---
title: koval plan, rozmiary cache i test w roku 2038
author: Sławek Majcher
date: 2026-12-22
time: 10:00
summary: Zobacz, co zrobiłoby budowanie, zanim je uruchomisz, przekaż kodowi rozmiary pamięci podręcznej i sprawdź program z zegarem ustawionym na 2038 rok.
tags: koval, cli, testing
---

Trzy nowe funkcje KOVAL odpowiadają na trzy pytania: co zrobi serwer, jaką pamięć podręczną ma docelowa maszyna i czy program będzie działał za kilkanaście lat. Wydania jeszcze nie ma i potrzebny jest własny serwer KOVAL. Rozmiary pamięci podręcznej i test czasu są w gałęzi `main`, a `koval plan` na razie tylko w `dev`.

## koval plan

`koval plan` to próba na sucho. Pokazuje, co by się stało, i niczego nie buduje.

```
koval plan https://github.com/you/project \
    --profile hardware.json
```

Plik `hardware.json` to opis, który program pomiarowy zapisuje na docelowej maszynie. Odpowiedź pokazuje dokładny commit, sposób budowania, każdą flagę kompilatora razem z regułą, z której wynika, czy może zostać użyty SWARog i czy wynik jest już w pamięci serwera. Serwer pobiera źródła, ale nie uruchamia żadnego kodu projektu. Ostrzega, gdy już po źródłach widać, że budowanie się nie uda. Inne błędy wyjdą dopiero przy prawdziwym budowaniu. Z opcją `--json` to samo dostają skrypty.

## Rozmiary pamięci podręcznej jako stałe

Kod, który przetwarza dane porcjami, musi dobrać ich rozmiar. Po dodaniu tych linii do `koval.toml` KOVAL przekazuje do budowania rozmiary pamięci podręcznej docelowego procesora:

```
[cache]
defines = true
```

C i C++ dostają makra takie jak `CACHEPARAMS_L2_BYTES`, a Rust zmienne środowiskowe o tych samych nazwach. Wartość, której program pomiarowy nie zna, jest pomijana, więc kod musi mieć własną domyślną. Funkcja jest domyślnie wyłączona. Makefile, który nadpisuje `CFLAGS`, gubi te makra. Na procesorach z różnymi rodzajami rdzeni odczytywany jest tylko pierwszy. Nazwy pochodzą z [CACHEPARAMS](/pl/cacheparams/), szkicu konwencji, z której mogą korzystać także inne narzędzia. Zysk zależy od programu, więc ten wpis nie podaje żadnej liczby.

## Podróż w czasie

Licznik czasu zapisany jako 32-bitowa liczba ze znakiem przepełni się 19 stycznia 2038 roku. KOVAL może uruchomić zbudowany program z zegarem maszyny wirtualnej ustawionym na tę chwilę:

```
[time_travel]
run = ["mytool", "--self-test"]
at = ["y2038", "y2038-after"]
```

Program działa raz z prawdziwym czasem i po razie dla każdej wybranej chwili. `y2038` startuje 7 sekund przed przepełnieniem, a `y2038-after` już po nim. Jeśli dziś program przechodzi, a wtedy nie, budowanie kończy się błędem `KV-B0007`. Po ustawieniu `on_failure = "warn"` zostaje tylko ostrzeżenie.

Ważny warunek: test zalicza kod wyjścia 0. Program sam musi sprawdzić coś, co zależy od czasu. Program, który tylko wypisuje swoją wersję, przejdzie w każdym roku. Są też gotowe ustawienia dla roku 2036 (format czasu NTP) i 2106 (32-bitowe sekundy bez znaku).

Szczegóły są w dokumentacji [wiersza poleceń](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/docs/cli.md) i pliku [koval.toml](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/docs/koval-toml.md).
