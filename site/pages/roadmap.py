#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Writes site/roadmap/ and site/pl/roadmap/, the short form of docs/roadmap.md.

  python3 -I site/pages/roadmap.py           write the pages
  python3 -I site/pages/roadmap.py --check   fail when a page is not what the texts here give

The texts are here; update DATE with them. Head, navigation and footer come from site/index.html
and site/pl/index.html.
"""
import argparse
import os
import re
import sys

SITE = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
DATE = ("25 December 2026", "25 grudnia 2026", "2026-12-25")
# state -> (name, what it means), each in English and Polish; the site's colours are pill-<state>
STATES = {
    "released": (("released", "wydane"), ("In a version with a number. There is none yet.", "W wersji z numerem. Jeszcze żadnej nie ma.")),
    "done": (("on the author\'s server", "na serwerze autora"), ("Works there today, tested.", "Działa tam dziś, sprawdzone.")),
    "branch": (("in the development branch", "w gałęzi roboczej"), ("Works and is tested there. Comes with v0.1.0.", "Działa tam i jest sprawdzone. Wejdzie z v0.1.0.")),
    "now": (("in progress", "w toku"), ("Being written or connected. Nobody can use it yet, so it does not count as done.", "Powstaje albo jest podłączane. Nikt nie może tego jeszcze użyć, więc nie liczy się jako gotowe.")),
    "next": (("planned", "zaplanowane"), ("Decided, not written.", "Zdecydowane, nienapisane.")),
}
# (state, title, text, items); an item is ([state,] English title, Polish title, English text, Polish text)
G = [
    ("now", ("In progress now", "Teraz w toku"), ("", ""), [
        ("Store for plugins", "Magazyn wtyczek", "An administrator takes a plugin in, reads what it may do, allows it, switches it off or removes it.", "Administrator przyjmuje wtyczkę, czyta, co jej wolno, pozwala na nią, wyłącza ją albo usuwa."),
        ("Confirming dangerous acts", "Potwierdzanie groźnych czynności", "Any program may ask for one, but only a person confirms it, in KOVAL\'s own panel or in <code>koval</code>, after reading exactly what will happen.", "Poprosić może każdy program, ale potwierdza tylko człowiek, w panelu KOVALa albo w <code>koval</code>, gdy przeczyta, co dokładnie się stanie."),
        ("KOVAL Guard", "KOVAL Guard", "Compares the versions in your program with public lists of known vulnerabilities, which it fetches by itself: before a build, and again when a new one is published. It finds published problems, and is not a promise that a program is safe.", "Porównuje wersje w programie z publicznymi listami znanych podatności, które sam pobiera: przed budowaniem i ponownie, gdy pojawi się nowa. Wykrywa opublikowane problemy i nie jest obietnicą, że program jest bezpieczny."),
        ("SWARog in assembly", "SWARog w asemblerze", "Missing instructions in <code>.S</code> files and in simple assembly blocks inside C, C++ and Rust are replaced too.", "Brakujące instrukcje są zamieniane także w plikach <code>.S</code> i w prostych wstawkach asemblera w C, C++ i Ruście."),
        ("A recipe file", "Plik z przepisem", "What a project needs, in the format of <code>koval.toml</code> but given from outside: <code>koval build --recipe</code>.", "To, czego potrzebuje projekt, w formacie <code>koval.toml</code>, ale podane z zewnątrz: <code>koval build --recipe</code>."),
        ("Looking at the event log", "Oglądanie dziennika zdarzeń", "In <code>koval</code> and in the panel. Writing it works already.", "W <code>koval</code> i w panelu. Zapisywanie już działa."),
    ]),
    ("next", ("Then, before v0.1.0, in this order", "Potem, przed v0.1.0, w tej kolejności"), ("There is no date. The gate: the installer works, and at least 15 of 20 popular projects build and pass their check, among them zstd, llama.cpp, whisper.cpp and OpenBLAS. A project that needs options counts only when KOVAL suggests them itself.", "Terminu nie ma. Warunek: instalator działa, a co najmniej 15 z 20 popularnych projektów buduje się i przechodzi sprawdzenie, w tym zstd, llama.cpp, whisper.cpp i OpenBLAS. Projekt, który potrzebuje opcji, liczy się tylko wtedy, gdy KOVAL sam je podpowie."), [
        ("1. Emergency command on the server", "1. Polecenie awaryjne na serwerze", "For the administrator of the machine, with a red box and a page of its own.", "Dla administratora maszyny, z czerwoną ramką i własną stroną."),
        ("now", "2. A second factor of KOVAL\'s own", "2. Własny drugi składnik KOVALa", "A key on your computer or a code from your phone, the same with every identity provider. Written in parts, not connected.", "Klucz na komputerze albo kod z telefonu, tak samo przy każdym dostawcy tożsamości. Części są napisane, niepodłączone."),
        ("3. The panel comes with the installation", "3. Panel razem z instalacją", "Today it is set up by hand.", "Dziś stawia się go ręcznie."),
        ("4. The new things in the panel and in <code>koval</code>", "4. Nowe rzeczy w panelu i w <code>koval</code>", "Plugins, confirming, requests for access, builds of others for administrators, for people and with <code>--json</code> for scripts. Then notices, chosen by each administrator.", "Wtyczki, potwierdzanie, prośby o dostęp, cudze buildy dla administratorów, dla ludzi i z <code>--json</code> dla skryptów. Potem powiadomienia, które wybiera każdy administrator."),
        ("5. Languages, doctor and SWARog become real plugins", "5. Języki, doctor i SWARog stają się prawdziwymi wtyczkami", "First C and C++, then Rust and a small example language, then the doctor and SWARog, and the API of plugins.", "Najpierw C i C++, potem Rust i mały język na przykład, potem doctor i SWARog, i API wtyczek."),
        ("6. A last complete test, documents and pictures", "6. Ostatni pełny test, dokumentacja i obrazki", "An outsider must be able to build a plugin from the guide alone.", "Ktoś z zewnątrz musi umieć zrobić wtyczkę z samego przewodnika."),
    ]),
    ("next", ("Beside these, also before v0.1.0", "Obok tego, też przed v0.1.0"), ("KOVAL is not made to fit particular projects, and it ships no rules by project name. The 20 projects only measure the general work.", "KOVAL nie jest robiony pod konkretne projekty i nie ma reguł na nazwę projektu. 20 projektów tylko mierzy ogólną pracę."), [
        ("Build tools as blocks", "Narzędzia do budowania jako klocki", "Missing tools and development packages are added as ready parts. The first block is Meson.", "Brakujące narzędzia i pakiety deweloperskie dokłada się jako gotowe części. Pierwszy klocek to Meson."),
        ("Dependencies fetched before the build", "Zależności pobrane przed budowaniem", "Some projects download parts while they build, and the build machine has no network. These parts will be named in <code>koval.toml</code> or in a recipe file, and KOVAL will suggest them.", "Niektóre projekty pobierają części w trakcie budowania, a maszyna budująca nie ma sieci. Te części poda się w <code>koval.toml</code> albo w pliku z przepisem, a KOVAL je podpowie."),
        ("More proofs by the doctor", "Więcej dowodów doctora", "Programs that choose their code while they run pass the scan when each choice is proven. The scan is not relaxed.", "Programy, które wybierają kod w czasie działania, przechodzą skan, gdy każdy wybór jest udowodniony. Skanu nie łagodzimy."),
        ("The server watches itself", "Serwer pilnuje samego siebie", "Guard compares also what KOVAL itself runs on, and shows who has access and has not used it for a long time.", "Guard porównuje też to, na czym działa sam KOVAL, i pokazuje, kto ma dostęp, choć dawno go nie używał."),
        ("The 20 projects again", "Jeszcze raz 20 projektów", "Built before the release and published with the reason for each. Today\'s result is on the <a href=\"/compat/#projects\">compatibility page</a>.", "Zbudowane przed wydaniem i opublikowane z powodem przy każdym. Dzisiejszy wynik jest na stronie <a href=\"/pl/compat/#projects\">Zgodność</a>."),
    ]),
    ("branch", ("Ready for v0.1.0", "Gotowe na v0.1.0"), ("Works in the development branch and is tested there.", "Działa w gałęzi roboczej i jest tam sprawdzone."), [
        ("Your own identity provider", "Własny dostawca tożsamości", "Any that speaks OpenID Connect, Google and Microsoft too. A file on the server says who may do what, with roles of your own.", "Każdy zgodny z OpenID Connect, także Google i Microsoft. Plik na serwerze mówi, komu co wolno, także z własnymi rolami."),
        ("Requests for access, on the server", "Prośby o dostęp, po stronie serwera", "Somebody without a role enters an invitation password, and the administrators are told. The field for it in the panel and in <code>koval</code> is still missing.", "Ktoś bez roli podaje hasło zaproszenia, a administratorzy dostają wiadomość. Pola na to w panelu i w <code>koval</code> jeszcze nie ma."),
        ("Installer with a one-time code", "Instalator z jednorazowym kodem", "The new computer asks for a code that you make on another device. Then it builds and installs.", "Nowy komputer prosi o kod, który tworzysz na innym urządzeniu. Potem buduje i instaluje."),
        ("More projects build as they are", "Więcej projektów buduje się bez niczego", "Projects in a subfolder, and programs that find their own libraries after installing.", "Projekty w podfolderze i programy, które po instalacji znajdują własne biblioteki."),
        ("Administrators apart", "Administratorzy osobno", "Your own builds are all you see, also as an administrator. Things of others are reached only on purpose, with <code>koval --all</code>. The panel has no screen for it yet.", "Widzisz tylko własne buildy, także jako administrator. Do cudzych sięga się tylko świadomie, przez <code>koval --all</code>. Panel nie ma jeszcze na to ekranu."),
        ("Suggested build options", "Podpowiadanie opcji budowania", "When a C or C++ project does not build, KOVAL works out from the project\'s own files which options may help, and <code>koval</code> prints the command. The panel does not show it yet.", "Gdy projekt w C lub C++ się nie buduje, KOVAL wyczytuje z jego własnych plików, które opcje mogą pomóc, a <code>koval</code> podaje gotowe polecenie. Panel jeszcze tego nie pokazuje."),
        ("The event log is written", "Dziennik zdarzeń się zapisuje", "The server writes down who did what, and a command checks that the chain of its files is whole.", "Serwer zapisuje, kto co zrobił, a polecenie sprawdza, czy łańcuch plików jest cały."),
        ("Ground for plugins", "Grunt pod wtyczki", "Folders that show the design, languages that describe themselves, and a package format with tools for authors. The server does not take packages yet.", "Foldery, które pokazują budowę, języki, które opisują się same, i format paczki z narzędziami dla autorów. Serwer jeszcze paczek nie przyjmuje."),
    ]),
    ("done", ("Works today", "Działa dziś"), ("On the author\'s server.", "Na serwerze autora."), [
        ("Builds for one machine", "Budowanie pod konkretną maszynę", "Programs and libraries in C and C++, programs in Rust, also for 32-bit x86. Each build in its own virtual machine without a network.", "Programy i biblioteki w C i C++, programy w Ruście, także na 32-bitowe x86. Każdy build w osobnej maszynie wirtualnej bez sieci."),
        ("SWARog", "SWARog", "Code for newer processors runs on older ones: SSE3 to AVX-512, except 16-bit floats. What builds and what is proven is on the <a href=\"/compat/\">compatibility page</a>.", "Kod dla nowszych procesorów działa na starszych: od SSE3 do AVX-512, oprócz liczb 16-bitowych. Co się buduje, a co jest udowodnione, pokazuje strona <a href=\"/pl/compat/\">Zgodność</a>."),
        ("Doctor", "Doctor", "<code>swarog doctor</code> finds instructions in a finished program that your processor cannot run.", "<code>swarog doctor</code> znajduje w gotowym programie instrukcje, których Twój procesor nie wykona."),
        ("Dry run, time travel, cache sizes", "Próba na sucho, podróż w czasie, rozmiary cache", "<code>koval plan</code> shows what a build would do, a program can be tested in the year 2038, and code can read the target\'s cache sizes.", "<code>koval plan</code> pokazuje, co zrobi build, program można sprawdzić w roku 2038, a kod może poznać rozmiary pamięci podręcznej."),
        ("Signed results, panel and command line", "Podpisane wyniki, panel i wiersz poleceń", "<code>koval verify</code> checks two post-quantum signatures. Builds and their live log are in the panel and in <code>koval</code>.", "<code>koval verify</code> sprawdza dwa podpisy postkwantowe. Buildy i ich log na żywo są w panelu i w <code>koval</code>."),
    ]),
    ("next", ("Beside the release, holding nothing up", "Obok wydania, niczego nie wstrzymuje"), ("SWARog can grow for years; the release does not wait for it.", "SWARog może rosnąć latami; wydanie na to nie czeka."), [
        ("now", "16-bit floats (FP16) and AMX", "Liczby 16-bitowe (FP16) i AMX", "Written on branches of their own, not part of SWARog yet. FP16 operations are checked for every pair of numbers, twice.", "Napisane na osobnych gałęziach, jeszcze nie są częścią SWARoga. Działania FP16 sprawdzamy dla każdej pary liczb, dwa razy."),
        ("Memory ordering and cache control", "Porządek w pamięci i czyszczenie cache", "Newer cache instructions replaced by older, stricter ones.", "Nowsze instrukcje cache zastąpione starszymi, bardziej rygorystycznymi."),
        ("Random programs every night", "Losowe programy co noc", "They catch errors that show only after the optimizer has worked on a whole program.", "Łapią błędy, które widać dopiero po optymalizacji całego programu."),
        ("CACHEPARAMS: ready loops", "CACHEPARAMS: gotowe pętle", "You say what to do with one piece of the data, the library cuts the work and finds the best size while the program runs. The <a href=\"/cacheparams/\">specification</a> is ready.", "Mówisz, co zrobić z jedną porcją danych, a biblioteka dzieli pracę i szuka najlepszego rozmiaru w czasie działania. <a href=\"/pl/cacheparams/\">Specyfikacja</a> jest gotowa."),
    ]),
    ("next", ("After v0.1.0", "Po v0.1.0"), ("", ""), [
        ("Several identity providers at once", "Kilku dostawców tożsamości naraz", "And sending the event log to another computer.", "A także wysyłanie dziennika zdarzeń na inny komputer."),
        ("Screens for plugins", "Ekrany wtyczek", "The panel and <code>koval</code> draw them from what a plugin says it can do.", "Panel i <code>koval</code> rysują je z tego, co wtyczka mówi, że potrafi."),
        ("Guard for finished programs", "Guard dla gotowych programów", "And help with updating a vulnerable dependency, after you have seen the difference.", "A także pomoc w aktualizacji podatnej zależności, gdy obejrzysz różnicę."),
        ("Programs that should not run on an Eee PC", "Programy, które nie powinny działać na Eee PC", "First a BitNet language model, with real times and proof that the results are right.", "Najpierw model językowy BitNet, z prawdziwymi czasami i dowodem, że wyniki są poprawne."),
        ("More for SWARog", "Więcej dla SWARoga", "Rounding modes, and on request only: atomic operations and Key Locker without its protection.", "Tryby zaokrąglania, a tylko na życzenie: operacje atomowe i Key Locker bez jego ochrony."),
        ("CACHEPARAMS from the disk to the processor", "CACHEPARAMS od dysku do procesora", "A start from the measurement of your machine, matrices and images, data larger than RAM.", "Start z pomiaru Twojej maszyny, macierze i obrazy, dane większe niż RAM."),
        ("Installer creator, catalogue of blocks", "Kreator instalatorów, katalog klocków", "Put together in the panel.", "Składane w panelu."),
        ("Zig and the Linux kernel", "Zig i jądro Linuksa", "As plugins.", "Jako wtyczki."),
        ("Experiment: Emu64", "Eksperyment: Emu64", "64-bit code on a 32-bit processor.", "64-bitowy kod na 32-bitowym procesorze."),
    ]),
]


def pages():
    """{file: text}"""
    files = {}
    for l, p in enumerate(("", "/pl")):
        t = lambda en, pl: (en, pl)[l]
        other = "/pl" if l == 0 else ""
        with open(SITE + p + "/index.html", encoding="utf-8") as f:
            home = f.read()
        head, foot = home[:home.index("<main>") + 7], home[home.index("</main>"):]
        title = t("Roadmap", "Roadmapa")
        desc = t("What in KOVAL and SWARog works, what is being built, and what comes before the first release.",
                 "Co w KOVALu i SWARogu działa, co powstaje i co jeszcze przed pierwszym wydaniem.")
        for pattern, new in (
                (r"<title>.*?</title>", "<title>%s - KOVAL</title>" % title),
                (r'<meta name="description" content=".*?">', '<meta name="description" content="%s">' % desc),
                (r'<link rel="canonical" href=".*?">', '<link rel="canonical" href="https://koval.slavekm.pl%s/roadmap/">' % p),
                (r'(<link rel="alternate" hreflang="..") href=".*?">', r'\1 href="https://koval.slavekm.pl%s/roadmap/">' % other),
                (r'(<a href="%s/roadmap/")' % p, r'\1 aria-current="page"'),
                (r'<a href="%s/"( hreflang=)' % other, r'<a href="%s/roadmap/"\1' % other)):
            head, n = re.subn(pattern, new, head)
            assert n == 1, (pattern, n)
        out = ["", "<h1>%s</h1>" % title, '<p class="lead">%s</p>' % desc, '<p class="dim">%s</p>' % t(
            'As of <time datetime="%s">%s</time>. The order may change, and there are no dates.' % (DATE[2], DATE[0]),
            'Stan na <time datetime="%s">%s</time>. Kolejność może się zmienić, terminów nie podajemy.' % (DATE[2], DATE[1])),
            '<ul class="states">%s</ul>' % "".join('<li><span class="pill pill-%s">%s</span> %s</li>' % (k, name[l], text[l]) for k, (name, text) in STATES.items())]
        for state, name, text, items in G:
            out += ["", '<section class="stage stage-%s">' % state, "<h2>%s</h2>" % name[l]] + (["<p>%s</p>" % text[l]] if text[l] else []) + ['<ul class="steps">']
            for it in items:
                st, *it = it if len(it) == 5 else (state, *it)
                out.append('  <li><b>%s</b> <span class="pill pill-%s">%s</span><br><span>%s</span></li>' % (it[l], st, STATES[st][0][l], it[2 + l]))
            out += ["</ul>", "</section>"]
        out += ["", '<p>%s<a href="https://github.com/slavek-is-hyperreal/KOVAL/blob/dev/docs/roadmap.md">docs/roadmap.md</a>.</p>' % t(
            "The full list with the technical details: ", "Pełna lista ze szczegółami technicznymi, po angielsku: "), ""]
        files[SITE + p + "/roadmap/index.html"] = head + "\n".join(out) + foot
    return files


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--check", action="store_true", help="write nothing; fail when a page is not current")
    check, old = ap.parse_args().check, []
    for path, text in pages().items():
        if not check:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as f:
                f.write(text)
            continue
        try:
            with open(path, encoding="utf-8") as f:
                same = f.read() == text
        except FileNotFoundError:
            same = False
        if not same:
            old.append(os.path.relpath(path, SITE))
    if old:
        sys.exit("not current: %s; run python3 -I site/pages/roadmap.py" % ", ".join(old))


if __name__ == "__main__":
    main()
