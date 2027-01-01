#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Writes site/roadmap/ and site/pl/roadmap/, the short form of docs/roadmap.md.

  python3 -I site/pages/roadmap.py           write the pages
  python3 -I site/pages/roadmap.py --check   fail when a page is not what the texts here give

The texts are here; update DATE with them. Head, menu, footer and the number of the release come from frame.py.
"""
import os
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import frame as F  # noqa: E402

DATE = ("31 December 2026", "31 grudnia 2026", "2026-12-31")
# state -> (name, what it means), each in English and Polish; the site's colours are pill-<state>
STATES = {
    "released": (("released", "wydane"), ("In version %s." % F.RELEASE, "W wersji %s." % F.RELEASE) if F.RELEASE else ("In a version with a number. There is none yet.", "W wersji z numerem. Jeszcze żadnej nie ma.")),
    "done": (("on the author\'s server", "na serwerze autora"), ("Works there today, tested.", "Działa tam dziś, sprawdzone.")),
    "branch": (("in the development branch", "w gałęzi roboczej"), ("Works and is tested there." + ("" if F.RELEASE else " Comes with v0.1.0."), "Działa tam i jest sprawdzone." + ("" if F.RELEASE else " Wejdzie z v0.1.0."))),
    "now": (("in progress", "w toku"), ("Being written or connected. Nobody can use it yet, so it does not count as done.", "Powstaje albo jest podłączane. Nikt nie może tego jeszcze użyć, więc nie liczy się jako gotowe.")),
    "next": (("planned", "zaplanowane"), ("Decided, not written.", "Zdecydowane, nienapisane.")),
}
# (state, title, text, items); an item is ([state,] English title, Polish title, English text, Polish text)
G = [
    ("now", ("In progress now", "Teraz w toku"), ("", ""), [
        ("branch", "Store for plugins", "Magazyn wtyczek", "An administrator takes a plugin in, reads what it may do, allows it, switches it off or removes it.", "Administrator przyjmuje wtyczkę, czyta, co jej wolno, pozwala na nią, wyłącza ją albo usuwa."),
        ("branch", "Confirming dangerous acts", "Potwierdzanie groźnych czynności", "Any program may ask for one, but only a person confirms it, in KOVAL\'s own panel or in <code>koval</code>, after reading exactly what will happen.", "Poprosić może każdy program, ale potwierdza tylko człowiek, w panelu KOVAL‑a albo w <code>koval</code>, gdy przeczyta, co dokładnie się stanie."),
        ("KOVAL Guard", "KOVAL Guard", "Compares the versions in your program with public lists of known vulnerabilities, which it fetches by itself: before a build, and again when a new one is published. The list of what your program is made of stays on the server. It finds published problems, and is not a promise that a program is safe.", "Porównuje wersje w programie z publicznymi listami znanych podatności, które sam pobiera: przed budowaniem i ponownie, gdy pojawi się nowa. Lista tego, z czego składa się Twój program, zostaje na serwerze. Wykrywa opublikowane problemy i nie jest obietnicą, że program jest bezpieczny."),
    ]),
    ("next", ("Then, before v0.1.0, in this order", "Potem, przed v0.1.0, w tej kolejności"), ("There is no date. The gate: the installer works, and at least 15 of 20 popular projects build and pass their check, among them zstd, llama.cpp, whisper.cpp and OpenBLAS. A project that needs options counts only when KOVAL suggests them itself.", "Terminu nie ma. Warunek: instalator działa, a co najmniej 15 z 20 popularnych projektów buduje się i przechodzi sprawdzenie, w tym zstd, llama.cpp, whisper.cpp i OpenBLAS. Projekt, który potrzebuje opcji, liczy się tylko wtedy, gdy KOVAL sam je podpowie."), [
        ("branch", "1. Emergency command on the server", "1. Polecenie awaryjne na serwerze", "For the administrator of the machine, with a red box and a page of its own.", "Dla administratora maszyny, z czerwoną ramką i własną stroną."),
        ("now", "2. A second factor of KOVAL\'s own", "2. Własny drugi składnik KOVAL‑a", "A key on your computer or a code from your phone, the same with every identity provider. Both work in the development branch. The last step is missing: that an administrator\'s ordinary work asks for it.", "Klucz na komputerze albo kod z telefonu, tak samo przy każdym dostawcy tożsamości. Oba działają w gałęzi roboczej. Brakuje ostatniego kroku: żeby pytała o nie także zwykła praca administratora."),
        ("branch", "3. The panel comes with the installation", "3. Panel razem z instalacją", "The installer sets it up too, if you want it.", "Instalator stawia także jego, jeśli tego chcesz."),
        ("now", "4. The new things in the panel and in <code>koval</code>", "4. Nowe rzeczy w panelu i w <code>koval</code>", "Plugins, confirming, requests for access and notices, chosen by each administrator, work in the development branch, for people and with <code>--json</code> for scripts. Builds of others, for administrators, are still missing in the panel. The rule: a new feature is finished only when it is in the panel, in the command line for people, and in the one for agents and scripts.", "Wtyczki, potwierdzanie, prośby o dostęp i powiadomienia, które wybiera każdy administrator, działają w gałęzi roboczej, dla ludzi i z <code>--json</code> dla skryptów. W panelu brakuje jeszcze cudzych buildów dla administratorów. Zasada: nowa funkcja jest gotowa dopiero, gdy ma ją panel, wiersz poleceń dla ludzi oraz ten dla agentów i skryptów."),
        ("branch", "5. Languages, doctor and SWARog become real plugins", "5. Języki, doctor i SWARog stają się prawdziwymi wtyczkami", "C and C++, Rust, a small example language, the doctor and SWARog work as plugins in the development branch, and a plugin can be asked for its data.", "C i C++, Rust, mały język na przykład, doctor i SWARog działają jako wtyczki w gałęzi roboczej, a wtyczkę można zapytać o jej dane."),
        ("6. A last complete test, documents and pictures", "6. Ostatni pełny test, dokumentacja i obrazki", "An outsider must be able to build a plugin from the guide alone.", "Ktoś z zewnątrz musi umieć zrobić wtyczkę z samego przewodnika."),
    ]),
    ("next", ("Beside these, also before v0.1.0", "Obok tego, też przed v0.1.0"), ("KOVAL is not made to fit particular projects, and it ships no rules by project name. The 20 projects only measure the general work.", "KOVAL nie jest robiony pod konkretne projekty i nie ma reguł na nazwę projektu. 20 projektów tylko mierzy ogólną pracę."), [
        ("Build tools as blocks", "Narzędzia do budowania jako klocki", "Missing tools and development packages are added as ready parts. The first block is Meson.", "Brakujące narzędzia i pakiety deweloperskie dokłada się jako gotowe części. Pierwszy klocek to Meson."),
        ("branch", "Dependencies fetched before the build", "Zależności pobrane przed budowaniem", "Some projects download parts while they build, and the build machine has no network. These parts are named in <code>koval.toml</code> or in a recipe file, and KOVAL suggests them.", "Niektóre projekty pobierają części w trakcie budowania, a maszyna budująca nie ma sieci. Te części podaje się w <code>koval.toml</code> albo w pliku z przepisem, a KOVAL je podpowiada."),
        ("Assembly inside other code", "Asembler wewnątrz innego kodu", "Simple blocks of assembly in C, C++ and Rust.", "Proste wstawki asemblera w C, C++ i Ruście."),
        ("More proofs by the doctor", "Więcej dowodów doctora", "Programs that choose their code while they run pass the scan when each choice is proven. The scan is not relaxed.", "Programy, które wybierają kod w czasie działania, przechodzą skan, gdy każdy wybór jest udowodniony. Skanu nie łagodzimy."),
        ("The server watches itself", "Serwer pilnuje samego siebie", "Guard compares also what KOVAL itself runs on, and shows who has access and has not used it for a long time.", "Guard porównuje też to, na czym działa sam KOVAL, i pokazuje, kto ma dostęp, choć dawno go nie używał."),
        ("branch", "Connections ready for quantum computers", "Połączenia gotowe na komputery kwantowe", "Somebody could record encrypted traffic today and open it years later. So <code>koval</code>, the server and the panel agree on their keys with ML-KEM, a method made against quantum computers, wherever the other side knows it. On 30 December 2026 NIST called the small elliptic curves, P-256 and Ed25519 among them, deprecated (<a href=\"https://csrc.nist.gov/projects/crypto-transitions\">NIST</a>). KOVAL treats them as broken: it takes them only as a last resort, to download public files.", "Ktoś może dziś nagrać zaszyfrowany ruch i otworzyć go za kilka lat. Dlatego <code>koval</code>, serwer i panel uzgadniają klucze także metodą ML-KEM, odporną na komputery kwantowe, wszędzie tam, gdzie zna ją druga strona. 30 grudnia 2026 NIST uznał małe krzywe eliptyczne, w tym P-256 i Ed25519, za przestarzałe (<a href=\"https://csrc.nist.gov/projects/crypto-transitions\">NIST</a>). KOVAL traktuje je jak złamane: używa ich tylko w ostateczności, do pobierania publicznych plików."),
        ("The 20 projects again", "Jeszcze raz 20 projektów", "Built before the release and published with the reason for each. Today\'s result is on the <a href=\"/compat/#projects\">page “Will it work?”</a>.", "Zbudowane przed wydaniem i opublikowane z powodem przy każdym. Dzisiejszy wynik jest na stronie <a href=\"/pl/compat/#projects\">Czy zadziała?</a>."),
    ]),
    ("branch", ("New in v%s" % F.RELEASE, "Nowe w v%s" % F.RELEASE) if F.RELEASE else ("Ready for v0.1.0", "Gotowe na v0.1.0"), ("Works in the development branch and is tested there.", "Działa w gałęzi roboczej i jest tam sprawdzone."), [
        ("Your own identity provider", "Własny dostawca tożsamości", "Any that speaks OpenID Connect, Google and Microsoft too. A file on the server says who may do what, with roles of your own.", "Każdy zgodny z OpenID Connect, także Google i Microsoft. Plik na serwerze mówi, komu co wolno, także z własnymi rolami."),
        ("Requests for access", "Prośby o dostęp", "An administrator invites, and somebody without a role asks with the password, in the panel or in <code>koval</code>. The role itself is written by the administrator of the machine.", "Administrator zaprasza, a ktoś bez roli prosi, podając hasło, w panelu albo w <code>koval</code>. Samą rolę wpisuje administrator maszyny."),
        ("Installer with a one-time code", "Instalator z jednorazowym kodem", "The new computer asks for a code that you make on another device. Then it builds and installs.", "Nowy komputer prosi o kod, który tworzysz na innym urządzeniu. Potem buduje i instaluje."),
        ("More projects build as they are", "Więcej projektów buduje się bez niczego", "Projects in a subfolder, and programs that find their own libraries after installing.", "Projekty w podfolderze i programy, które po instalacji znajdują własne biblioteki."),
        ("Administrators apart", "Administratorzy osobno", "Your own builds are all you see, also as an administrator. Things of others are reached only on purpose, with <code>koval --all</code>. The panel has no list of them yet.", "Widzisz tylko własne buildy, także jako administrator. Do cudzych sięga się tylko świadomie, przez <code>koval --all</code>. Panel nie ma jeszcze ich listy."),
        ("Suggested build options", "Podpowiadanie opcji budowania", "When a C or C++ project does not build, KOVAL works out from the project\'s own files which options may help, and <code>koval</code> prints the command. The panel shows them in the report of the build.", "Gdy projekt w C lub C++ się nie buduje, KOVAL wyczytuje z jego własnych plików, które opcje mogą pomóc, a <code>koval</code> podaje gotowe polecenie. Panel pokazuje je w raporcie z budowania."),
        ("SWARog in assembly files", "SWARog w plikach asemblera", "Instructions that the processor lacks are replaced in the <code>.S</code> files of C and C++ projects. It needs a newly built image. It covers the small instructions for bits and numbers, and SSE3 to SSE4.2. AVX, Rust and assembly inside other code come later.", "W plikach <code>.S</code> projektów w C i C++ zamieniane są instrukcje, których procesor nie ma. Potrzebny jest nowo zbudowany obraz. Obejmuje to małe instrukcje do bitów i liczb oraz SSE3 do SSE4.2. AVX, Rust i wstawki w innym kodzie przyjdą później."),
        ("16-bit floats (FP16) and AMX", "Liczby 16-bitowe (FP16) i AMX", "SWARog replaces both, AMX in 64-bit programs. Every pair of 16-bit numbers was tried in the four basic operations, in two complete runs, and the <a href=\"/compat/\">single functions</a> were compared with the real instruction or Intel\'s emulator. It needs newly built images.", "SWARog zamienia jedno i drugie, AMX w programach 64-bitowych. W czterech podstawowych działaniach sprawdzono każdą parę liczb 16-bitowych, w dwóch pełnych przebiegach, a <a href=\"/pl/compat/\">pojedyncze funkcje</a> porównano z prawdziwą instrukcją albo z emulatorem Intela. Potrzebne są nowo zbudowane obrazy."),
        ("A recipe file", "Plik z przepisem", "What a project needs, in the format of <code>koval.toml</code> but given from outside: <code>koval build --recipe</code>. KOVAL can write its suggestions into one: <code>--write-recipe</code>.", "To, czego potrzebuje projekt, w formacie <code>koval.toml</code>, ale podane z zewnątrz: <code>koval build --recipe</code>. KOVAL umie zapisać w nim swoje podpowiedzi: <code>--write-recipe</code>."),
        ("The event log", "Dziennik zdarzeń", "The server writes down who did what. Everybody reads what is theirs, administrators read all of it, in the panel and with <code>koval log</code>. <code>koval log check</code> tells whether a copy of the log is whole.", "Serwer zapisuje, kto co zrobił. Każdy czyta to, co jego, a administratorzy wszystko, w panelu i przez <code>koval log</code>. <code>koval log check</code> mówi, czy kopia dziennika jest cała."),
        ("Ground for plugins", "Grunt pod wtyczki", "Folders that show the design, languages that describe themselves, and a package format with tools for authors.", "Foldery, które pokazują budowę, języki, które opisują się same, i format paczki z narzędziami dla autorów."),
    ]),
    ("done", ("Works today", "Działa dziś"), ("On the author\'s server.", "Na serwerze autora."), [
        ("Builds for one machine", "Budowanie pod konkretną maszynę", "Programs and libraries in C and C++, programs in Rust, also for 32-bit x86. Each build in its own virtual machine without a network.", "Programy i biblioteki w C i C++, programy w Ruście, także na 32-bitowe x86. Każdy build w osobnej maszynie wirtualnej bez sieci."),
        ("SWARog", "SWARog", "Code for newer processors runs on older ones: SSE3 to AVX-512, except 16-bit floats. The gaps in them were filled in four packages: the oldest ones, 512-bit integers, instructions for AI and cryptography, floating point. Random numbers and the processor number come from Linux where the instructions are missing. What builds, and how sure that is, stands on the <a href=\"/compat/\">page “Will it work?”</a>.", "Kod dla nowszych procesorów działa na starszych: od SSE3 do AVX-512, oprócz liczb 16-bitowych. Luki w nich wypełniły cztery pakiety: najstarsze braki, liczby całkowite 512-bitowe, instrukcje dla AI i kryptografii, liczby zmiennoprzecinkowe. Liczby losowe i numer procesora daje Linux, gdy brakuje do nich instrukcji. Co się buduje i jak bardzo to pewne, pokazuje strona <a href=\"/pl/compat/\">Czy zadziała?</a>."),
        ("Doctor", "Doctor", "<code>swarog doctor</code> finds instructions in a finished program that your processor cannot run.", "<code>swarog doctor</code> znajduje w gotowym programie instrukcje, których Twój procesor nie wykona."),
        ("Dry run, time travel, cache sizes", "Próba na sucho, podróż w czasie, rozmiary cache", "<code>koval plan</code> shows what a build would do, a program can be tested in the year 2038, and code can read the target\'s cache sizes.", "<code>koval plan</code> pokazuje, co zrobi build, program można sprawdzić w roku 2038, a kod może poznać rozmiary pamięci podręcznej."),
        ("Signed results, panel and command line", "Podpisane wyniki, panel i wiersz poleceń", "<code>koval verify</code> checks two post-quantum signatures. Builds and their live log are in the panel and in <code>koval</code>.", "<code>koval verify</code> sprawdza dwa podpisy postkwantowe. Buildy i ich log na żywo są w panelu i w <code>koval</code>."),
    ]),
    ("next", ("Beside the release, holding nothing up", "Obok wydania, niczego nie wstrzymuje"), ("SWARog can grow for years; the release does not wait for it.", "SWARog może rosnąć latami; wydanie na to nie czeka."), [
        ("Memory ordering and cache control", "Porządek w pamięci i czyszczenie cache", "Newer cache instructions replaced by older, stricter ones.", "Nowsze instrukcje cache zastąpione starszymi, bardziej rygorystycznymi."),
        ("Random programs every night", "Losowe programy co noc", "They catch errors that show only after the optimizer has worked on a whole program.", "Łapią błędy, które widać dopiero po optymalizacji całego programu."),
        ("CACHEPARAMS: ready loops", "CACHEPARAMS: gotowe pętle", "You say what to do with one piece of the data, the library cuts the work and finds the best size while the program runs. The <a href=\"/cacheparams/\">specification</a> is ready.", "Mówisz, co zrobić z jedną porcją danych, a biblioteka dzieli pracę i szuka najlepszego rozmiaru w czasie działania. <a href=\"/pl/cacheparams/\">Specyfikacja</a> jest gotowa."),
    ]),
    ("next", ("After v0.1.0", "Po v0.1.0"), ("", ""), [
        ("Proofs of the replacements", "Dowody zamienników", "Every way a replacement can go gets a proof, or a run over all possible inputs, where the kind of instruction allows it. The comparison with the real instruction stays, and the page <a href=\"/compat/\">Will it work?</a> will tell the four levels of certainty apart. A trial with 20 rules runs beside the release work. We do not promise 100%.", "Każda droga, którą może pójść zamiennik, dostaje dowód albo sprawdzenie wszystkich możliwych danych, tam gdzie rodzaj instrukcji na to pozwala. Porównanie z prawdziwą instrukcją zostaje, a strona <a href=\"/pl/compat/\">Czy zadziała?</a> pokaże osobno cztery stopnie pewności. Próba z 20 regułami idzie obok prac nad wydaniem. Stu procent nie obiecujemy."),
        ("Several identity providers at once", "Kilku dostawców tożsamości naraz", "And sending the event log to another computer.", "A także wysyłanie dziennika zdarzeń na inny komputer."),
        ("Screens for plugins", "Ekrany wtyczek", "The panel and <code>koval</code> draw them from what a plugin says it can do.", "Panel i <code>koval</code> rysują je z tego, co wtyczka mówi, że potrafi."),
        ("More in the panel", "Więcej w panelu", "Starting a build, with a dry run first; the files and signatures of a result, and what SWARog replaced. The command line can start a build already: <code>koval build</code>.", "Uruchomienie builda, najpierw na sucho; pliki i podpisy wyniku oraz to, co zamienił SWARog. Wiersz poleceń już umie uruchomić build: <code>koval build</code>."),
        ("Guard for finished programs", "Guard dla gotowych programów", "And help with updating a vulnerable dependency, after you have seen the difference.", "A także pomoc w aktualizacji podatnej zależności, gdy obejrzysz różnicę."),
        ("Programs that should not run on an Eee PC", "Programy, które nie powinny działać na Eee PC", "First a BitNet language model, with real times and proof that the results are right.", "Najpierw model językowy BitNet, z prawdziwymi czasami i dowodem, że wyniki są poprawne."),
        ("More for SWARog", "Więcej dla SWARoga", "Rounding modes, a search for wrong results in old AMD instructions with a second emulator, and on request only: atomic operations and Key Locker without its protection.", "Tryby zaokrąglania, szukanie złych wyników w starych instrukcjach AMD z drugim emulatorem, a tylko na życzenie: operacje atomowe i Key Locker bez jego ochrony."),
        ("CACHEPARAMS from the disk to the processor", "CACHEPARAMS od dysku do procesora", "A start from the measurement of your machine, for which you choose the time: a few seconds, about 30 seconds, or at most 5 minutes. Then matrices and images, data larger than RAM, and as an experiment packed data.", "Start z pomiaru Twojej maszyny, którego czas wybierasz: kilka sekund, około 30 sekund albo najwyżej 5 minut. Potem macierze i obrazy, dane większe niż RAM, a na próbę dane spakowane."),
        ("Installer creator, catalogue of blocks", "Kreator instalatorów, katalog klocków", "Put together in the panel.", "Składane w panelu."),
        ("Zig and the Linux kernel", "Zig i jądro Linuksa", "As plugins.", "Jako wtyczki."),
        ("Experiment: Emu64", "Eksperyment: Emu64", "64-bit code on a 32-bit processor.", "64-bitowy kod na 32-bitowym procesorze."),
    ]),
]


def pages():
    """{path below the site: text}; what works today stands first."""
    files = {}
    order = sorted(G, key=lambda g: ("done", "branch").index(g[0]) if g[0] in ("done", "branch") else 2)
    for l, p in enumerate(F.PREFIX):
        t = lambda en, pl: (en, pl)[l]
        title = t("Roadmap", "Roadmapa")
        desc = t("What in KOVAL and SWARog works, what is being built, and what comes next." if F.RELEASE else "What in KOVAL and SWARog works, what is being built, and what comes before the first release.",
                 "Co w KOVAL‑u i SWARogu działa, co powstaje i co będzie dalej." if F.RELEASE else "Co w KOVAL‑u i SWARogu działa, co powstaje i co jeszcze przed pierwszym wydaniem.")
        out = ['<section class="k-title">', "<h1>%s</h1>" % F.cut(title), '<p class="lead">%s</p>' % desc, '<p class="dim">%s</p>' % t(
            'As of <time datetime="%s">%s</time>. The order may change, and there are no dates.' % (DATE[2], DATE[0]),
            'Stan na <time datetime="%s">%s</time>. Kolejność może się zmienić, terminów nie podajemy.' % (DATE[2], DATE[1])),
            '<ul class="states">%s</ul>' % "".join('<li><span class="pill pill-%s">%s</span> %s</li>' % (k, name[l], text[l]) for k, (name, text) in STATES.items()), "</section>"]
        for state, name, text, items in order:
            out += ["", '<section class="stage stage-%s">' % state, "<h2>%s</h2>" % name[l]] + (["<p>%s</p>" % text[l]] if text[l] else []) + ['<ul class="steps">']
            for it in items:
                st, *it = it if len(it) == 5 else (state, *it)
                out.append('  <li><b>%s</b> <span class="pill pill-%s">%s</span><br><span>%s</span></li>' % (it[l], st, STATES[st][0][l], it[2 + l]))
            out += ["</ul>", "</section>"]
        out += ["", '<section><p>%s<a href="%s/blob/dev/docs/roadmap.md">docs/roadmap.md</a>.</p></section>' % (t(
            "The full list with the technical details: ", "Pełna lista ze szczegółami technicznymi, po angielsku: "), F.REPO)]
        files[(p + "/roadmap/index.html").lstrip("/")] = F.page(l, "/roadmap/", "%s - KOVAL" % title, desc, "\n".join(out))
    return files


if __name__ == "__main__":
    check = "--check" in sys.argv
    old = F.write(pages(), check)
    if check and old:
        sys.exit("not current: %s; run python3 -I site/pages/roadmap.py" % ", ".join(old))
