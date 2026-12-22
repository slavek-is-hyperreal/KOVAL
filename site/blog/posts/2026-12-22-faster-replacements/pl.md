---
title: Pięć szybszych zamienników brakujących instrukcji
author: Sławek Majcher
date: 2026-12-22
time: 12:00
summary: Zamienniki w SWARogu były poprawne, ale część z nich wolna. Co przyspieszyło, jak to sprawdzono i dlaczego dokładny BitNet nie ruszył z miejsca.
tags: swarog, performance
---

SWARog zastępuje instrukcje, których procesor nie ma. Najpierw liczyło się to, żeby wynik miał te same bity co po prawdziwej instrukcji. Część zamienników była przez to wolna, więc pięć z nich przepisano. Kroki 1 i 2 są w gałęzi `main`. Kroki od 3 do 5 są w gałęzi `dev`. Żaden nie jest częścią wydania, bo wydania jeszcze nie ma.

## Pięć kroków

1. Zaokrąglanie i konwersje liczb połówkowej precyzji nie wywołują już funkcji bibliotecznych na procesorach bez SSE4.1 lub F16C. Kod SSE2 jest wstawiany w miejscu.
2. Konwersja z połówkowej precyzji do float to teraz jedno mnożenie: 4,5 ns zamiast 5,7 ns na 8 wartości. Dwie inne operacje 256-bitowe zajmują po dwie instrukcje SSE2.
3. `vpermd` i `vpermps` na procesorach z samym AVX: dziewięć instrukcji zamiast przechodzenia przez stos.
4. `pclmulqdq`, używana w kryptografii, bez rozszerzenia PCLMUL: zwykłe mnożenia całkowite zamiast pętli o 64 krokach, bez skoków i tablic, według metody z biblioteki BearSSL.
5. Mnożenie z dodawaniem i jednym zaokrągleniem (FMA) na liczbach float: krótka ścieżka dla prawie wszystkich danych, wolna i dokładna tylko w rzadkich przypadkach.

Wszystkie czasy zmierzono na jednym procesorze Ivy Bridge i5-3450 z LLVM 19. Wiersze dla Core 2 to kod zbudowany pod ten procesor i uruchomiony na i5, a nie pomiar prawdziwego Core 2.

| Operacja, ns na instrukcję | Zbudowane pod | Przed | Po |
|---|---|---|---|
| `vpermd`, 256 bitów | Ivy Bridge | 3,72 | 1,91 |
| `psadbw`, 256 bitów | Core 2 | 6,16 | 0,97 |
| `pclmulqdq`, niezależne iloczyny | Core 2 | 90,5 | 21,4 |
| FMA na float, 256 bitów | Core 2 | 27,3 | 12,8 |

Nowe FMA ma też najgorszy przypadek. Gdy każdy wynik jest liczbą zdenormalizowaną, potrafi być do 7% wolniejsze niż przedtem.

## Jak sprawdzana jest dokładność

Programy testowe wykonują zamiennik i prawdziwą instrukcję na tych samych danych i porównują bity. Gdy danych wejściowych jest dość mało, sprawdzany jest każdy przypadek: wszystkie 65 536 wartości połówkowej precyzji w 8 trybach obliczeń i wszystkie układy indeksów `vpermd`. Celowo zepsute wersje muszą wywrócić testy.

Są też granice. Flagi wyjątków nie są odtwarzane. FMA jest dokładne w domyślnym trybie zaokrąglania, do najbliższej wartości. Pozostałe tryby zaokrąglania i ustawienie traktujące liczby zdenormalizowane jak zera nie są objęte tą gwarancją.

## Gdzie nic nie przyspieszyło

Testem był model Microsoftu BitNet b1.58 2B-4T, generowanie 32 tokenów, pięć przeplatanych serii.

| Wersja, tokeny na sekundę (mediana) | Przed | Po |
|---|---|---|
| dokładne FMA | 1,92 (od 1,85 do 1,93) | 1,88 (od 1,86 do 1,90) |
| opcja `fma-unfused` | 10,62 (od 10,32 do 11,71) | 12,39 (od 11,43 do 12,52) |

Zysk w drugim wierszu nie pochodzi ze zmian w FMA. Daje go zmiana 256-bitowej instrukcji `pmaddwd` z kroku 2.

Opcja `fma-unfused` zaokrągla dwa razy zamiast raz, więc jej wyniki różnią się od wyników procesora z FMA. Trzeba ją włączyć ręcznie. Przy dokładnych obliczeniach model nie przyspieszył, choć zmienione funkcje mierzone osobno są od 1,6 do 1,7 raza szybsze. Przyczyna nie jest jeszcze znana.

Pełne tabele są w pliku [fast-lowerings.md](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/swarog/docs/fast-lowerings.md).
