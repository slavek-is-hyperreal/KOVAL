# Protocol 0 between the core and a plugin's VM

`protocol` in a manifest is `0`. This is the whole protocol, in words; the forms
are the types of `src/protocol.rs`, for `scan` those of `formats/schema/src/scan.rs`.
A later change of meaning gets a new number.
**Implemented: `build` and `scan`.** `answer` and `notify` are not called yet.

1. The core starts a VM of the plugin's own root image, read-only (a compiler
   pass has none: its drive is a read-only disk of the language's build VM). The
   VM has no network card. Time and memory are limited.
2. The core's start script mounts the disks and runs `<entry> <command>`: the
   program that the manifest names in `entry`, with a command from `commands`.
   Everything it prints is the log of the job.
3. **Request:** `/run/ctl/request.json`, at most 1 MiB, on the read-only control
   disk. A field that a plugin does not know may be passed over; another
   `protocol` or `command` ends with status 2.
   When the core asks for SWARog, the file `env` beside it holds the request's
   `env` once more, `KEY=VALUE\0...`: a compiler wrapper takes the settings of
   the pass from there, because the project's build scripts can change the
   environment but not that disk.
4. **Inputs:** on the input disk, `/run/in`, which may be written to. Only what
   the plugin's permissions allow is put there; what is not allowed is not in the
   VM.
5. **Answer:** files in the folder that the request names in `out`, and among them
   `.koval-answer.json`, at most 1 MiB. The core reads them with its strict
   extractor (plain files and folders only) and trusts nothing in them.
6. **Exit status:**

| Status | Meaning |
|---|---|
| 0 | done; the answer must say `done` too |
| 1 | failed, with a message in the answer |
| 2 | the request was not understood |
| other | crash; 126 and 127: `entry` is not there or cannot be started |

## The request of `build`

| Field | Holds |
|---|---|
| `src` | the checkout |
| `source_dir` | where the project is in the checkout, when not at its root |
| `detected` | the file of the manifest's `detect` that was found |
| `out` | where the results go |
| `meta` | files of the core: `hardware.json`, and `merged.profdata` in the mode `pgo_optimize` |
| `fetched` | a folder with the sources that the project names in `[[fetch]]`, when there are any; with `"fetch": "cargo"` the crates of `Cargo.lock`, as `cargo vendor` leaves them |
| `target` | the target triple, when one was chosen |
| `mode` | `normal`, `pgo_instrument` or `pgo_optimize` |
| `programs` | the programs that were asked for; empty: everything that is installed |
| `return_only` | the one program that goes back; missing: everything that was built. This field and the next three only with `"flags": "rustflags"`, and only when they say something |
| `package` | the package that was asked for |
| `workspace` | `true`: every package of the workspace |
| `features` | the features that the rules of the project choose |
| `options` | for each option of the manifest that was given, its list of strings, checked by the core |
| `env` | the environment for the build tools |

**The core chooses the flags.** With `"flags": "cflags"` they stand in `CFLAGS`,
`CXXFLAGS` and `LDFLAGS`, the compilers in `CC` and `CXX`. The plugin hands them
on and adds none for the processor. `KOVAL_LDFLAGS` repeats the linker flags for
a `Makefile` that sets its own. With `"flags": "rustflags"` they stand in
`RUSTFLAGS`, for a cross target the linker in `CARGO_TARGET_<TRIPLE>_LINKER`; cargo
runs with `--release`, `--locked` and `--offline`, and with `--target` exactly when
the request has a `target`: by that the wrapper of SWARog tells the crates of the
program from build scripts. For a 32-bit x86 target `KOVAL_C_TARGET` names it
and `KOVAL_CC_FLAGS` holds flags for every compiler call. `KOVAL_SWAROG=1` asks
for a build with the SWARog pass, with its settings in `SWAROG_*`.

## The answer

```json
{ "protocol": 0, "status": "failed", "message": { "text": "cannot find {file}", "args": { "file": "main.c" } } }
```

`status` is `done` or `failed`. The text is English; an unknown field is refused.
These names in `out` have a meaning for the core and are no part of the result:

| Name | Holds |
|---|---|
| `.koval-links` | links between libraries, `link\0target\0...`; the core checks and makes them |
| `.koval-downloads` | what a failed CMake build wanted to fetch, for the core's suggestions |
| `.koval-swarog/` | the reports of the SWARog pass, one JSON file for each module |

### Programs of the project

A build runs programs of the project (`Makefile`, `build.rs`), and they may leave others running. The answer is the
plugin's own word, so a plugin ends them all before it writes it, and writes it as a new file: whatever lies under that name
is taken away first, a folder too, and no link is followed. The easiest way is a process namespace, in which the
kernel ends everything with the first process: `unshare --pid --fork --kill-child --mount-proc PROGRAM`
(`plugins/c/plugin`). When `entry` has ended, the core's start script ends all that still runs, and only
then reads the exit status and packs the files.

## The command `scan`

A scanner gets the finished files of one build, in a machine of its own, after
the build. The core reads the first bytes of every file itself and asks about
each x86 ELF file (`elf-x86`) and each static library (`archive`).

| Field of the request | Holds |
|---|---|
| `files` | a list: `path` for the scanner, `name` in the result, `type` |
| `features` | what the target processor can do, as the hardware profile names it |
| `proofs` | the kinds of proof that the core accepts: `cpuid_branch`, `ifunc`. Whatever a scanner proves in another way counts as `unknown` |
| `out` | where the answer goes |

Beside `.koval-answer.json` the scanner writes `findings.json` into `out`, at
most 32 MiB: `files` with exactly one entry for each file of the request, in
its order. An entry is one of:

| Entry | Meaning |
|---|---|
| `{"code": {"scan", "origins", "proof"}}` | read in full. `scan` counts the instructions, those that the target lacks (`outside`), per set of missing features (`by_needs`) and per name (`by_mnemonic`), and lists the first 20. `proof`, exactly when `outside` is not 0, divides them into `guarded` (per kind of proof), `unguarded` and `unknown`; or it is `{"Err": "why"}`, and nothing in this file is proven |
| `{"no_code": {}}` | an archive without x86 code |
| `{"unreadable": {"why"}}` | it cannot be read in full |

Counts are whole numbers up to 2^64 - 1; the core signs one above 2^53 as text.
The core adds up every sum again. A missing or additional entry, a sum that is
wrong, a kind of proof that nobody asked for, an unknown field, a crash or no
answer in time: the build fails with `KV-B0013`, also when its project accepts
findings. What the scanner found is handled as the project's settings say.

**What this cannot do:** a scanner that says "nothing found" in the right form
is believed. The signed statement names it with its digest.

A plugin cannot call KOVAL's API. What a plugin says is a claim, never proof.
Texts of a plugin are cleaned (`text` module of this crate) before the core
stores them.
