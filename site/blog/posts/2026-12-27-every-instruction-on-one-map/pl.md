---
title: 2046 instrukcji na jednej mapie
author: Sławek Majcher
date: 2026-12-27
time: 04:07
summary: Nowa strona KOVAL-a pokazuje każdą instrukcję x86 od 1978 roku i mówi, czy da się jej użyć na starym komputerze. Także wtedy, gdy odpowiedź brzmi „nie” albo „nie wiadomo”.
tags: koval, swarog, x86
---

„Czy to zadziała na moim komputerze?” To proste pytanie, a odpowiedź zwykle brzmi „to zależy”. Nowa strona KOVAL-a próbuje powiedzieć, od czego.

## Od 1978 roku do jutra

Procesory w pecetach uczą się nowych instrukcji od 1978 roku. Katalog Intela zna ich dziś 2046. Najstarsze rozumie każdy pecet. 228 jest dopiero zapowiedzianych i nie ma ich jeszcze żaden procesor w sprzedaży.

Wszystkie są teraz na [jednej mapie](/pl/compat/instructions/). Przy każdej stoi, co się z nią stanie na pięciu rodzajach procesorów, od Pentium M z 2003 roku po Haswella z 2013:

- procesor sam ją zna,
- SWARog, wtyczka KOVAL-a do kompilatora, wstawia w jej miejsce kilka starszych,
- nie da się i wiadomo dlaczego.

Mapę można przejść po kolei, tak jak rosła, albo [szukać od A do Z](/pl/compat/instructions/a-z/).

## Dlaczego nie 100%

Na Core 2 z 2006 roku program w C może użyć 1362 z tych 2046 instrukcji. To dwie trzecie i brzmi słabo.

Tyle że o 857 instrukcji nie prosi żadne wywołanie, które zmierzyliśmy, w żadnym języku. Jedne są dla systemu operacyjnego, inne dopiero zapowiedziane, jeszcze inne wybiera sam kompilator. Dlatego jest też druga liczba: z funkcji, które program w C może na tym procesorze wywołać, buduje się 87%. Obie są prawdziwe. Odpowiadają na inne pytania.

## „Działa” i „na pewno działa”

To, że program się zbuduje, nie znaczy jeszcze, że policzy dobrze. Dlatego zamiennik i prawdziwa instrukcja dostają te same liczby: zera, nieskończoności, wartości skrajne i losowe. Potem porównujemy każdy bit.

„Pewne” znaczy, że procesor sam zna instrukcję albo że wynik zamiennika był taki sam. Gdy nikt tego jeszcze pewnie nie porównał, strona mówi to wprost. To test, a nie dowód: wszystkich liczb nie da się sprawdzić. [Jak to mierzymy, krok po kroku](/pl/compat/how/).

## Co jeszcze jest nowe

- **Wygląd z wycinanki** i Regi: zmęczony procesor, któremu SWARog wstawił nowe zęby.
- **Znaki zapytania** przy trudnych słowach. Nie trzeba wiedzieć, co to jest kompilator, żeby czytać dalej. Wszystkie wyjaśnienia są też w [słowniczku](/pl/words/).
- **20 popularnych programów**: 12 buduje się bez niczego, 3 potrzebują opcji, a 5 jeszcze się nie buduje. Przy każdym stoi [powód](/pl/compat/#projects).

Wydania nadal nie ma. Co działa, a co dopiero powstaje, jest na [roadmapie](/pl/roadmap/).
