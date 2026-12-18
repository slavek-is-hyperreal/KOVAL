# Idea: a code graph of every build, and structured queries for agents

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
does: `koval plan` shows every default as an explicit decision ("hardware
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

## Not taken over

- Heavy infrastructure (separate graph and vector databases, a model in the
  loop): Koval stays mechanical and reproducible.
- Classical-only signatures for anchors: Koval's policy is post-quantum.

## Open questions

- Graph granularity for C++ templates and Rust generics (one node per
  definition, instantiations as metadata?).
- Size limits for very large projects (store per-file shards, keyed by file
  hash, reused across builds through the cache).
- Which languages need a parser at all once the compiler view exists
  (Fortran and COBOL for legacy numeric code are candidates).
