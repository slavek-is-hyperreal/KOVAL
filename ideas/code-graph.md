# Idea: a code graph of every build, and structured queries for agents

> Since then: part of the plan in [docs/roadmap.md](../docs/roadmap.md#binary-insight-for-people-and-agents); not built.

Status: idea only (2026-12-18). Not planned yet.

Koval already has the project's sources inside the sandbox and the compiler's
view of them (LLVM IR, debug info). A small, deterministic code graph made
during the build would let people and agents ask *where* and *why*, not only
*what*. Everything here is mechanical: no language model inside Koval.

## 1. A light code graph per build

Produced in the guest next to the artifact, as a JSON file (no graph
database):

- **Nodes:** file, module, function, method, type; for numeric legacy code
  also records and data items.
- **Edges:** `contains` (file → symbol, always one hop), `declares` (lexical
  scope: type → method, module → function), `calls`, `imports` (including
  `#include`), `implements`/`extends` where the language has them.
- **Deterministic ids:** `function:<path>:<name>`, with `#L<line>` appended
  only when the same name is defined twice in one file (overloads,
  conditional definitions). The same commit always gives the same ids, so
  graphs of two builds can be diffed.
- **No noise:** anonymous closures and lambdas are not nodes of their own;
  they are attributed to the enclosing function.
- **Source of truth:** first what the compiler already knows (LLVM IR call
  graph, DWARF), which is exact for the code that was actually compiled;
  language parsers only where no compiler view exists.

Uses:

- `swarog doctor` (see [swarog-doctor.md](swarog-doctor.md)): "AVX2 in
  `quantize_row`, called from `ggml_compute_forward` and `main`", i.e. on a
  hot path, and help telling CPUID-guarded code from unguarded code.
- The panel's "why this build" view: which functions received which
  instructions, which got lowered by SWARog, which stayed native.
- Build diffs: functions added, removed or changed between two commits, and
  how their instruction mix changed.

## 2. Signed anchors from the binary back to the source

The provenance record (see `docs/provenance.md`) gains anchors: binary
symbol (or address range, by build-id) → commit, file, function id from the
graph. The anchors are inside the signed provenance (ML-DSA-87 + SLH-DSA), so
tampering with either the binary or the mapping is detectable. This is what
lets a crash report, a SWARog finding or a security advisory point at a
source line of *this* binary.

## 3. Agents produce query trees, never query strings

Agents ask Koval about the code graph, the SWARog matrix and the build
history. Instead of a free-text or string-built query language, the query is
a JSON tree that Koval compiles:

```json
{"schema": 1,
 "start": {"alias": "f", "kind": "function", "where": {"uses_isa": "AVX2"}},
 "steps": [{"from": "f", "to": "caller", "edge": "calls", "direction": "in",
            "min_depth": 1, "max_depth": 3, "role": "collect"}],
 "return": ["f", "caller"]}
```

- Syntax errors are impossible (the tree either parses or is rejected with
  an explanation) and injection is impossible (all values are bound, never
  spliced into text).
- The same request shape works from the CLI (`koval query --json`), the
  panel and an agent.

## 4. No silent defaults

A query step, a build request or a doctor run states everything that
decides its result. A missing required field is a parse error with an
explanation, not a guess. For builds this extends what the cache key already
does: `koval plan` (planned: the command exists but returns `KV-U0003` until the server has a plan endpoint) would show every default as an explicit decision ("hardware
defaults: on, because `koval.toml` has no `[defaults]`").

## 5. Empty is a valid answer

Every step declares its role:

| role | what the step does | when nothing matches |
|---|---|---|
| `filter` | narrows the result | the row disappears |
| `collect` | enriches the result | empty list, the row stays |

Reports keep "nothing found" apart from "could not check" (`unknown`), so
"no AVX2 in this library" never silently means "this library was not
scanned".

## 6. Threads and the data they share (owner, 2026-12-22)

The same graph can also hold **data objects** (global variables, heap
allocations by their allocation site) and two more kinds of edges: `starts`
(a function starts a thread that runs another function) and `reads`/`writes`
(a function uses an object). An object that functions of two threads reach is
*shared*. Each such answer is one of three: proven private, shared, unknown;
unknown counts as shared.

Uses: [SWARog Emu64](swarog-emu64.md) (only shared 64-bit data needs indivisible
accesses, private data can use the cheap pair of registers), Runtime stage R4
(missing atomic operations), and "which data do these threads share" as a
question a person or an agent may ask.

Limit: two pointers often cannot be proven to differ, so the graph will say
"unknown" often. How often, on real programs, is the first thing to measure.

## Not taken over

- Heavy infrastructure (separate graph and vector databases, a model in the
  loop): Koval stays mechanical and reproducible.
- Classical-only signatures for anchors: Koval's policy is post-quantum.

## Market check and decisions (2026-12-18)

A market review (sources below) changed the emphasis:

- **General code navigation for agents is a commodity.** Agents already
  use grep, clangd and rust-analyzer (official Claude Code plugins), IDE
  whole-codebase indexes, and a dozen MCP servers that build C++ graphs;
  GitHub archived stack-graphs. Koval should not compete there.
- **What only Koval can offer is the binary side:** which instructions each
  compiled function and instance uses, what SWARog lowered, whether code sits
  behind a CPUID guard, and build-id anchors. Source indexers (SCIP, LSP,
  clangd) cannot see this, because they read source, not what was compiled.
- **Demand for `swarog doctor` is well documented:** SIGILL on older CPUs in
  local LLM tools (Ollama, llama.cpp), PyTorch on import, games, and RHEL 10
  refusing to boot without x86-64-v3; x86-64 levels stay fragmented across
  distributions. No existing tool combines detection, guard classification,
  source location and advice (`elfx86exts` lists ISA sets only).
- **Per-function signed anchors are speculative** today: SLSA and in-toto
  work per artifact; the EU Cyber Resilience Act requires machine-readable
  SBOMs from December 2027, per component. Anchors come after ordinary
  per-artifact attestation.

### Answers to the open questions

1. **Templates and generics: a hybrid, built from IR.** One definition node
   (file and line from DWARF) plus one child node per instantiation, linked
   by `instantiates`, carrying the symbol, its instruction mix, size, SWARog
   status and flags. Queries collapse to the definition unless a step asks
   for `expand: "instances"`. Rules:
   - a template never instantiated has no instance node, and the report says
     the definition was not compiled;
   - instance ids get a suffix from the demangled path plus generic
     arguments, never from raw Rust mangled names (their hash changes with
     `-C metadata`);
   - the first version already needs `inlined_into` edges from DWARF
     inlined subroutines, otherwise "called from" is wrong at `-O2`.
2. **Size and storage: shards per compile unit, not per source file**, since
   one header compiles differently under different macros and `-march`.
   - Shard key = input hash + effective flags + target + toolchain + graph
     schema version (a subset of the cache key), so unchanged units are
     reused across builds.
   - Definitions from headers stored once, by content hash.
   - A manifest of shards per build; a diff of two builds starts as a diff
     of manifests.
   - Format: NDJSON compressed with zstd; SCIP only as a later export.
   - Limits are explicit (`"truncated": true` with a reason), never silent.
3. **Languages: no source parsers in the first version.** C, C++ and Rust
   come from IR and DWARF. Fortran later through flang (gfortran gives DWARF
   only); it matters for HPC. Go and Zig: DWARF only. COBOL: not pursued (its
   market is mainframe migration, and native COBOL builds go through
   generated C anyway).

### First version (MVP), in order

1. `swarog doctor --json` with layered guard detection (see
   [swarog-doctor.md](swarog-doctor.md)).
2. Per-build function graph for C, C++ and Rust: per-instance instruction
   mix, `calls`, `inlined_into`.
3. A small set of JSON query steps in the CLI.
4. Build diffs from shard manifests.

Later: signed anchors, Fortran via flang, SCIP export or an MCP server, Go
and Zig.

### Sources (selection)

- Sourcegraph SCIP and scip-clang design: https://github.com/sourcegraph/scip ,
  https://github.com/sourcegraph/scip-clang/blob/main/docs/Design.md
- Kythe schema: https://kythe.io/docs/schema/ ; Glean:
  https://engineering.fb.com/2024/12/19/developer-tools/glean-open-source-code-indexing/
- rustc monomorphization collector:
  https://doc.rust-lang.org/nightly/nightly-rustc/src/rustc_monomorphize/collector.rs.html
- Claude Code code intelligence plugins: https://code.claude.com/docs/en/plugins/code-intelligence
- GitHub stack-graphs (archived): https://github.com/github/stack-graphs
- PyTorch AVX2-only discussion: https://dev-discuss.pytorch.org/t/dropping-avx-support-avx2-only/202
- llama.cpp SIGILL report: https://github.com/ggml-org/llama.cpp/issues/1583
- RHEL 10 and x86-64-v3: https://developers.redhat.com/articles/2024/01/02/exploring-x86-64-v3-red-hat-enterprise-linux-10
- Fedora x86-64-v3 packages: https://fedoraproject.org/wiki/Changes/Build_x86-64-v3_Packages
- Ubuntu amd64v3: https://ubuntu.com/blog/optimising-ubuntu-performance-on-amd64-architecture
- elfx86exts: https://github.com/pkgw/elfx86exts
- SLSA: https://slsa.dev/spec/v1.2/onepage ; EU CRA reporting:
  https://digital-strategy.ec.europa.eu/en/policies/cra-reporting

Evidence gaps: no independent benchmark of agents on template-heavy C++;
Fortran usage figures come from HPC centre reports and forums.

## Open questions

- None of the original three remain open (answered above). New: how to
  present per-instance instruction mixes in the panel without overwhelming
  it (collapsed by default).
