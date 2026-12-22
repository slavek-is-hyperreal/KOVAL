#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Writes site/compat/ and site/pl/compat/: what KOVAL and SWARog support for Rust, C and C++.

  python3 site/pages/compat.py

The instruction map comes from swarog/matrix/x86/ (x86map.py); X86_MATRIX names another directory.
The other two tables are kept here by hand: update DATE with them.
Head, navigation and footer are taken from site/index.html and site/pl/index.html.
"""
import os
import re

import x86map

SITE = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
DATA = os.environ.get("X86_MATRIX") or os.path.join(SITE, "..", "swarog", "matrix", "x86")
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

PROJECTS = [  # name, language, mark, English, Polish
    ("hexyl 0.17.0", "Rust", "yes", "built and installed with one command, in a test", "zbudowany i zainstalowany jednym poleceniem, w teście"),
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


LEGEND = [
    ("<b>Built in</b>: the CPU has the instruction.", "<b>Ma sam</b>: procesor zna tę instrukcję."),
    ("<b>Works</b>: SWARog or the compiler replaces it, and the tested results equal those of the real instruction.",
     "<b>Działa</b>: zamienia ją SWARog albo kompilator, a sprawdzone wyniki są takie same jak z prawdziwej instrukcji."),
    ("<b>Almost</b>: it works, but the result can differ with unusual rounding settings or with values that are not numbers (NaN).",
     "<b>Prawie</b>: działa, ale wynik może się różnić przy nietypowych ustawieniach zaokrąglania albo dla wartości, które nie są liczbami (NaN)."),
    ("<b>Builds</b>: the program builds, but the result has not been compared reliably yet.",
     "<b>Buduje się</b>: program się buduje, ale wyniku jeszcze pewnie nie porównano."),
    ("<b>On request</b>: only when the project asks for it.", "<b>Na życzenie</b>: tylko gdy projekt o to poprosi."),
    ("<b>Not yet</b> and <b>refused</b>: the build stops with a message that names the function. A dash: the function does not exist for that processor.",
     "<b>Jeszcze nie</b> i <b>odmowa</b>: budowanie zatrzymuje się z komunikatem, który podaje nazwę funkcji. Kreska: funkcja nie istnieje dla tego procesora."),
]


def cell(c, l, span=""):
    mark, *text = (c,) if isinstance(c, str) else c
    cls, *word = MARKS[mark]
    extra = '<br><span class="dim">%s</span>' % text[l] if text and text[l] else ""
    return '<td%s><b class="mark mark-%s">%s</b>%s</td>' % (span, cls, word[l], extra)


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
                "Every x86 function a C or C++ program can call from the compiler's headers, sorted by the instructions it needs; Rust has most of them under the same names. Open a group, then a feature, to see every function with its state on each CPU. The columns are the CPU the program should run on, and the percentage says how many of the functions a program can use there.",
                "Każda funkcja x86, którą program w C lub C++ może wywołać z nagłówków kompilatora, ułożona według potrzebnych instrukcji. Rust ma większość z nich pod tymi samymi nazwami. Rozwiń grupę, a potem rozszerzenie, żeby zobaczyć każdą funkcję i jej stan na każdym procesorze. Kolumny to procesor, na którym program ma działać, a procent mówi, ilu z tych funkcji można tam użyć."),
            "<ul>%s</ul>" % "".join("<li>%s</li>" % t(*x) for x in LEGEND),
            x86map.render(DATA, l),
            '<p class="dim">%s</p>' % t(
                "What happens to each function was checked with LLVM 19, the compiler for C and C++ on the server. The results were compared with LLVM 18: on Core 2 for all functions that work there, and for SWARog's own replacements also on Pentium M and Ivy Bridge. Inline assembly is not covered.",
                "To, co dzieje się z każdą funkcją, sprawdzono w LLVM 19, czyli kompilatorze C i C++ na serwerze. Wyniki porównano w LLVM 18: na Core 2 dla wszystkich działających tam funkcji, a dla zamienników SWARoga także na Pentium M i Ivy Bridge. Wstawki asemblera nie są objęte."),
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
