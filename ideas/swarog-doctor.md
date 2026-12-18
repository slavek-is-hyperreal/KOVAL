# Idea: `swarog doctor`, ISA detection and rewrite advice for people and AI agents

Status: idea only, not planned yet (owner's note, 2026-12-18).

## The situation it is for

A program dies with "Illegal instruction" (SIGILL), or a build refuses to
start because the code needs AVX2 and the machine has only AVX. Today someone
has to find out by hand which instruction failed, which ISA extension it
belongs to, which function and source line it came from, and what to do about
it. An AI coding agent in the same situation sees only "exit code 132" and
guesses.

## What it would do

One command, mechanical, no AI inside:

```
swarog doctor <binary> [--cpu <name> | --profile <koval hardware profile>] [--json]
swarog doctor --core <core file> <binary>
swarog doctor <source dir or .ll/.bc> --target-cpu <name>
```

1. **Detect.** Find every instruction the target CPU cannot run:
   - in a binary: disassemble (XED, already used by `scan-asm`), compare each
     instruction's ISA set with the target's features (`check-isa`);
   - after a crash: take the faulting address from the core file or the
     kernel log, decode that one instruction;
   - in source or IR: list the `llvm.x86.*` intrinsics and the target
     features the code requests (what the SWARog pass already classifies).
2. **Locate.** Map each finding to function, file and line through debug
   info (DWARF), and to the intrinsic name where it came from one.
3. **Classify** with SWARog's own table: for each finding, whether SWARog
   lowers it (and on which rung), keeps it native, refuses it (hard error,
   e.g. RDRAND), or needs an opt-in with a stated semantic change.
4. **Advise**, as data, not as edits:
   - "rebuild with SWARog for `ivybridge`: 41 of 43 sites are lowered
     automatically" (with the exact command, or the Koval build request);
   - "2 sites need a decision: `_rdrand64_step` in `rng.c:88` (no software
     equivalent; use the OS random source), `_xbegin` in `lock.c:12`
     (opt-in `rtm-abort` keeps the fallback path)";
   - the expected cost where known (instruction counts per helper from the
     stage docs).

## Why a CLI is enough (and MCP is optional)

An agent already runs commands. A CLI with a stable `--json` output (schema
version, stable finding codes, exit codes in the Koval style: 0 nothing to do,
1 findings, 2 usage, 5 refused by policy) gives an agent everything:

```json
{"schema":1,"type":"doctor","target":"ivybridge",
 "findings":[{"code":"SW-F0001","insn":"vpmaddubsw ymm","isa":"AVX2",
   "function":"ggml_vec_dot_q4_0_q8_0","file":"ggml-quants.c","line":4012,
   "intrinsic":"_mm256_maddubs_epi16","swarog":"lowered","rung":"avx"}],
 "summary":{"lowered":41,"native":120,"refused":1,"opt_in":1},
 "next":[{"action":"rebuild","command":"..."}]}
```

The agent then decides what to change in the source, or simply rebuilds
through SWARog. An MCP server would be a thin wrapper over the same JSON for
clients that prefer tools to shell commands; it adds nothing the CLI cannot
do, so it comes after the CLI, if ever.

The rewriting itself stays mechanical (the SWARog pass). The tool only tells
a person or an agent what is wrong and what the mechanical options are.

## How it fits Koval

- `koval doctor <binary>` in the CLI design (docs/cli.md) is the same idea at
  the Koval level: it would call this, with the machine's hardware profile as
  the target.
- A failed run reported back to Koval (exit 132) could attach the doctor
  report to the build, so the panel shows "this binary needs AVX2 at
  `foo.c:123`; rebuild for this machine?".

## Pieces that already exist

- `swarog/tools/check-isa.sh` and `scan-asm.py` (XED decoding, per-target
  ISA checks).
- The SWARog classification table (`opt -swarog-list-table`).
- Target-feature sets per CPU from LLVM, including the AES gap found in
  stage 4.
- The Rust intrinsic matrix, which shows the expected outcome per intrinsic
  and target.

## Open questions

- Source mapping without debug info: function symbols only, or also
  heuristics from the intrinsic pattern.
- Static scan of a whole binary reports code that never runs (dispatch
  paths guarded by CPUID). It must tell guarded sites from unguarded ones,
  or at least say that it cannot.
- Shared libraries: scan the whole dependency closure (`ldd`) or only the
  main binary.
