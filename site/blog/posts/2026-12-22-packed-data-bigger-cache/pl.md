---
title: Upakowane dane jako większy cache: co pokazał pomiar
author: Sławek Majcher
date: 2026-12-22
time: 11:00
summary: Liczby zapisane na mniejszej liczbie bitów łatwiej mieszczą się w pamięci podręcznej. Czasem to pomaga, a zwykłe kafelkowanie pętli daje dużą część tego samego efektu.
tags: performance, cache, research
---

Wiele programów trzyma małe liczby w 32-bitowych zmiennych. Można je zapisać na 8, 10 lub 16 bitach i dodać wspólną wartość bazową dla każdego bloku 1024 liczb. Wtedy w tej samej pamięci podręcznej mieści się ich od dwóch do czterech razy więcej. Pytanie brzmiało, czy obliczenia będą od tego szybsze. To eksperyment: w KOVAL ani w SWARogu nie ma takiego kodu. Sam pomysł jest stary. Badacze baz danych opisali go w 2006 roku, a później mierzyły go między innymi projekty takie jak FastLanes.

## Warunki

Jeden procesor Intel i5-3450 (32 KB L1, 256 KB L2, 6 MB L3). Liczono sumy i iloczyny skalarne na wygenerowanych danych, które zawsze mieszczą się w swojej szerokości. Każdy wynik porównano z wynikiem na danych nieupakowanych i żaden się nie różnił.

## Co pomogło

Liczenie bezpośrednio na wąskich wartościach, w jednym przejściu po danych w L3 albo w RAM, było od 1,55 do 4,3 raza szybsze od szybszej wersji bez pakowania. Wyniki wielowątkowe w RAM wyglądają lepiej, niż powinny, bo kod bez pakowania zwalnia przy czterech wątkach.

Drugi wariant, czyli rozpakowanie do 32 bitów i te same działania co wcześniej, byłby wygodniejszy w użyciu. W L3 był na ogół wolniejszy od szybszej wersji bez pakowania: osiągał od 0,3 do 0,84 jej szybkości. Wobec tych samych 32-bitowych działań na danych nieupakowanych doszedł najwyżej do 1,07. W RAM przy czterech wątkach był od 1,88 do 3,4 raza szybszy, a przy jednym różnie: od 0,76 do 1,86.

## Kafelkowanie pętli

Kafelkowanie polega na tym, że program bierze porcję mieszczącą się w pamięci podręcznej, wykonuje na niej kilka przejść i dopiero potem idzie dalej. Nie wymaga pakowania. Tabela pokazuje pierwszy wariant, czyli liczenie na wąskich wartościach, dla 12 MB danych przed pakowaniem, 16 przejść, 3 wątki, AVX.

| Szerokość | Pętli nie da się kafelkować | Wobec kafelkowanych danych bez pakowania |
|---|---|---|
| 8 bitów | 8,9 raza szybciej | 3,3 raza szybciej |
| 10 bitów | 3,6 raza szybciej | 1,17 raza szybciej |
| 16 bitów | 4,4 raza szybciej | 2,05 raza szybciej |

Duże liczby dotyczą więc pętli, których nie da się kafelkować, na przykład gdy każde przejście potrzebuje wyniku poprzedniego. Wobec kafelkowania duża część przewagi znika. To, co zostaje dla 8 i 16 bitów, bierze się z węższych działań i mniejszej liczby bajtów do przesłania.

## Próg

Przed pomiarem przyjęto, że warto to robić od przyspieszenia 1,3 raza. Po zobaczeniu wyników próg obniżono do 1,1 raza. Warto o tym pamiętać, czytając wnioski. Dla 10 bitów wobec kafelkowania wynik wyniósł od 1,06 do 1,23 raza przy trzech wątkach i od 1,02 do 1,08 przy jednym. Część tego zakresu nie sięga więc nawet niższego progu.

## Gdzie pakowanie przegrywa

- Dane upakowane na 10 bitach, które i tak mieszczą się w L1: 0,78 szybkości dla sumy i 0,87 dla iloczynu skalarnego.
- Obliczenie ograniczone przez same działania, wielomian 8 stopnia w L1: 0,90, 0,77 i 0,70 szybkości dla 8, 10 i 16 bitów.
- Samo pakowanie kosztuje od około 1 do 2 ns na wartość. Danych czytanych tylko raz nie warto pakować w trakcie działania programu.

To jedna maszyna i dwa rodzaje obliczeń, które wyjątkowo dobrze pasują do tej metody. Prawdziwy program dopiero musi pokazać to samo.
