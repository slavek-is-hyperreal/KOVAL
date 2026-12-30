# Rule files (`.automagicon`)

What SWARog does with an intrinsic is data: one rule per decision, in
`plugins/swarog/rules/*.automagicon`. How a lowering works is code: a rule names a C++
function of `plugins/swarog/lib/SWARogLower.cpp` or of a file it includes (`plugins/swarog/lib/lower/*.inc`). SWARog Ext uses the same format, schema
and tool: its link rules are described [below](#layer-link-swarog-ext); build-flag
and source rules are planned (see `docs/roadmap.md`).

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
| `layer` | `ir`; `asm` is one machine instruction in an assembly file (`match.mnemonics`, one LLVM feature in `requires`, a sequence of `asm/Sequences.inc` in `replace.function`, always `constant_time`; [assembly.md](assembly.md)); `link` has its own fields ([below](#layer-link-swarog-ext)). The names `flags` and `source` are reserved: a file with such a rule is refused ("not implemented"), never skipped. |
| `match` | `exact`: whole intrinsic names, or `prefix`: name prefixes. Generic intrinsics are named without a type suffix (`llvm.fma`). Four instructions have names in the same style: `llvm.fpext.half` (`fpext` of half), `llvm.fptrunc.half` (`fptrunc` of float to half), `llvm.fptrunc.double.half` (the same from double, in functions compiled for AVX512-FP16) and `llvm.fma.half` (fused multiply-add on half). |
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

`generic.round` needs SSE2 on the target; without it its library calls stay. On targets without SSE2
(no MXCSR, only the x87 control word), all supported half conversions and operations (float, double,
x87 extended and 64-bit integer conversions to half, half extensions, arithmetic, `frem`, `sqrt`,
`fma`/`fmuladd`, min/max, sign ops, rounding functions, compares, `atomicrmw` `fadd`/`fsub`/`fmax`/`fmin`,
and vectors) and bfloat truncations from float, double and x87 extended are lowered to pure integer
bitcode helpers returning `i16` (`eax`) instead of calling `__trunc*hf2` / `__trunc*bf2`, which return
in `xmm0`. Without SSE2, every half and bfloat integer helper rounds to nearest, ties to even, ignoring
the x87 control word (as the integer FMA helpers do). Any unsupported operation (such as `fp128` or
integers wider than 64 bits to half, transcendental math on half, or code compiled for AVX512-FP16)
stays refused.
On targets with SSE2, arithmetic, compares and integer conversions on half are first written out as conversions and
float operations, as the backend does. What stays a library call, as in the native build: double to
half (`__truncdfhf2`), and the math library on half. In code compiled for AVX512-FP16 double to half, the
constrained (`strictfp`) operations and rounding to integral values (`llvm.floor.f16`) are lowered too
([stage5c-fp16b.md](stage5c-fp16b.md)). Atomic arithmetic on half stays with LLVM and the run-time library.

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
| The server's `OPT_INS` and `docs/koval-toml.md` list exactly the opt-in keys | `cargo test` (`core/server/src/swarog.rs`) |

## Adding a rule

1. Write the lowering function (`Value *lowerX(Ctx &X, ...)`) in the file of its package,
   `lib/lower/<package>.inc`, or in `SWARogLower.cpp`, or reuse one. In a function with an opt-in variant, `X.variant()` says whether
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

A new opt-in key also goes into `OPT_INS` (`core/server/src/swarog.rs`) and
`docs/koval-toml.md`; `cargo test` fails until it does.

## AVX-512: ternary logic and shifts by an immediate

Most of AVX-512 is lowered by the packages of stage 5B
([wide512](stage5b-wide512.md), [intext](stage5b-intext.md), [float512](stage5b-float512.md),
[mem512](stage5b-mem512.md), [bf16](stage5b-bf16.md)). These came first, for targets without the feature:

| Instructions | Needs natively | Lowering |
|---|---|---|
| `vpternlogd/q`, 512 bit | AVX512F | the truth table as and/or/xor/not of the three operands |
| `vpternlogd/q`, 128 and 256 bit | AVX512F + VL | the same |
| `pslli`, `psrli`, `psrai` of dwords and qwords, 512 bit | AVX512F | generic shifts; a count of the element width or more gives 0, or the sign for `psrai` |
| the same of words, 512 bit | AVX512BW | the same |
| `psraiq`, 128 and 256 bit | AVX512F + VL | the same |

Their oracle is `equiv/avx512logic` (every `vpternlog` immediate at every width;
run-time and constant counts) against SDE Skylake-X; mutations 90 to 92.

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
replace the default lowering (`SWAROG_ALLOW`, `SWAROG_FMA_IMPL`, `SWAROG_X87`) and tests without
an oracle program (`optin`, `tzcnt`, `ct`) are no evidence. Evidence carries the
hash of the plugin and of the test source, so results of another build are refused.

The machine-readable data is committed, one file per LLVM major,
`matrix/llvm<major>.json`:

- One build has one LLVM, so the summary over all majors needs the results of the
  others; and only a run with Intel SDE can produce them, which the CI runs on
  a push and the image builds do not have (the nightly `swarog-sde` workflow has SDE).
- One line per intrinsic and sorted names keep the diff to the lines of the
  changed rule (about 1.7 MB in total).

### Checks and update

| Check | Needs |
|---|---|
| `ctest -R swarog-rules`: the JSON files agree with the rule files, every tested cell names a rung of an oracle, the Markdown is what the JSON files give | nothing |
| `ctest -R swarog-matrix`, after the equivalence groups: the JSON file of this LLVM is what the plugin and the tests give | LLVM; without SDE it compares everything except the test results |

After a change of a rule, a rung or a test, for every LLVM major:

```bash
SWAROG_MATRIX_UPDATE=1 ctest --test-dir build-llvm19 -R 'swarog-(equiv|sse4|bmi|crypto|fp|sse3avx|wide512|intext|float512|mem512|bf16|matrix)'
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
python3 plugins/swarog/tools/automagicon/matrix.py drift --llvm 24 --names names.txt
```

`ctest` of a build for a major without a committed file prints the same comparison
and fails.

## Layer link (SWARog Ext)

A link rule replaces a linked function X by an implementation Y in a whole C/C++
program, or only lists where X is called. The files are `rules/link/*.automagicon`;
the code they name is next to them (`rules/link/src/`, `rules/link/oracle/`). The
build server compiles them in (`core/server/src/extlink.rs`) and a project enables them
in `koval.toml` (`[swarog_ext] link`, see `docs/koval-toml.md`). They are in a
directory of their own, so the ir tools (`generate`, `cover`, the matrix, the
doctor) never see them; those tools also ignore link rules passed to them.

```json
{ "id": "ct-memcmp", "layer": "link",
  "match": { "symbols": ["memcmp", "bcmp", "__memcmpeq"] },
  "when": { "targets": ["x86_64-unknown-linux-gnu"], "languages": ["c", "c++"], "libc": "glibc" },
  "action": "replace",
  "replace": { "method": "wrap", "source": "src/ct_memcmp.c",
               "cflags": ["-fno-builtin-memcmp", "-fno-builtin-bcmp"] },
  "oracle": { "driver": "cmp3", "source": "oracle/cmp3.c",
              "checks": [ { "symbol": "memcmp", "compare": "sign" },
                          { "symbol": "bcmp", "compare": "zero" },
                          { "symbol": "__memcmpeq", "compare": "zero" } ] } }
```

| Field | Meaning |
|---|---|
| `match.symbols` | The functions (linker symbols) the rule is about. |
| `when` | Where it may apply: `targets` (Rust target triples), `languages` (`c`, `c++`), `libc` (`glibc`). A project that enables it for anything else is refused. |
| `action` | `replace` (needs `replace` and `oracle`) or `detect` (needs `reason`; `replace` and `oracle` are not allowed). |
| `replace.method` | `wrap`: `-Wl,--wrap=<symbol>` for every symbol; the source defines `__wrap_<symbol>` for each (checked). `defsym` is reserved and refused: `--defsym` would also give the definition to shared libraries that call the symbol, which changes them too. |
| `replace.source` | The C source of Y, built by the server in the build VM with the build's `CC` and `-O2 -fPIC -fno-builtin`. Its `__wrap_` functions should be hidden, so that a shared library linked with the same flags does not export them. |
| `replace.cflags` | Only `-fno-builtin-<symbol of the rule>`: flags for the project build that keep calls as calls (otherwise the compiler may inline them or call another symbol). |
| `oracle.driver` | A driver kind the server knows: it makes the inputs and computes the reference results. `cmp3`: `int f(const void *, const void *, size_t)`. |
| `oracle.source` | The driver program: it reads the inputs, calls X (the library's) and `__wrap_X` on each and prints both results. |
| `oracle.checks` | Exactly one per symbol: `compare` is `exact` (equal values), `sign` (equal signs) or `zero` (both zero or both non-zero), the contract of the function. |
| `reason`, `note` | As for ir rules; `reason` is printed with every detected call. |

**Rules without an oracle never rewrite.** The schema allows `replace` and
`oracle` only together, and `detect` with neither; a detect rule adds no flags and
no files to a build.

**How a rule is proven.** The oracle runs in the build VM before the project's
code: X and Y on the same inputs (for `cmp3` about 3,600 cases), compared by the
server with its own reference: X must agree with it (else there is no verdict) and
so must Y (else the rule is wrong and the job fails). The guest also compares the
outputs with the reference results the server sends and stops before the build
when they do not pass. After the build the server
disassembles the returned programs (`core/server/src/extlink_sites.rs`): calls of
`__wrap_X` (redirected), calls of X through its PLT entry or GOT slot or of a
definition in the program (not redirected), and compares the bytes of each
`__wrap_X` with those of the driver that passed. Equivalence is shown on the tested
inputs only: a driver kind is added only for functions whose contract a finite,
structured input set covers well (for `cmp3`: every length up to 72, differences at
the start, middle and end, bytes that tell signed from unsigned, a later difference
of the opposite sign, long and random buffers, all alignments).

**Known limit of `--wrap`.** It redirects only undefined references. Calls inside
the object file that defines X, and calls inside shared libraries, keep using X.
The first kind is listed with each site (and fails the job unless the project
accepts it); the second is listed per library.

**Format version.** Link rules did not change the format's version: a file with
a link rule was refused by every earlier reader ("not implemented"), so no reader
can misread one.

### Checks

| What | Where |
|---|---|
| Schema, the files exist, `__wrap_` defined for each symbol, `cflags` name only symbols of the rule, one check per symbol, one replacement per symbol over all files, `defsym` refused | `automagicon.py link` and `check`, `ctest -R swarog-rules` |
| The server compiles the same plan as `automagicon.py link`, and every file of `rules/link` is compiled in | `cargo test -p server extlink` |
| Inputs, reference, judging; flags; the sites of a program compiled on the test machine | `cargo test -p server extlink` |
| A real C build in a Firecracker VM: rule applied, oracle run, sites and record; a wrong replacement fails; a detect rule changes nothing | `KOVAL_TEST_FC=1 cargo test -p server test_ext_link_c_in_vm` |

### The shipped rules

| Rule | Why |
|---|---|
| `ct-memcmp` (replace) | `memcmp` on a secret (a MAC, a token) leaks where the first difference is through its time; this is a classic timing bug, and a whole program can be fixed without touching its code. The replacement reads every byte without a branch on the data and returns glibc's value (the byte difference), so the sign, the only result C promises, is the same. Its oracle can show equivalence because the contract is small and the inputs cover it. Constant time itself is a property of the code (no data-dependent branch, checked by reading it), not something the oracle measures. |
| `audit-unbounded-copy` (detect) | `strcpy`, `strcat`, `sprintf`, `vsprintf`, `gets` copy into a buffer whose size they are never told. A bounded replacement cannot be made at link time: only the compiler knows the size of the destination (`_FORTIFY_SOURCE`), so the rule only lists the calls. |

