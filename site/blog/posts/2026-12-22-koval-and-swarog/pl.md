---
title: Czym są KOVAL i SWARog i po co powstały
author: Sławek Majcher
date: 2026-12-22
time: 08:08
summary: Serwer, który buduje program pod maszynę, na której ma działać, oraz przebieg kompilatora zastępujący instrukcje, których starszy procesor nie ma.
tags: koval, swarog
---

Gotowe wydanie programu zwykle musi działać na wielu komputerach. Korzysta więc tylko z tego, co mają wszystkie. Nowszy procesor albo większa pamięć podręczna pozostają częściowo niewykorzystane. Pomaga kompilacja na docelowym komputerze, ale wtedy to on musi wykonać całe budowanie.

## KOVAL

KOVAL to serwer budujący programy. Na docelowej maszynie uruchamia się mały program pomiarowy. Opisuje on możliwości procesora, pamięci podręczne, pamięć, dyski i kartę graficzną. Serwer zamienia ten opis na flagi kompilatora, pobiera źródła i buduje program. Każde budowanie działa w osobnej mikromaszynie Firecracker bez sieci. Wynik wraca na docelową maszynę. Obsługiwane są projekty w Ruście oraz w C i C++ (CMake, autotools, zwykły Makefile). Gotowy wynik może zostać podpisany dwoma algorytmami postkwantowymi (ML-DSA-87 i SLH-DSA), a polecenie `koval verify` sprawdza podpisy.

Przykład z pomiaru to llama.cpp b13418 na procesorze Intel Core i5-3450, uruchomiony przez `llama-bench -t 4` na trójkowym modelu 1,5B. Oficjalny plik z wydania dla tego procesora przetwarzał około 9,1 tokenu na sekundę przy wczytywaniu promptu i 6,5 przy generowaniu. Wersja zbudowana przez KOVAL osiągała około 21,9 i 13,3. Na czterech promptach dała wynik identyczny co do bajtu. Zysk pochodzi głównie z nowszego kompilatora (GCC 14.2 zamiast 11.4), a nie ze specjalnych instrukcji procesora. Szczegóły są w [opisie pomiaru](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/docs/results-llama-cpp-2026-12.md).

## SWARog

Część kodu ma szybką ścieżkę tylko dla nowszych instrukcji, na przykład AVX2. Na starszym procesorze taki program kończy się błędem albo korzysta z wolnego kodu zastępczego. SWARog to przebieg w kompilatorze LLVM. Zastępuje każdą brakującą instrukcję ciągiem instrukcji, które procesor potrafi wykonać. Źródła projektu zostają bez zmian. Gdy SWARog nie ma zamiennika, kończy pracę błędem. KOVAL może go użyć w projektach w C, C++ i Ruście, których build nie pasuje do docelowego procesora.

Zamiennik jest porównywany z prawdziwą instrukcją. Ten sam program testowy działa raz z oryginalnymi instrukcjami w emulatorze Intela (SDE), a raz w wersji dla starszego procesora. Wyniki muszą być identyczne. Testy przechodzą z LLVM 18, 19 i 23.

Przykład to BitNet b1.58 2B-4T, model językowy Microsoftu z wagami po 1,58 bita, na procesorze Intel Core i5-3450 z 2012 roku. Ten procesor ma AVX, ale nie ma AVX2. Zwykła wersja programu Microsoftu uruchamiała się, lecz wypisywała same znaki zapytania. Zbudowana kompilatorem clang ze SWARogiem, bez zmian w źródłach projektu, dała na czterech promptach ten sam tekst co wersja AVX2 w emulatorze Intela. Przy dokładnych obliczeniach generuje około 2 tokenów na sekundę. Włączany ręcznie tryb `fma-unfused` osiąga około 11, ale zaokrągla dwa razy zamiast raz, więc jego wyniki mogą się nieco różnić. Szczegóły są w [opisie testu BitNet](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/docs/results-bitnet-2026-12.md).

Był też test na prawdziwym starym sprzęcie: Celeron M 900 MHz z rodziny Pentium M, bez SSE3. Uruchomiono na nim 84 pliki testowe (28 programów, każdy zbudowany trzema wersjami LLVM). Wszystkie dały wyniki identyczne co do bajtu z zapisanymi w emulatorze. Test wykonano 20 grudnia na wcześniejszym stanie kodu i nie mierzył szybkości.

## Ograniczenia i stan prac

SWARog obsługuje tylko x86. AVX-512 jest pokryte częściowo. Nie widzi ręcznie pisanego asemblera. Kod zastępczy bywa wyraźnie wolniejszy od oryginalnej instrukcji.

KOVAL nie ma jeszcze żadnego wydania i nie działa jako publiczna usługa. Źródła są w [repozytorium](https://github.com/slavek-is-hyperreal/KOVAL) na licencji MIT. Nowe zmiany trafiają najpierw do gałęzi `dev`.
