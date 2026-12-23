---
title: Mamo, chcę komputer do LLM-ów
author: Sławek Majcher
date: 2026-12-23
time: 15:55
summary: Laptop mojej mamy ze strychu, procesor 900 MHz bez SSE3 i model językowy. Jedno słowo co kilka sekund, za to tekst dokładnie taki jak na szybszym komputerze.
tags: swarog, bitnet, eee-pc
---

– Mamo, chcę komputer do LLM-ów!

– Mamy komputer do LLM-ów w domu.

Komputer do LLM-ów w domu:

![Netbook Eee PC z włączonym programem. Na ekranie: procesor Celeron M 900 MHz, 989 MB pamięci, zdanie „Once upon a time, a small computer” dopisane przez model i pomiar: 20 tokenów, 7,5 s na token, 2 minuty 51 sekund.](/img/blog/eee-pc-bitnet.jpg)

Ten komputer to Eee PC. Kupiła go moja mama jako lekki laptop, żeby móc pracować na nim w szkole. Był jednak słaby nawet jak na rok produkcji i tak naprawdę w miarę działał na nim tylko XP. Gdy strony WWW zaczęły się zacinać, trafił na półkę, a potem do pudła na strychu.

Bateria umarła (cud, że Li-Ion nie poszedł tropem [starej reklamy Apple](https://www.youtube.com/watch?v=lLJtqwNZO84): burn, baby, burn, disco inferno), ale była WYMIENIALNA (wink, wink do obecnych producentów), więc komputer działa. Chciałem go do czegoś wykorzystać, choćby jako zwykły odtwarzacz Spotify. Zderzyłem się ze ścianą: brak wsparcia, a do tego Chrome, który potrzebuje instrukcji, których wcale potrzebować nie musi.

Wtedy się wkurzyłem. Postanowiłem pokazać, że nawet LLM-a na tym odpalę.

Uczciwie: laptop ma procesor Celeron M 900 MHz i 1 GB pamięci, a zna tylko SSE i SSE2. Program na ekranie to bitnet.cpp Microsoftu. Jego szybki kod jest napisany pod AVX2, którego ten procesor nie ma.

Ja napisałem początek zdania: „Once upon a time, a small computer”. Model dopisał: „was given a new purpose”. Mały komputer dostał nowe zadanie.

## Jak to działa

Ten sam szybki kod zbudowany bez SWARoga kończy się tu od razu błędem nieznanej instrukcji. [SWARog](https://github.com/slavek-is-hyperreal/KOVAL) działa w trakcie kompilacji: każdą instrukcję, której procesor nie zna, zamienia na ciąg takich, które zna. Źródła programu zostały bez zmian. Zamiany trafiły w 1794 miejsca w kodzie.

Najważniejsze jest to, że wynik się nie zmienia. W dwóch próbach po 64 tokeny netbook napisał co do bajtu to samo co komputer z procesorem Core i5.

## Jak szybko

Wolno. Token to słowo albo jego kawałek.

| Model | Rozmiar pliku | Czas na token |
|---|---|---|
| Falcon-E 1B | 666 MB | ok. 7,5 s |
| Falcon-E 1B, tryb szybszy | 666 MB | ok. 5,2 s |
| BitNet 2B | 1188 MB | ok. 35 s |

Tryb szybszy zaokrągla w obliczeniach dwa razy zamiast raz, więc przy niektórych pytaniach tekst wychodzi inny. Ostatni model jest większy niż cała pamięć tego komputera, więc jego części są ciągle doczytywane z dysku. Też działa, ale sprawdzone było tylko 6 tokenów. To pojedyncze pomiary, a nie średnie z wielu prób.

To, co widać na zdjęciu, czyli 20 tokenów, zajęło 2 minuty i 51 sekund. Do rozmowy się to nie nadaje.

## Co z tego wynika

Poza satysfakcją to także dobry sprawdzian. Jeśli kod pisany pod nowe procesory daje ten sam wynik na sprzęcie bez SSE3, to zamienniki naprawdę liczą to, co powinny. Każdy z nich jest porównywany z prawdziwą instrukcją, ale cały działający program sprawdza jeszcze, czy wszystkie razem do siebie pasują.

Czego to nie dowodzi: że dla każdego pytania tekst będzie identyczny. Na netbooku sprawdzone były dwa.

Ta wersja została zbudowana ręcznie, jeszcze nie przez serwer KOVAL. Stan reszty prac jest na [roadmapie](/pl/roadmap/).
