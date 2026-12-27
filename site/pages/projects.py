# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The projects that were built to see how far KOVAL gets (imported by compat.py). Kept by hand:
update DATE with it. The set of 20 is a measure, not a target: no project gets rules of its own.
Every entry says why it builds or not as a general cause, one that other projects share."""

DATE = ("25 December 2026", "25 grudnia 2026")

# (name and version or commit, language, general cause in English, in Polish)
AS_IS = [
    ("llama.cpp b068191", "C++", "Parts of its code use instructions that the processor lacks; SWARog replaced them.",
     "Część kodu używa instrukcji, których procesor nie ma; zamienił je SWARog."),
    ("xxHash e626a72", "C", "The same: SWARog replaced its AVX2 and AVX-512 code.", "Tak samo: SWARog zamienił jego kod AVX2 i AVX-512."),
    ("zstd f8745da", "C", "It has a file in assembly with BMI2 instructions. In the development branch SWARog replaces such instructions in assembly too. Built with a test image.",
     "Ma plik w asemblerze z instrukcjami BMI2. W gałęzi roboczej SWARog zamienia takie instrukcje także w asemblerze. Zbudowany na próbnym obrazie."),
    ("whisper.cpp 96ec4d9", "C++", "An ordinary CMake project; everything it needs is in its source.", "Zwykły projekt CMake; wszystko, czego potrzebuje, ma w źródłach."),
    ("lz4 ebb370c, brotli eb91887, SQLite 0587294", "C", "Ordinary C without code for one processor only; everything needed is in the source.",
     "Zwykły C bez kodu tylko na jeden procesor; wszystko, co potrzebne, jest w źródłach."),
    ("libjpeg-turbo a09e168", "C", "Its programs looked for their library in a system folder. KOVAL now makes programs of CMake projects look beside themselves first.",
     "Jego programy szukały swojej biblioteki w folderze systemowym. Teraz programy z projektów CMake szukają jej najpierw obok siebie."),
    ("OpenBLAS e016600", "C", "Builds, but only as a static library, and it asks the processor of the server instead of your profile. For another computer it needs an option.",
     "Buduje się, ale tylko jako biblioteka statyczna, i pyta o procesor serwera, a nie Twojego komputera. Na inny komputer potrzebuje opcji."),
    ("hexyl 0.17.0", "Rust", "An ordinary Cargo project.", "Zwykły projekt Cargo."),
    ("ripgrep 496a9db, fd d5e5384, bat 61398f0", "Rust", "Builds with a warning: it carries AVX2 code beside the ordinary one and chooses while it runs, and KOVAL cannot prove every one of these choices yet.",
     "Buduje się z ostrzeżeniem: obok zwykłego kodu ma kod AVX2 i wybiera w czasie działania, a KOVAL nie umie jeszcze udowodnić każdego takiego wyboru."),
]
WITH_OPTIONS = [
    ("BLIS e8566eb", "C", "Its configure script wants the name of a processor family.", "Jego skrypt configure żąda nazwy rodziny procesorów."),
    ("ncnn 404c75f", "C++", "It builds a copy of its code for every kind of processor and chooses while it runs. Without options the result became too large. Options leave the other copies out.",
     "Buduje kopię kodu dla każdego rodzaju procesora i wybiera w czasie działania. Bez opcji wynik był za duży. Opcje pomijają pozostałe kopie."),
    ("x265 b81f650", "C++", "The project lies in a subfolder, which has to be named, and it does not install its own shared library, so a second option builds it in.",
     "Projekt leży w podfolderze, który trzeba podać, i nie instaluje własnej biblioteki współdzielonej, więc druga opcja wbudowuje ją w program."),
]
NOT_YET = [
    ("curl 43f2ebf", "C", "The build image lacks development packages, first of all OpenSSL. Without encryption it builds, but we do not count that.",
     "W obrazie do budowania brakuje pakietów deweloperskich, przede wszystkim OpenSSL. Bez szyfrowania się buduje, ale tego nie liczymy."),
    ("dav1d 0218c8d", "C", "It needs the build tool Meson, which is not there yet.", "Wymaga narzędzia Meson, którego jeszcze nie ma."),
    ("FFTW 7184fc7", "C", "Its git repository lacks files that its authors generate only for a release.", "W jego repozytorium git nie ma plików, które autorzy generują dopiero do wydania."),
    ("BitNet 0b341e5", "C++", "It compiles to the end, but its own installation step asks for a file that was never made. Built by hand with SWARog it works: 11.3 tokens a second on a processor without AVX2 with the faster option that rounds twice (fma-unfused), about 2 with exact arithmetic.",
     "Kompiluje się do końca, ale jego własny krok instalacji szuka pliku, który nigdy nie powstał. Zbudowany ręcznie ze SWARogiem działa: 11,3 tokena na sekundę na procesorze bez AVX2 z szybszą opcją, która zaokrągla dwa razy (fma-unfused), około 2 z dokładną arytmetyką."),
]


# Built on 21 to 23 December 2026, before the set of 20, partly with an earlier version of the server.
EARLIER = [
    ("regex, memchr, sha2, crc32fast", "Rust", "Libraries: they were built with SWARog inside a test program.", "Biblioteki: zbudowano je ze SWARogiem wewnątrz programu testowego."),
    ("hexyl 0.17.0", "Rust", "Built and installed with one command, in a test.", "Zbudowany i zainstalowany jednym poleceniem, w teście."),
    ("lz4 1.10.0", "C", "Built also for a 32-bit processor.", "Zbudowany także na procesor 32-bitowy."),
]


def many(rows):
    return sum(len(r[0].split(", ")) for r in rows)


assert many(AS_IS) + many(WITH_OPTIONS) + many(NOT_YET) == 20
