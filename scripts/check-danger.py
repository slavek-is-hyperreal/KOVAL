#!/usr/bin/env python3
"""check-danger.py: the red frames of root's commands and their page say the same, in both languages.

  scripts/check-danger.py           exit 1 if something is missing or differs
  scripts/check-danger.py --write   makes docs/emergency.md anew

One file holds the words: core/server/src/emergency/danger.json. The server's program shows them (danger.rs), and
docs/emergency.md is made from it here, so neither can be changed alone. Checked besides:
- every command has its box and its five parts in English and in Polish, with the same placeholders, and names the same
  protections that it goes past;
- the program asks for no box that is not there, and there is no box that it does not ask for;
- no other document describes these commands a second time: whoever names one links to the page.
"""
import json, os, re, sys, textwrap

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORDS = "core/server/src/emergency/danger.json"
PAGE = "docs/emergency.md"
PARTS = ("head", "why", "wrong", "undo")
LANGS = ("en", "pl")
WIDE = 76
# Texts of people, not of the project's documents.
APART = ("archive/", "site/blog/", "ideas/")
COMMAND = re.compile(r"\bserver admin (?:publisher (?:add|replace|renew|revoke)|plugin (?:authorize|block|remove|disable)\b(?! (?:sha384|DIGEST|<))|policy|account (?:block|unblock)|"
                     r"break-glass|factor code|panel key|release|provenance-keys revoke)")


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def places(text):
    return sorted(re.findall(r"\{[a-z]*\}", text))


def pairs(value, at=""):
    """Every text in both languages, with where it stands."""
    if isinstance(value, dict) and set(value) == set(LANGS):
        yield at, value
    elif isinstance(value, dict):
        for k, v in value.items():
            yield from pairs(v, f"{at}.{k}")
    elif isinstance(value, list):
        for i, v in enumerate(value):
            yield from pairs(v, f"{at}.{v.get('key', i) if isinstance(v, dict) else i}")


def words(d):
    """What is wrong in the file of words."""
    out = []
    for at, p in pairs(d):
        for lang in LANGS:
            if not isinstance(p[lang], str) or not p[lang].strip():
                out.append(f"{WORDS}: {at}: nothing in {lang}")
        if places(p["en"]) != places(p["pl"]):
            out.append(f"{WORDS}: {at}: other placeholders in Polish")
        # What the reader types is a command, not a text.
        if len(re.findall(r"server admin", p["en"])) != len(re.findall(r"server admin", p["pl"])):
            out.append(f"{WORDS}: {at}: other commands in Polish")
        if p["en"] == p["pl"] and not re.fullmatch(r"server admin [\w -]*(\{\w+\})?", p["en"]):
            out.append(f"{WORDS}: {at}: not translated")
    for b in d["boxes"]:
        for part in PARTS:
            if set(b.get(part, {})) != set(LANGS):
                out.append(f"{WORDS}: {b.get('key')}: no {part} in both languages")
        if b.get("past") not in d["past"]:
            out.append(f"{WORDS}: {b.get('key')}: goes past what is not described")
    # The protections, by their names in each language.
    for key, names in {"act": (("protected places", "identity provider", "own factor"), ("miejsca chronione", "dostawcę tożsamości", "drugi składnik")),
                       "key": (("protected places", "own factor"), ("miejsca chronione", "drugi składnik"))}.items():
        for lang, all_ in zip(LANGS, names):
            for n in all_:
                if n not in d["past"][key][lang]:
                    out.append(f"{WORDS}: past.{key}: {lang} does not name: {n}")
    return out


def program(d):
    """The boxes that the program asks for are the boxes that are there."""
    code = ""
    for f in ("core/server/src/emergency/mod.rs", "core/server/src/admin.rs", "core/server/src/provenance.rs"):
        code += read(f).split("#[cfg(test)]\nmod tests")[0]
    asked = set(re.findall(r'(?:act\(|on\(|ask_first\(|key: )"([a-z.-]+)"', code)) | set(re.findall(r'\("([a-z]+\.[a-z]+)", "(?:admin\.lock|rights\.grant)"\)', code))
    there = {b["key"] for b in d["boxes"]}
    return [f"the program asks for the box {k}, which is not in {WORDS}" for k in sorted(asked - there)] + \
           [f"{WORDS}: no command asks for the box {k}" for k in sorted(there - asked)]


def frame(d, b, lang):
    """As danger.rs draws it, with names where the act's own text stands."""
    rows = []

    def say(text, mark=""):
        for i, line in enumerate(textwrap.wrap(text, WIDE - len(mark), break_long_words=False, break_on_hyphens=False)):
            rows.append((mark if i == 0 else " " * len(mark)) + line)
    title = "!!!" + 3 * f"  {d['title'][lang]}  !!!"
    rows += [" " * ((WIDE - len(title)) // 2) + title, ""]
    say(b["head"][lang])
    if b["final"]:
        say(d["final"][lang], "!!! ")
    say(d["page"]["says"][lang], "- ")
    say(d["past"][b["past"]][lang], "!!! ")
    say(f"{d['wrong'][lang]} {b['wrong'][lang]}", "!!! ")
    say(d["not"][lang], "!!! ")
    say(d["recorded"][lang])
    say(f"{d['undo'][lang]} {b['undo'][lang]}")
    say(d["type"][lang].replace("{word}", b["type"]))
    line = "═" * (WIDE + 2)
    return "\n".join([f"!!! ╔{line}╗ !!!"] + [f"!!! ║ {r:<{WIDE}} ║ !!!" for r in rows] + [f"!!! ╚{line}╝ !!!"])


def page(d):
    p = d["page"]
    out = [f"<!-- Made by scripts/check-danger.py --write from {WORDS}. Change that file. -->",
           f"# {p['title']['en']} / {p['title']['pl']}", "", "[English](#english) · [Polski](#polski)", ""]
    for lang, name in zip(LANGS, ("English", "Polski")):
        out += [f"## {name}", "", "> [!CAUTION]", f"> {p['intro'][lang]}", ">", f"> {d['not'][lang]}", "",
                f"**{p['how'][lang]}.** {p['how_text'][lang]}", "", f"**{p['see'][lang]}.** {p['see_text'][lang]}", ""]
        for b in d["boxes"]:
            wrong = b["wrong"][lang][0].upper() + b["wrong"][lang][1:]
            undo = b["undo"][lang]
            out += [f"### `{b['command']}`" + ("" if lang == "en" else " (pl)"), "", "> [!CAUTION]", f"> {b['head'][lang]}" + (f" **{d['final'][lang]}.**" if b["final"] else ""), "",
                    "```text", frame(d, b, lang), "```", "",
                    f"- **{p['for'][lang]}:** {b['why'][lang]}",
                    f"- **{p['wrong'][lang]}:** {wrong}",
                    f"- **{p['not'][lang]}:** {d['not'][lang]}",
                    f"- **{p['see'][lang]}:** `koval admin root`, `server admin record`",
                    f"- **{p['undo'][lang]}:** {undo}", ""]
    return "\n".join(out).rstrip("\n") + "\n"


def documents(d):
    """No second description, and a link where a command is named."""
    out, texts = [], [p[lang] for _, p in pairs({"b": d["boxes"], "n": d["not"], "p": d["past"]}) for lang in LANGS if len(p[lang]) >= 60]
    for here, dirs, files in os.walk(ROOT):
        dirs[:] = [x for x in dirs if x not in ("target", "node_modules") and not x.startswith(".")]
        for name in files:
            path = os.path.relpath(os.path.join(here, name), ROOT)
            if not name.endswith(".md") or path == PAGE or path.startswith(APART):
                continue
            text = read(path)
            flat = " ".join(text.split())
            out += [f"{path}: describes a command of root a second time: {t[:60]}..." for t in texts if t in flat]
            found = COMMAND.search(flat)
            if found and "emergency.md" not in text:
                out.append(f"{path}: names `{found[0]}` and does not link to {PAGE}")
    return out


def main():
    d = json.loads(read(WORDS))
    wrong = words(d) + program(d)
    if wrong:
        sys.exit("\n".join(wrong))
    if sys.argv[1:] == ["--write"]:
        with open(os.path.join(ROOT, PAGE), "w", encoding="utf-8") as f:
            f.write(page(d))
        return
    if sys.argv[1:]:
        sys.exit(__doc__)
    try:
        now = read(PAGE)
    except FileNotFoundError:
        now = ""
    if now != page(d):
        wrong.append(f"{PAGE} is not what {WORDS} says: python3 -I scripts/check-danger.py --write")
    wrong += documents(d)
    if wrong:
        sys.exit("\n".join(wrong))
    print(f"{len(d['boxes'])} commands of root, each with its box and its five parts in both languages")


if __name__ == "__main__":
    main()
