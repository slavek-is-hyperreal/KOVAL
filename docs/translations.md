# Translations

Everything a person reads in Koval can be translated, and every part and every
plugin carries its own translations.

- **English stands in the code**, in `text!`, `tr!` and `word!` of the small
  crate `formats/lang/`. The English text is its own key.
- **Each part has its own files**: `<part>/lang/<code>.po`, for example
  `clients/cli/lang/pl.po`. The format is gettext, so Poedit, Weblate or a text editor
  will do. Two parts may translate the same word differently, and a part may
  know a language that others lack.
- **Without a translation the English text is shown.** Polish must be complete:
  the CI checks it.
- **Programs are not affected.** `--json`, error codes, field names and exit
  codes are the same in every language.
- **The language** is that of the system (`LC_ALL`, `LC_MESSAGES`, `LANG`), or
  `KOVAL_LANG`, for example `KOVAL_LANG=en koval job list`.

## A new language

```bash
scripts/lang.py new de clients/cli        # makes clients/cli/lang/de.po with every text and empty translations
```

Then add the code in the root of that crate, `languages!("pl", "de");`, and
translate. A partly translated file is useful at once. Names in braces, such as
`{job}`, are arguments: keep each of them, in any order.

## A new part or plugin

1. Depend on `koval-lang` and write `koval_lang::languages!("pl");` in the crate
   root. A crate that uses the macros without this line does not compile.
2. Write texts as `tr!("{count} files in {dir}", count = n, dir)`. An argument
   without a name in the text, or the other way round, does not compile either.
3. Run `scripts/lang.py new pl <directory>` and translate. `scripts/lang.py update`
   renews the files after every change of a text; `check` is what the CI runs.

The rule for plugins that are not crates of this repository is in
[plugins.md](plugins.md#translations-every-plugin-brings-its-own).

## State

Done: `koval` (the CLI), the errors of `koval-client`, the probe and the program
installer (`install.sh`, texts in `core/server/lang/`). The installation wizard
(`deploy/setup.sh`) is in Polish and English, but not yet with such files. Next:
the doctor and the panel.

The server's sentences about a build are in both languages: the message of a
failed build and the report. The English is what it always was, for programs,
the archive and the signature; the Polish stands beside it (`error_text` and
`build_metadata.texts`, [api.md](api.md#2-query-build-job-status)). In the
server such a sentence is a `Said`, written with `said!` (`core/server/src/said.rs`).
It has no `Display`, so a `format!` that would lose the Polish does not compile.
Sentences of the doctor and of SWARog, which reach the server as text, stand in
`core/server/src/tool_words.rs`. Still English: what `koval plan` says, details of
the sandbox, of signing and of fetching that only an administrator can change,
and always the output of compilers, logs, and the words of a project or a plugin.
