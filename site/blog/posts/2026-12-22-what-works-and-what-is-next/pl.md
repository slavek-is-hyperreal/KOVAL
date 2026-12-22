---
title: Co już działa, co jest w toku i co dalej
author: Sławek Majcher
date: 2026-12-22
time: 23:40
summary: Stan KOVAL i SWARoga pod koniec grudnia: cztery znane projekty, cichy błąd w obliczeniach, zgłoszenie do LLVM i praca nad 32-bitowymi komputerami.
tags: koval, swarog, status
---

To krótki przegląd stanu prac. Wydania jeszcze nie ma. To, co jest w części „Co już działa”, znajduje się w gałęzi `main`. Reszta jest w budowie i może się zmienić.

## Co już działa

- **Większe projekty.** Serwer buduje llama.cpp, whisper.cpp, zstd i OpenBLAS bez zmian w ich źródłach. Dwa ostatnie wymagają opcji w ustawieniach budowania. Wynikiem może być też biblioteka C albo C++, a nie tylko program.
- **Tabele instrukcji.** Strona [Zgodność](/pl/compat/) pokazuje funkcje x86 dla Rusta, C i C++ oraz ich stan na pięciu procesorach. Przy C jest ich 6775. Zależnie od procesora można użyć od 62% do 65%.
- **Pomiar pamięci podręcznej.** Program pomiarowy potrafi sprawdzić na docelowej maszynie, jak szybkie są kolejne poziomy pamięci.

## Błąd, który niczego nie zgłaszał

SWARog dzieli szerokie wektory na kawałki, liczy każdy osobno i skleja wynik. Przy czterech lub więcej kawałkach sklejanie brało złą długość. Program się budował i działał, ale część liczb była zła. Tak było na przykład przy dodawaniu 32 liczb połówkowej precyzji na procesorze Core 2.

Błąd jest naprawiony. Doszedł test, który go wykrywa, i sprawdzanie poprawności kodu po każdej zamianie. Taki błąd jest gorszy od awarii, bo sam się nie pokazuje. Dlatego zamienniki są porównywane z prawdziwą instrukcją, a testy próbuje się oszukać celowo zepsutym kodem.

## Zgłoszenie do LLVM

Przy testach wyszło, że narzędzie `llc` z LLVM wywala się albo zużywa całą pamięć, gdy w programie dla 32-bitowego x86 pojawi się funkcja istniejąca tylko w trybie 64-bitowym. Zgłoszenie jest publiczne: [llvm-project#255421](https://github.com/llvm/llvm-project/issues/255421). Ma etykietę `confirmed`, czyli błąd został potwierdzony. Na poprawkę jeszcze czeka.

## Co jest w toku

- **Więcej zamienników.** Powstają cztery paczki: SSE3, SSSE3 i AVX, 512-bitowe operacje na liczbach całkowitych, 512-bitowe na ułamkach oraz instrukcje do sieci neuronowych i szyfrów. Pierwsza i ostatnia są napisane i przechodzą testy osobno. Teraz są sprawdzane razem.
- **C i C++ na 32-bitowe x86.** Pierwszy mały program zbudował się w maszynie wirtualnej. Większe projekty dopiero czekają na próbę.
- **BitNet na Eee PC.** To próba uruchomienia modelu językowego na netbooku z procesorem Celeron M 900 MHz i 1 GB pamięci. Nie wiadomo jeszcze, czy się uda ani jak wolno będzie działał.

## Co dalej

Po tych pracach przychodzi kolej na KOVAL Guard. Ma on porównywać dokładne wersje zależności z publicznymi bazami znanych luk. Ostrzeże przed budowaniem, a także później, gdy nowa luka dotyczy czegoś, co już zostało zbudowane. Nie będzie to obietnica, że program jest bezpieczny. Potem zostają kolejne projekty do sprawdzenia i pierwsze wydanie, `v0.1.0`. Daty nie ma. Pełna lista jest na [roadmapie](/pl/roadmap/), a kod w [repozytorium](https://github.com/slavek-is-hyperreal/KOVAL).
