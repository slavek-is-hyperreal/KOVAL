# KOVAL doctor action

Add it after your release build. It runs `swarog doctor` on your binaries and
fails or warns when they use instructions above the CPU you promise to
support, and no CPUID guard is proven for them. Catches the "illegal
instruction" bug report before the release.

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
      fail-on: unguarded
```

Pin the action by tag or full commit SHA. The doctor is built from this
repository at the same ref (`cargo install --locked --git ... --rev <ref>`)
and cached with `actions/cache`; the first run compiles it (a few minutes).
Needs a runner with `cargo` and `jq` (GitHub's Ubuntu images have both).
x86-64 ELF files only; other files are skipped.

## Inputs

| input | default | meaning |
|---|---|---|
| `binaries` | required | glob(s) of ELF files, relative to the workspace; `**` works; several globs separated by spaces |
| `min-cpu` | `x86-64-v2` | lowest CPU you support: `x86-64`, `x86-64-v2`, `x86-64-v3`, `x86-64-v4`, or a name like `nehalem`, `ivybridge`, `haswell`, `skylake-avx512` (see [swarog-doctor.md](../../docs/swarog-doctor.md)) |
| `fail-on` | `unguarded` | `unguarded`: fail when a site has no guard mechanism in its file; `unknown`: also fail when a guard is not proven; `never`: report only |
| `closure` | `false` | also check the shared libraries the binary needs. Off because system libraries are not yours to fix |
| `doctor-version` | the ref the action is used at | tag or commit of this repository to build the doctor from |
| `doctor-path` | none | use this `swarog` binary, install nothing |

## Outputs

`result` (`pass`, `warn` or `fail`), `checked` (files), `guarded`,
`unguarded`, `unknown` (site counts). The job summary has one row per file
and the first five not-guarded sites of each, with function and missing
feature. `warn` means something was found but `fail-on` lets it pass; it
shows as a warning annotation.

## What "guarded" means, and its limits

A site is an instruction the `min-cpu` cannot run. It is *guarded* when the
doctor proves, by data-flow analysis of the machine code, that every path to
it passes a CPUID test (or an ifunc / `target_clones` resolver) for the
feature it needs. *Unguarded* means the file has no dispatch mechanism at
all, so the instruction runs on every CPU: a real bug for your `min-cpu`.
*Unknown* means "not proven": the guard may be there but the analysis cannot
see it.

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
