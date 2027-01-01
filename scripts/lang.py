#!/usr/bin/env python3
"""lang.py: the translation files of every part and the texts in its code.

  scripts/lang.py update [--koval PATH]   rewrite every .po from the texts in the code: new ones get an empty
                                          msgstr, unused ones are dropped, comments of translators are kept
  scripts/lang.py check  [--koval PATH]   exit 1 if a file is not what `update` would write, or a Polish text
                                          is missing
  scripts/lang.py new CODE PART           an empty file for a new language of a part, such as `new de cli`;
                                          then add the code to languages!(...) in the root of that crate

A part is a directory with src/ and formats/lang/*.po: lang, core, cli, and every later part and plugin; none has to
be listed here. A text is the literal in text!(...), tr!(...), word!(...), known!(...) or said!(...), after say, warn or translate in
a shell script, and a summary or hint of the
error catalogue. The help texts of the command line come from the program itself: PATH is a built `koval`
(default: the debug build). How it works: formats/lang/src/lib.rs.
"""
import json, os, re, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LITERAL = r'"((?:[^"\\]|\\.)*)"'
CALL = re.compile(r"\b(?:text!|tr!|word!|known!|said!)\(\s*" + LITERAL, re.S)
SHELL = re.compile(r"\b(?:say|warn|translate) " + LITERAL)
CATALOGUE = re.compile(r"\b(?:summary|hint): " + LITERAL, re.S)


def unescape(s):
    s = re.sub(r"\\\n\s*", "", s)
    return re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m[1], m[1]), s)


def escape(s):
    return s.replace("\\", "\\\\").replace('"', '\\"').replace("\t", "\\t").replace("\n", "\\n")


def parts():
    """Every directory of the repository that has translations of its own."""
    out = []
    for here, dirs, files in os.walk(ROOT):
        dirs[:] = [d for d in dirs if d not in ("target", "node_modules") and not d.startswith(".")]
        # The texts of a plugin package stand in its manifest: scripts/check-language-plugins.py.
        if "manifest.json" not in files and "lang" in dirs and "src" in dirs and any(f.endswith(".po") for f in os.listdir(os.path.join(here, "lang"))):
            out.append(os.path.relpath(here, ROOT))
    return sorted(out)


def from_code(part):
    """{text: [files]} in the order of the code."""
    out = {}
    for here, dirs, files in os.walk(os.path.join(ROOT, part, "src")):
        dirs.sort()
        for name in sorted(files):
            if not name.endswith((".rs", ".sh")):
                continue
            path = os.path.relpath(os.path.join(here, name), ROOT)
            code = open(os.path.join(ROOT, path), encoding="utf-8").read().split("#[cfg(test)]\nmod tests")[0]
            # Comments explain the macros with examples.
            code = re.sub(r"^\s*//.*$", "", code, flags=re.M)
            if name.endswith(".sh"):
                code = re.sub(r"^\s*#.*$", "", code, flags=re.M)
            found = [(m.start(), m[1]) for m in (SHELL if name.endswith(".sh") else CALL).finditer(code)]
            found = [f for f in found if not f[1].startswith("$")]
            if path == "clients/client/src/error.rs":
                found += [(m.start(), m[1]) for m in CATALOGUE.finditer(code)]
            for _, text in sorted(found):
                used = out.setdefault(unescape(text), [])
                if path not in used:
                    used.append(path)
    return out


def from_help(koval):
    env = {**os.environ, "KOVAL_LANG": "en", "KOVAL_CONFIG": "/nonexistent/config.json"}
    doc = json.loads(subprocess.run([koval, "schema", "--commands", "--json"], env=env, check=True, capture_output=True, text=True).stdout)
    texts = []

    def walk(c):
        texts.append(c["about"])
        texts.extend(a["help"] for a in c["args"])
        for s in c["subcommands"]:
            walk(s)

    texts.extend(doc["global_help"])
    for c in doc["commands"]:
        walk(c)
    return [t for t in texts if t]


def read_po(path):
    """{msgid: (msgstr, [comment lines], fuzzy)}"""
    out, notes, flags, part, cur = {}, [], "", None, {}
    quoted = lambda s: unescape(s.strip()[1:-1])

    def end():
        nonlocal notes, flags, part, cur
        if "id" in cur and cur["id"]:
            out[cur["id"]] = (cur.get("str", ""), notes, "fuzzy" in flags)
        notes, flags, part, cur = [], "", None, {}

    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        if line.startswith("#") and part == "str":
            end()
        if line.startswith("# "):
            notes.append(line)
        elif line.startswith("#,"):
            flags = line
        elif line.startswith("msgid "):
            if part == "str":
                end()
            part = "id"
            cur["id"] = quoted(line[6:])
        elif line.startswith("msgstr "):
            part = "str"
            cur["str"] = quoted(line[7:])
        elif line.startswith('"'):
            cur[part] += quoted(line)
    end()
    return out


def write_po(code, texts, old):
    lines = ['msgid ""', 'msgstr ""', f'"Language: {code}\\n"', '"Content-Type: text/plain; charset=UTF-8\\n"', '"Content-Transfer-Encoding: 8bit\\n"', ""]
    for text, files in texts.items():
        translated, notes, fuzzy = old.get(text, ("", [], False))
        lines += notes + ["#: " + " ".join(files)]
        if fuzzy:
            lines.append("#, fuzzy")
        for key, value in (("msgid", text), ("msgstr", translated)):
            parts = re.findall(r"[^\n]*\n|[^\n]+", value)
            if len(parts) > 1:
                lines += [f'{key} ""'] + [f'"{escape(p)}"' for p in parts]
            else:
                lines.append(f'{key} "{escape(value)}"')
        lines.append("")
    return "\n".join(lines)


def main():
    args = sys.argv[1:]
    koval = os.path.join(os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target")), "debug", "koval")
    if "--koval" in args:
        i = args.index("--koval")
        koval = args[i + 1]
        del args[i : i + 2]
    if not args or args[0] not in ("update", "check", "new") or len(args) != (3 if args[0] == "new" else 1):
        sys.exit(__doc__)
    if args[0] == "new":
        if not re.fullmatch(r"[a-z]{2,3}", args[1]):
            sys.exit("a language code has two or three small letters, such as de")
        os.makedirs(os.path.join(ROOT, args[2], "lang"), exist_ok=True)
        open(os.path.join(ROOT, args[2], "lang", args[1] + ".po"), "x", encoding="utf-8").write(write_po(args[1], {}, {}))
        args = ["update"]
    bad = False
    for part in parts():
        texts = from_code(part)
        if part == "clients/cli":
            for t in from_help(koval):
                files = texts.setdefault(t, [])
                if "koval --help" not in files:
                    files.append("koval --help")
        folder = os.path.join(ROOT, part, "lang")
        for name in sorted(f for f in os.listdir(folder) if f.endswith(".po")):
            path = os.path.join(folder, name)
            old = read_po(path)
            new = write_po(name[:-3], texts, old)
            missing = [t for t in texts if not old.get(t, ("",))[0]]
            dropped = [t for t in old if t not in texts]
            print(f"{part}/lang/{name}: {len(texts)} texts, {len(missing)} without a translation, {len(dropped)} no longer used")
            for t in missing[:20]:
                print("  missing:", escape(t)[:150])
            stale = open(path, encoding="utf-8").read() != new
            bad |= stale or (name == "pl.po" and bool(missing))
            if stale and args[0] == "update":
                open(path, "w", encoding="utf-8").write(new)
    if args[0] == "check" and bad:
        sys.exit("run scripts/lang.py update, then translate what is missing")


if __name__ == "__main__":
    main()
