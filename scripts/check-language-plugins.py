#!/usr/bin/env python3
"""The manifests of the plugins with a program (plugins/c, plugins/rust, plugins/example, plugins/doctor), of plugins/swarog, and what goes with them.

    python3 -I scripts/check-language-plugins.py

- Of C and Rust the `language` part is that of the example in formats/plugin/tests/samples, with which a test of the server
  compares the built-in language: so all three say the same.
- The program of a language knows every file that `detect` names and does not refuse, and every option.
- The Polish translation has every text of the manifest, of tools.json and of the program's answers, and nothing
  else.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def texts(manifest):
    """The texts for people, as the format defines them."""
    out = {manifest["name"], manifest["summary"]}
    out |= {p["why"] for p in manifest["permissions"]} | {a["text"] for a in manifest["api"]["actions"]}
    out |= {d["refuse"] for d in manifest.get("language", {"detect": []})["detect"] if "refuse" in d}
    f = manifest["function"]
    for thing in f["things"].values():
        out.update((thing["name"], thing["plural"]))
        out.update(field["name"] for field in thing["fields"].values())
    out.update(q["name"] for q in f["questions"].values())
    return out


def known(program, name, pattern):
    """The words of the program's line `NAME = {...}`; none without such a line."""
    line = re.search(rf"^{name} = \{{(.*)\}}$", program, re.M)
    return set(re.findall(pattern, line[1])) if line else set()


def check(folder, example):
    bad = []
    manifest = json.loads((folder / "manifest.json").read_text(encoding="utf-8"))
    language = manifest.get("language", {"detect": []})
    if manifest["id"] != folder.name or example and language != example["language"]:
        bad.append("the id is not the name of the folder, or the language part differs from the example of the format")
    # The doctor's is compiled.
    program = "".join(p.read_text(encoding="utf-8") for p in (folder / "plugin", folder / "src/plugin.rs") if p.exists())
    if bool(program) != ("entry" in manifest):
        bad.append("a program without an entry in the manifest, or the other way round")
    detected = {d["file"] for d in language["detect"] if "refuse" not in d}
    # A program that takes one file only compares with it, or opens what is named.
    systems = known(program, "SYSTEMS", r'"([\w.]+)": "\w+"') or set(re.findall(r'"detected"\) != "([\w.]+)"', program))
    if example and systems != detected:
        bad.append(f"the program knows the files {sorted(systems)}, detect names {sorted(detected)}")
    options = known(program, "OPTIONS", r'"(\w+)"')
    if options != set(language.get("options", {})):
        bad.append(f"the program knows the options {sorted(options)}")
    wanted = texts(manifest) | set(re.findall(r'(?:answer\(out, "failed",|return|\.then_some\() ?"([^"]+ [^"]+)"', program))
    tools = folder / "tools.json"
    for purposes in json.loads(tools.read_text(encoding="utf-8")).values() if tools.exists() else ():
        wanted |= set(purposes.values())
    po = (folder / "lang/pl.po").read_text(encoding="utf-8")
    have = {json.loads(k): json.loads(v) for k, v in re.findall(r'^msgid (".+")\nmsgstr (".*")$', po, re.M)}
    bad += [f"no Polish text for: {t}" for t in sorted(wanted) if not have.get(t)]
    bad += [f"a Polish text for nothing: {t}" for t in sorted(have.keys() - wanted)]
    print("\n".join(f"plugins/{folder.name}: {b}" for b in bad) or f"plugins/{folder.name}: {len(detected)} files, {len(options)} options, {len(wanted)} texts")
    return bad


def main():
    examples = json.loads((ROOT / "formats/plugin/tests/samples/examples.json").read_text(encoding="utf-8"))["manifests"]
    return 1 if any([check(ROOT / "plugins" / name, examples.get(name) if name not in ("doctor", "swarog") else None) for name in ("c", "rust", "example", "doctor", "swarog")]) else 0


if __name__ == "__main__":
    sys.exit(main())
