# KOVAL doctor action

Add it after your release build. It runs `swarog doctor` on your binaries and
fails or warns when they use instructions above the CPU you promise to
support, and no CPUID guard is proven for them. It can find an "illegal
instruction" bug before the release, **but with the default `fail-on` it does
not fail on every unprotected instruction**: choose the setting first.

```yaml
permissions:
  contents: read
steps:
  - uses: actions/checkout@<full commit sha>
  - run: cargo build --release
  - uses: slavek-is-hyperreal/KOVAL/action/doctor@<tag>
    with:
      binaries: target/release/myapp
      min-cpu: x86-64-v2
      fail-on: unguarded   # the default; stricter: unknown
```

| `fail-on` | the step fails on | it lets through, with a warning |
|---|---|---|
| `unguarded` (default) | unprotected instructions in a file that has no CPU test at all; a test of the wrong CPU feature that `min-cpu` passes | everything "not proven". This includes a really unprotected instruction in a file that has one CPU test anywhere, also in a library linked into it (the two larger Rust programs of this project that we looked at contain `cpuid`; a "hello world" did not) |
| `unknown` (stricter) | all of the above and every site that is not proven guarded | nothing that is not proven; but it also fails on correct programs whose guard the doctor cannot follow (see below) |

Neither setting fails on a guard that tests the CPU and not the operating
system: that is a warning. Neither sees what the doctor itself cannot see
([limits](../../docs/swarog-doctor.md#guard-detection)). A file that cannot be
read or fully analysed fails the step under every setting.

Pin the action by tag or full commit SHA. The doctor is built from this
repository at the same ref. The ref is first resolved to its commit
(`git ls-remote`), and the doctor is built (`cargo install --locked --git ...
--rev <commit>`) and cached with `actions/cache` under that commit, so a moved
tag or branch gets the new program; the first run compiles it (a few minutes).
Needs a runner with `cargo`, `git` and `jq` (GitHub's Ubuntu images have them).
x86-64 ELF files. Other files that a glob finds beside them are skipped;
an ELF file for another machine fails the step. Static libraries
count as not analysed. 32-bit x86 files are listed, but nothing in them is
proven.

## Inputs

| input | default | meaning |
|---|---|---|
| `binaries` | required | glob(s) of ELF files, relative to the workspace; `**` works; several globs separated by spaces or newlines |
| `min-cpu` | `x86-64-v2` | lowest CPU you support: `x86-64`, `x86-64-v2`, `x86-64-v3`, `x86-64-v4`, or a name like `nehalem`, `ivybridge`, `haswell`, `skylake-avx512` (see [swarog-doctor.md](../../docs/swarog-doctor.md)) |
| `fail-on` | `unguarded` | `unguarded`: fail when a site has no guard mechanism in its file, or sits behind a test of the wrong CPU feature that `min-cpu` passes (for example SSE4.2 tested, AVX2 used); `unknown`: also fail when a guard is not proven; `never`: report only |
| `closure` | `false` | also check the shared libraries the binary needs. Off because system libraries are not yours to fix |
| `doctor-version` | the ref the action is used at | tag, branch or full (40 characters) commit hash of this repository to build the doctor from |
| `doctor-path` | none | use this `swarog` binary, install nothing |

Every part of `binaries` must match at least one ELF file or static library,
otherwise the step fails: a mistyped name is not passed over because another
one matched. Spaces always separate, so write a space inside a name as `?`
(`dist/my?app`); a glob such as `dist/*` finds such names as they are. Other
files that a glob finds beside ELF files are skipped.

## Outputs

`result` (`pass`, `warn`, `fail` or `incomplete`), `checked` (files),
`not-analysed` (files), `guarded`, `unguarded`, `unknown`, `wrong-test` (site
counts; `wrong-test` sites are also counted in `unknown`), `tzcnt-as-bsf`
(see below). A wrong test is
listed by name in the summary. If your program checks the needed feature in a
way the doctor cannot follow, on top of a test it can, this is a false alarm:
use `fail-on: never` for that file, or make the test direct.

When the check itself fails (exit status 2, for example a name that matches no
ELF file, or a doctor that does not run) only `result` (`fail`) is set.

`incomplete` (exit status 3, whatever `fail-on` says) means some file, or
some library with `closure`, could not be read in full: no section headers, a
section past the end of the file, sections that disagree with the program
headers, more than 512 MiB, a static library, a library not found, bytes the
program runs into that do not decode (newer instructions than the doctor
knows). Finding
nothing there proves nothing. The job summary has one row per file
and the first five not-guarded sites of each, with function and missing
feature. `warn` means something was found but `fail-on` lets it pass; it
shows as a warning annotation. A file that may not be read, or a link that
leads nowhere, or a directory that a glob may not enter, also gives
`incomplete`. A guard without the operating system
check is named in the summary and gives `warn` (under every `fail-on`, unless
the result is worse).

## `tzcnt` on a CPU without BMI1

A `min-cpu` without BMI1 (`x86-64`, `x86-64-v2`, `ivybridge`, ...) does not stop
at `tzcnt`: it ignores the F3 prefix and runs `bsf`. For input 0, `tzcnt` gives
the operand size and `bsf` leaves the destination undefined; for other inputs
the value is the same, but the flags ZF and CF are not. LLVM and GCC emit these
bytes on purpose (`rep bsf`) and handle 0 apart, and nobody can tell them from a
`tzcnt` somebody meant, so this is information, not a warning: it is counted in
`tzcnt-as-bsf`, listed in the job summary with the first functions, and never
changes `result`. CPUID tests are not looked at for this count: a `tzcnt`
behind a test for BMI1 is counted too, and is harmless. Rust programs built for such a CPU usually have some. It is
harmless where 0 never reaches the instruction or is tested apart, and ZF and CF
are not read after it. Check this in hand-written assembly and in code built for
a CPU with BMI1 (`-mbmi`, `-march=haswell`), or set `min-cpu` to a CPU with
BMI1. The instructions are defined under TZCNT and BSF in volume 2 of Intel's
[Software Developer's Manual](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html).

## What "guarded" means, and its limits

A site is an instruction the `min-cpu` cannot run. It is *guarded* when the
doctor proves, by data-flow analysis of the machine code, that every path to
it passes a CPUID test of the features it needs. For an `ifunc` or
`target_clones` implementation that test is the one on the resolver's path
that returns it: a resolver that tests SSE4.2 and returns AVX2 code proves
nothing about AVX2. Code under a resolver that asks another module for the
CPU features (glibc's own libraries) stays `unknown`. *Unguarded* means the file has no dispatch mechanism at
all, so the instruction runs on every CPU: a real bug for your `min-cpu`.
*Unknown* means "not proven": the guard may be there but the analysis cannot
see it. So does a site that only the doctor's second proof shows, for functions
called through pointers: that proof is in the report, but it does not count yet.

Be honest about it: **false "unknown" exist.** Flags kept in heap objects or
passed as arguments, dispatch tables (ffmpeg, dav1d, ggml), libraries with
exported feature variables (OpenSSL), assembly without symbols and code the
doctor cannot analyse end up `unknown` even when the program is correct.
That is why `fail-on: unguarded` is the default. The reverse is meant not to
happen (every doubt becomes `unknown`), but the analysis is static and has
documented gaps; confirm important cases by running under Intel SDE. Details:
[swarog-doctor.md](../../docs/swarog-doctor.md#guard-detection).

A different file may guard code in this one (a CPU-feature check in your
launcher, a plugin picked at run time): `unguarded` is a statement about the
checked file only.
