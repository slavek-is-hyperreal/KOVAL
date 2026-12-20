# Rule files (`.automagicon`)

What SWARog does with an intrinsic is data: one rule per decision, in
`swarog/rules/*.automagicon`. How a lowering works is code: a rule names a C++
function of `swarog/lib/SWARogLower.cpp`. The same format is meant for SWARog Ext
(link, build-flag and source rewrites, see `docs/roadmap.md`).

At build time `tools/automagicon/automagicon.py` (Python standard library only)
checks the files and writes `SWARogRules.inc`, the C++ tables for the LLVM major
being built. The plugin contains the tables; it reads no file at run time. The
generated file is not committed.

## Format, version 0

A file is JSON with a header and a list of rules. The schema is
`rules/automagicon.v0.schema.json`; the tool interprets that file, so there is no
second definition of the format.

```json
{
  "format": "automagicon",
  "version": 0,
  "description": "...",
  "rules": [
    { "id": "avx2.psllv", "layer": "ir",
      "match": { "exact": ["llvm.x86.avx2.psllv.d", "llvm.x86.avx2.psllv.q"] },
      "requires": "avx2", "action": "lower",
      "replace": { "function": "lowerPsxxv", "args": { "shift": "shl" } },
      "oracle": ["equiv/avx2"] }
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | Stable, unique over all files. Used in messages and by `-swarog-debug-drop-rule`. |
| `layer` | `ir`. The names `link`, `flags` and `source` are reserved: a file with such a rule is refused ("not implemented"), never skipped. |
| `match` | `exact`: whole intrinsic names, or `prefix`: name prefixes. Generic intrinsics are named without a type suffix (`llvm.fma`). Two instructions have names in the same style: `llvm.fpext.half` (`fpext` of half) and `llvm.fptrunc.half` (`fptrunc` of float to half). |
| `llvm` | Optional `min` and `max` LLVM major (inclusive) for which the rule exists. |
| `requires` | Feature spec that makes the instruction legal: `a`, `a+b` (both), `a+b\|c` (either alternative), `""` (always). LLVM feature names, plus the synthetic `rdtscp`. |
| `requires_narrow` | Optional: replaces `requires` for the 128 and 256-bit forms of a name (suffix `.128`/`.256`, else the first vector type in the name). Used by AVX-512 families, whose narrow forms need AVX512VL or have a VEX twin. |
| `requires_operand` | Optional: a C++ function that asks for one more feature depending on an immediate (`sseCmpPredicate`: compare predicates 8 to 31 need AVX). |
| `action` | What to do when the target lacks the feature, see below. |
| `replace` | The C++ `function`, its `args`, and `helpers`: the bitcode helpers it may link ([helpers.md](helpers.md)). |
| `opt_in` | `key` (for `-swarog-allow`, `SWAROG_ALLOW` and `[swarog] allow` in `koval.toml`) and `reason`, printed in every warning. |
| `reason` | Printed in the error; only for action `error`. |
| `oracle` | Tests that prove the replacement, as `<group>` or `<group>/<equivalence test>` of `test/run-tests.sh`. |
| `constant_time` | `true`: the default replacement is checked by the constant-time checker (group `ct`). |
| `note` | For the reader of the file; not used. |

| `action` | Target has the feature | Target lacks it |
|---|---|---|
| `native` | native instruction | error: no lowering exists |
| `error` | native instruction | error with `reason`: must never be lowered |
| `lower` | native instruction | `replace`. With `opt_in`, the key selects a weaker variant of the same function, with a warning per use |
| `opt-in` | native instruction | error unless the key is given; then `replace`, with a warning per use |

`lower` and `opt-in` need `replace`, `oracle` and an `exact` match. An intrinsic
without a rule is an error for every target.

## Which rule wins

1. A rule whose `exact` list contains the name.
2. Otherwise the rule with the longest matching `prefix`.

The order of rules and files never matters. The same string may not occur in two
rules whose LLVM ranges overlap, whether as `exact` or as `prefix`: the tool
reports it as ambiguous. The winning rule is used as a whole; nothing is inherited
from a less specific one.

## Generic IR

A generic intrinsic or instruction is legal for every target, so a rule for one applies only where
LLVM's own expansion would be a library call or wrong: in a function that was **compiled for** the
feature (its own `target-cpu` and `target-features`, before the pass rewrites them), on a target
without it. `floorf` in a function without SSE4.1 stays what it is: the program already needs libm.

| Rule | Function compiled for | Without the rule |
|---|---|---|
| `generic.fma`, `generic.fmuladd` | FMA or AVX512F | `fmaf` / `fma` |
| `generic.round` (floor, ceil, trunc, roundeven, rint, nearbyint, round of float and double) | SSE4.1 | `floorf`, `roundevenf`, ... per element |
| `generic.half-to-float`, `generic.float-to-half` | F16C | `__extendhfsf2`, `__truncsfhf2` per element |
| `generic.pdep`, `generic.pext` (LLVM 23) | any | - |

`generic.round` and the half rules need SSE2 on the target; without it the library calls stay.
Arithmetic, compares and integer conversions on half are first written out as conversions and
float operations, as the backend does. What stays a library call, as in the native build: double to
half (`__truncdfhf2`). Not handled: constrained (`strictfp`) intrinsics, and math intrinsics
directly on half (`llvm.floor.f16`).

## Checks

| What | Where |
|---|---|
| Schema, unknown or repeated fields, reserved layers, duplicate ids, ambiguous matches, unknown functions and arguments, missing oracle | every build (`generate`) |
| Oracle names an existing test; negative tests of all of the above; no opt-in key in the C++ source | `ctest -R swarog-rules` (no LLVM needed) |
| The lowered object of every test program and rung needs no library function that its native build does not need | every `group_equiv` test, the `strip` group and the inventories (`test/check-new-symbols.sh`) |
| The oracle's program really calls the rule's intrinsics | every `group_equiv` test (`automagicon.py cover`) |
| Every intrinsic of this LLVM has a rule, every rule decides at least one, feature names exist | `ctest -R swarog-table` |
| The tests notice a wrong rule (feature spec, argument) | mutations 31 and 32 of `test/run-mutation.sh` |
| The support matrix is up to date | `ctest -R swarog-rules`, `ctest -R swarog-matrix` (below) |
| The server's `OPT_INS` and `docs/koval-toml.md` list exactly the opt-in keys | `cargo test` (`server/src/swarog.rs`) |

## Adding a rule

1. Write the lowering function in `SWARogLower.cpp` (`Value *lowerX(Ctx &X, ...)`),
   or reuse one. In a function with an opt-in variant, `X.variant()` says whether
   the rule's key was given.
2. A new function or argument is registered in `FUNCTIONS` in `automagicon.py`:
   the argument names, and the C++ expression for each word a rule may use.
   `split128` is accepted by every function: on targets with the named 128-bit
   intrinsic (SSE2 for `llvm.x86.sse2.*`, else SSSE3) it is applied to both halves instead.
3. Add the rule to the file of its family. Check the feature spec against the SDM
   (`tools/doccheck`) and the backend (`tools/llvm-port/verify-features.sh`).
4. Add the test that is its oracle, and name it.
5. Build and run `ctest` for every supported LLVM major, and update the support
   matrix (below).

A new opt-in key also goes into `OPT_INS` (`server/src/swarog.rs`) and
`docs/koval-toml.md`; `cargo test` fails until it does.

## Support matrix

[support-matrix.md](support-matrix.md) says what SWARog does with every x86
intrinsic on every rung (target CPU of the tests) in every tested LLVM major.
`tools/automagicon/matrix.py` generates it; nothing in it is typed by hand:

| Part | Source |
|---|---|
| Intrinsics of an LLVM major, feature set of a rung, decision per cell | the pass itself: `opt -swarog-list-cells -swarog-target-cpu=<cpu>` |
| Rungs, test configurations | the `group_equiv` calls of `test/run-tests.sh` |
| Rule, opt-in key, oracle | `rules/*.automagicon` |
| Evidence | every `group_equiv` test writes, per rung, whether the output was that of the oracle and which intrinsics the pass lowered in the program (its report). |

A cell is `lowered` only if a test that the rule names as oracle lowered the
intrinsic on that rung and passed; otherwise it is `untested`. Settings that
replace the default lowering (`SWAROG_ALLOW`, `SWAROG_FMA_IMPL`) and tests without
an oracle program (`optin`, `tzcnt`, `ct`) are no evidence. Evidence carries the
hash of the plugin and of the test source, so results of another build are refused.

The machine-readable data is committed, one file per LLVM major,
`matrix/llvm<major>.json`:

- One build has one LLVM, so the summary over all majors needs the results of the
  others; and only a run with Intel SDE can produce them, which CI and image
  builds do not have.
- One line per intrinsic and sorted names keep the diff to the lines of the
  changed rule (about 0.9 MB in total, 35 kB compressed).

### Checks and update

| Check | Needs |
|---|---|
| `ctest -R swarog-rules`: the JSON files agree with the rule files, every tested cell names a rung of an oracle, the Markdown is what the JSON files give | nothing |
| `ctest -R swarog-matrix`, after the equivalence groups: the JSON file of this LLVM is what the plugin and the tests give | LLVM; without SDE it compares everything except the test results |

After a change of a rule, a rung or a test, for every LLVM major:

```bash
SWAROG_MATRIX_UPDATE=1 ctest --test-dir build-llvm19 -R 'swarog-(equiv|sse4|bmi|crypto|fp|matrix)'
```

### A new LLVM major

`drift` compares the intrinsics of an LLVM with the rules before anything is built
for it: names that are new (and the rule whose prefix takes them, which may be
wrong for them), names that are gone, names without a rule, and rules without a
name. It exits with 1 for the last two.

```bash
for p in "" -intrinsic-prefix=x86; do
  llvm-tblgen -gen-intrinsic-enums $p -I $LLVM/include $LLVM/include/llvm/IR/Intrinsics.td
done > names.txt
python3 swarog/tools/automagicon/matrix.py drift --llvm 24 --names names.txt
```

`ctest` of a build for a major without a committed file prints the same comparison
and fails.
