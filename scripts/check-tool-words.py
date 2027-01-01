#!/usr/bin/env python3
"""Does the server still know the sentences of SWARog and the doctor?

    python3 -I scripts/check-tool-words.py             exit 1 when not (for CI)

core/server/src/tool_words.rs holds copies of them, to say them in Polish too. The server may not read
the plugins' sources, so a sentence changed there would fall back to English without a word. Every piece
between the {names} of a copy has to stand in a text of the sources.
"""
import pathlib, re, sys

REPO = pathlib.Path(__file__).resolve().parent.parent
COPIES = "core/server/src/tool_words.rs"
# The comment above a group of copies: where its sentences are made.
GROUPS = {"SWARog's assembler": ["plugins/swarog"], "The pass, about inline assembly": ["plugins/swarog"],
          "The doctor:": ["plugins/doctor", "core/server/src"]}
SOURCES = {".cpp", ".h", ".inc", ".rs"}


def copies(source):
    """{group: [sentence]}"""
    out, group = {}, None
    for line in source[source.index("const KNOWN"):].split("];")[0].splitlines():
        line = line.strip()
        if line.startswith("// "):
            group = next((g for g in GROUPS if line[3:].startswith(g)), None)
        elif group and (m := re.match(r'known!\("((?:[^"\\]|\\.)*)"\)', line)):
            out.setdefault(group, []).append(m[1])
    return out


def texts(folders):
    """The sources as one text, with strings that were written in pieces put together."""
    all_of = ""
    for folder in folders:
        for f in sorted((REPO / folder).rglob("*")):
            if f.suffix in SOURCES and f.is_file() and str(f.relative_to(REPO)) != COPIES:
                all_of += f.read_text(encoding="utf-8", errors="replace") + "\n"
    return re.sub(r"\\\n\s*", "", re.sub(r'"\s*\n\s*"', "", all_of))


def missing(sentence, source):
    return [p for p in re.split(r"\{\w+\}", sentence) if re.search(r"\w", p) and p not in source]


def main():
    # It finds a changed sentence, and takes one that is there.
    assert missing("it needs {x} now", 'say("it needs " + x + " today")') == [" now"] and not missing("it needs {x}", '"it needs "')
    found = copies((REPO / COPIES).read_text(encoding="utf-8"))
    if set(found) != set(GROUPS):
        print(f"{COPIES}: no group of sentences for: {', '.join(sorted(set(GROUPS) - set(found)))}")
        return 1
    bad = 0
    for group, sentences in found.items():
        source = texts(GROUPS[group])
        for s in sentences:
            for piece in missing(s, source):
                bad += 1
                print(f"{COPIES}: {s!r}: {piece!r} is not in {', '.join(GROUPS[group])} (any more); change the copy and its Polish")
    print(f"{sum(map(len, found.values()))} sentences of SWARog and the doctor, {bad} unknown to their makers")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
