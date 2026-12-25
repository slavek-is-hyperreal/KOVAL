---
title: Kreator, dwa języki i spór z emulatorem Intela
author: Sławek Majcher
date: 2026-12-25
time: 06:10
summary: Co doszło w KOVAL i SWARogu przez trzy dni: instalacja krok po kroku, sprawdzanie podpisów, inny wynik na prawdziwym Xeonie niż w emulatorze i przebudowa pod wtyczki.
tags: koval, swarog, status
---

Wydania `v0.1.0` jeszcze nie ma. To, co jest w pierwszych dwóch częściach, znajduje się w gałęzi `main`. Przebudowa z ostatniej części dopiero powstaje.

## Co doszło

- **Kreator instalacji.** Prowadzi przez postawienie serwera krok po kroku i zakłada pierwsze konto z drugim składnikiem logowania.
- **Polski i angielski.** Program `koval`, instalator i program badający komputer mówią w obu językach. Wyjście `--json`, z którego korzystają inne programy, ma jedną postać.
- **Podpisy sprawdzane przy pobieraniu.** `koval` porównuje sumę kontrolną i podpis pobranego programu. Klucz podpisu można też unieważnić.
- **Skan każdego wyniku na x86.** Serwer sprawdza, czy gotowy program nie zawiera instrukcji, których docelowy procesor nie zna. Gdy czegoś nie udało się sprawdzić, mówi o tym wprost.
- **Restart serwera.** Zadania czekające w kolejce go przeżywają, a przerwane kończą się jasnym komunikatem.
- **Więcej AVX-512 w SWARogu.** Doszły odczyt i zapis rozproszonych danych (gather i scatter), łączone mnożenie z dodawaniem w różnych trybach zaokrąglania oraz instrukcje BF16.

## Emulator mówi jedno, procesor drugie

Zamienniki SWARoga są co noc porównywane z emulatorem Intel SDE. Od dziś to porównanie musi też przejść, zanim ruszy gałąź `main`.

Przy liczbach 16-bitowych (FP16) emulator okazał się jednak złym wzorcem. Chodzi o mnożenie zera przez nieskończoność z dodaniem NaN, czyli wartości „to nie jest liczba”. Prawdziwy Xeon zwraca NaN, który był dodawany. SDE 10.17 zwraca swój domyślny NaN. Zgłoszenie jest na [forum Intela](https://community.intel.com/t/xeon-avx512-fp16-0-infinity-nan-in-vfmadd-ph-sh-returns-the-addends-nan-but-intel-sde-10-17-returns-the-default-nan/147080/1) i na razie nie ma odpowiedzi.

To rzadki przypadek, ale wniosek jest ogólny. SDE, gdy tylko może, oddaje instrukcje prawdziwemu procesorowi. Ten sam test potrafi więc dać inny wynik na innym komputerze. Gdy emulator i procesor się różnią, rozstrzyga procesor.

## Co jest w toku

KOVAL jest dzielony na małe jądro, któremu wszyscy muszą ufać, i na wtyczki. Rust, C i C++, SWARog oraz sprawdzanie instrukcji mają być takimi samymi wtyczkami jak te napisane przez kogoś innego. Każda będzie podpisana.

Zmienia się też logowanie. Ma działać z dowolnym dostawcą zgodnym z OpenID Connect, nie tylko z Keycloakiem. Role ustawi się w jednym pliku. Niebezpieczne czynności administratora potwierdzi osobny składnik samego KOVAL, niezależny od dostawcy.

Do tego dochodzą testy całych budowań w maszynach wirtualnych na GitHubie. Dziś ruszyły po raz pierwszy i jeszcze nie są zielone.

Daty wydania nie ma. Plan jest na [roadmapie](/pl/roadmap/), a kod w [repozytorium](https://github.com/slavek-is-hyperreal/KOVAL).
