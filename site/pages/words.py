# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The hard words of the site, explained once for all pages (imported by frame.py and pages.py).

In a text write {{?instruction:processor instruction}}: the first time on a page the words get a "?" that opens the
explanation, later ones stay plain. It is a <details>, so it needs no script. Not in headings, links or summaries.
The page /words/ shows all of them. "more" is only on that page.
"""
# key -> per language: the question (also read aloud on the "?"), the short explanation, more for the page of words
WORDS = {
    "instruction": (
        ("What is a processor instruction?",
         "One single move that a processor knows: add two numbers, compare them, copy one to another place. A program is a very long list of such moves. Newer processors know more of them.",
         "Think of a dance. An old dancer knows the simple steps, a young one also knows a turn that does three steps at once. If the music asks for that turn, the old dancer would have to stop. SWARog writes the turn out as several simple steps."),
        ("Co to jest instrukcja procesora?",
         "Jeden ruch, który procesor umie wykonać: dodać dwie liczby, porównać je, przenieść w inne miejsce. Program to bardzo długa lista takich ruchów. Nowsze procesory znają ich więcej.",
         "Jak w tańcu. Stary tancerz zna proste kroki, młody zna też obrót, który robi trzy kroki naraz. Gdy muzyka zażąda obrotu, stary musiałby stanąć. SWARog rozpisuje ten obrót na kilka prostych kroków.")),
    "extension": (
        ("What is an extension such as AVX2 or SSE4.2?",
         "A set of new moves that processors learned together, in one year. AVX2, for example, came in 2013. A program that asks for AVX2 stops on an older processor.",
         "Like a new chapter in a cookbook: whoever has only the old edition cannot cook from it. The name tells which chapter a program needs."),
        ("Co to jest rozszerzenie, na przykład AVX2 albo SSE4.2?",
         "Zestaw nowych ruchów, których procesory nauczyły się razem, w jednym roku. AVX2 pojawiło się na przykład w 2013. Program, który chce AVX2, na starszym procesorze staje.",
         "Jak nowy rozdział w książce kucharskiej: kto ma stare wydanie, nic z niego nie ugotuje. Nazwa mówi, którego rozdziału potrzebuje program.")),
    "function": (
        ("What is a function here?",
         "A name by which a programmer asks for a special instruction, for example <code>_mm_shuffle_epi8</code>. Programmers call it an intrinsic. Several functions can lead to the same instruction.",
         "Like dishes on a menu: two names may well come out of the same pan. That is why there are more functions than instructions."),
        ("Co to jest tutaj funkcja?",
         "Nazwa, którą programista prosi o specjalną instrukcję, na przykład <code>_mm_shuffle_epi8</code>. Programiści mówią na nią intrinsic. Kilka funkcji może prowadzić do tej samej instrukcji.",
         "Jak dania w karcie: dwie nazwy mogą wyjść z tej samej patelni. Dlatego funkcji jest więcej niż instrukcji.")),
    "replacement": (
        ("What is a replacement?",
         "Several old instructions that together do what one missing instruction does. SWARog, a part of KOVAL, puts them in while the program is being built. They are slower than the real one, but the program runs.",
         "No screwdriver at hand? A knife does it too, only it takes a few moves more. The screw ends up just as tight, and that is what we check."),
        ("Co to jest zamiennik?",
         "Kilka starych instrukcji, które razem robią to, co jedna brakująca. Wstawia je SWARog, część KOVAL-a, gdy program się buduje. Są wolniejsze od prawdziwej, ale program działa.",
         "Nie ma śrubokręta? Nożem też się da, tylko trzeba kilku ruchów więcej. Śruba ma być dokręcona tak samo i właśnie to sprawdzamy.")),
    "emulator": (
        ("What is an emulator?",
         "A program that pretends to be another processor. Intel’s emulator plays processors that we do not have. It is slow, and it can be wrong; then the real processor decides.",
         "Like a flight simulator: good for practice, but in the end the aeroplane is right."),
        ("Co to jest emulator?",
         "Program, który udaje inny procesor. Emulator Intela gra procesory, których nie mamy. Jest powolny i może się mylić; wtedy rozstrzyga prawdziwy procesor.",
         "Jak symulator lotu: dobry do ćwiczeń, ale w razie czego rację ma samolot.")),
    "bits": (
        ("What do 32-bit and 64-bit mean?",
         "How long a number a processor takes in one bite. PCs from about 2003 on are mostly 64-bit, small netbooks and older ones often 32-bit. A 64-bit program does not run on a 32-bit processor.",
         "Like the width of a road: on the wide one twice as much passes at once, but a wide lorry does not fit on the narrow one. Whether yours is 64-bit is shown by the letters <code>lm</code> in the line “Flags” of <code>lscpu</code>."),
        ("Co znaczy 32-bitowy i 64-bitowy?",
         "Jak długą liczbę procesor bierze na jeden kęs. Pecety od około 2003 roku są przeważnie 64-bitowe, małe netbooki i starsze często 32-bitowe. Program 64-bitowy nie ruszy na procesorze 32-bitowym.",
         "Jak szerokość drogi: szeroką przejedzie naraz dwa razy więcej, ale szeroka ciężarówka nie zmieści się na wąskiej. Czy Twój jest 64-bitowy, mówią litery <code>lm</code> w wierszu „Flagi” w <code>lscpu</code>.")),
    "sure": (
        ("What does “sure” mean here?",
         "The processor has the instruction itself, or we built the replacement for this processor and compared its result with that of the real instruction, bit by bit, and it was the same. We compared samples and special cases, not every possible number, so it is a test and not a proof.",
         "Like a scale checked with a set of weights: if it is right for all of them we trust it, although nobody has weighed everything in the world."),
        ("Co tu znaczy „pewne”?",
         "Procesor sam ma tę instrukcję albo zbudowaliśmy zamiennik dla tego procesora, porównaliśmy jego wynik z wynikiem prawdziwej instrukcji, bit po bicie, i był taki sam. Porównaliśmy próbki i przypadki szczególne, a nie każdą możliwą liczbę, więc to test, a nie dowód.",
         "Jak waga sprawdzona zestawem odważników: jeśli zgadza się na wszystkich, ufamy jej, choć nikt nie zważył całego świata.")),
    "source": (
        ("What is source code?",
         "The program as people write it, as text. A computer cannot run it like that yet; it has to be built first. The source of many programs is open to everybody.",
         "The recipe, not the cake. Whoever has the recipe can bake the cake for their own oven."),
        ("Co to jest kod źródłowy?",
         "Program w postaci, w jakiej piszą go ludzie, czyli tekst. Komputer jeszcze go tak nie uruchomi, najpierw trzeba go zbudować. Źródła wielu programów są otwarte dla wszystkich.",
         "Przepis, a nie ciasto. Kto ma przepis, upiecze ciasto we własnym piekarniku.")),
    "build": (
        ("What does it mean to build a program?",
         "To turn the source code into a file that a processor can run. A program called a compiler does that. While it works it can fit the result to one particular processor, and that is what KOVAL is about.",
         "Like a tailor: the same pattern can become a suit off the peg or one made to measure."),
        ("Co to znaczy zbudować program?",
         "Zamienić kod źródłowy w plik, który procesor potrafi uruchomić. Robi to program zwany kompilatorem. Może przy tym dopasować wynik do jednego konkretnego procesora i właśnie o to chodzi w KOVAL-u.",
         "Jak u krawca: z tego samego wykroju może wyjść garnitur z wieszaka albo na miarę.")),
    "assembly": (
        ("What is assembly?",
         "A way of writing a program in which a person names every single instruction. It is rare, but the fastest parts of programs that handle films or encryption are often written like that.",
         "Usually you tell the taxi driver the address. In assembly you say: left, right, stop, go. More work, and it only fits this one town."),
        ("Co to jest asembler?",
         "Sposób pisania programu, w którym człowiek podaje każdą instrukcję z nazwy. Rzadki, ale najszybsze części programów do filmów albo szyfrowania często powstają właśnie tak.",
         "Zwykle taksówkarzowi podaje się adres. W asemblerze mówi się: w lewo, w prawo, stój, jedź. Więcej roboty i pasuje tylko do tego jednego miasta.")),
}
