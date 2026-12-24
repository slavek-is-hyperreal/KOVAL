#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Writes site/roadmap/ and site/pl/roadmap/, the short form of docs/roadmap.md.

  python3 site/pages/roadmap.py

The texts are here; update DATE with them. Head, navigation and footer come from site/index.html
and site/pl/index.html.
"""
import os
import re

SITE = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
DATE = ("24 December 2026", "24 grudnia 2026", "2026-12-24")
S={'en':{'done':'done','now':'in progress','next':'next','later':'later'},'pl':{'done':'gotowe','now':'w toku','next':'następne','later':'później'}}
# (state, title, text, items); an item is ([state,] English title, Polish title, English text, Polish text)
G=[
('done',('Working today','Działa dziś'),('In the <code>main</code> branch and running on the author\'s server.','W gałęzi <code>main</code>, działa na serwerze autora.'),[
 ('Builds for one machine','Budowanie pod konkretną maszynę','Programs and libraries in C and C++, programs in Rust, each build in its own virtual machine without a network.','Programy i biblioteki w C i C++, programy w Ruście, każdy build w osobnej maszynie wirtualnej bez sieci.'),
 ('SWARog for SSE3 to AVX-512, FMA, AES and SHA','SWARog dla SSE3 do AVX-512, FMA, AES i SHA','Code for newer CPUs runs on older ones; every replacement is compared with the real instruction. Most of AVX-512 is covered too.','Kod dla nowszych procesorów działa na starszych; każdy zamiennik jest porównany z prawdziwą instrukcją. Pokryta jest też większość AVX-512.'),
 ('Dry run, time travel, cache sizes','Próba na sucho, podróż w czasie, rozmiary cache','<code>koval plan</code> shows what a build would do, a program can be tested in the year 2038, and code can read the target\'s cache sizes.','<code>koval plan</code> pokazuje, co zrobi build, program można sprawdzić w roku 2038, a kod może poznać rozmiary pamięci podręcznej.'),
 ]),
('now',('Before the first release, v0.1.0','Przed pierwszym wydaniem, v0.1.0'),('The gate: the installer works, and at least 15 of 20 popular projects build and pass their check, among them zstd, llama.cpp, whisper.cpp and OpenBLAS.','Warunek: instalator działa, a co najmniej 15 z 20 popularnych projektów buduje się i przechodzi sprawdzenie, w tym zstd, llama.cpp, whisper.cpp i OpenBLAS.'),[
 ('now','One-command installer','Instalator jednym poleceniem','<code>curl ... | sh</code> measures the machine, builds the program and installs it. It runs on the author\'s server; next are more machines.','<code>curl ... | sh</code> mierzy komputer, buduje program i go instaluje. Działa na serwerze autora, następne są próby na innych komputerach.'),
 ('now','Doctor with fewer blind spots','Doctor z mniejszą liczbą białych plam','The scan of a finished program proves more kinds of CPU checks.','Skan gotowego programu udowadnia więcej rodzajów sprawdzeń procesora.'),
 ('now','Popular projects build as they are','Popularne projekty budują się bez zmian','llama.cpp and whisper.cpp build with no options, zstd and OpenBLAS with a few. Next: reviewed recipes and a set of 20 projects.','llama.cpp i whisper.cpp budują się bez opcji, zstd i OpenBLAS z kilkoma. Następne: sprawdzone przepisy i zestaw 20 projektów.'),
 ('done','C and C++ for 32-bit x86','C i C++ na 32-bitowe x86','The server builds C and C++ for 32-bit machines like the Eee PC, as it did for Rust. Next: the installer on such a machine.','Serwer buduje C i C++ także na 32-bitowe komputery, takie jak Eee PC, tak jak wcześniej Rusta. Następne: instalator na takim komputerze.'),
 ('next','Build images from blocks','Obrazy do budowania z klocków','Missing tools are added as blocks. The first one is Meson, tested on dav1d.','Brakujące narzędzia dokłada się jako klocki. Pierwszy to Meson, sprawdzian na dav1d.'),
 ]),
('next',('One API and equal plugins','Jedno API i równe wtyczki'),('The highest priority before v0.1.0. A small core keeps what everybody must trust; everything else is a plugin, and every user interface talks to the same API.','Najwyższy priorytet przed v0.1.0. Mały rdzeń trzyma to, czemu wszyscy muszą ufać; cała reszta to wtyczki, a każdy interfejs rozmawia z tym samym API.'),[
 ('next','Equal plugins','Równe wtyczki','Rust, C and C++, SWARog and the doctor become plugins like any other. An administrator adds and removes them; a plugin names every server it sends to, and KOVAL enforces that list.','Rust, C i C++, SWARog i doctor stają się wtyczkami takimi jak każda inna. Dodaje je i usuwa administrator; wtyczka wymienia każdy serwer, do którego coś wysyła, a KOVAL pilnuje tej listy.'),
 ('next','Roles and permissions','Role i uprawnienia','Finer permissions than three roles, and a file that maps the roles of your identity provider to those of KOVAL.','Dokładniejsze uprawnienia niż trzy role i plik, który paruje role Twojego dostawcy tożsamości z rolami KOVALa.'),
 ('next','Any user interface','Dowolny interfejs','The API says what can be done, not how it looks. The panel, <code>koval</code> for people and <code>koval --json</code> for agents each make their own shape of it, and you can write another.','API mówi, co można zrobić, a nie jak to wygląda. Panel, <code>koval</code> dla ludzi i <code>koval --json</code> dla agentów robią z tego własny kształt, a Ty możesz napisać kolejny.'),
 ]),
('next',('KOVAL Guard: known vulnerabilities','KOVAL Guard: znane podatności'),('A priority. KOVAL knows exactly which versions went into a program, so it can compare them with public vulnerability databases. The list of your dependencies stays on the server. This finds published problems in the parts that can be identified; it is not a promise that a program is safe.','Priorytet. KOVAL wie dokładnie, które wersje trafiły do programu, więc może je porównać z publicznymi bazami podatności. Lista Twoich zależności zostaje na serwerze. To wykrywa opublikowane problemy w rozpoznanych częściach. Nie jest obietnicą, że program jest bezpieczny.'),[
 ('next','G1: before a build','G1: przed budowaniem','A vulnerable dependency gives a warning, or stops the build when you ask for it, and the safe version is named.','Podatna zależność daje ostrzeżenie albo, na Twoje żądanie, zatrzymuje budowanie, a KOVAL podaje bezpieczną wersję.'),
 ('next','G2: after a build','G2: po budowaniu','When a new vulnerability is published, you learn which of your earlier builds contain it and can build them again.','Gdy pojawi się nowa podatność, dowiesz się, które wcześniejsze buildy ją zawierają, i zbudujesz je ponownie.'),
 ('later','G3: finished programs','G3: gotowe programy','The same check for files that already exist, in <code>swarog doctor</code>.','To samo sprawdzenie dla istniejących plików, w <code>swarog doctor</code>.'),
 ('later','G4: help with the repair','G4: pomoc w naprawie','A build with the fixed version, after you have seen the difference.','Build z poprawioną wersją, gdy obejrzysz różnicę.'),
 ]),
('next',('Panel and command line','Panel i wiersz poleceń'),('A rule from now on: a new feature is finished only when it is in all three places, the panel, the command line for people, and the command line for agents and scripts (<code>--json</code>). Each one starts with the question who needs it and what they do next.','Zasada od teraz: nowa funkcja jest skończona dopiero wtedy, gdy jest w trzech miejscach: w panelu, w wierszu poleceń dla ludzi i w wierszu poleceń dla agentów i skryptów (<code>--json</code>). Każdą zaczyna pytanie, kto jej potrzebuje i co zrobi dalej.'),[
 ('next','The server watches itself','Serwer pilnuje samego siebie','Every few hours KOVAL compares its own parts with the lists of known problems. Once a day it shows who still has access and has not used it for a long time, and whether the backup is fresh. It updates nothing by itself.','Co kilka godzin KOVAL porównuje własne części z listami znanych problemów. Raz dziennie pokazuje, kto nadal ma dostęp, choć dawno go nie używał, i czy kopia zapasowa jest świeża. Niczego sam nie aktualizuje.'),
 ('next','Guard in the panel and the command line','Guard w panelu i w wierszu poleceń','Findings, exceptions with an end date, and alerts, together with G1 and G2.','Znalezione podatności, wyjątki z datą końca i alarmy, razem z G1 i G2.'),
 ('next','Start a build','Zlecanie budowania','From the panel, with a dry run first. The command line can do it already: <code>koval build</code>.','Z panelu, najpierw jako próba na sucho. Wiersz poleceń już to potrafi: <code>koval build</code>.'),
 ('later','Results and signatures','Wyniki i podpisy','Files of a build, its signatures, and what SWARog replaced.','Pliki z buildu, jego podpisy i to, co zamienił SWARog.'),
 ]),
('now',('SWARog Runtime and assembly','SWARog Runtime i asembler'),('A small piece of code linked into the program for what a CPU cannot do at all. These stages run next to the release and do not hold it up.','Mały kawałek kodu dołączany do programu dla rzeczy, których procesor w ogóle nie potrafi. Te etapy idą obok wydania i go nie wstrzymują.'),[
 ('done','R2: ask the system instead of the hardware','R2: system zamiast sprzętu','Random numbers and the processor number come from Linux when the instructions are missing.','Losowość i numer rdzenia pochodzą z Linuksa, gdy brakuje instrukcji.'),
 ('next','R3: memory ordering and cache control','R3: porządek w pamięci i czyszczenie cache','Newer cache instructions replaced by older, stricter ones.','Nowsze instrukcje cache zastąpione starszymi, bardziej rygorystycznymi.'),
 ('next','A1: inline assembly','A1: wstawki asemblera','Simple blocks inside C, C++ and Rust replaced automatically, with a report on every block.','Proste wstawki w C, C++ i Ruście zamieniane automatycznie, z raportem o każdej wstawce.'),
 ('later','R1: rounding modes','R1: tryby zaokrąglania','Exact results also when a program changes how the CPU rounds.','Dokładne wyniki także wtedy, gdy program zmienia sposób zaokrąglania.'),
 ('later','A2: assembly files','A2: pliki asemblera','Each missing instruction in a <code>.S</code> file replaced by a tested one.','Każda brakująca instrukcja w pliku <code>.S</code> zastąpiona sprawdzonym zamiennikiem.'),
 ('next','R6: AMX','R6: AMX','Matrix instructions of the newest server CPUs, kept in ordinary memory. Older CPUs can run such programs, but not faster.','Instrukcje macierzowe najnowszych procesorów serwerowych, trzymane w zwykłej pamięci. Starsze procesory uruchomią takie programy, ale nie przyspieszą.'),
 ('later','R7: Key Locker without protection','R7: Key Locker bez ochrony','Only on request and with a loud warning: the program works, but its keys are not protected as they are in the hardware.','Tylko na życzenie i z wyraźnym ostrzeżeniem: program działa, ale jego klucze nie są chronione tak jak w sprzęcie.'),
 ('later','R4: missing atomic operations','R4: brakujące operacje atomowe','Only on request, because the guarantee is weaker than the hardware\'s.','Tylko na życzenie, bo gwarancja jest słabsza niż w sprzęcie.'),
 ('later','Experiment: Emu64','Eksperyment: Emu64','64-bit code on a 32-bit CPU: first single operations, then whole programs. It runs on the side and holds nothing up.','64-bitowy kod na 32-bitowym procesorze: najpierw pojedyncze operacje, potem całe programy. Idzie z boku i niczego nie wstrzymuje.'),
 ]),
('now',('CACHEPARAMS: the probe measures, the library plans, the program tunes itself','CACHEPARAMS: sonda mierzy, biblioteka liczy, program się dostraja'),('No tables of processors and disks in your code. The plan covers the whole path of the data, from the disk to the fastest memory of the processor. These steps run next to the release and do not hold it up.','Bez tablic procesorów i dysków w kodzie. Plan obejmuje całą drogę danych, od dysku do najszybszej pamięci procesora. Te etapy idą obok wydania i go nie wstrzymują.'),[
 ('done','CP1: draft 2 of the specification','CP1: szkic 2 specyfikacji','Values, loops and measurement as <a href="/cacheparams/">one solution</a>.','Wartości, pętle i pomiar jako <a href="/pl/cacheparams/">jedno rozwiązanie</a>.'),
 ('next','CP2: ready loops','CP2: gotowe pętle','You say what to do with one piece, the library cuts the work. C, C++ and Rust.','Mówisz, co zrobić z jedną porcją, a biblioteka dzieli pracę. C, C++ i Rust.'),
 ('next','CP3: tuning while the program works','CP3: strojenie podczas pracy','The program finds the best piece size on its own.','Program sam znajduje najlepszy rozmiar porcji.'),
 ('later','CP4: a start from the measurement','CP4: start z pomiaru','KOVAL measures the disk, the RAM and every cache of the target, and the program begins with a good plan. You or the author of the installer choose how long it measures: a few seconds, about 30 seconds, or at most 5 minutes.','KOVAL mierzy dysk, RAM i każdą pamięć podręczną docelowego komputera, a program zaczyna od dobrego planu. Ty albo autor instalatora wybieracie, jak długo trwa pomiar: kilka sekund, około 30 sekund albo najwyżej 5 minut.'),
 ('later','CP5: matrices, images and grids','CP5: macierze, obrazy i siatki','Loops for rectangles and for many passes over the same data.','Pętle dla prostokątów i dla wielu przejść po tych samych danych.'),
 ('later','CP6: data larger than RAM','CP6: dane większe niż RAM','The next part is read while the last one is being worked on.','Następna część się czyta, gdy poprzednia się liczy.'),
 ('later','CP7: packed data','CP7: dane spakowane','An experiment: more numbers in the same cache.','Eksperyment: więcej liczb w tej samej pamięci podręcznej.'),
 ]),
('now',('SWARog coverage and later plans','Pokrycie SWARoga i dalsze plany'),('AVX and AVX-512 are covered, except for 16-bit floats and a few rare instructions. Next comes AMX, then KOVAL Guard.','AVX i AVX-512 są pokryte, oprócz liczb 16-bitowych i kilku rzadkich instrukcji. Następne jest AMX, a po nim KOVAL Guard.'),[
 ('done','A map of every x86 instruction','Mapa wszystkich instrukcji x86','Every function with its state on five processors, for Rust, C and C++, is on the <a href="/compat/">compatibility page</a>.','Każda funkcja i jej stan na pięciu procesorach, dla Rusta, C i C++, są na stronie <a href="/pl/compat/">Zgodność</a>.'),
 ('done','SSE3, AVX and AVX-512: filling the gaps','SSE3, AVX i AVX-512: uzupełnianie braków','Four packages: the oldest gaps, 512-bit integers, instructions for AI and cryptography, floating point.','Cztery paczki: najstarsze braki, liczby całkowite 512-bit, instrukcje dla AI i kryptografii, liczby zmiennoprzecinkowe.'),
 ('done','Compiler crashes sorted by themselves','Awarie kompilatorów oznaczane automatycznie','A crash in the test runs is marked as our bug, a deliberate test or a possible LLVM bug.','Awaria w testach dostaje oznaczenie: nasz błąd, celowa próba albo możliwy błąd LLVM.'),
 ('next','Random programs every night','Losowe programy co noc','Small generated programs mix replaced instructions with ordinary code. They catch errors that show only after the optimizer has worked on the whole program.','Małe wygenerowane programy mieszają zamienione instrukcje ze zwykłym kodem. Łapią błędy, które widać dopiero po optymalizacji całego programu.'),
 ('now','16-bit floats (FP16)','Liczby 16-bitowe (FP16)','In progress beside AMX. Operations on two numbers will be checked for all 4.3 billion pairs, in two complete runs that must agree, so that a memory error cannot pass as a result.','W toku, obok AMX. Działania na dwóch liczbach sprawdzimy dla wszystkich 4,3 miliarda par, w dwóch pełnych przebiegach, które muszą się zgodzić, żeby błąd pamięci nie uszedł za wynik.'),
 ('later','Wrong results in rarely used instructions','Złe wyniki w rzadko używanych instrukcjach','A search in old AMD instructions, with a second emulator for comparison. After Guard.','Szukanie w starych instrukcjach AMD, z drugim emulatorem do porównania. Po Guardzie.'),
 ('later','A proof instead of tests','Dowód zamiast testów','A small trial: one replacement proved equal for every possible input.','Mała próba: jeden zamiennik udowodniony dla każdego możliwego wejścia.'),
 ('later','Programs that should not run on an Eee PC','Programy, które nie powinny działać na Eee PC','First a BitNet language model, then a blog post with real times and proof that the results are right.','Najpierw model językowy BitNet, potem wpis na blogu z prawdziwymi czasami i dowodem, że wyniki są poprawne.'),
 ('later','Catalogue of blocks','Katalog klocków','Compose a build image in the panel.','Składanie obrazu do budowania w panelu.'),
 ]),
]


def main():
    for l, p in enumerate(("", "/pl")):
        t = lambda en, pl: (en, pl)[l]
        lang, other = ("en", "/pl") if l == 0 else ("pl", "")
        with open(SITE + p + "/index.html", encoding="utf-8") as f:
            home = f.read()
        head, foot = home[:home.index("<main>") + 7], home[home.index("</main>"):]
        title = t("Roadmap", "Roadmapa")
        desc = t("What works in KOVAL and SWARog, what is being built, and what is planned.",
                 "Co w KOVAL i SWARogu działa, co powstaje i co jest zaplanowane.")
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
            'Stan na <time datetime="%s">%s</time>. Kolejność może się zmienić, terminów nie podajemy.' % (DATE[2], DATE[1]))]
        for state, name, text, items in G:
            out += ["", '<section class="stage stage-%s">' % state, "<h2>%s</h2>" % name[l]] + (["<p>%s</p>" % text[l]] if text[l] else []) + ['<ul class="steps">']
            for it in items:
                st, *it = it if len(it) == 5 else (state, *it)
                out.append('  <li><b>%s</b> <span class="pill pill-%s">%s</span><br><span>%s</span></li>' % (it[l], st, S[lang][st], it[2 + l]))
            out += ["</ul>", "</section>"]
        out += ["", '<p>%s<a href="https://github.com/slavek-is-hyperreal/KOVAL/blob/dev/docs/roadmap.md">docs/roadmap.md</a>.</p>' % t(
            "The full list with the technical details: ", "Pełna lista ze szczegółami technicznymi, po angielsku: "), ""]
        os.makedirs(SITE + p + "/roadmap", exist_ok=True)
        with open(SITE + p + "/roadmap/index.html", "w", encoding="utf-8") as f:
            f.write(head + "\n".join(out) + foot)


if __name__ == "__main__":
    main()
