#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Writes site/compat/ and site/pl/compat/: what KOVAL and SWARog support for Rust, C and C++.

  python3 site/pages/compat.py

The instruction table comes from swarog/matrix/llvm19.json (the compiler of the C and C++ image)
and llvm23.json (Rust image). The other two tables are kept here by hand: update DATE with them.
Head, navigation and footer are taken from site/index.html and site/pl/index.html.
"""
import collections
import json
import os
import re

SITE = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
MATRIX = os.path.join(SITE, "..", "swarog", "matrix")
DATE = ("22 December 2026", "22 grudnia 2026")
REPO = "https://github.com/slavek-is-hyperreal/KOVAL"

# mark -> (class, English, Polish)
MARKS = {
    "yes": ("ok", "yes", "tak"), "own": ("own", "built in", "ma sam"), "part": ("part", "partly", "częściowo"),
    "no": ("no", "not yet", "jeszcze nie"), "opt": ("part", "on request", "na życzenie"),
    "unt": ("part", "not tested", "bez testu"), "fail": ("no", "fails", "nie buduje się"),
}

LANG = [  # row, Rust, C, C++; a cell is (mark, English, Polish) or a mark
    (("Build system", "System budowania"), ("yes", "Cargo", "Cargo"),
     *[("part", "CMake, autotools, Makefile; no Meson yet", "CMake, autotools, Makefile; jeszcze bez Mesona")] * 2),
    (("Dependencies", "Zależności"), ("part", "crates.io, with a Cargo.lock", "crates.io, z plikiem Cargo.lock"),
     *[("part", "must be in the source tree or be git submodules named in koval.toml", "muszą być w źródłach albo w submodułach git wpisanych w koval.toml")] * 2),
    (("Programs as a result", "Programy jako wynik"), "yes", "yes", "yes"),
    (("Libraries as a result", "Biblioteki jako wynik"), "no", "no", "no"),
    (("Builds for x86-64", "Budowanie na x86-64"), "yes", "yes", "yes"),
    (("Builds for other CPUs", "Budowanie na inne procesory"),
     ("yes", "ARM 64-bit, ARMv7, ARMv6, 32-bit x86, WebAssembly", "ARM 64-bit, ARMv7, ARMv6, 32-bitowe x86, WebAssembly"), "no", "no"),
    (("Tuning with a profile (PGO)", "Strojenie na podstawie profilu (PGO)"), "yes", "yes", "yes"),
    (("SWARog replaces missing x86 instructions", "SWARog zamienia brakujące instrukcje x86"), "yes", "yes", "yes"),
    (("SWARog in inline assembly and .S files", "SWARog we wstawkach asemblera i plikach .S"), "no", "no", "no"),
]

FAMILIES = [  # name, feature specs of the matrix
    ("SSE3", ["sse3"]), ("SSSE3", ["ssse3"]), ("SSE4.1, SSE4.2, CRC32", ["sse4.1", "sse4.2", "crc32"]), ("AVX", ["avx"]),
    ("AVX2", ["avx2"]), ("FMA", ["fma"]), ("F16C", ["f16c"]), ("BMI1, BMI2", ["bmi", "bmi2"]), ("AES", ["aes"]),
    ("PCLMULQDQ", ["pclmul"]), ("SHA-1, SHA-256", ["sha"]), ("VAES, VPCLMULQDQ (256 bit)", ["vaes+avx", "vpclmulqdq+avx"]),
    ("RDTSCP", ["rdtscp"]), ("CLWB, CLFLUSHOPT", ["clwb", "clflushopt"]), ("RDRAND", ["rdrnd"]), ("RDSEED", ["rdseed"]),
    ("GFNI", ["gfni", "gfni+avx"]), ("AVX-512", None),
]
RUNGS = [("pentium-m-m32", "Pentium M"), ("x86-64", ("any x86-64", "każdy x86-64")), ("core2", "Core 2"),
         ("ivybridge", "Ivy Bridge"), ("haswell", "Haswell")]

PROJECTS = [  # name, language, mark, English, Polish
    ("hexyl 0.17.0", "Rust", "yes", "built and installed with one command, on the development version", "zbudowany i zainstalowany jednym poleceniem, na wersji rozwojowej"),
    ("regex, memchr, sha2, crc32fast", "Rust", "yes", "libraries built with SWARog inside a test program", "biblioteki zbudowane ze SWARogiem w programie testowym"),
    ("lz4 1.10.0", "C", "yes", "", ""),
    ("llama.cpp b13418", "C++", "part", "<code>llama-bench</code> and <code>llama-completion</code>; the full set of tools failed the scan", "<code>llama-bench</code> i <code>llama-completion</code>; pełny zestaw narzędzi nie przeszedł skanu"),
    ("whisper.cpp 1.9.6", "C++", "yes", "<code>whisper-cli</code> and <code>whisper-bench</code>", "<code>whisper-cli</code> i <code>whisper-bench</code>"),
    ("BitNet", "C++", "part", "works with SWARog when built by hand; not through the server yet", "działa ze SWARogiem po ręcznym zbudowaniu; jeszcze nie przez serwer"),
    ("zstd 1.5.7", "C", "fail", "the scan cannot prove that its BMI2 code is guarded", "skan nie potrafi udowodnić, że kod BMI2 jest chroniony"),
    ("xxHash 0.8.3", "C", "fail", "SWARog lacks three AVX-512 replacements", "SWARogowi brakuje trzech zamienników AVX-512"),
    ("OpenBLAS 0.3.34", "C", "fail", "a library, and its build log is too long", "to biblioteka, a jej log jest za długi"),
    ("BLIS 2.0, FFTW", "C", "fail", "need options the request cannot carry, or generated files", "wymagają opcji, których nie da się podać w zleceniu, albo wygenerowanych plików"),
    ("dav1d 1.5.5", "C", "fail", "needs Meson", "wymaga Mesona"),
]


def cell(c, l, span=""):
    mark, *text = (c,) if isinstance(c, str) else c
    cls, *word = MARKS[mark]
    extra = '<br><span class="dim">%s</span>' % text[l] if text and text[l] else ""
    return '<td%s><b class="mark mark-%s">%s</b>%s</td>' % (span, cls, word[l], extra)


def family(matrix, specs, rung):
    """The state of a family on a rung: 'own', 'yes', ... or (done, all)."""
    i = [r["name"] for r in matrix["rungs"]].index(rung)
    n = collections.Counter(x["states"][i] for name, x in matrix["intrinsics"].items()
                            if (x.get("requires") in specs if specs else "avx512" in name))
    n.pop("n/a", None)  # forms that do not exist for a 32-bit program
    total, done = sum(n.values()), n["lowered"] + n["helper"] + n["native"]
    assert total, specs
    for state, mark in (("native", "own"), ("opt-in", "opt"), ("untested", "unt"), ("refused", "no")):
        if n[state] == total:
            return mark
    return "yes" if done == total else ("no" if not done else (done, total))


def instructions(l):
    m19, m23 = (json.load(open(os.path.join(MATRIX, "llvm%d.json" % v), encoding="utf-8")) for v in (19, 23))
    out = []
    for name, specs in FAMILIES:
        row = "<tr><th>%s</th>" % name
        for rung, _ in RUNGS:
            a, b = family(m19, specs, rung), family(m23, specs, rung)
            # the images of C/C++ and Rust use different LLVM versions; the page has one table for both
            assert (a if isinstance(a, str) else a[0]) == (b if isinstance(b, str) else b[0]), (name, rung, a, b)
            row += cell(a, l) if isinstance(a, str) else cell(("part", *["%d / %d" % a] * 2), l)
        out.append(row + "</tr>")
    return "\n".join(out)


def table(head, body):
    return '<div class="table-scroll"><table class="compat">\n<tr>%s</tr>\n%s\n</table></div>' % ("".join("<th>%s</th>" % h for h in head), body)


def main():
    for l, p in enumerate(("", "/pl")):
        t = lambda en, pl: (en, pl)[l]
        other = "/pl" if l == 0 else ""
        with open(SITE + p + "/index.html", encoding="utf-8") as f:
            home = f.read()
        head, foot = home[:home.index("<main>") + 7], home[home.index("</main>"):]
        title = t("Compatibility", "Zgodność")
        desc = t("What KOVAL and SWARog support for Rust, C and C++: build systems, processors, instruction sets and projects tried.",
                 "Co KOVAL i SWARog obsługują w językach Rust, C i C++: systemy budowania, procesory, zestawy instrukcji i sprawdzone projekty.")
        for pattern, new in (
                (r"<title>.*?</title>", "<title>%s - KOVAL</title>" % title),
                (r'<meta name="description" content=".*?">', '<meta name="description" content="%s">' % desc),
                (r'<link rel="canonical" href=".*?">', '<link rel="canonical" href="https://koval.slavekm.pl%s/compat/">' % p),
                (r'(<link rel="alternate" hreflang="..") href=".*?">', r'\1 href="https://koval.slavekm.pl%s/compat/">' % other),
                (r'(<a href="%s/compat/")' % p, r'\1 aria-current="page"'),
                (r'<a href="%s/"( hreflang=)' % other, r'<a href="%s/compat/"\1' % other)):
            head, n = re.subn(pattern, new, head)
            assert n == 1, (pattern, n)
        lang = "\n".join("<tr><th>%s</th>%s</tr>" % (r[0][l], cell(r[1], l) + (cell(r[2], l, ' colspan="2"') if r[2] == r[3] else cell(r[2], l) + cell(r[3], l))) for r in LANG)
        projects = "\n".join("<tr><th>%s</th><td>%s</td>%s</tr>" % (n, g, cell((m, e, q), l)) for n, g, m, e, q in PROJECTS)
        body = "\n".join([
            "", "<h1>%s</h1>" % title, '<p class="lead">%s</p>' % desc,
            '<p class="dim">%s</p>' % t("As of %s. There is no release yet." % DATE[0], "Stan na %s. Wydania jeszcze nie ma." % DATE[1]),
            "<h2>%s</h2>" % t("Languages", "Języki"), table(["", "Rust", "C", "C++"], lang),
            "<h2>%s</h2>" % t("x86 instructions, for all three languages", "Instrukcje x86, wspólnie dla trzech języków"),
            "<p>%s</p>" % t(
                "The rows are what a program uses, the columns are the CPU it should run on. <b>Built in</b>: the CPU has the instructions. <b>Yes</b>: SWARog replaces them, and tests compare the result with the real instruction. <b>On request</b>: only a weaker replacement exists, and you have to switch it on. <b>Not yet</b>: the build stops with an error that names the instruction.",
                "Wiersze to instrukcje, których używa program, kolumny to procesor, na którym ma działać. <b>Ma sam</b>: procesor zna te instrukcje. <b>Tak</b>: SWARog je zamienia, a testy porównują wynik z prawdziwą instrukcją. <b>Na życzenie</b>: jest tylko słabszy zamiennik i trzeba go włączyć. <b>Jeszcze nie</b>: budowanie zatrzymuje się z błędem, który podaje nazwę instrukcji."),
            table([""] + [r if isinstance(r, str) else r[l] for _, r in RUNGS], instructions(l)),
            '<p class="dim">%s</p>' % t(
                "The table counts the special operations that SWARog has to replace itself. Ordinary arithmetic, for example adding two vectors, is split by the compiler and works on every CPU here, so about half of the basic AVX-512 functions work in spite of the last row. The tests use samples of input values; they are not a proof.",
                "Tabela liczy operacje specjalne, które SWARog musi zamienić sam. Zwykłe działania, na przykład dodawanie dwóch wektorów, rozkłada kompilator i działają one na każdym z tych procesorów, dlatego mimo ostatniego wiersza działa około połowy podstawowych funkcji AVX-512. Testy używają próbek danych, nie są dowodem."),
            "<h2>%s</h2>" % t("Projects tried", "Sprawdzone projekty"),
            "<p>%s</p>" % t("Built without changes to their source, mostly on 21 and 22 December 2026, partly with an earlier version of the server.",
                            "Budowane bez zmian w źródłach, głównie 21 i 22 grudnia 2026, częściowo na wcześniejszej wersji serwera."),
            table([t("Project", "Projekt"), t("Language", "Język"), t("Result", "Wynik")], projects),
            "<p>%s</p>" % t(
                'What comes next is on the <a href="/roadmap/">roadmap</a>. Every single operation is in the <a href="%s/blob/dev/swarog/docs/support-matrix.md">full support matrix</a>.' % REPO,
                'Co będzie dalej, pokazuje <a href="/pl/roadmap/">roadmapa</a>. Każda pojedyncza operacja jest w <a href="%s/blob/dev/swarog/docs/support-matrix.md">pełnej tabeli wsparcia</a>, po angielsku.' % REPO),
            ""])
        os.makedirs(SITE + p + "/compat", exist_ok=True)
        with open(SITE + p + "/compat/index.html", "w", encoding="utf-8") as f:
            f.write(head + body + foot)


if __name__ == "__main__":
    main()
