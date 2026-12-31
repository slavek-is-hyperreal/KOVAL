# Protocol 0 between the core and a plugin's VM

`protocol` in a manifest is `0`. This is the whole protocol, in words; the forms
are the types of `src/protocol.rs`. A later change of meaning gets a new number.
**Implemented: `build`.** `scan`, `answer` and `notify` are not called yet.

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

A plugin cannot call KOVAL's API. What a plugin says is a claim, never proof.
Texts of a plugin are cleaned (`text` module of this crate) before the core
stores them.
