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

## Guard detection (level 1, heuristic)

Every function with sites gets one state:

- **`guarded`**: the function is an ifunc implementation, or reached only
  from one. Evidence is required: an ifunc resolver (the value of an
  `STT_GNU_IFUNC` symbol, or the addend of an `R_X86_64_IRELATIVE` /
  `R_386_IRELATIVE` relocation) takes the address of the function's start
  with `lea` (or an absolute immediate), and every other reference to the
  function comes from functions in the same set: no direct call or jump from
  other code, no call from the resolver itself, no pointer in data sections
  or relocations, not exported, not the entry point or `DT_INIT`/`DT_FINI`,
  no reference from code outside every known function. Callees reached only
  by calls and jumps from such functions are included; functions whose
  address they take are not. GCC/Clang `target_clones` and the `ifunc`
  attribute are recognised this way, in stripped files too (function extents
  then come from `.dynsym` and `.eh_frame`).
- **`unguarded`**: the file has no guard mechanism at all: no ifunc symbol,
  no `IRELATIVE` relocation, no `cpuid`/`xgetbv`, no CPU-feature symbol
  (`__cpu_model`, `__cpu_indicator_init`, `std_detect`, glibc's
  `__x86_get_cpu_features`). A caller in another module, or a `dlopen` after
  a check in another module (ggml's CPU backend variants), can still guard
  it, so `unguarded` is a statement about this file only.
- **`unknown`**: everything else. Hints (`hints`) record what was seen without
  changing the state: the function executes `cpuid` itself, reads a location
  that a `cpuid` function writes (a feature flag), or uses a CPU-feature
  symbol. A branch on such a flag is the usual pattern (miniaudio's `lzcnt`),
  but this level does not prove that the branch dominates the site.

What level 1 does not check: that the resolver's condition tests the feature
the implementation needs. A resolver that returns an AVX2 function without
testing AVX2 is a bug this level cannot see. Dispatch tables filled after a
`cpuid` check (PyTorch ATen, ggml) are `unknown`. A false `guarded` would
hide a crash, so every doubt resolves to `unknown`; confirm with a run under
Intel SDE emulating the target.

Two ways a reference can still be missed, which could give a false
`guarded`: code is decoded linearly, so data inside code can hide the
instructions after it; and 32-bit relative offsets to functions stored in data
(relative vtables, tables of offsets) are not recognised as references.
On 32-bit files, addresses computed from the GOT base (`GOTOFF`) are not
recognised either, and no test covers 32-bit guards.

One named exception, applied only to the file whose soname is `libc.so.6`: `__libc_ifunc_impl_list` (GLIBC_PRIVATE, used
by glibc's own tests) takes the address of every ifunc variant to fill a
table in which each entry carries its CPU condition. Its address-takes are
not counted as references; a file where this applied lists it in
`mechanisms.ignored_address_takers`.

The server's host scan does not use the guard states yet; until it does,
CPUID-guarded code still needs `[[swarog.exception]]`
([koval-toml.md](koval-toml.md)).

## Output

Human text by default (`--verbose` lists every function, guarded ones
included). With `--json`, one JSON document on stdout:

```json
{
  "schema": 1, "type": "doctor", "tool": "swarog doctor 0.1.0",
  "binary": "bin/llama-cli",
  "target": {"name": "ivybridge", "source": "cpu", "flags": ["avx", "..."]},
  "guard_detection": {"level": 1, "heuristic": true, "note": "..."},
  "closure": {"files": 13, "unresolved": [], "skipped_entries": [],
              "library_path": [], "sysroot": null, "search_order": "..."},
  "files": [{
    "path": "bin/libmtmd.so.0", "real_path": "...", "name": "libmtmd.so.0",
    "soname": "libmtmd.so.0", "role": "needed", "found_by": "runpath",
    "needed_by": ["bin/llama-cli"], "error": null,
    "instructions": 196355, "outside": 23, "tzcnt_on_non_bmi": 0, "undecodable": 0,
    "symbols": "symtab", "functions_known": 848, "debug_info": "none",
    "mechanisms": {"ifunc_symbols": 0, "irelative_relocations": 0, "cpuid_functions": 1,
                   "cpu_feature_symbols": [], "ignored_address_takers": []},
    "counts": {"guarded": 0, "unguarded": 0, "unknown": 23},
    "by_class": {"unknown": 23},
    "needs_action_by_features": {"lzcnt": 23},
    "functions": [{
      "name": "_ZL54ma_dr_flac__decode_samples_with_residual__rice__scalar...",
      "demangled": "ma_dr_flac__decode_samples_with_residual__rice__scalar(...)",
      "address": "0x94480", "guard": "unknown", "evidence": null,
      "hints": ["reads 0x11c358, which ma_dr_flac_open(...) writes after executing cpuid"],
      "outside": 20,
      "sites": [{"mnemonic": "lzcnt", "features": ["lzcnt"], "swarog": "unknown",
                 "count": 20, "addresses": ["..."], "locations": []}]
    }]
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

- `schema` is 1. New fields may be added within a version; a field that
  changes meaning or disappears bumps it.
- `files[].role`: `root`, `needed` or `interpreter`; `found_by`: `root`,
  `rpath`, `library_path`, `runpath`, `ld.so.conf`, `default`, `path`,
  `interp`. Addresses are file virtual addresses (as `objdump` prints them).
- `files[].functions[]`: per function (`name` and `address` are `null` for
  code outside every known function), sorted with not-guarded functions
  first. `sites[]` groups instructions by mnemonic and missing feature set;
  `addresses` and `locations` list at most 8. `features` uses the server
  scan's names (`avx2`, `sse4_1`, `lzcnt`, `avx512_vnni`), the names
  `[[swarog.exception]]` takes.
- `debug_info`: `dwarf`, `none`, `separate (.gnu_debuglink, not read)`,
  `compressed (not read)` or `unreadable`. Without DWARF, `locations` is empty.
- `classes`: one entry per missing feature set (key as in `features`, joined
  with `+`).
- `advice[].action` (stable codes): `rebuild_with_swarog`,
  `rebuild_with_opt_in`, `no_fix`, `investigate`, `needs_exception`,
  `prebuilt_library`, `resolve_libraries`, `none`. A file from the system's
  library directories (found by `default` or `ld.so.conf`, or the
  interpreter) gets no `rebuild_*` and no `needs_exception`: Koval neither
  builds nor scans it.
- Errors: `{"schema": 1, "type": "error", "code": "KV-U0001" | "KV-U0005",
  "message": "..."}` (usage, local I/O), as in the `koval` CLI.

Exit codes: 0 nothing to do (no instruction outside the target, or all
guarded); 1 findings (`unknown` or `unguarded` sites), an unresolved library
or an unreadable file; 2 usage or local I/O error.
