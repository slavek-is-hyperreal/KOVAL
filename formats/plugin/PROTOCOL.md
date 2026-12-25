# Protocol 0 between the core and a plugin's VM

`protocol` in a manifest is `0`. This is the whole protocol, in words. The core
does not exist yet for it; a later change of meaning gets a new number.

1. The core starts a VM of the plugin's own root image (a compiler pass has
   none: its drive is a read-only disk of the language's build VM). The VM has
   no network card. Time and memory are limited.
2. The core runs `koval-plugin <command>`, with the command from `commands`:
   `build`, `scan`, `answer` or `notify`.
3. **Request:** `request.json`, at most 1 MiB, on the read-only control disk.
4. **Inputs:** on the input disk. Only what the plugin's permissions allow is
   put there; what is not allowed is not in the VM.
5. **Answer:** `answer.json`, at most 1 MiB, and files, as one tar on the
   output disk. The core reads it with its strict extractor and trusts nothing
   in it: it is checked like any input from outside.
6. **Exit status:**

| Status | Meaning |
|---|---|
| 0 | done |
| 1 | failed, with a message |
| 2 | the request was not understood |
| other | crash |

A plugin cannot call KOVAL's API. What a plugin says is a claim, never proof.
Texts of a plugin are cleaned (`text` module of this crate) before the core
stores them.
