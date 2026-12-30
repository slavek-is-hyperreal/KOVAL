#!/usr/bin/env python3
"""The manifest of plugins/c and what goes with it.

    python3 -I scripts/check-c-plugin.py

- Its `language` part is that of the example in formats/plugin/tests/samples, with which a test of the server
  compares the built-in language: so all three say the same.
- The program knows every file that `detect` names and does not refuse, and every option.
- The Polish translation has every text of the manifest and of the program's answers, and nothing else but the
  words of data/tools.json, which build.sh writes.
"""
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
C = ROOT / "plugins/c"


def texts(manifest):
    """The texts for people, as the format defines them."""
    out = {manifest["name"], manifest["summary"]}
    out |= {p["why"] for p in manifest["permissions"]} | {a["text"] for a in manifest["api"]["actions"]}
    out |= {d["refuse"] for d in manifest["language"]["detect"] if "refuse" in d}

    f = manifest["function"]
    for thing in f["things"].values():
        out.update((thing["name"], thing["plural"]))
        out.update(field["name"] for field in thing["fields"].values())
    out.update(q["name"] for q in f["questions"].values())
    return out


def main():
    bad = []
    manifest = json.loads((C / "manifest.json").read_text(encoding="utf-8"))
    example = json.loads((ROOT / "formats/plugin/tests/samples/examples.json").read_text(encoding="utf-8"))["manifests"]["c"]
    if manifest["language"] != example["language"]:
        bad.append("the language part differs from the example of the format")
    program = (C / "plugin").read_text(encoding="utf-8")
    systems = set(re.findall(r'"([\w.]+)": "\w+"', re.search(r"^SYSTEMS = \{(.*)\}$", program, re.M)[1]))
    detected = {d["file"] for d in manifest["language"]["detect"] if "refuse" not in d}
    if systems != detected:
        bad.append(f"the program knows the files {sorted(systems)}, detect names {sorted(detected)}")
    options = set(re.findall(r'"(\w+)"', re.search(r"^OPTIONS = \{(.*)\}$", program, re.M)[1]))
    if options != set(manifest["language"]["options"]):
        bad.append(f"the program knows the options {sorted(options)}")
    wanted = texts(manifest)
    wanted |= {t for t in re.findall(r'answer\(out, "failed", "([^"]+)"', program)}
    purposes = re.search(r"PURPOSE = \{(.*?)\}", (C / "build.sh").read_text(encoding="utf-8"), re.S)[1]
    wanted |= set(re.findall(r'"[^"]+": "([^"]+)"', purposes))
    po = (C / "lang/pl.po").read_text(encoding="utf-8")
    have = {json.loads(k): json.loads(v) for k, v in re.findall(r'^msgid (".+")\nmsgstr (".*")$', po, re.M)}
    bad += [f"no Polish text for: {t}" for t in sorted(wanted) if not have.get(t)]
    bad += [f"a Polish text for nothing: {t}" for t in sorted(have.keys() - wanted)]
    print("\n".join(bad) or f"plugins/c: {len(detected)} files, {len(options)} options, {len(wanted)} texts")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
