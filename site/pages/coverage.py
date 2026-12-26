# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Nothing that the data hold may be missing on the pages (called by compat.py, so build.py --check fails).

This reads the data files and the finished HTML by itself, without the tables of the generator: every function of every
language stands once in its lists and once on the page with everything, every instruction once on the map and once on its
page with everything, each with its states on five processors; every state that occurs is explained; and the marks,
counted, are the numbers that the pages print.
"""
import collections
import json
import os
import re

import x86map

N = 5
LEVEL = {"✓": 0, "≈": 1, "~": 2, "!": 3, "✗": 3, "?": 3, "–": 3}   # sign -> place among sure, almost, builds, does not work
LANGUAGES = {"rust": "rust-llvm23.json", "c": "intrinsics-llvm19.json", "cpp": "intrinsics-llvm19.json"}
STATES = {"rust": "states-rust-llvm23.json", "c": "states-llvm19.json", "cpp": "states-llvm19.json"}


def load(data, name):
    path = os.path.join(data, name)
    with open(path if os.path.exists(path) else os.path.join(x86map.REPO_DATA, name), encoding="utf-8") as f:
        return json.load(f)


def functions_on(text):
    """[(name, five marks)] of a page with a list of functions."""
    out = []
    for name, rest in re.findall(r"<p(?: id=\"[^\"]+\")?><span><code>([^<]+)</code>(.*?)</p>", text):
        out.append((name, tuple(re.sub(r"<sup>.*?</sup>|<[^>]+>", "", x) for x in re.findall(r"<b class=\"mark-\w+\">(.*?)</b>", rest))))
    return out


def instructions_on(text):
    """[(name, {way: five marks})] of a page with a list of instructions."""
    out = []
    for name, rest in re.findall(r'<div class="r"(?: id="[^"]+")?><p class="wide"><code>(\w+)</code>(.*?)</div>', text, re.S):
        ways = {}
        for who, cells in re.findall(r"<p><span>([^<]*)</span>(.*?)</p>", rest):
            marks = [(re.sub(r"<sup>.*?</sup>|</?i>", "", x), "l-all" in c) for c, x in re.findall(r'<b class="([^"]+)">(.*?)</b>', cells)]
            marks = [marks[0][0].split(",")[0]] * N if marks and marks[0][1] else [x for x, _ in marks]
            for w in who.split(", "):
                ways[w] = tuple(marks)
        out.append((name, ways))
    return out


def printed(text, pattern):
    """The numbers "a of b" of a page, as whole numbers."""
    return [tuple(int(re.sub(r"\D", "", x)) for x in m) for m in re.findall(pattern, text)]


def problems(files, data):
    out = []
    say = lambda *x: out.append(" ".join(map(str, x)))
    inventory = load(data, "inventory.json")
    catalogue = {c for s in inventory["isa_sets"].values() for c in s["iclasses"]}
    plain = lambda text: re.sub(r"</?i>", "", text)
    for l, p in ((0, ""), (1, "pl/")):
        overview = files[p + "compat/index.html"]
        for slug, title in (("rust", "Rust"), ("c", "C"), ("cpp", "C++")):
            wanted = {n for n in load(data, LANGUAGES[slug])["intrinsics"] if not n.endswith("_internal")}
            base = p + "compat/%s/" % slug
            if base + "index.html" not in files or 'href="/%s"' % base not in overview:
                say(base, "has no page, or /compat/ does not lead to it")
                continue
            lists = {k: functions_on(v) for k, v in files.items() if k.startswith(base) and k != base + "all/index.html"}
            whole = functions_on(files.get(base + "all/index.html", ""))
            some = [x for v in lists.values() for x in v]
            for what, rows in (("the lists of " + base, some), (base + "all/", whole)):
                names = collections.Counter(n for n, _ in rows)
                if set(names) != wanted or max(names.values()) > 1:
                    say(what, "do not hold every function once: missing", sorted(wanted - set(names))[:5], "unknown", sorted(set(names) - wanted)[:5], "twice", [n for n, c in names.items() if c > 1][:5])
                if any(len(m) != N or not all(m) for _, m in rows):
                    say(what, "have a function without five states")
            if sorted(some) != sorted(whole):
                say(base, "the short lists and the page with everything differ")
            for k, rows in [*lists.items(), (base + "all/index.html", whole)]:
                legend = re.search(r'<details class="legend">.*?</details>', files[k], re.S)
                for sign in {x[:1] for _, m in rows for x in m} - {"–"}:
                    if not legend or "<b>%s" % sign not in legend.group(0):
                        say(k, "shows", sign, "without explaining it")
            # what the processor has: straight from the states file
            states = load(data, STATES[slug])
            at = [r["name"] for r in states["rungs"]]
            own = x86map.STATES["own"][1 + l]
            for i, (rung, _) in enumerate(x86map.RUNGS):
                has = sum(row["s"][at.index(rung)] == "N" for n, row in states["intrinsics"].items() if n in wanted)
                got = sum(m[i] == own for _, m in whole)
                if has != got:
                    say(base, "on", rung, "built in on the page:", got, "in", STATES[slug], has)
            # the sums on the page of the language: functions, instructions, all x86, for every processor
            sums = printed(files[base + "index.html"], r'<p class="big">\d+% <small>([\d,\u00a0]+) (?:of|z) ([\d,\u00a0]+)</small>')
            for i in range(N):
                levels = collections.Counter(LEVEL[m[i][0]] for _, m in whole if m[i][0] not in "–?")
                want = sum(levels[x] for x in (0, 1, 2)), sum(levels.values())
                if len(sums) != 3 * N or sums[3 * i] != want:
                    say(base, "processor", i, "prints", sums[3 * i:3 * i + 1], "functions, the marks say", want)
        # the map
        base = p + "compat/instructions/"
        rows = [x for k, v in files.items() if k.startswith(base) and k != base + "all/index.html" for x in instructions_on(v)]
        whole = instructions_on(files.get(base + "all/index.html", ""))
        names = collections.Counter(n for n, _ in rows)
        if set(names) != catalogue or max(names.values()) > 1 or sorted(rows, key=lambda x: x[0]) != sorted(whole, key=lambda x: x[0]):
            say(base, "does not hold every instruction of the catalogue once, or its page with everything differs: missing", sorted(catalogue - set(names))[:5])
        if 'href="/%s"' % base not in overview:
            say(base, "is not linked from /compat/")
        ways = {"Rust": "rust", "C": "c", "C++": "cpp", (".S files", "pliki .S")[l]: None}
        table = re.search(r'<table class="compat stack k-sums">.*?</table>', files[base + "index.html"], re.S).group(0)
        for way, slug in ways.items():
            if any(len(x.get(way, ())) != N for _, x in rows):
                say(base, way, "is missing for an instruction")
                continue
            works = [sum(LEVEL[x[way][i][0]] < 3 for _, x in rows) for i in range(N)]
            sure = [sum(LEVEL[x[way][i][0]] == 0 for _, x in rows) for i in range(N)]
            line = next((x for x in re.findall(r"<tr>.*?</tr>", table, re.S) if re.sub(r"<[^>]+>", "", re.search(r"<th.*?</th>", x).group(0)) == way), "")
            if printed(line, r"<b>([\d,\u00a0]+)</b> <small>\w+ ([\d,\u00a0]+)</small>") != list(zip(works, sure)):
                say(base, way, "the table does not print what the marks say:", list(zip(works, sure)))
            if slug:
                sums = printed(files[p + "compat/%s/index.html" % slug], r'<p class="big">\d+% <small>([\d,\u00a0]+) (?:of|z) ([\d,\u00a0]+)</small>')
                if [sums[3 * i + 2] for i in range(N)] != [(w, len(catalogue)) for w in works]:
                    say(base, way, "differs from all x86 on the page of the language:", works, sums[2::3])
        for sign in {re.sub(r"^(\S \S+).*", r"\1", m) for _, x in rows for v in x.values() for m in v}:
            for k in files:
                if k.startswith(base) and re.search(r'<b class="l-\w+[^"]*">%s' % re.escape(sign), plain(files[k])) and not re.search(r'<li><b class="l-\w+">%s' % re.escape(sign), files[k]):
                    say(k, "shows", sign, "without explaining it")
    return out
