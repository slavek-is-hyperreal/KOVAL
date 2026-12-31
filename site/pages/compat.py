#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Writes site/compat/ and site/pl/compat/: what KOVAL and SWARog support for Rust, C and C++.

  python3 -I site/pages/compat.py                     write the pages
  python3 -I site/pages/compat.py --date 2026-12-31   the same after a data file changed: when it was measured
  python3 -I site/pages/compat.py --check             fail when a page is not what today's data give

Pages: the overview; <language>/ with all processors side by side; <language>/<processor>/ with one
result; <language>/<extension>/ with every function; <language>/all/ with all of them on one page;
instructions/ (instructions.py), how/ (method.py). No scripts and no style attributes: the site's
Content-Security-Policy allows neither. coverage.py checks on the finished pages that nothing is lost.

Every number is counted (x86count.py) from plugins/swarog/matrix/x86/; X86_MATRIX names another
directory. compat-data.json holds the digest of every data file and the day it was measured, so that
a page cannot carry an old date over new data. The table of languages is kept here by hand, the
projects in projects.py. Head, menu, footer and the number of the release come from frame.py.
"""
import argparse
import collections
import datetime
import hashlib
import html
import json
import os
import re
import sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import coverage  # noqa: E402
import frame as F  # noqa: E402
import instructions  # noqa: E402
import method  # noqa: E402
import projects  # noqa: E402
import x86count  # noqa: E402
import x86desc  # noqa: E402
import x86map  # noqa: E402
import x86reason  # noqa: E402

SITE = F.SITE
DATA = os.environ.get("X86_MATRIX") or x86map.REPO_DATA
RECORD = os.path.join(HERE, "compat-data.json")
SOURCES = ("asm.automagicon", "cpp-llvm19.json", "instructions-llvm19.json", "intrinsics-llvm18.json", "intrinsics-llvm19.json", "intrinsics-llvm23.json",
           "inventory.json", "known-mismatches-llvm18.json", "rust-llvm23.json", "states-llvm18.json", "states-llvm19.json", "states-rust-llvm23.json",
           "tested-llvm18.json", "tested-rust-llvm23.json")
TESTED = ("tested-llvm18.json", "tested-rust-llvm23.json")  # C and C++, Rust
REPO = F.REPO
MONTHS = ("January February March April May June July August September October November December".split(),
          "stycznia lutego marca kwietnia maja czerwca lipca sierpnia września października listopada grudnia".split())
SPLIT = 230  # a list with more functions gets one page per category, a longer category parts: for old computers a page has at most 5,000 elements

# processor -> (address, year of the first ones)
CPUS = {"pentium-m-m32": ("pentium-m", ("32-bit, 2003", "32-bitowy, 2003")), "x86-64": ("x86-64", ("every 64-bit PC", "każdy 64-bitowy PC")),
        "core2": ("core-2", ("2006", "2006")), "ivybridge": ("ivy-bridge", ("2012", "2012")), "haswell": ("haswell", ("2013", "2013"))}

LEVELS = [  # class, name, what it means
    ("sure", ("Sure", "Pewne"),
     ("The processor has the instruction itself, or the result was compared with the real instruction on this processor and was the same.",
      "Procesor ma tę instrukcję sam albo wynik porównano na tym procesorze z prawdziwą instrukcją i był taki sam.")),
    ("almost", ("Almost", "Prawie"),
     ("Compared too, and the same in ordinary use. The result may differ under unusual floating-point settings or for values that are not numbers (NaN).",
      "Też porównane i takie samo w zwykłym użyciu. Wynik może się różnić przy nietypowych ustawieniach liczb zmiennoprzecinkowych albo dla wartości, które nie są liczbami (NaN).")),
    ("builds", ("Builds, not surely compared", "Buduje się, bez pewnego porównania"),
     ("The program builds, but on this processor nobody has compared the result reliably yet.",
      "Program się buduje, ale na tym procesorze nikt jeszcze pewnie nie porównał wyniku.")),
    ("missing", ("Does not work", "Nie działa"),
     ("The build stops with a message that names the function. A few work only on request, with a weaker guarantee.",
      "Budowanie zatrzymuje się z komunikatem, który podaje nazwę funkcji. Kilka działa tylko na życzenie, ze słabszą gwarancją.")),
]

MARKS = {
    "yes": ("ok", "yes", "tak"), "part": ("part", "partly", "częściowo"), "no": ("no", "not yet", "jeszcze nie"),
}
LANG = [  # row, Rust, C and C++; a cell is (mark, English, Polish) or a mark
    (("Build system", "System budowania"), ("yes", "Cargo", "Cargo"),
     ("part", "CMake, autotools, Makefile; no Meson yet", "CMake, autotools, Makefile; jeszcze bez Mesona")),
    (("Dependencies", "Zależności"), ("part", "crates.io, with a Cargo.lock", "crates.io, z plikiem Cargo.lock"),
     ("part", "in the source tree, or git submodules asked for in koval.toml or the request", "w źródłach albo w submodułach git włączonych w koval.toml lub w zleceniu")),
    (("Result", "Wynik"), ("part", "programs; no libraries yet", "programy; jeszcze bez bibliotek"), ("yes", "programs and libraries", "programy i biblioteki")),
    (("Builds for", "Buduje na"),
     ("yes", "x86-64, 32-bit x86, ARM 64-bit, ARMv7, ARMv6, WebAssembly", "x86-64, 32-bitowe x86, ARM 64-bit, ARMv7, ARMv6, WebAssembly"),
     ("part", "x86-64 and 32-bit x86; no ARM yet", "x86-64 i 32-bitowe x86; jeszcze bez ARM")),
    (("Tuning with a profile (PGO)", "Strojenie na podstawie profilu (PGO)"), "yes", "yes"),
    (("SWARog replaces missing x86 functions", "SWARog zamienia brakujące funkcje x86"), "yes", "yes"),
    (("SWARog in assembly (.S files)", "SWARog w asemblerze (pliki .S)"), "no",
     ("part", "%d instructions, in the development branch; no AVX and no inline assembly yet", "instrukcji: %d, w gałęzi roboczej; jeszcze bez AVX i bez wstawek w kodzie")),
]


def release(l):
    return (" Version %s." % F.RELEASE, " Wersja %s." % F.RELEASE)[l] if F.RELEASE else (" There is no release yet.", " Wydania jeszcze nie ma.")[l]


def slug(text):
    return re.sub(r"[^a-z0-9]+", "-", text.lower().replace("ł", "l")).strip("-")


def day(iso, l):
    d = datetime.date.fromisoformat(iso)
    return "%d %s %d" % (d.day, MONTHS[l][d.month - 1], d.year)


# ---- pieces ----------------------------------------------------------------------------------
def swatch(level):
    return '<svg class="swatch" width="16" height="16" aria-hidden="true">%s</svg>' % segment(level, "0", "16", 16)


def segment(level, x, width, height):
    """One part of a bar. The parts differ in form as well as in colour: full, with a gap, hatched, empty."""
    rect = '<rect class="bar-%s" x="%s" y="%s" width="%s" height="%s"%s/>'
    if level == "almost":
        half = height // 2 - 1
        return rect % (level, x, 0, width, half, "") + rect % (level, x, height - half, width, half, "")
    if level == "missing":
        return rect % (level, x, height - 3, width, 3, "")
    return rect % (level, x, 0, width, height, ' fill="url(#hatch)"' if level == "builds" else "")


def bar(share, l, height=22):
    """A bar of four parts. The text for screen readers says the same as the numbers beside it."""
    label = ", ".join("%s %d%%" % (name[l], share.pct[i]) for i, (_, name, _) in enumerate(LEVELS))
    out, x = [], 0
    for i, (level, name, _) in enumerate(LEVELS):
        if share.pct[i]:
            out.append('<g><title>%s: %d%%</title>%s</g>' % (name[l], share.pct[i], segment(level, "%d%%" % x, "%d%%" % share.pct[i], height)))
        x += share.pct[i]
    return '<svg class="bar" width="100%%" height="%d" role="img" aria-label="%s">%s</svg>' % (height, label, "".join(out))


HATCH = ('<svg width="0" height="0" class="defs" aria-hidden="true"><defs><pattern id="hatch" width="7" height="7" patternUnits="userSpaceOnUse" '
         'patternTransform="rotate(45)"><rect class="hatch-ground" width="7" height="7"/><rect class="hatch-line" width="3" height="7"/></pattern></defs></svg>')


def percent(share, i):
    return "&lt;1%" if share.n[i] and not share.pct[i] else "%d%%" % share.pct[i]


def parts(share, l, short=False):
    """The four parts with sign, number and name."""
    return '<ul class="parts%s">%s</ul>' % (" parts-short" if short else "", "".join(
        "<li>%s<b>%s</b> <span>%s%s</span></li>" % (
            swatch(level), percent(share, i), name[l].split(",")[0] if short else name[l], "" if short else ": " + x86map.number(share.n[i], l))
        for i, (level, name, _) in enumerate(LEVELS)))


def measures(l, language):
    """For each of the three ways of counting: the question, the name, and one sentence."""
    return [
        (("Will my program build?", "Czy mój program się zbuduje?")[l], ("Functions", "Funkcje")[l],
         ("Of the x86 functions that a %s program can call on this processor." % language,
          "Z funkcji x86, które program w %s może wywołać na tym procesorze." % IN_POLISH[language])[l]),
        (("How many instructions is that?", "Ile to instrukcji?")[l], ("Instructions behind them", "Instrukcje, do których prowadzą")[l],
         ("Of the instructions those functions become. Many functions share one instruction, in several widths and forms, so there are fewer. An instruction counts as soon as one of its functions does, at the level of the best one.",
          "Z instrukcji, w które te funkcje się zamieniają. Wiele funkcji to jedna instrukcja w kilku szerokościach i odmianach, więc jest ich mniej. Instrukcja liczy się, gdy działa choć jedna jej funkcja, i ma poziom najlepszej z nich.")[l]),
        (("How much of all x86 is it?", "Ile to z całego x86?")[l], ("All x86 instructions", "Wszystkie instrukcje x86")[l],
         ("Of every instruction in Intel's catalogue, also those that %s has no function for: for operating systems, for processors that are only announced, or chosen by the compiler alone. This number will never reach 100%%." % language,
          "Z każdej instrukcji w katalogu Intela, także tych, do których %s nie ma funkcji: dla systemów operacyjnych, dla procesorów dopiero zapowiedzianych albo wybieranych przez sam kompilator. Ta liczba nigdy nie dojdzie do 100%%." % language)[l]),
    ]


IN_POLISH = {"Rust": "Ruście", "C": "C", "C++": "C++"}


def of(share, l):
    return ("%s of %s", "%s z %s")[l] % (x86map.number(share.works, l), x86map.number(share.total, l))


def cell(c, l):
    mark, *text = (c,) if isinstance(c, str) else c
    cls, *word = MARKS[mark]
    return '<b class="mark mark-%s">%s</b>%s' % (cls, word[l], ' <span class="dim">%s</span>' % text[l] if text else "")


# ---- one language and its lists ----------------------------------------------------------------
class Language:
    def __init__(self, lang, functions, counter):
        self.lang, self.functions, self.title, self.slug = lang, functions, lang["title"], lang["slug"]
        self.counts = [counter.count(functions, i) for i in range(len(x86map.RUNGS))]
        self.tree = collections.defaultdict(list)  # (family, extension) -> names
        for name, (feats, _, entry, _) in functions.items():
            self.tree[x86map.feature_of(name, feats, entry)].append(name)
        self.page_of = {n: "/compat/%s/%s/%s" % (self.slug, address, path) for _, _, address, names in self.extensions()
                        for path, _, _, some in pieces(names) for n in some}  # function -> address of its list

    def share(self, names, i):
        return x86count.Share(x86count.LEVEL[c] for c in (self.functions[n][1][i] for n in names) if c in x86count.LEVEL)

    def extensions(self):
        """(family title, extension title, address, names) in the order of Intel's guide."""
        for g, (family, subs) in enumerate(x86map.GROUPS):
            prefix = {"AVX-512 family": "AVX-512 ", "AMD only": "AMD "}.get(family[0], "")
            for i, (sub, _) in enumerate(subs):
                if self.tree.get((g, i)):
                    name = tuple(n if n.startswith("AVX10") else prefix + n for n in ((sub, sub) if isinstance(sub, str) else sub))
                    yield family, name, slug(name[0]), self.tree[(g, i)]


def pieces(names):
    """[(address below that of the extension, category or None, (part, parts), names)]: the pages of one list."""
    if len(names) <= SPLIT:
        return [("", None, (1, 1), sorted(names))]
    by, out = collections.defaultdict(list), []
    for n in names:
        by[x86desc.category(n)].append(n)
    for c in sorted(by, key=list(x86desc.CATEGORIES).index):
        ordered, sub = sorted(by[c]), slug(x86desc.CATEGORIES[c][0]) + "/"
        parts_ = -(-len(ordered) // SPLIT)
        size = -(-len(ordered) // parts_)  # parts of nearly equal length
        for i in range(0, len(ordered), size):
            out.append((sub + ("part-%d/" % (i // size + 1) if i else ""), c, (i // size + 1, -(-len(ordered) // size)), ordered[i:i + size]))
    return out


def list_link(p, language, address):
    return "%s/compat/%s/%s/" % (p, language.slug, address)


def extension_rows(language, l, p, cpus, tag):
    """One row per extension: a link to its list and, per processor, what works and what is sure."""
    out, last, at = [], None, {id(v): k for k, v in language.tree.items()}
    for family, name, address, names in language.extensions():
        if family != last:
            out.append("%s<%s>%s</%s>\n<div class=\"ext%s\">" % ("</div>\n" if last else "", tag, family[l], tag, " ext-one" if len(cpus) == 1 else ""))
            last = family
        cells = []
        for i in cpus:
            s = language.share(names, i)
            what = '<b>%d%%</b> <small>%s</small>' % (s.works_pct, ("sure %s", "pewne %s")[l] % percent(s, 0)) if s.total else "<b>–</b>"
            if len(cpus) == 1:
                what = (bar(s, l, 12) if s.total else "") + what
            ident = ' id="w-%d-%d-%d"' % (*at[id(names)], i) if len(cpus) > 1 else ""
            cells.append('<span class="cell"%s><i>%s</i> %s</span>' % (ident, x86map.RUNGS[i][1][l], what))
        out.append('<p><a href="%s">%s</a> <small>%s</small>%s</p>' % (list_link(p, language, address), name[l], x86map.count(len(names), l), "".join(cells)))
    return "\n".join(out) + "</div>"


def by_reason(language, i, level, l, p):
    """The functions of one level on processor i, grouped by reason, with the extensions concerned.
    The groups must add up to the number that the bar shows."""
    where = {n: (name[l], address) for _, name, address, names in language.extensions() for n in names}
    why = collections.defaultdict(list)
    for n, x in language.functions.items():
        if x86count.LEVEL.get(x[1][i]) == level:
            why[x[3][i]].append(n)
    assert None not in why and sum(map(len, why.values())) == language.counts[i][0].n[x86count.LEVELS.index(level)]
    out = []
    for key, names in sorted(why.items(), key=lambda x: (-len(x[1]), x[0])):
        ext = collections.Counter(where[n] for n in names)
        links = ", ".join('<a href="%s">%s</a>' % (list_link(p, language, a), t) for (t, a), _ in ext.most_common(5))
        more = len(ext) - 5
        out.append("<li><b>%s</b> %s <small>%s%s</small></li>" % (
            x86map.number(len(names), l), x86reason.text(key, l), links, (" and %d more", " i jeszcze %d")[l] % more if more > 0 else ""))
    return '<ul class="reasons">%s</ul>' % "".join(out)


def sure_parts(language, i, l):
    """What the sure part consists of."""
    n = language.counts[i][3]["cells"]
    own_tests = ("compared in %s itself" % language.title, "porównane w samym %s" % {"Rust": "Ruście", "C": "C", "C++": "C"}[language.title])[l]
    parts_ = [(n["own"], ("instructions that the processor has", "instrukcje, które procesor ma sam")[l]), (n["ok"], own_tests if language.slug != "cpp" else ("compared in C", "porównane w C")[l]),
              (n["okc"], ("compared in C, and Rust makes the same calls", "porównane w C, a Rust robi te same wywołania")[l])]
    return ("The sure ones: %s.", "Pewne to: %s.")[l] % "; ".join("%s %s" % (x86map.number(k, l), what) for k, what in parts_ if k)


def reason_data(language):
    """The reasons as data: one line per function, one letter per processor ("." needs none)."""
    keys = sorted({k for x in language.functions.values() for k in x[3] if k})
    sign = {k: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"[i] for i, k in enumerate(keys)}
    out = ["{", ' "processors": %s,' % json.dumps([r for r, _ in x86map.RUNGS]),
           ' "reasons": {%s},' % ", ".join("%s: %s" % (json.dumps(sign[k]), json.dumps({"key": k, "en": x86reason.text(k, 0), "pl": x86reason.text(k, 1)}, ensure_ascii=False)) for k in keys),
           ' "functions": {']
    out.append(",\n".join('  "%s": "%s"' % (n, "".join(sign[k] if k else "." for k in x[3])) for n, x in sorted(language.functions.items()) if any(x[3])))
    return "\n".join(out) + "\n }\n}\n"


# ---- the whole site ------------------------------------------------------------------------------
class Pages:
    def __init__(self):
        self.files = {}  # path below site/ -> text
        self.weights = {}  # (language or x86, 0 or 1) -> megabytes of the page with everything
        self.languages = ()
        self.map = None

    def add(self, l, path, title, desc, parts_, band=""):
        main = band + '<div class="k-flow">\n%s\n</div>' % "\n".join(x for x in parts_ if x)
        self.files[(F.PREFIX[l] + path + "index.html").lstrip("/")] = F.page(l, path, "%s - KOVAL" % title, desc, main)

    def whole(self, l, path, title, desc, main):
        """A page whose main part has sections of its own."""
        self.files[(F.PREFIX[l] + path + "index.html").lstrip("/")] = F.page(l, path, "%s - KOVAL" % title, desc, main)

    def weigh(self, slug, l, path):
        """Notes how heavy a page is; every link to it says so."""
        self.weights[slug, l] = len(self.files[(F.PREFIX[l] + path + "index.html").lstrip("/")].encode()) / 1e6

    def finish(self):
        for k, v in self.files.items():
            if "@weight:" in v:
                l = int(k.startswith("pl/"))
                self.files[k] = re.sub("@weight:([a-z0-9]+)@", lambda q: ("%.1f MB" % self.weights[q.group(1), l]).replace(".", ".,"[l]), v)

    def problems(self):
        """What the generator itself must never write: scripts, styles the site forbids, links to nowhere."""
        ids = {k: set(re.findall(r' id="([^"]+)"', v)) for k, v in self.files.items()}
        for k, text in self.files.items():
            if not k.endswith(".html"):
                continue
            if re.search(r"<script| style=|\son\w+=", text):
                yield "%s: a script or a style attribute; the site's policy blocks both" % k
            for href in set(re.findall(r'href="([^"]*)"', text)):
                target, _, anchor = href.partition("#")
                target = target.partition("?")[0]
                if target and not re.match(r"[a-z]+:|/", target):  # relative to this page
                    target = os.path.normpath(os.path.join("/", os.path.dirname(k), target)) + "/" * target.endswith("/")
                if not target:
                    ok = anchor in ids[k]
                elif target.startswith(("/compat/", "/pl/compat/")):
                    file = target.lstrip("/") + ("index.html" if target.endswith("/") else "")
                    ok = file in self.files and (not anchor or anchor in ids[file])
                else:
                    ok = not target.startswith("/") or os.path.exists(SITE + target)
                if not ok:
                    yield "%s: the link %s leads nowhere" % (k, href)


# what is written on the box or in lscpu -> the processor of this page that it has at least everything of
NAMES = [
    (("Pentium M, Celeron M, Core Duo, Atom N2xx", "Pentium M, Celeron M, Core Duo, Atom N2xx"), "2003–2009", "Pentium M"),
    (("Athlon 64, Phenom, the first 64-bit Pentium 4", "Athlon 64, Phenom, pierwsze 64-bitowe Pentium 4"), "2003–2011", ("any x86-64", "każdy x86-64")),
    (("Core 2, Core i3, i5, i7 with three digits or with a 2 in front (i5-2400)", "Core 2, Core i3, i5, i7 z trzema cyframi albo z dwójką na początku (i5-2400)"), "2006–2012", "Core 2"),
    (("Pentium and Celeron of the years since, AMD FX", "Pentium i Celeron z późniejszych lat, AMD FX"), ("since 2011", "od 2011"), "Core 2"),
    (("Core i3, i5, i7 with a 3 in front (i5-3450)", "Core i3, i5, i7 z trójką na początku (i5-3450)"), "2012", "Ivy Bridge"),
    (("Core i3, i5, i7 with a 4 in front and newer ones, AMD Ryzen", "Core i3, i5, i7 z czwórką na początku i nowsze, AMD Ryzen"), ("since 2013", "od 2013"), "Haswell"),
]


def overview(pages, languages, dates, m, l, p):
    t = lambda en, pl: (en, pl)[l]
    one = lambda x: x if isinstance(x, str) else x[l]
    title = t("Will it work?", "Czy zadziała?")
    desc = t("How to find out whether KOVAL can build your program for your Linux computer: the processor, the project, and how sure each result is.",
             "Jak sprawdzić, czy KOVAL zbuduje Twój program na Twój komputer z Linuksem: procesor, projekt i to, jak pewny jest każdy wynik.")
    chooser = []
    for x in languages:
        rows = []
        for i, (rung, name) in enumerate(x86map.RUNGS):
            s = x.counts[i][0]
            rows.append('<li><a href="%s/compat/%s/%s/"><b>%s</b> <small>%s</small>%s<span class="nums"><b>%d%%</b> %s, <b>%s</b> %s</span></a></li>' % (
                p, x.slug, CPUS[rung][0], name[l], CPUS[rung][1][l], bar(s, l, 14), s.works_pct, t("builds", "się buduje"), percent(s, 0), t("sure", "pewne")))
        chooser.append('<section><h3 id="%s"><a href="%s/compat/%s/">%s</a></h3><ul class="pick">%s</ul></section>' % (x.slug, p, x.slug, x.title, "".join(rows)))
    example = next(x for x in languages if x.slug == "rust")
    at = [r for r, _ in x86map.RUNGS].index("core2")
    f, ins, whole, extra = example.counts[at]
    n = lambda x: x86map.number(x, l)
    ways = "".join('<li><h4>%s</h4><p class="big">%d%% <small>%s</small></p>%s<p>%s</p></li>' % (q, s.works_pct, of(s, l), bar(s, l), text)
                   for (q, _, text), s in zip(measures(l, "Rust"), (f, ins, whole)))
    levels = "".join("<li>%s<b>%s.</b> %s</li>" % (swatch(c), name[l], text[l]) for c, name, text in LEVELS)
    lang_rows = "\n".join('<tr><th>%s</th><td data-l="Rust">%s</td><td data-l="C, C++">%s</td></tr>' % (r[0][l], cell(r[1], l), cell(r[2], l).replace("%d", str(len(m.asm)))) for r in LANG)
    todo = lambda rows: '<ul class="projects-list">%s</ul>' % "".join(
        "<li><b>%s</b> <small>%s</small><br>%s</li>" % (name, lang, (en, pl)[l]) for name, lang, en, pl in rows)
    works, asked, no = (projects.many(x) for x in (projects.AS_IS, projects.WITH_OPTIONS, projects.NOT_YET))
    names = "\n".join('<tr><th scope="row">%s</th><td data-l="%s">%s</td><td data-l="%s"><b>%s</b></td></tr>' % (
        one(what), t("Year", "Rok"), one(year), t("Look at", "Patrz na"), one(which)) for what, year, which in NAMES)
    pages.add(l, "/compat/", title, desc, [
        HATCH, "<h1>%s</h1>" % F.cut(title), '<p class="lead">%s</p>' % t(
            "Mostly it does. It depends on two things: your computer, and the program.", "Zwykle tak. Zależy to od dwóch rzeczy: od komputera i od programu."),
        x86map.four_tables(m.ways[:-1], m, "", l, p),
        '<p class="k-jump">' + " ".join('<a href="#%s">%s</a>' % x for x in (
            ("computer", t("My computer", "Mój komputer")), ("project", t("My program", "Mój program")), ("sure", t("The numbers", "Liczby")))) + ' <a href="%s/compat/how/">%s</a> <a href="%s/compat/instructions/a-z/">%s</a></p>' % (
            p, t("How we measure", "Jak to mierzymy"), p, t("Find an instruction from A to Z", "Znajdź instrukcję od A do Z")),
        '<h2 id="computer">%s</h2>' % t("1. Your computer", "1. Twój komputer"),
        "<p>%s</p>" % t("A PC with Linux, {{?bits:32-bit or 64-bit}}. Programs in Rust also for ARM. The {{?replacement:replacements}} for missing {{?instruction:instructions}} were tried on a real Celeron M without SSE3; the installer has not been tried on a machine that old yet.",
                        "PC z Linuksem, {{?bits:32- albo 64-bitowy}}. Programy w Ruście także na ARM. {{?replacement:Zamienniki}} brakujących {{?instruction:instrukcji}} sprawdzono na prawdziwym Celeronie M bez SSE3; instalatora na tak starej maszynie jeszcze nie."),
        "<p>%s</p>" % t("Which processor do you have? Type this in a terminal and look at the line “Model name”:", "Jaki masz procesor? Wpisz to w terminalu i spójrz na wiersz „Nazwa modelu”:"),
        '<pre tabindex="0" role="region" aria-label="%s">$ lscpu\n%s</pre>' % (t("Example", "Przykład"), t("Model name:   Intel(R) Core(TM) i5-3450 CPU @ 3.10GHz", "Nazwa modelu:   Intel(R) Core(TM) i5-3450 CPU @ 3.10GHz")),
        '<table class="compat stack k-names">\n<tr><th>%s</th><th>%s</th><th>%s</th></tr>\n%s\n</table>' % (
            t("The name says", "W nazwie jest"), t("Year", "Rok"), t("Look at", "Patrz na"), names),
        "<p>%s</p>" % t("We counted for five kinds of processor. Yours usually has at least everything that the one in the last column has; a few large desktop models are older inside than their number. The line “Flags” of <code>lscpu</code> decides. Without <code>lm</code> it is a 32-bit processor: look at Pentium M, whatever else stands there. With <code>lm</code>, take the first that fits: <code>avx2</code> is Haswell, <code>f16c</code> together with <code>rdrand</code> is Ivy Bridge, <code>ssse3</code> is Core 2. Otherwise “any x86-64”, which holds for every 64-bit PC.",
                        "Policzyliśmy to dla pięciu rodzajów procesora. Twój ma zwykle co najmniej wszystko, co ten z ostatniej kolumny; kilka dużych modeli do komputerów stacjonarnych jest w środku starszych, niż mówi numer. Rozstrzyga wiersz „Flagi” w <code>lscpu</code>. Nie ma w nim <code>lm</code>? To procesor 32-bitowy: patrz na Pentium M, cokolwiek jeszcze tam stoi. Jest <code>lm</code>? Weź pierwsze, co pasuje: <code>avx2</code> to Haswell, <code>f16c</code> razem z <code>rdrand</code> to Ivy Bridge, <code>ssse3</code> to Core 2. W innym razie „każdy x86-64”, bo pasuje do każdego 64-bitowego PC."),
        '<h3 id="choose">%s</h3>' % t("What works there, by language", "Co na nim działa, według języka programu"),
        "<p>%s</p>" % t("Newer programs like to call special {{?function:functions}} that newer processors brought. Each bar shows how many of them work on an older one, and how many of those are {{?sure:sure}}.", "Nowsze programy lubią wołać specjalne {{?function:funkcje}}, które przyszły z nowszymi procesorami. Każdy pasek pokazuje, ile z nich działa na starszym i ile z tych jest {{?sure:pewnych}}."),
        '<p class="key">%s</p>' % " ".join("<span>%s%s</span>" % (swatch(c), name[l].split(",")[0]) for c, name, _ in LEVELS),
        '<div class="chooser">%s</div>' % "".join(chooser), dates,
        '<h2 id="project">%s</h2>' % t("2. Your program", "2. Twój program"),
        '<h3 id="languages">%s</h3>' % t("What each language gets", "Co ma każdy język"),
        '<table class="compat stack">\n<tr><th></th><th>Rust</th><th>C, C++</th></tr>\n%s\n</table>' % lang_rows,
        '<h3 id="projects">%s</h3>' % t("20 popular projects", "20 popularnych projektów"),
        "<p>%s</p>" % t(
            "They measure how far KOVAL gets; none of them has rules of its own. Whether one builds follows from general causes, named below. Built on %s without changes to their source, each with a short check of the result, for one processor (Ivy Bridge), partly with an earlier version of the server from the same day." % projects.DATE[0],
            "To miara tego, jak daleko sięga KOVAL; żaden nie ma własnych reguł. O tym, czy się zbuduje, decydują ogólne przyczyny, podane niżej. Budowane %s bez zmian w źródłach, każdy z krótkim sprawdzeniem wyniku, na jeden procesor (Ivy Bridge), częściowo na wcześniejszej wersji serwera z tego samego dnia." % projects.DATE[1]),
        "<h4>%s</h4>" % t("Build as they are: %d" % works, "Budują się bez niczego: %d" % works), todo(projects.AS_IS),
        "<h4>%s</h4>" % t("Build with options: %d" % asked, "Budują się z opcjami: %d" % asked),
        "<p>%s</p>" % t("We found these options by hand, with trials. In the development branch KOVAL works out options from a project's own files and prints them with the failed build; for each of them, a build with exactly what it printed passed its check.",
                        "Te opcje znaleźliśmy ręcznie, próbami. W gałęzi roboczej KOVAL wyczytuje opcje z plików samego projektu i podaje je przy nieudanym buildzie; dla każdego z nich build dokładnie z tym, co podał, przeszedł sprawdzenie."), todo(projects.WITH_OPTIONS),
        "<h4>%s</h4>" % t("Do not build yet: %d" % no, "Jeszcze się nie budują: %d" % no), todo(projects.NOT_YET),
        "<h4>%s</h4>" % t("Tried before, in a smaller test", "Wypróbowane wcześniej, w mniejszym teście"), todo(projects.EARLIER),
        '<h2 id="sure">%s</h2>' % t("3. How sure is it?", "3. Jak bardzo to pewne?"),
        "<p>%s</p>" % t("“{{?build:Builds}}” and “gives the right result” are two different things, so every bar has four parts:", "„{{?build:Buduje się}}” i „daje dobry wynik” to dwie różne rzeczy, dlatego każdy pasek ma cztery części:"),
        '<ul class="levels">%s</ul>' % levels,
        '<p><a href="%s/compat/how/">%s</a></p>' % (p, t("How do you know? How we measure, step by step", "Skąd to wiadomo? Jak mierzymy, krok po kroku")),
        '<h3 id="ways">%s</h3>' % t("One question, three numbers", "Jedno pytanie, trzy liczby"),
        "<p>%s</p>" % t("How much of x86 works? It depends on what you count. Here for Rust on Core 2:", "Ile z x86 działa? Zależy, co liczyć. Tutaj Rust na Core 2:"),
        '<ol class="ways">%s</ol>' % ways,
        *("<p>%s</p>" % x for x in instructions.why_so_many(m, l)),
        '<p><a href="%s/compat/instructions/">%s</a></p>' % (p, t("The map of all x86 instructions", "Mapa wszystkich instrukcji x86")),
        "<p>%s</p>" % t(
            "<b>Why %d%% and then %d%%?</b> The first two numbers count only what Rust has functions for. The last one is divided by all %s instructions in Intel's catalogue. %s of them do not work in Rust on Core 2: for %s we know of no Rust function, and %s can be called, but are refused or have no replacement yet. The last group is our real list of gaps."
            % (f.works_pct, whole.works_pct, n(whole.total), n(whole.n[3]), n(extra["no_function"]), n(whole.n[3] - extra["no_function"])),
            "<b>Dlaczego raz %d%%, a raz %d%%?</b> Dwie pierwsze liczby obejmują tylko to, do czego Rust ma funkcje. Ostatnią dzielimy przez wszystkie instrukcje w katalogu Intela, a jest ich %s. W Ruście na Core 2 nie działa z nich %s: do %s nie znamy funkcji w Ruście, a %s można wywołać, ale je odrzucamy albo nie mają jeszcze zamiennika. Ta ostatnia grupa to nasza prawdziwa lista braków."
            % (f.works_pct, whole.works_pct, n(whole.total), n(whole.n[3]), n(extra["no_function"]), n(whole.n[3] - extra["no_function"]))),
        '<p class="dim">%s</p>' % t(
            "The catalogue is the data of Intel XED, version %s, which also knows the sets of AMD. An instruction is counted once by its name, whatever its operand size." % m.counter.source["tag"].lstrip("v"),
            "Katalog to dane programu Intel XED w wersji %s, który zna też zestawy AMD. Instrukcję liczymy raz, po nazwie, bez względu na rozmiar argumentów." % m.counter.source["tag"].lstrip("v")),
        "<p>%s</p>" % t(
            'What comes next is on the <a href="/roadmap/">roadmap</a>. Every operation inside the compiler is in the <a href="%s/blob/dev/plugins/swarog/docs/support-matrix.md">full support matrix</a>.' % REPO,
            'Co będzie dalej, pokazuje <a href="/pl/roadmap/">roadmapa</a>. Każda operacja wewnątrz kompilatora jest w <a href="%s/blob/dev/plugins/swarog/docs/support-matrix.md">pełnej tabeli wsparcia</a>, po angielsku.' % REPO)])


def evidence(language, l):
    """How a result counts as compared, in the words of each language."""
    if language.slug == "rust":
        return ("<b>What the evidence for Rust is.</b> The best is a test in Rust itself: the function is built with the replacement, as the server builds it, and compared bit for bit with the real instruction, on the processor itself or in Intel's emulator, with samples and edge cases, not every possible value. Where that has not run yet, a result of C counts only if the Rust function becomes exactly the same calls, and the lists say “as in C”. Everything else says “builds”, with the reason beside it.",
                "<b>Skąd wiadomo o Ruście.</b> Najlepszy jest test w samym Ruście: funkcję budujemy z zamiennikiem, tak jak robi to serwer, i porównujemy bit po bicie z prawdziwą instrukcją, na samym procesorze albo w emulatorze Intela, na próbkach i przypadkach brzegowych, a nie na wszystkich możliwych wartościach. Gdzie jeszcze nie poszedł, wynik z C liczy się tylko wtedy, gdy funkcja w Ruście zamienia się w dokładnie te same wywołania, a lista mówi „jak w C”. Wszystko inne ma „buduje się” i obok powód.")[l]
    if language.slug == "cpp":
        return ("<b>What the evidence for C++ is.</b> C++ uses the same functions as C. We compiled every call as C and as C++ and compared what the compiler makes of it; where it is the same, the result of C holds.",
                "<b>Skąd wiadomo o C++.</b> C++ używa tych samych funkcji co C. Każde wywołanie skompilowaliśmy jako C i jako C++ i porównaliśmy, co robi z niego kompilator; gdzie to samo, tam obowiązuje wynik C.")[l]
    return ("<b>What the evidence for C is.</b> For each function a small program was built with the replacement and compared, bit for bit, with the real instruction: on the processor itself or in Intel's emulator. The inputs are samples and edge cases, not every possible value. The tests ran with LLVM 18; the server compiles C with LLVM 19.",
            "<b>Skąd wiadomo o C.</b> Dla każdej funkcji mały program zbudowany z zamiennikiem porównano bit po bicie z prawdziwą instrukcją: na samym procesorze albo w emulatorze Intela. Dane to próbki i przypadki brzegowe, a nie wszystkie możliwe wartości. Testy szły w LLVM 18, a serwer kompiluje C w LLVM 19.")[l]


def left_out(language, i, l):
    e, out = language.counts[i][3], []
    if e["cells"]["unk"]:
        out.append(("%s could not be measured here and are left out of every number." % x86map.count(e["cells"]["unk"], l),
                    "%s: tylu nie dało się tu zmierzyć i nie ma ich w żadnej liczbie." % x86map.count(e["cells"]["unk"], l))[l])
    if e["unmapped"]:
        out.append(("For %s we do not know the instruction, so they count only as functions." % x86map.count(e["unmapped"], l),
                    "%s: dla tylu nie znamy instrukcji, więc liczą się tylko jako funkcje." % x86map.count(e["unmapped"], l))[l])
    if language.slug == "rust":
        out.append(("Which instruction a Rust function becomes is taken from the C function of the same name.",
                    "To, w jaką instrukcję zamienia się funkcja w Ruście, bierzemy z funkcji C o tej samej nazwie.")[l])
    if x86map.RUNGS[i][0] == "pentium-m-m32":
        out.append(("Intel's catalogue has no Pentium M; the Pentium 4 stands for it.", "W katalogu Intela nie ma Pentium M; zastępuje go Pentium 4.")[l])
    return " ".join(out)


def language_page(pages, x, languages, dates, l, p):
    t = lambda en, pl: (en, pl)[l]
    title = t("x86 in %s" % x.title, "x86 w języku %s" % x.title)
    desc = t("What a %s program can use on five processors when KOVAL builds it with SWARog, and how sure each result is." % x.title,
             "Czego program w %s może użyć na pięciu procesorach, gdy KOVAL buduje go ze SWARogiem, i jak pewny jest każdy wynik." % IN_POLISH[x.title])
    lead = t("Which x86 {{?function:functions}} a %s program can use on five processors when KOVAL builds it with SWARog, and how {{?sure:sure}} each result is." % x.title,
             "Których {{?function:funkcji}} x86 program w %s może użyć na pięciu procesorach, gdy KOVAL buduje go ze SWARogiem, i jak {{?sure:pewny}} jest każdy wynik." % IN_POLISH[x.title])
    names = [m[1] for m in measures(l, x.title)]
    cards = []
    for i, (rung, name) in enumerate(x86map.RUNGS):
        body = "".join('<h4>%s</h4><p class="big">%d%% <small>%s</small></p>%s%s' % (m, s.works_pct, of(s, l), bar(s, l, 16), parts(s, l, True))
                       for m, s in zip(names, x.counts[i][:3]))
        cards.append('<section class="cpu"><h3><a href="%s/compat/%s/%s/">%s</a> <small>%s</small></h3>%s</section>' % (
            p, x.slug, CPUS[rung][0], name[l], CPUS[rung][1][l], body))
    pages.add(l, "/compat/%s/" % x.slug, title, desc, [
        HATCH, crumbs(p, l, [], languages, x, shared=True), headline(t("x86 in %s" % x.title, "x86 w %s" % IN_POLISH[x.title]), ""),
        '<p class="lead">%s</p>' % lead, x86map.four_tables(pages.map.ways[:-1], pages.map, x.slug, l, p), dates,
        "<h2>%s</h2>" % t("All processors compared", "Porównanie wszystkich procesorów"),
        '<div class="cpus wide">%s</div>' % "".join(cards),
        "<p>%s</p>" % evidence(x, l), '<p><a href="%s/compat/how/">%s</a></p>' % (p, t("How we measure, step by step", "Jak to mierzymy, krok po kroku")), "<p>%s</p>" % x.lang["note"](DATA, l),
        random_note(x, l),
        '<h2 id="missing">%s</h2>' % t("What is missing", "Czego brakuje"),
        "<p>%s</p>" % t("How many functions a program cannot use there, or only on request. A processor in the table above leads to the reasons.", "Ilu funkcji program nie może tam użyć albo tylko na życzenie. Nazwa procesora w tabeli wyżej prowadzi do powodów."),
        missing_table(x, l),
        '<h2 id="lists">%s</h2>' % t("By extension, with every function", "Według rozszerzeń, z każdą funkcją"),
        "<p>%s</p>" % t("The order is that of Intel's Intrinsics Guide. A name opens the list of its functions. The large number says how many a program can use there, the small one how many are sure. SVML is not listed: it is a library of Intel's, not functions of the compiler. The descriptions in the lists are short and our own; the link Intel leads to the full one.",
                        "Kolejność jak w Intel Intrinsics Guide. Nazwa otwiera listę funkcji. Duża liczba mówi, ilu z nich program może użyć, mała, ile jest pewnych. SVML tu nie ma: to biblioteka Intela, a nie funkcje kompilatora. Opisy na listach są krótkie i własne; odnośnik Intel prowadzi do pełnego."),
        '<div>%s</div>' % extension_rows(x, l, p, range(len(x86map.RUNGS)), "h3")])


def crumbs(p, l, more, languages, x, tail="", shared=False):
    links = ['<a href="%s/compat/">%s</a>' % (p, ("Will it work?", "Czy zadziała?")[l])] + more
    others = [] if shared else ['<a href="%s/compat/%s/%s">%s</a>' % (p, y.slug, tail, y.title) for y in languages if y is not x]
    return '<p class="crumbs">%s%s</p>' % (" › ".join(links), (" · %s: " % ("the same in", "to samo w")[l]) + " · ".join(others) if others else "")


def cpu_page(pages, x, i, languages, data, l, p):
    t = lambda en, pl: (en, pl)[l]
    rung, name = x86map.RUNGS[i]
    built = day(data["states-rust-llvm23.json" if x.slug == "rust" else "states-llvm19.json"]["measured"], l)
    tested = [data[k]["measured"] for k in ("%s, %s" % (f, rung) for f in (reversed(TESTED) if x.slug == "rust" else TESTED[:1])) if k in data]
    dates = '<p class="dim">%s</p>' % (t("What builds: measured on %s. ", "Co się buduje: zmierzone %s. ") % built + (
        t("Results compared on this processor: %s.", "Wyniki porównane na tym procesorze: %s.") % " – ".join(day(d, l) for d in sorted(set(tested))) if tested else
        t("No results have been compared on this processor yet; what is sure here are its own instructions.", "Na tym procesorze nie porównano jeszcze żadnych wyników; pewne są tu tylko jego własne instrukcje."))
        + release(l))
    title = t("%s on %s" % (x.title, name[0]), "%s na %s" % (x.title, name[1]))
    desc = t("What a %s program can use on %s when KOVAL builds it with SWARog." % (x.title, name[0]),
             "Czego program w %s może użyć na procesorze %s, gdy KOVAL buduje go ze SWARogiem." % (IN_POLISH[x.title], name[1]))
    blocks = "".join('<section class="measure"><h2>%s</h2><p class="big">%d%% <small>%s</small></p>%s%s<p>%s</p></section>' % (
        q, s.works_pct, of(s, l), bar(s, l, 30), parts(s, l), text) for (q, _, text), s in zip(measures(l, x.title), x.counts[i][:3]))
    others = " · ".join('<a href="%s/compat/%s/%s/">%s</a>' % (p, x.slug, CPUS[r][0], n[l]) for r, n in x86map.RUNGS if r != rung)
    pages.add(l, "/compat/%s/%s/" % (x.slug, CPUS[rung][0]), title, desc, [
        HATCH, crumbs(p, l, ['<a href="%s/compat/%s/">%s</a>' % (p, x.slug, x.title)], languages, x, CPUS[rung][0] + "/"),
        headline(x.title, t("on %s" % name[0], "na %s" % name[1])), '<p class="lead">%s</p>' % desc,
        "<p>%s: %s</p>" % (t("Another processor", "Inny procesor"), others), dates, blocks,
        "<p>%s</p>" % evidence(x, l),
        '<p class="dim">%s</p>' % left_out(x, i, l),
        '<p><a href="%s/compat/how/#levels">%s</a></p>' % (p, t("What the four parts mean, and how we measure", "Co znaczą cztery części i jak to mierzymy")),
        "<h2>%s</h2>" % t("Why not everything is sure", "Dlaczego nie wszystko jest pewne"), "<p>%s</p>" % sure_parts(x, i, l),
        *(y for level, head in (("almost", t("Almost: %s", "Prawie: %s")), ("builds", t("Builds, not surely compared: %s", "Buduje się, bez pewnego porównania: %s")),
                                ("missing", t("Does not work: %s", "Nie działa: %s"))) if x.counts[i][0].n[x86count.LEVELS.index(level)]
          for y in ("<h3>%s</h3>" % head % x86map.number(x.counts[i][0].n[x86count.LEVELS.index(level)], l), by_reason(x, i, level, l, p))),
        "<h2>%s</h2>" % t("By extension, with every function", "Według rozszerzeń, z każdą funkcją"),
        extension_rows(x, l, p, [i], "h3")])


def function_rows(x, names, l, level=2):
    """The rows of a list, with a heading for every category and the reasons as letters above."""
    order = list(x86desc.CATEGORIES)
    cpus = [r[1][l] for r in x86map.RUNGS]
    seen = collections.Counter(k for n in names for k in x.functions[n][3] if k)
    sign = {k: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"[i] for i, (k, _) in enumerate(sorted(seen.items(), key=lambda q: (-q[1], q[0])))}
    why = "".join("<li><b>%s</b> %s</li>" % (a, x86reason.text(k, l)) for k, a in sign.items())
    out, last = ['<div class="x86map"><div class="list"><p class="cpus"><span></span>%s</p>' % "".join("<span>%s</span>" % c for c in cpus)], None
    for c, n in sorted((order.index(x86desc.category(n)), n) for n in names):
        if c != last:
            out.append("<h%d>%s</h%d>" % (level, x86desc.CATEGORIES[order[c]][l], level))
            last = c
        feats, cells, entry, _ = x.functions[n]
        out.append(x86map.function_row(DATA, x.lang, n, feats, entry, cells, l, (), [sign.get(k, "") for k in x.functions[n][3]], ids=level == 2))
    return "\n".join(["<h%d>%s</h%d>" % (level, ("Why not sure", "Dlaczego nie „pewne”")[l], level), '<ul class="reasons">%s</ul>' % why] * bool(why) + out) + "</div></div>"


def legend(l):
    return '<details class="legend"><summary>%s</summary><ul>%s</ul></details>' % (
        ("What the marks mean", "Co znaczą oznaczenia")[l], "".join("<li>%s</li>" % s[l] for s in x86map.LEGEND))


def random_note(x, l):
    refused = ("Refused in %s." % x.lang["refused_in"][0], "Odrzucane %s." % x.lang["refused_in"][1])[l]
    return "<p>%s</p>" % (("Random numbers and the processor number (RDRAND, RDSEED, RDTSCP, RDPID) are shown for an ordinary Linux program, where SWARog asks the operating system. ",
                           "Liczby losowe i numer procesora (RDRAND, RDSEED, RDTSCP, RDPID) pokazujemy dla zwykłego programu pod Linuksem, w którym SWARog pyta o nie system operacyjny. ")[l] + refused)


def half_note(l):
    return "<p>%s</p>" % ("In the development branch SWARog replaces the calculations with 16-bit floats (FP16), also in 32-bit programs, with results rounded to 16 bits as the processor rounds them. An installation gets this together with build images made from that branch.",
                          "W gałęzi roboczej SWARog zamienia rachunki na liczbach 16-bitowych (FP16), także w programach 32-bitowych, a wyniki zaokrągla do 16 bitów tak jak procesor. Instalacja dostaje to razem z obrazami do budowania zrobionymi z tej gałęzi.")[l]


def tile_note(x, l):
    nightly = x.slug == "rust"
    return "<p>%s</p>" % (("In the development branch SWARog computes AMX in software: the tables that the processor would hold live in the memory of the program. This is for ordinary 64-bit Linux programs; a 32-bit program cannot ask for AMX at all. The results are those of the real instruction, apart from the rare cases that the letters below explain. The speed is not: one table product takes thousands of steps in place of a few dozen. A program that first asks Linux whether AMX is there still hears no, and takes its other way. An installation gets this together with build images made from that branch.",
                           "W gałęzi roboczej SWARog liczy AMX programowo: tabele, które trzymałby procesor, leżą w pamięci programu. Dotyczy to zwykłych 64-bitowych programów na Linuksa; program 32-bitowy w ogóle nie może poprosić o AMX. Wyniki są takie jak z prawdziwej instrukcji, poza rzadkimi przypadkami, które wyjaśniają litery niżej. Szybkość nie: jedno mnożenie tabel to tysiące kroków zamiast kilkudziesięciu. Program, który najpierw pyta Linuksa, czy jest AMX, nadal słyszy, że nie, i idzie swoją drugą drogą. Instalacja dostaje to razem z obrazami do budowania zrobionymi z tej gałęzi.")[l]
                          + ((" Rust offers these functions only in its nightly version, and KOVAL builds with the stable one.", " Rust daje te funkcje tylko w wersji nightly, a KOVAL buduje stabilną.")[l] if nightly else ""))


def headline(words, rest):
    """The name in cut letters and the rest of the title in plain ones."""
    return '<h1 class="k-head">%s%s</h1>' % (F.cut(words), ' <span class="k-rest">%s</span>' % rest if rest else "")


def list_pages(pages, x, dates, l, p):
    """The functions of every extension; a very long list is split by category."""
    t = lambda en, pl: (en, pl)[l]
    cpus = [r[1][l] for r in x86map.RUNGS]
    spoken = t("in %s" % x.title, "w %s" % IN_POLISH[x.title])

    def head(names, first, rest, desc, more):
        shares = "".join('<li><b>%s</b>%s<span class="nums"><b>%d%%</b> %s, <b>%s</b> %s</span></li>' % (
            cpus[i], bar(s, l, 12), s.works_pct, t("builds", "się buduje"), percent(s, 0), t("sure", "pewne"))
            if s.total else "<li><b>%s</b><span class=\"nums\">–</span></li>" % cpus[i]
            for i, s in ((i, x.share(names, i)) for i in range(len(cpus))))
        return [HATCH, crumbs(p, l, ['<a href="%s/compat/%s/">%s</a>' % (p, x.slug, x.title)] + more, [], x, shared=True),
                headline(first, rest), '<p class="lead">%s</p>' % desc, dates, '<ul class="pick pick-small">%s</ul>' % shares]

    for _, name, address, names in x.extensions():
        path = "/compat/%s/%s/" % (x.slug, address)
        full = name[l][0].upper() + name[l][1:]
        title = "%s %s" % (full, spoken)
        desc = t("%s and what happens to each on five processors when KOVAL builds with SWARog." % x86map.count(len(names), 0).capitalize(),
                 "%s i to, co się z każdą dzieje na pięciu procesorach, gdy KOVAL buduje ze SWARogiem." % x86map.count(len(names), 1))
        about = [random_note(x, l) if any("rdrand" in n or "rdtscp" in n or "rdpid" in n for n in names) else ""] + [half_note(l)] * (name[0] == "AVX-512 FP16") + [tile_note(x, l)] * (name[0] == "AMX")
        some = pieces(names)
        if len(some) == 1:
            pages.add(l, path, title, desc, head(names, full, spoken, desc, []) + about + [legend(l), function_rows(x, names, l)])
            continue
        links = []
        for sub, c, (part, parts_), piece in some:
            of_kind = [q for q in some if q[1] == c]
            whole = [n for q in of_kind for n in q[3]]
            label = x86desc.CATEGORIES[c][l]
            if part == 1:
                links.append('<li><a href="%s%s%s">%s</a> <small>%s</small></li>' % (p, path, sub, label, x86map.count(len(whole), l)))
            rest = "%s: %s" % (spoken, label[0].lower() + label[1:]) + (t(", part %d of %d", ", część %d z %d") % (part, parts_) if parts_ > 1 else "")
            sub_desc = desc.replace(x86map.count(len(names), l), x86map.count(len(whole), l))
            others = "<h2>%s</h2><ol>%s</ol>" % (t("The parts of this list, by name", "Części tej listy, według nazw"), "".join(
                "<li>%s</li>" % (("<b>%s</b>" if q[0] == sub else '<a href="%s%s%s">%%s</a>' % (p, path, q[0])) % ("<code>%s</code> – <code>%s</code>" % (q[3][0], q[3][-1])))
                for q in of_kind)) if parts_ > 1 else ""
            pages.add(l, path + sub, "%s %s" % (full, rest), sub_desc,
                      head(whole, full, rest, sub_desc, ['<a href="%s%s">%s</a>' % (p, path, full)]) + about + [others, legend(l), function_rows(x, piece, l)])
        pages.add(l, path, title, desc, head(names, full, spoken, desc, []) + about + [
            "<h2>%s</h2><ul>%s</ul>" % (t("The functions by kind", "Funkcje według rodzaju"), "".join(links))])


def missing_table(x, l):
    """What is missing, by family and processor. These ids and those of extension_rows are the ids of the notes that the
    pages of December 2026 had: old links keep working."""
    t = lambda en, pl: (en, pl)[l]
    by, rows = collections.defaultdict(list), []
    for (g, _), names in x.tree.items():
        by[g] += names

    def cells(names, ident):
        shares = [x.share(names, i) for i in range(len(x86map.RUNGS))]
        return "".join('<td id="%s-%d" data-l="%s">%s</td>' % (ident, i, r[1][l], "<b>%s</b> <small>%s %s</small>" % (
            x86map.number(s.n[3], l), t("of", "z"), x86map.number(s.total, l)) if s.total else "–") for i, (r, s) in enumerate(zip(x86map.RUNGS, shares)))
    for g in sorted(by):
        rows.append('<tr><th scope="row">%s</th>%s</tr>' % (x86map.GROUPS[g][0][l], cells(by[g], "w-%d" % g)))
    rows.append('<tr><th scope="row">%s</th>%s</tr>' % (t("Together", "Razem"), cells(list(x.functions), "w-all")))
    return '<table class="compat stack">\n<tr><th>%s</th>%s</tr>\n%s\n</table>' % (
        t("Family", "Rodzina"), "".join('<th scope="col">%s</th>' % r[1][l] for r in x86map.RUNGS), "\n".join(rows))


def full_page(pages, x, dates, l, p):
    """Every function of a language on one page: families and extensions, collapsed."""
    t = lambda en, pl: (en, pl)[l]
    title = t("All of %s on one page" % x.title, "Cały język %s na jednej stronie" % x.title)
    out, last, order = [], None, list(x.extensions())
    nums = lambda ns: "".join('<b><span class="sr">%s: </span>%s</b>' % (r[1][l], "%d%%" % s.works_pct if s.total else "–") for r, s in ((r, x.share(ns, i)) for i, r in enumerate(x86map.RUNGS)))
    head = lambda name, names: '<summary><span class="k-name"><b>%s</b> <small>%s</small></span><span class="k-line"><i></i>%s</span></summary>' % (name, x86map.count(len(names), l), nums(names))
    for family, name, address, names in order:
        if family != last:
            out.append(("</details>\n" if last else "") + '<details class="k-group">' + head(family[l], [n for f, _, _, ns in order if f == family for n in ns]))
            last = family
        out.append('<details class="k-group k-inner" id="%s">%s\n%s</details>' % (address, head(name[l], names), function_rows(x, names, l, 3)))
    path = "/compat/%s/all/" % x.slug
    pages.add(l, path, title, t("Every x86 function of %s with its state on five processors, on one page." % x.title, "Każda funkcja x86 w %s ze stanem na pięciu procesorach, na jednej stronie." % IN_POLISH[x.title]), [
        crumbs(p, l, ['<a href="%s/compat/%s/">%s</a>' % (p, x.slug, x.title)], pages.languages, x, shared=True), headline(title, ""),
        x86map.four_tables(pages.map.ways[:-1], pages.map, x.slug, l, p, True), x86map.heavy(x.slug, "/compat/%s/#lists" % x.slug, l, p),
        dates, "<p>%s</p>" % t("Open a family, then an extension. A percentage says how many of the functions a program can use on that processor.", "Otwórz rodzinę, potem rozszerzenie. Procent mówi, ilu funkcji program może użyć na tym procesorze."),
        random_note(x, l), legend(l), '<div class="k-map"><p class="k-cols" aria-hidden="true"><span></span>%s</p>%s</details></div>' % ("".join("<span>%s</span>" % r[1][l] for r in x86map.RUNGS), "\n".join(out))])
    pages.weigh(x.slug, l, path)


# ---- the record of the data --------------------------------------------------------------------
def digests():
    out = {}
    for name in SOURCES:
        if name in TESTED:  # every processor was tested on a day of its own
            for rung, rows in (x86map.read(DATA, name) or {"rungs": {}})["rungs"].items():
                out["%s, %s" % (name, rung)] = hashlib.sha256(json.dumps(rows, sort_keys=True).encode()).hexdigest()
            continue
        path = instructions.ASM if name == "asm.automagicon" else os.path.join(DATA, name)
        with open(path if os.path.exists(path) else os.path.join(x86map.REPO_DATA, name), "rb") as f:
            out[name] = hashlib.sha256(f.read()).hexdigest()
    return out


def record(date):
    """The dates of the data files; a changed file needs a new date."""
    old = {}
    if os.path.exists(RECORD):
        with open(RECORD, encoding="utf-8") as f:
            old = json.load(f)
    now, changed = {}, []
    for name, digest in digests().items():
        if old.get(name, {}).get("sha256") == digest:
            now[name] = old[name]
        else:
            changed.append(name)
            now[name] = {"measured": date, "sha256": digest}
    if changed and not date:
        sys.exit("changed since the pages were written: %s\nwrite them again with --date and the day it was measured" % ", ".join(changed))
    return now, json.dumps(now, indent=1, sort_keys=True) + "\n"


def build(data):
    pages, counter = Pages(), x86count.Counter(DATA)
    try:
        languages = [Language(x, x["load"](DATA), counter) for x in x86map.LANGUAGES]
    except x86reason.Unknown as e:
        sys.exit("no words in x86reason.py for: %s" % e)
    for x in languages:
        for n, (_, cells, _, keys) in x.functions.items():
            for i, (cell, key) in enumerate(zip(cells, keys)):
                if (key is None) != (cell in x86reason.LONE):
                    sys.exit("%s in %s on %s is %r and has %s reason" % (n, x.title, x86map.RUNGS[i][0], cell, "no" if key is None else "a"))
        pages.files["compat/reasons-%s.json" % x.slug] = reason_data(x)
    if not all(x.functions for x in languages):
        sys.exit("a language has no data")
    pages.languages = languages
    pages.map = m = instructions.Map(counter, languages)
    method.add_files(pages, m)
    for l, p in enumerate(("", "/pl")):
        when = lambda *names: " – ".join(day(d, l) for d in sorted({f(data[n]["measured"] for n in names) for f in (min, max)}))
        dates = '<p class="dim">%s%s</p>' % ((
            "What builds: measured on %s. Results compared: %s.", "Co się buduje: zmierzone %s. Porównanie wyników: %s.")[l] % (
                when("states-llvm19.json", "states-rust-llvm23.json"), when(*(n for n in data if n.startswith(TESTED)))), release(l))
        overview(pages, languages, dates, m, l, p)
        instructions.add(pages, m, dates, l, p)
        method.add(pages, m, data, DATA, l, p, sys.modules[__name__])
        for x in languages:
            full_page(pages, x, dates, l, p)
            language_page(pages, x, languages, dates, l, p)
            for i in range(len(x86map.RUNGS)):
                cpu_page(pages, x, i, languages, data, l, p)
            list_pages(pages, x, dates, l, p)
    pages.finish()
    return pages, languages, m


def committed():
    for p in ("compat", "pl/compat"):
        for d, _, files in os.walk(os.path.join(SITE, p)):
            for f in files:
                yield os.path.relpath(os.path.join(d, f), SITE)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="store_true", help="write nothing; fail when a page or the record is not current")
    ap.add_argument("--date", type=lambda s: datetime.date.fromisoformat(s).isoformat(), help="YYYY-MM-DD: when the changed data were measured")
    ap.add_argument("--table", action="store_true", help="print the counts")
    a = ap.parse_args()
    data, text = record(None if a.check else a.date)
    pages, languages, m = build(data)
    bad = list(pages.problems()) + coverage.problems(pages.files, DATA)
    there = set(committed())
    if a.check:
        for name, content in pages.files.items():
            path = os.path.join(SITE, name)
            if name not in there:
                bad.append("%s is missing" % name)
            else:
                with open(path, encoding="utf-8") as f:
                    if f.read() != content:
                        bad.append("%s is older than its data or its generator" % name)
        bad += ["%s is not written by the generator" % n for n in sorted(there - set(pages.files))]
    if bad:
        print("\n".join(bad[:20]) + ("\n... %d in all" % len(bad) if len(bad) > 20 else ""))
        sys.exit("site/compat is not current: python3 -I site/pages/compat.py")
    if not a.check:
        for name in there - set(pages.files):
            os.unlink(os.path.join(SITE, name))
            try:
                os.removedirs(os.path.dirname(os.path.join(SITE, name)))
            except OSError:
                pass
        for name, content in pages.files.items():
            path = os.path.join(SITE, name)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as f:
                f.write(content)
        with open(RECORD, "w", encoding="utf-8") as f:
            f.write(text)
    if a.table:
        for x in languages:
            for i, (rung, _) in enumerate(x86map.RUNGS):
                print("%-4s %-13s %s" % (x.slug, rung, " | ".join("%d of %d, %d%% (%s)" % (
                    s.works, s.total, s.works_pct, "/".join(map(str, s.pct))) for s in x.counts[i][:3])))
    unsaid = [c for c in m.counter.catalogue if not instructions.x86idesc.describe(c)]
    missing = {n for x in languages for n in x.functions if not x86desc.describe(n)}
    sizes = sorted(((len(v.encode()), k) for k, v in pages.files.items()), reverse=True)
    print("%d pages, %d KB in all; the largest: %s, %d KB; functions compared: %d; functions without a description: %d; instructions without one: %d" % (
        len(pages.files), sum(s for s, _ in sizes) // 1024, sizes[0][1], sizes[0][0] // 1024, sum(len(x.functions) for x in languages), len(missing), len(unsaid)))


if __name__ == "__main__":
    main()
