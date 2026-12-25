#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Writes site/compat/ with one subpage per language, and the same under site/pl/: what KOVAL and SWARog support for Rust, C and C++.

  python3 site/pages/compat.py

The instruction maps come from plugins/swarog/matrix/x86/ (x86map.py); X86_MATRIX names another directory.
The other two tables are kept here by hand: update DATE with them.
Head, navigation and footer are taken from site/index.html and site/pl/index.html.
"""
import gzip
import os
import re
import sys

sys.dont_write_bytecode = True
import x86desc  # noqa: E402
import x86map  # noqa: E402

SITE = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
DATA = os.environ.get("X86_MATRIX") or os.path.join(SITE, "..", "plugins", "swarog", "matrix", "x86")
DATE = ("24 December 2026", "24 grudnia 2026")
REPO = "https://github.com/slavek-is-hyperreal/KOVAL"

# mark -> (class, English, Polish)
MARKS = {
    "yes": ("ok", "yes", "tak"), "part": ("part", "partly", "częściowo"),
    "no": ("no", "not yet", "jeszcze nie"), "opt": ("part", "on request", "na życzenie"),
    "unt": ("part", "not tested", "bez testu"), "fail": ("no", "fails", "nie buduje się"),
}

LANG = [  # row, Rust, C, C++; a cell is (mark, English, Polish) or a mark
    (("Build system", "System budowania"), ("yes", "Cargo", "Cargo"),
     *[("part", "CMake, autotools, Makefile; no Meson yet", "CMake, autotools, Makefile; jeszcze bez Mesona")] * 2),
    (("Dependencies", "Zależności"), ("part", "crates.io, with a Cargo.lock", "crates.io, z plikiem Cargo.lock"),
     *[("part", "must be in the source tree or be git submodules asked for in koval.toml or the request", "muszą być w źródłach albo w submodułach git włączonych w koval.toml lub w zleceniu")] * 2),
    (("Programs as a result", "Programy jako wynik"), "yes", "yes", "yes"),
    (("Libraries as a result", "Biblioteki jako wynik"), "no", "yes", "yes"),
    (("Builds for x86-64", "Budowanie na x86-64"), "yes", "yes", "yes"),
    (("Builds for other CPUs", "Budowanie na inne procesory"),
     ("yes", "ARM 64-bit, ARMv7, ARMv6, 32-bit x86, WebAssembly", "ARM 64-bit, ARMv7, ARMv6, 32-bitowe x86, WebAssembly"),
     *[("part", "32-bit x86; no ARM yet", "32-bitowe x86; jeszcze bez ARM")] * 2),
    (("Tuning with a profile (PGO)", "Strojenie na podstawie profilu (PGO)"), "yes", "yes", "yes"),
    (("SWARog replaces missing x86 instructions", "SWARog zamienia brakujące instrukcje x86"), "yes", "yes", "yes"),
    (("SWARog in inline assembly and .S files", "SWARog we wstawkach asemblera i plikach .S"), "no", "no", "no"),
]

PROJECTS = [  # name, language, mark, English, Polish
    ("hexyl 0.17.0", "Rust", "yes", "built and installed with one command, in a test", "zbudowany i zainstalowany jednym poleceniem, w teście"),
    ("regex, memchr, sha2, crc32fast", "Rust", "yes", "libraries built with SWARog inside a test program", "biblioteki zbudowane ze SWARogiem w programie testowym"),
    ("lz4 1.10.0", "C", "yes", "also for a 32-bit CPU", "także na procesor 32-bitowy"),
    ("llama.cpp b13418", "C++", "yes", "", ""),
    ("whisper.cpp 1.9.6", "C++", "yes", "", ""),
    ("BitNet", "C++", "part", "works with SWARog when built by hand; not through the server yet", "działa ze SWARogiem po ręcznym zbudowaniu; jeszcze nie przez serwer"),
    ("zstd 1.5.7", "C", "yes", "with one build option; without it the scan cannot prove that its BMI2 code is guarded", "z jedną opcją budowania; bez niej skan nie potrafi udowodnić, że kod BMI2 jest chroniony"),
    ("xxHash 0.8.3", "C", "yes", "with SWARog, which replaces its AVX2 and AVX-512 code", "ze SWARogiem, który zamienia jego kod AVX2 i AVX-512"),
    ("OpenBLAS 0.3.34", "C", "yes", "as a library, with options that name the CPU family", "jako biblioteka, z opcjami, które podają rodzinę procesora"),
    ("BLIS 2.0, FFTW", "C", "fail", "BLIS needs the name of a configuration, FFTW from git lacks generated files; not tried again since", "BLIS wymaga nazwy konfiguracji, FFTW z gita nie ma wygenerowanych plików; później nie próbowano"),
    ("dav1d 1.5.5", "C", "fail", "needs Meson", "wymaga Mesona"),
]


def cell(c, l, span=""):
    mark, *text = (c,) if isinstance(c, str) else c
    cls, *word = MARKS[mark]
    extra = '<br><span class="dim">%s</span>' % text[l] if text and text[l] else ""
    return '<td%s><b class="mark mark-%s">%s</b>%s</td>' % (span, cls, word[l], extra)


def table(head, body):
    return '<div class="table-scroll"><table class="compat">\n<tr>%s</tr>\n%s\n</table></div>' % ("".join("<th>%s</th>" % h for h in head), body)


def page(p, l, path, title, desc, main_html):
    """Writes site<p><path>index.html with the head, navigation and footer of the home page."""
    other = "/pl" if l == 0 else ""
    with open(SITE + p + "/index.html", encoding="utf-8") as f:
        home = f.read()
    head, foot = home[:home.index("<main>") + 6], home[home.index("</main>"):]
    for pattern, new in (
            (r"<title>.*?</title>", "<title>%s - KOVAL</title>" % title),
            (r'<meta name="description" content=".*?">', '<meta name="description" content="%s">' % desc),
            (r'<link rel="canonical" href=".*?">', '<link rel="canonical" href="https://koval.slavekm.pl%s%s">' % (p, path)),
            (r'(<link rel="alternate" hreflang="..") href=".*?">', r'\1 href="https://koval.slavekm.pl%s%s">' % (other, path)),
            (r'(<a href="%s/compat/")' % p, r'\1 aria-current="%s"' % ("page" if path == "/compat/" else "true")),
            (r'<a href="%s/"( hreflang=)' % other, r'<a href="%s%s"\1' % (other, path))):
        head, n = re.subn(pattern, new, head)
        assert n == 1, (pattern, n)
    os.makedirs(SITE + p + path, exist_ok=True)
    with open(SITE + p + path + "index.html", "w", encoding="utf-8") as f:
        f.write(head + "\n" + main_html + "\n" + foot)


def main():
    missing = set()
    loaded = [(lang, lang["load"](DATA)) for lang in x86map.LANGUAGES]
    for _, functions in loaded:
        missing |= {n for n in functions if not x86desc.describe(n)}
    for l, p in enumerate(("", "/pl")):
        t = lambda en, pl: (en, pl)[l]
        cpus = [r[1][l] for r in x86map.RUNGS]
        as_of = '<p class="dim">%s</p>' % t("As of %s. There is no release yet." % DATE[0], "Stan na %s. Wydania jeszcze nie ma." % DATE[1])
        summaries = "\n".join(
            '<tr><th><a href="%s/compat/%s/">%s</a></th><td>%s</td>%s</tr>' % (
                p, lang["slug"], lang["title"], len(functions) or t("not measured", "nie zmierzono"),
                "".join('<td class="pct"><b class="mark mark-%s">%s</b>%s</td>' % (c, w, x86map.mark("%s/compat/%s/#w-all-%d" % (p, lang["slug"], i), l) if lack else "")
                        for i, (c, w, lack) in enumerate(x86map.totals(functions, l))))
            for lang, functions in loaded)
        title = t("Compatibility", "Zgodność")
        desc = t("What KOVAL and SWARog support for Rust, C and C++: build systems, processors, instruction sets and projects tried.",
                 "Co KOVAL i SWARog obsługują w językach Rust, C i C++: systemy budowania, procesory, zestawy instrukcji i sprawdzone projekty.")
        lang_rows = "\n".join("<tr><th>%s</th>%s</tr>" % (r[0][l], cell(r[1], l) + (cell(r[2], l, ' colspan="2"') if r[2] == r[3] else cell(r[2], l) + cell(r[3], l))) for r in LANG)
        projects = "\n".join("<tr><th>%s</th><td>%s</td>%s</tr>" % (n, g, cell((m, e, q), l)) for n, g, m, e, q in PROJECTS)
        page(p, l, "/compat/", title, desc, "\n".join([
            "<h1>%s</h1>" % title, '<p class="lead">%s</p>' % desc, as_of,
            "<h2>%s</h2>" % t("Languages", "Języki"), table(["", "Rust", "C", "C++"], lang_rows),
            "<h2>%s</h2>" % t("x86 instructions", "Instrukcje x86"),
            "<p>%s</p>" % t(
                "Each language has its own page with every x86 function and its state on five processors. The percentage says how many of the functions that exist for a processor, and were checked, a program can use there.",
                "Każdy język ma osobną stronę ze wszystkimi funkcjami x86 i ich stanem na pięciu procesorach. Procent mówi, ilu funkcji, które dla procesora istnieją i zostały sprawdzone, program może tam użyć."),
            table([t("Language", "Język"), t("Functions", "Funkcje")] + cpus, summaries),
            "<h2>%s</h2>" % t("Projects tried", "Sprawdzone projekty"),
            "<p>%s</p>" % t("Built without changes to their source, between 21 and 23 December 2026, partly with an earlier version of the server.",
                            "Budowane bez zmian w źródłach, między 21 a 23 grudnia 2026, częściowo na wcześniejszej wersji serwera."),
            table([t("Project", "Projekt"), t("Language", "Język"), t("Result", "Wynik")], projects),
            "<p>%s</p>" % t(
                'What comes next is on the <a href="/roadmap/">roadmap</a>. Every single operation is in the <a href="%s/blob/dev/plugins/swarog/docs/support-matrix.md">full support matrix</a>.' % REPO,
                'Co będzie dalej, pokazuje <a href="/pl/roadmap/">roadmapa</a>. Każda pojedyncza operacja jest w <a href="%s/blob/dev/plugins/swarog/docs/support-matrix.md">pełnej tabeli wsparcia</a>, po angielsku.' % REPO)]))
        for lang, functions in loaded:
            name = lang["title"]
            title = t("x86 instructions in %s" % name, "Instrukcje x86 w języku %s" % name)
            desc = t("Every x86 function of %s and what happens to it on five processors when KOVAL builds with SWARog." % name,
                     "Każda funkcja x86 języka %s i to, co się z nią dzieje na pięciu procesorach, gdy KOVAL buduje ze SWARogiem." % name)
            others = " · ".join('<a href="%s/compat/%s/">%s</a>' % (p, x["slug"], x["title"]) for x, _ in loaded if x is not lang)
            unknown = sum("unk" in x[1] for x in functions.values())
            body = [
                '<p class="crumbs"><a href="%s/compat/">%s</a> · %s: %s</p>' % (p, t("Compatibility", "Zgodność"), t("other languages", "inne języki"), others),
                "<h1>%s</h1>" % title, '<p class="lead">%s</p>' % desc, as_of,
                "<p>%s</p>" % lang["note"](DATA, l),
                "<p>%s</p>" % t(
                    "The layout follows Intel's Intrinsics Guide: family, extension, category. SVML is not listed: it is a library of Intel's, not functions of the compiler. Open a family, then an extension. The columns are the processor the program should run on; a percentage says how many of the functions a program can use there. The descriptions are our own short summaries; the link leads to the full one.",
                    "Układ jest taki jak w Intel Intrinsics Guide: rodzina, rozszerzenie, kategoria. Nie ma SVML: to biblioteka Intela, a nie funkcje kompilatora. Rozwiń rodzinę, a potem rozszerzenie. Kolumny to procesor, na którym program ma działać; procent mówi, ilu z tych funkcji można tam użyć. Opisy to nasze krótkie streszczenia; pełny opis jest pod odnośnikiem."),
                "<p>%s</p>" % t(
                    "Random numbers and the processor number (RDRAND, RDSEED, RDTSCP, RDPID) are shown for an ordinary Linux program, where SWARog asks the operating system. They are refused in %s." % lang["refused_in"][0],
                    "Liczby losowe i numer procesora (RDRAND, RDSEED, RDTSCP, RDPID) pokazujemy dla zwykłego programu pod Linuksem, w którym SWARog pyta o nie system operacyjny. Odrzucane są %s." % lang["refused_in"][1]),
                "<ul>%s</ul>" % "".join("<li>%s</li>" % t(*x) for x in x86map.LEGEND)]
            if unknown and functions:
                body.append("<p>%s</p>" % t("Not checked on at least one processor: %s." % x86map.count(unknown, 0),
                                             "Niesprawdzone na co najmniej jednym procesorze: %s." % x86map.count(unknown, 1)))
            if functions:
                body.append(x86map.render(DATA, lang, functions, l))
            page(p, l, "/compat/%s/" % lang["slug"], title, desc, "\n".join(body))
    print("functions without a description: %d" % len(missing))
    print(" ".join(sorted(missing)))
    for p in ("", "/pl"):
        for path in [""] + [x["slug"] + "/" for x in x86map.LANGUAGES]:
            with open(SITE + p + "/compat/" + path + "index.html", "rb") as f:
                b = f.read()
            print("%s/compat/%s raw %d KB, gzip %d KB" % (p, path, len(b) // 1024, len(gzip.compress(b, 9)) // 1024))


if __name__ == "__main__":
    main()
