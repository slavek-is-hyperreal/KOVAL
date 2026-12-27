# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The page "How we measure", /compat/how/, from src/how.<language>.html, and the results as data (called by compat.py).

{{data:key}} in the text is a number or a date from the data; an unknown key stops the generator.
"""
import json
import os
import re

import frame as F
import instructions
import pages as P
import x86count
import x86map

TESTS = {"c": "tested-llvm18.json", "rust": "tested-rust-llvm23.json"}
COMPARED = ("ok", "mismatch", "mismatch-mxcsr", "oracle-unstable", "crash")
WORKFLOW = os.path.join(F.HERE, "..", "..", ".github", "workflows", "swarog-sde.yml")
RAW = F.REPO + "/tree/dev/plugins/swarog/matrix/x86"


def add_files(pages, m):
    """The results as data: one line per function or instruction, a letter per processor."""
    code = {k: "abcdefghijklmnop"[i] for i, k in enumerate([*x86map.STATES, "none", "stay"])}
    head = lambda what: ['{', ' "processors": %s,' % json.dumps([r for r, _ in x86map.RUNGS]), ' "states": %s,' % json.dumps(
        {code[k]: x86map.STATES[k][1] if k in x86map.STATES else {"none": instructions.NONE, "stay": instructions.STAY}[k][1] for k in code}, ensure_ascii=False), ' "%s": {' % what]
    for x in m.ways[:-1]:
        rows = ['  %s: ["%s", %s]' % (json.dumps(n), "".join(code[c] for c in f[1]), json.dumps(sorted(m.counter.instructions_of(n) or ()))) for n, f in sorted(x.functions.items())]
        pages.files["compat/results-%s.json" % x.slug] = "\n".join(head("functions")) + "\n" + ",\n".join(rows) + "\n }\n}\n"
    rows = ['  "%s": {"sets": %s, %s}' % (c, json.dumps(m.history.sets_of[c]), ", ".join('"%s": "%s"' % (x.slug, "".join(code[k] for k, _ in m.cells(x, c))) for x in m.ways)) for c in sorted(m.counter.catalogue)]
    pages.files["compat/results-instructions.json"] = "\n".join(head("instructions")) + "\n" + ",\n".join(rows) + "\n }\n}\n"


def emulator():
    with open(WORKFLOW, encoding="utf-8") as f:
        return re.search(r"sde-external-([\d.]+)-", f.read()).group(1)


def runs(dates, data, day, l):
    """When every processor was compared last, and how many functions."""
    rows = []
    for slug, name in (("c", "C, C++"), ("rust", "Rust")):
        got = x86map.need(data, TESTS[slug])["rungs"]
        for rung, title in x86map.RUNGS:
            row = got.get(rung)
            if not row:
                rows.append((name, title[l], ("not measured", "nie zmierzono")[l], "", ""))
                continue
            done = sum(v["r"] in COMPARED for v in row.values())
            same = sum(v["r"] == "ok" for v in row.values())
            rows.append((name, title[l], x86map.number(done, l), x86map.number(same, l), day(dates["%s, %s" % (TESTS[slug], rung)]["measured"], l)))
    heads = (("Language", "Processor", "Replaced functions compared", "The same in every case", "Last time"), ("Język", "Procesor", "Porównane zamieniane funkcje", "Takie same w każdym przypadku", "Ostatnio"))[l]
    return '<table class="compat stack">\n<tr><th scope="col">%s, %s</th>%s</tr>\n%s\n</table>' % (heads[0], heads[1], "".join('<th scope="col">%s</th>' % h for h in heads[2:]), "\n".join(
        '<tr><th scope="row">%s, %s</th>%s</tr>' % (r[0], r[1], "".join('<td data-l="%s">%s</td>' % (h, v) for h, v in zip(heads[2:], r[2:]))) for r in rows))


def add(pages, m, dates, data, l, p, tools):
    """tools: what compat.py draws with (bar, levels, day)."""
    rust = next(x for x in m.languages if x.slug == "rust")
    at = [r for r, _ in x86map.RUNGS].index("core2")
    f, ins, whole = rust.counts[at][:3]
    n = lambda x: x86map.number(x, l)
    tested = {k: x86map.need(data, v)["rungs"] for k, v in TESTS.items()}
    files = "".join('<li><a href="/compat/%s">%s</a> <small>%s kB</small></li>' % (
        name, title[l], n(round(len(pages.files["compat/" + name].encode()) / 1000))) for name, title in (
            *(("results-%s.json" % x.slug, ("%s: every function, its state and its instructions" % x.title, "%s: każda funkcja, jej stan i instrukcje" % x.title)) for x in m.ways[:-1]),
            ("results-instructions.json", ("All x86: every instruction and its state, by way", "Cały x86: każda instrukcja i jej stan, według sposobu")),
            *(("reasons-%s.json" % x.slug, ("%s: the reasons for everything that is not sure" % x.title, "%s: powody wszystkiego, co nie jest pewne" % x.title)) for x in m.ways[:-1])))
    known = {
        "functions": n(f.total), "functions_pct": f.works_pct, "instructions": n(ins.total), "instructions_pct": ins.works_pct, "all": n(whole.total), "all_pct": whole.works_pct,
        "bars": '<ol class="ways">%s</ol>' % "".join('<li><h3>%s</h3><p class="big">%d%% <small>%s</small></p>%s<p>%s</p></li>' % (q, s.works_pct, tools.of(s, l), tools.bar(s, l), text) for (q, _, text), s in zip(tools.measures(l, "Rust"), (f, ins, whole))),
        "comparisons": n(sum(v["r"] in COMPARED for x in tested.values() for r in x.values() for v in r.values())),
        "wrong": n(sum(x86count.LEVEL.get(c) == "missing" and c == "bad" for x in m.languages for y in x.functions.values() for c in y[1])),
        "emulator": emulator(), "runs": runs(dates, data, tools.day, l), "files": "<ul>%s</ul>" % files, "raw": RAW, "asm": instructions.count(len(m.asm), l),
        "asm_day": tools.day(dates["asm.automagicon"]["measured"], l), "states_day": tools.day(max(dates[k]["measured"] for k in ("states-llvm19.json", "states-rust-llvm23.json")), l),
        "levels": '<ul class="levels">%s</ul>' % "".join('<li>%s<b>%s.</b> %s</li>' % (tools.swatch(c), name[l], text[l]) for c, name, text in tools.LEVELS), "hatch": tools.HATCH,
        "tables": x86map.four_tables(m.ways[:-1], m, "", l, p),
    }
    with open(os.path.join(F.HERE, "src", "how.%s.html" % F.LANG[l]), encoding="utf-8") as src:
        text = src.read().rstrip()
    text = re.sub(r"\{\{data:(\w+)\}\}", lambda q: str(known[q.group(1)]), text)
    text = re.sub(r"\{\{(?:pic|part):([^}]+)\}\}", P.picture, text)
    title = ("How we measure", "Jak to mierzymy")[l]
    desc = ("How KOVAL finds out whether a replaced instruction gives the right result: what is counted, how one function is tested, what decides, and what is not proven.",
            "Skąd KOVAL wie, czy zamieniona instrukcja daje dobry wynik: co liczymy, jak sprawdzamy jedną funkcję, co rozstrzyga i czego nie udowodniono.")[l]
    pages.whole(l, "/compat/how/", title, desc, F.fill(text, l))
