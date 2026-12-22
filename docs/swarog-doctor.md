# `swarog doctor`

Finds every instruction a target CPU cannot run in a binary and in its whole
shared-library closure, says where it is (file, function, DWARF file:line),
classifies it with SWARog's rule files, says whether it sits behind a CPUID
guard, and gives the advice as data. Mechanical, no AI inside. Design and
background: [ideas/swarog-doctor.md](../ideas/swarog-doctor.md); roadmap:
"Binary insight for people and agents", item 1.

Status (MVP): binaries and their closure, static analysis only. Not yet: core
files, source or IR input, a confirming run under Intel SDE, `koval doctor`.

```
swarog doctor <binary> --target <cpu | native | profile.json> [--json]
              [--sysroot <dir>] [--library-path <dir>]... [--no-closure] [--verbose]
```

The tool is the `swarog` binary of the `swarog-doctor` crate
(`cargo build -p swarog-doctor`). Its library holds the ISA feature table
that the server's host scan uses too, so both agree on what a target lacks.

A CI check built on it: the GitHub Action [`action/doctor`](../action/doctor/README.md)
(release binaries against a minimum CPU, `fail-on` unguarded / unknown / never).

## Target

- A CPU name as LLVM's `-march` defines it: `x86-64`, `x86-64-v2`,
  `x86-64-v3`, `x86-64-v4`, `core2`, `nehalem`, `westmere`, `sandybridge`,
  `ivybridge`, `haswell`, `broadwell`, `skylake`, `skylake-avx512`. These are
  the CPUs a SWARog build targets (`SWAROG_TARGET_CPU`). LLVM leaves AES out
  of Westmere to Broadwell, so an AES instruction is outside `ivybridge`
  although most Ivy Bridge chips have AES; describe a real machine with its
  profile instead. `rdtscp` and `monitor`, which LLVM does not model, are
  added from `nehalem` and `core2` up.
- `native`: the flags of `/proc/cpuinfo` on this machine.
- A KOVAL hardware profile (`*.json`, [hardware-profile.md](hardware-profile.md)):
  its `cpu.flags`, as the server's scan uses them.

## Library closure

`DT_NEEDED` is followed recursively with glibc's search order: `DT_RPATH`
(only without `DT_RUNPATH`, inherited from the loading objects), then
`--library-path` (where `LD_LIBRARY_PATH` would be; the environment is not
read, so the result does not depend on the shell), then `DT_RUNPATH`, then
the directories of `/etc/ld.so.conf` with its `include` lines (the source of
`ld.so.cache`; the cache file is not read), then the default directories.
`$ORIGIN` is expanded; entries with `$LIB` or `$PLATFORM` are skipped and
listed in `closure.skipped_entries`. A candidate of the wrong class or
machine is skipped. The program interpreter (`PT_INTERP`) is part of the
closure. With `--sysroot`, every absolute path is looked up under it,
absolute symbolic links inside it included.

A library that is not found is listed in `closure.unresolved` with the
directories searched; it is never guessed, and the exit code is 1. Libraries
loaded with `dlopen` are not visible to this walk.

## Classification with the rule files

The rules (`swarog/rules/*.automagicon`, compiled into the tool) are written
per LLVM intrinsic; a binary shows instructions. The doctor therefore maps on
the feature level: for each instruction it takes the set of features the
target lacks (LLVM spelling) and looks at every rule with a `requires`
alternative containing that whole set.

| `swarog` | When |
|---|---|
| `lowerable` | every matching rule is `lower` (optionally with a faster opt-in variant, listed in `opt_in_keys`) |
| `opt_in` | every matching rule is `opt-in`: SWARog lowers only with the key, with a stated semantic change |
| `error` | every matching rule is `error`: no software equivalent (`reasons`) |
| `no_lowering` | every matching rule is `native`: SWARog keeps the instruction and has no lowering |
| `unknown` | no rule names the features (for example `lzcnt`, `popcnt`, `movbe`: LLVM has no intrinsics for them), or the rules disagree |

A binary cannot show whether an instruction came from an intrinsic, from the
compiler's own code generation (a build for the target does not emit it) or
from inline assembly (never lowered). `lowerable` therefore means "SWARog's
rules lower every intrinsic of this feature", not a promise for the exact
site. `tzcnt` on a target without BMI1 is counted separately
(`tzcnt_on_non_bmi`), as in the server's scan: LLVM emits it as `rep bsf`.
`prefetchw` in 64-bit code on a target without it is counted separately too
(`prefetchw_as_hint`): it is only a hint. AMD APM volume 3 lists it as supported
whenever long mode is; the Intel SDM (volume 3B, undefined opcodes) says that
`0F 0D` opcodes not otherwise defined behave as NOP, from which we infer the
same for Intel processors that predate the instruction. In 32-bit code it stays
a violation.

## Guard detection

Every site (an instruction the target lacks) gets one state:

- **`guarded`**: proven by level 1 (ifunc) or level 2 (a CPUID test), below.
- **`unguarded`**: the file has no guard mechanism at all: no ifunc symbol,
  no `IRELATIVE` relocation, no `cpuid`/`xgetbv`, no CPU-feature symbol
  (`__cpu_model`, `__cpu_indicator_init`, `std_detect`, glibc's
  `__x86_get_cpu_features`). A caller in another module, or a `dlopen` after
  a check in another module (ggml's CPU backend variants), can still guard
  it, so `unguarded` is a statement about this file only.
- **`unknown`**: everything else, with a `reason`.

A false `guarded` would hide a crash, so every doubt resolves to `unknown`.
The analysis is static; confirm with a run under Intel SDE emulating the
target.

### Level 1: ifunc

The function is an ifunc implementation, or reached only from one. Evidence
is required: an ifunc resolver (the value of an `STT_GNU_IFUNC` symbol, or the
addend of an `R_X86_64_IRELATIVE` / `R_386_IRELATIVE` relocation) takes the
address of the function's start with `lea` (or an absolute immediate), and
every other reference to the function comes from functions in the same set: no
direct call or jump from other code, no call from the resolver itself, no
pointer in data sections or relocations, not exported, not the entry point or
`DT_INIT`/`DT_FINI`, no reference from code outside every known function.
Callees reached only by calls and jumps from such functions are included;
functions whose address they take are not. GCC/Clang `target_clones` and the
`ifunc` attribute are recognised this way, in stripped files too (function
extents then come from `.dynsym` and `.eh_frame`).

Not checked: that the resolver's condition tests the feature the
implementation needs.

One named exception, applied only to the file whose soname is `libc.so.6`:
`__libc_ifunc_impl_list` (GLIBC_PRIVATE, used by glibc's own tests) takes the
address of every ifunc variant to fill a table in which each entry carries its
CPU condition. Its address-takes are not counted as references; a file where
this applied lists it in `mechanisms.ignored_address_takers`.

### Level 2: CPUID tests (x86-64 only)

A site is `guarded` when every path to it, across calls, passes a test that
proves the features it needs. The proof is a data-flow analysis of the machine
code; it needs no symbols for the code and does not look for patterns.

1. **Facts.** A fact is "this CPU has feature F" or "the operating system
   saves this register state". `cpuid` with a known leaf (and subleaf) and
   `xgetbv` with ecx = 0 are the only sources; the table of bits is
   `doctor/src/cpu.rs` (Intel SDM vol. 2A, AMD APM vol. 3). Facts never become
   false while a program runs. A feature implies those it extends by
   definition (`avx2` implies `avx`); bits that only happen to come together
   (`avx2` and `fma`, `bmi2`, `lzcnt`) imply nothing.
2. **Values.** For each bit of a value the analysis knows which facts are
   proven when the bit is 1 and when it is 0; for a value that can be one of a
   few numbers, which facts each number proves. Masks, shifts, inversion,
   `setcc`, `cmov`, `sbb`, level numbers and returned values all keep this, in
   registers, stack slots and (for Rust's std) SSE registers.
3. **Paths.** Per function, basic blocks are followed in all directions. A
   branch on such a value adds the facts of the side taken; where paths meet,
   only facts proven on all of them remain (this covers dominance, and more:
   two different guards on two paths also count). Exception landing pads start
   with nothing proven. Small functions that return features, or fill a
   structure with them, are evaluated in the context of each call.
4. **Globals.** A flag in memory is followed only when every access to it is
   visible: it is not exported, no pointer to its object is stored or passed
   to code that is not followed, every function that touches the object can be
   analysed, and the bounds of the object are known (a symbol with a size; in
   a stripped file only when no address before the flag in its section is
   taken). Its value is the join of its initial value and every store in the
   file, so the order of execution does not matter: a flag that `argv`, the
   environment or a `set_flags()` can also set proves nothing. The run-time
   libraries' own objects, libgcc's `__cpu_model` and Rust's `std_detect`
   cache, are recognised without symbols by the layout of what their
   initialiser stores; the meaning of their bits is still derived from that
   code, not from a table.
5. **Calls.** What is proven at a function's entry is what every call and jump
   to it proves. A function that is exported, whose address is taken, or that
   unknown code reaches starts with nothing. Function pointers count when the
   analysis follows them completely: a private pointer that only
   feature-tested code sets (Rust's memchr) is a guard, a table is not.

`evidence` names the facts, the branches that establish them, and the calls in
between. For AVX and AVX-512 code `os_support_checked` says whether the test
includes the operating system's support (XGETBV; AVX-512 needs five state
bits, AVX two).

A function is not analysed when an indirect jump cannot be bounded: a jump
table whose entries leave the function, or whose end is not certain. A jump
through a value the analysis lost is taken to go to every target of every jump
table the function refers to, or to another function.

Reasons for `unknown` (`reason.code`): `exported`, `address_taken`,
`unguarded_call` (some caller proves nothing), `no_caller`,
`other_feature_tested`, `not_analysable`, `not_reached`, `never_true` (the
condition is never true in this file), `no_cpuid_bit`, `no_function` (code
outside every known function, such as assembly without symbols),
`no_feature_test` (no known function runs `cpuid`), `calling_convention` (Go,
Haskell), `too_complex`.

Tests that are there but wrong are listed in `findings`, separately from the
states:

- `wrong_feature_test`: the tests on every path prove some feature, not the
  one the code uses (tests SSE4.2, runs AVX2). The site stays `unknown`.
  `target_passes` says whether the target passes those tests, so that the
  instruction can really run on it.
- `missing_os_check`: the CPU feature is tested, operating-system support is
  not. The site is `guarded` for a target without the feature, but the code is
  wrong on a system that does not save the registers. Does not change the
  exit code.

What level 2 does not see, or assumes:

- Flags passed as arguments, kept in heap or `this` objects, or held in
  dispatch tables (ffmpeg, dav1d, PyTorch ATen, ggml); libraries that keep
  features in an exported or overridable variable (OpenSSL's
  `OPENSSL_ia32cap_P`, which the environment can set).
- `<cpuid.h>`'s `__get_cpuid()` at `-O0`, where the result is only valid
  together with the return value.
- That a leaf the code reads exists (`cpuid` leaf 0 says how many there are):
  an Intel CPU answers for a missing leaf with the data of its last one.
- Compiled code that follows the System V calling convention and does not
  write outside its objects. Functions that overwrite callee-saved registers
  are detected.
- Code is decoded linearly, so data inside code can hide the instructions
  after it; and 32-bit relative offsets to functions stored in data (relative
  vtables) are not recognised as references. Both could give a false
  `guarded`, in level 1 too.
- 32-bit files get level 1 only, and there addresses computed from the GOT
  base (`GOTOFF`) are not recognised; no test covers 32-bit guards.

- Stripped fixed-address files: the start-up code and libgcc's
  `__cpu_indicator_init` have no unwind entries there, so a flag next to them
  is used by "code outside every known function" and not followed.

Known misses of the fixtures (`unknown` where a guard exists; listed in
`doctor/tests/guards.rs`): a tristate flag at clang -O0, a feature level and a
function pointer chosen by `cmov` at gcc -O2, and RustCrypto-style atomics at -O0 (read through calls that
get the atomic's address).

`doctor/tests/mutations.sh` breaks these rules one at a time and checks that
the tests notice.

### The server's host scan

The scan (`[swarog]`, [koval-toml.md](koval-toml.md)) is the authority on
which instructions the target lacks; for each file that has some, the server
runs this analysis in a child process (time, memory and output limits) and
removes from the findings **only the instructions proven by level 2**
(`evidence.kind = "cpuid_branch"`). Everything else fails the build as before,
as `unguarded` or `unknown` with the reason. In particular:

- A level 1 (`ifunc`) `guarded` is **not** accepted, because level 1 does not
  check which feature the resolver tests; the server reports
  `unknown (ifunc_condition_not_checked)`. This includes `target_clones`.
  (`swarog doctor` and the GitHub Action still report such sites as
  `guarded`.)
- 32-bit files have level 1 only, so nothing in them is accepted.
- An analysis that fails, times out, crashes, or does not account for exactly
  the instructions the scan found accepts nothing (`analysis_failed`).
- `missing_os_check` sites are accepted (the target lacks the CPU feature, so
  the branch is not taken) and recorded as warnings, as are
  `wrong_feature_test` findings.

What was accepted is recorded per file in `build_metadata.swarog.guarded`
(instructions per feature set and the features the tests prove), the rest in
`build_metadata.swarog.unproven`.

`[[swarog.exception]]` is deprecated but still honoured for what cannot be
proven: dispatch tables, flags in heap objects, exported flags such as
OpenSSL's, ifunc resolvers, 32-bit code. It will be removed when those are
covered or have another answer.

## Output

Human text by default (`--verbose` lists every function, guarded ones
included). With `--json`, one JSON document on stdout:

```json
{
  "schema": 1, "type": "doctor", "tool": "swarog doctor 0.1.0",
  "binary": "bin/llama-cli",
  "target": {"name": "ivybridge", "source": "cpu", "flags": ["avx", "..."]},
  "guard_detection": {"level": 2, "heuristic": true, "note": "..."},
  "closure": {"files": 13, "unresolved": [], "skipped_entries": [],
              "library_path": [], "sysroot": null, "search_order": "..."},
  "files": [{
    "path": "bin/libmtmd.so.0", "real_path": "...", "name": "libmtmd.so.0",
    "soname": "libmtmd.so.0", "role": "needed", "found_by": "runpath",
    "needed_by": ["bin/llama-cli"], "error": null,
    "instructions": 196355, "outside": 23, "tzcnt_on_non_bmi": 0, "undecodable": 0,
    "symbols": "symtab", "functions_known": 848, "debug_info": "none",
    "mechanisms": {"ifunc_symbols": 0, "irelative_relocations": 0, "cpuid_functions": 1,
                   "cpu_feature_symbols": [], "ignored_address_takers": [],
                   "feature_flags": [{"address": "0x115388",
                                      "symbol": "ma_dr_flac__gIsLZCNTSupported",
                                      "runtime": null, "features": ["lzcnt"],
                                      "not_followed": null}],
                   "functions_analysed": 4, "functions_not_analysable": 0},
    "counts": {"guarded": 23, "unguarded": 0, "unknown": 0},
    "by_class": {"unknown": 23},
    "needs_action_by_features": {},
    "functions": [{
      "name": "_ZL54ma_dr_flac__decode_samples_with_residual__rice__scalar...",
      "demangled": "ma_dr_flac__decode_samples_with_residual__rice__scalar(...)",
      "address": "0x908c0", "guard": "guarded",
      "evidence": {"kind": "cpuid_branch", "resolver": null, "dispatched": null, "via": [],
                   "tests": ["lzcnt"], "branches": ["0x9099f in ma_dr_flac__decode...", "..."],
                   "callers": [], "os_support_checked": null},
      "hints": ["reads 0x115388, which ma_dr_flac_open(...) writes after executing cpuid"],
      "outside": 20,
      "sites": [{"mnemonic": "lzcnt", "features": ["lzcnt"], "swarog": "unknown",
                 "count": 20, "guard": "guarded", "evidence": {"...": "..."}, "reason": null,
                 "addresses": ["..."], "locations": []}]
    }],
    "findings": [{"code": "wrong_feature_test", "function": "main", "address": "0x1234",
                  "count": 3, "needs": ["avx2"], "tested": ["sse4_2"],
                  "target_passes": true, "text": "..."}]
  }],
  "classes": {"lzcnt": {"class": "unknown", "llvm_features": ["lzcnt"], "rules": [],
              "opt_in_keys": [], "reasons": [], "note": "no SWARog rule requires lzcnt: ..."}},
  "summary": {"files": 13, "files_with_findings": 5, "outside": 8643,
              "guarded": 8026, "unguarded": 0, "unknown": 617, "needs_action": 617,
              "needs_action_by_class": {"lowerable": 21, "unknown": 268, "...": 0},
              "unresolved_libraries": 0},
  "advice": [{"action": "investigate", "file": "libmtmd.so.0", "sites": 23,
              "features": ["lzcnt"], "opt_in_keys": [], "reasons": [], "text": "..."},
             {"action": "needs_exception", "file": "libmtmd.so.0", "...": "..."}]
}
```

(Shortened, from a bitnet.cpp build on an Ubuntu 24.04 host: the system's
glibc accounts for most of the counts.)

Field contract:

- `schema` is 1 (guard level 2 only added fields). New fields may be added within a version; a field that
  changes meaning or disappears bumps it.
- `files[].role`: `root`, `needed` or `interpreter`; `found_by`: `root`,
  `rpath`, `library_path`, `runpath`, `ld.so.conf`, `default`, `path`,
  `interp`. Addresses are file virtual addresses (as `objdump` prints them).
- `files[].functions[]`: per function (`name` and `address` are `null` for
  code outside every known function), sorted with not-guarded functions
  first. `guard` is `guarded` only when every site of the function is, and
  `evidence` is then that of one of them. `sites[]` groups instructions by
  mnemonic, missing feature set, state and reason; each group has its own
  `guard`, `evidence` (`null` unless guarded) and `reason` (`code` and `text`,
  `null` unless unknown). The counts are per instruction, so a function with
  one proven and one unproven site adds to both;
  `addresses` and `locations` list at most 8. `features` uses the server
  scan's names (`avx2`, `sse4_1`, `lzcnt`, `avx512_vnni`), the names
  `[[swarog.exception]]` takes.
- `evidence.kind`: `ifunc` (with `resolver`, `dispatched`, `via`) or
  `cpuid_branch` (with `tests`, `branches`, `callers`, `os_support_checked`);
  the fields of the other kind are `null` or empty.
- `mechanisms.feature_flags`: globals that hold CPU features, the features
  seen in them, and why a flag is not followed (`not_followed`). `runtime` is
  `std_detect`, `cpu_model` or `null`.
- `findings[]`: see "Level 2". Stable codes.
- `debug_info`: `dwarf`, `none`, `separate (.gnu_debuglink, not read)`,
  `compressed (not read)` or `unreadable`. Without DWARF, `locations` is empty.
- `classes`: one entry per missing feature set (key as in `features`, joined
  with `+`).
- `advice[].action` (stable codes): `rebuild_with_swarog`,
  `rebuild_with_opt_in`, `no_fix`, `investigate`, `fix_guard` (a
  `wrong_feature_test`), `needs_exception`,
  `prebuilt_library`, `resolve_libraries`, `none`. A file from the system's
  library directories (found by `default` or `ld.so.conf`, or the
  interpreter) gets no `rebuild_*` and no `needs_exception`: Koval neither
  builds nor scans it.
- Errors: `{"schema": 1, "type": "error", "code": "KV-U0001" | "KV-U0005",
  "message": "..."}` (usage, local I/O), as in the `koval` CLI.

Exit codes: 0 nothing to do (no instruction outside the target, or all
guarded); 1 findings (`unknown` or `unguarded` sites), an unresolved library
or an unreadable file; 2 usage or local I/O error.
