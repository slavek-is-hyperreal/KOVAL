# Strumieniowe, stronicowane archiwum świadome formatów: badanie i projekt

Data: 2026-12-18. Wejście: `ideas/streamed-paged-archive/README.md` (wraz z sekcją "Rate-matched compression").
Tryb: tylko odczyt i web; sklonowano `tamp` i `openzl` (płytko) do tego katalogu.
Nic nie kompilowano, nic nie mierzono.

## Konwencja znaczników

- **ŹRÓDŁO**: przeczytałem w pliku/specyfikacji (podana ścieżka lub opis miejsca).
- **DOK**: z dokumentacji/webu w tej sesji (podany URL). Wyszukiwarka zwracała streszczenia, nie zawsze pełny tekst; gdzie to ważne, zaznaczam.
- **WNIOSEK**: moje wnioskowanie, nieprzetestowane.
- **PAMIĘĆ**: wiedza z treningu, NIE zweryfikowana w tej sesji. Traktować jako hipotezę do sprawdzenia, zanim wejdzie do specyfikacji. Dotyczy zwłaszcza liczb i szczegółów rejestrów.

Uczciwe zastrzeżenie: część wyników wyszukiwarki to preprinty z datami 2026 (np. arXiv 2611.22900), których nie umiem niezależnie zweryfikować poza tym, co zwrócił fetch. Cytuję je jako DOK.

---

## TL;DR (8 punktów)

1. **Nikt nie połączył całego łańcucha** (schemat formatu, podział, kodek i słownik per część, indeks o dostępie swobodnym, dekompresja w locie, okno RAM chronione MPU). Klocki istnieją i są dojrzałe; najbliższe całości: ZIM + EROFS (indeks i części), OpenZL (schemat -> graf kodeków), blaris i emCompress (MCU), Zephyr demand paging (okno + eviction), Arm Ethos-U (sprzętowy dekoder wag). Żaden nie ma więcej niż 2-3 ogniw naraz.
2. **Rdzeń projektu: "siatka o stałym rozmiarze wyjścia z przyciąganiem do granic logicznych".** Części mają rozmiar wyjściowy k x granula (np. 512 B x {1,2,4,8,16}), cięcie jest przyciągane do granicy semantycznej ze schematu; gdy jej brak, tnie się twardo. Daje to prosty alokator slotów (idea EROFS) i sensowne granice (ZIM/Parquet).
3. **Kluczowy wniosek techniczny: bufor wyjściowy jest oknem historii LZ**, więc dekompresor LZ4/LZSS nie potrzebuje osobnej pamięci na okno, a słownik leży we **flashu** (XIP) i jest czytany w miejscu (0 B RAM). Domyślny kodek: LZ4 z zewnętrznym słownikiem we flashu, nie zstd.
4. **Nowy element od właściciela, "rate-matched compression", jest dobrze ugruntowany w literaturze:** Oodle (Kraken/Mermaid/Selkie/Leviathan) sprzedaje to samo jako rodzinę kodeków uporządkowaną po szybkości dekodowania (DOK), a praca bicriteria LZ77 (Ferragina, Nitto, Venturini; SODA 2014) formalizuje wybór parsowania minimalizującego rozmiar przy zadanym czasie dekodowania (DOK). Nikt, kogo znalazłem, nie robi tego **na zmierzonym urządzeniu docelowym w czasie budowy**; to jest nisza KOVAL. Reguła: `B_eff = min(B_flash x ratio, v_dec(rdzeń))` oraz `B_eff >= tempo konsumenta`.
5. **MPU to nie MMU.** Brak translacji adresów oznacza, że część zawsze trafia pod ten sam adres (overlay). Cortex-M33 (PMSAv8, 8 lub 16 regionów) pozwala na kilka "widoków" z MemManage; ARMv7-M ma subregiony (PAMIĘĆ), więc więcej slotów. Cortex-M0+ ma tylko HardFault (DOK ST AN4838), więc tam tylko tryb jawny. MPU chroni też tylko CPU, nie DMA.
6. **Sprzętowych dekompresorów w zwykłych MCU nie znalazłem** (wyszukiwanie dało biblioteki programowe i patenty; to nie dowód nieistnienia). Realne odpowiedniki: dekoder wag Arm Ethos-U (DOK), IP LZ4 (CAST), małe projekty Verilog. Pomysł "rdzeń jako DSP" jest tańszą, dostępną dziś ścieżką: **drugi rdzeń (RP2040/RP2350 core1, ESP32-S3, STM32H7 M7+M4) jako dedykowany dekoder strumieniowy**, z interfejsem `decode(job)` wymienialnym na sprzęt.
7. **Liczby programowe są skromne, ale wystarczające dla części 1-4 KB.** Ten sam MCU i te same dane (STM32U575, M33 @160 MHz, kod -O0, DOK Frontiers 2026): LZ4 dekompresuje ok. 6,7-6,9 MB/s, FastLZ 7,3 MB/s, miniz 4,7 MB/s, heatshrink tylko 0,5-0,75 MB/s (LZ4 ok. 9-13x szybszy od heatshrink). tamp: 1,5 MB/s (RP2040 @125), 2,2 (ESP32-S3), 3,2 (ESP32-C3), 8,6 MB/s (STM32H7 @280) (ŹRÓDŁO). zstd na blokach 512 B na RP2040 @250 MHz: 63-654 µs, czyli ok. 0,8-8 MB/s zależnie od danych (ŹRÓDŁO: kripton). Dekoder, nie flash, wyznacza `B_eff`. TinyML jest najlepszym dopasowaniem koncepcyjnym (znany harmonogram, granice warstw), ale ma najsłabszy współczynnik lossless (ok. 1,1-1,4x, PAMIĘĆ/WNIOSEK) i warstwy FC są poza zasięgiem dekodera programowego.
8. **Rekomendowany prototyp:** Etap 0 na hoście (packer, symulator, **probe-benchmark kodeków** i pomiar ratio vs rozmiar części), Etap 1 na RP2350 lub STM32U5 (Cortex-M33) w trybie jawnym, LZ4 + słownik we flashu, dekoder na core1, demo: czcionki CJK i kafle; Etap 2: MemManage; Etap 3: TinyML. KOVAL wybiera kodek, poziom, rozmiary części i okno z zmierzonych liczb.

---

## Przegląd

### 1. Kontenery o dostępie swobodnym i projekty indeksu

| System | Jednostka dostępu | Indeks | Co warto wziąć | Czego brak |
|---|---|---|---|---|
| squashfs | blok 4 KB-1 MB (domyślnie 128 KB, PAMIĘĆ) | tabela offsetów bloków per plik + fragmenty (PAMIĘĆ) | duże bloki = dobry współczynnik, cache bloków | brak świadomości formatu; bloki za duże dla MCU |
| **EROFS** | **stały rozmiar wyjścia**: zmiennej długości dane wejściowe -> "pclustery"; "lclustery" to jednostki indeksu; indeks "compacted" od v5.3 (DOK: docs.kernel.org/filesystems/erofs.html, v5.14-v6.x); LZ4 i MicroLZMA per plik, dekompresja in-place | indeks kompaktowy, arytmetyczny | stały rozmiar wyjścia = prosty alokator i indeks; in-place decompression; wybór kodeka per plik | brak schematu; cel to Linux/MMU |
| zstd seekable format | ramki niezależne + tabela na końcu w ramce skippable; stopka: `Number_Of_Frames`, `Seek_Table_Descriptor` (bit 7 = `Checksum_Flag`), `Seekable_Magic_Number`; skumulowana suma `Compressed_Size` daje offset następnej ramki (ŹRÓDŁO: `zstd/contrib/seekable_format/zstd_seekable_compression_format.md`, v0.1.0) | wpis `Compressed_Size`, `Decompressed_Size`, `[Checksum]` na ramkę (8-12 B; ŹRÓDŁO) | prosty model | brak słowników per część, brak schematu |
| xz multi-block | bloki + indeks na końcu (PAMIĘĆ) | (unpadded size, uncompressed size) | filtry BCJ (w tym ARM Thumb): wzorzec "transformacja + kodek" | ciężki dekoder LZMA |
| BGZF | bloki <= 64 KB gzip; indeks `.gzi` (PAMIĘĆ) | wirtualne offsety (coffset<<16 \| uoffset) | **adres dwuskładnikowy: blok + offset w bloku** | tylko gzip |
| ZIP | każdy plik osobno + central directory (PAMIĘĆ) | katalog centralny na końcu | dostęp per plik | brak pod-części |
| **ZIM** (openZIM) | **klaster** (blok kompresowany, wiele "blobów") + dirent | nagłówek 80 B; lista wskaźników klastrów (8 B/offset; długość = różnica sąsiednich); lista wskaźników dirent (sortowana po tytule); dirent = (nr klastra 4 B, nr bloba); w klastrze tabela offsetów blobów (4 B, rozszerzone 8 B); pierwszy bajt klastra = typ kompresji (zstd=5); checksum 16 B na końcu (DOK: openzim.org/wiki/ZIM_File_Format/4; źródła podają różne offsety pola clusterPtrPos, 40 vs 48, więc sprawdzić w specyfikacji) | **klaster + tabela offsetów blobów + adres (klaster, blob)**: wzorzec dla pod-części; kodek per klaster | duże klastry (ok. 1 MB, PAMIĘĆ); serwer, nie MCU; brak schematu |
| WARC/CDX | rekord gzip osobno + indeks CDX z offsetem i długością | zewnętrzny indeks tekstowy | rekord osobno, indeks = offset+długość | brak pod-części |
| **Parquet / ORC** | strona w kolumnie w grupie wierszy; kodek **per kolumna** + kodowania (dictionary, RLE/bit-packing, delta) (PAMIĘĆ) | stopka z metadanymi + page index | **logiczna struktura (kolumna) wyznacza kodowanie i kodek** | analityka; stopka thrift ciężka na MCU |
| HDF5 / Zarr | chunk stałego rozmiaru + filtry per chunk (shuffle, delta, blosc) (PAMIĘĆ) | B-drzewo chunków / pliki per chunk | **chunk + łańcuch filtrów** = "transformacja + kodek" per część | ciężkie |
| SQLite (rozszerzenia kompresji) | strona/wiersz | np. ZIPVFS, sqlite-zstd (PAMIĘĆ; nie weryfikowano) | VFS jako punkt zaczepienia | komercyjne lub zewnętrzne |

WNIOSEK: trzy wzorce do przejęcia: (a) EROFS: stały rozmiar wyjścia i indeks arytmetyczny; (b) BGZF/ZIM: adres (część, offset w części); (c) HDF5/Parquet: łańcuch "transformacja + kodek" przypisany logicznej jednostce.

### 2. Opis formatów (schematy)

- **Kaitai Struct**: deklaratywne `.ksy` w YAML, kompilator generuje parsery w ok. 11 językach; dodano serializację (DOK: LWN 924133). Duża biblioteka gotowych formatów (DOK: repo `kaitai_struct_formats`). Opisuje parsowanie, nie *politykę cięcia*; brak pojęcia "jednostka dostępu".
- **ImHex pattern language (`.hexpat`)**: C-podobny język nakładany na bajty; narzędzie analityczne, nie generator kodu (DOK). **010 Editor Binary Templates**: podobna filozofia, proceduralne (PAMIĘĆ).
- **DFDL** (OGF): XML; wyszukiwanie dało prawie nic (DOK pośrednio). Z PAMIĘCI: opisuje format tak, by parsować i **odtwarzać** dane (round trip).
- **Construct (Python)**, **Spicy (Zeek)**: DSL do parsowania, głównie sieciowe (PAMIĘĆ).
- **OpenZL SDDL** (SDDL2 w v0.2, DOK Phoronix 2026-05): jedyny z opisów, który **bezpośrednio steruje kompresją**.

Który może sterować cięciem i wyborem kodeka? **Żaden wprost.** Rekomendacja (WNIOSEK): własny, mały schemat polityki "KPA-schema" (JSON/CBOR): jednostki dostępu, punkty tnące, klasy kompresji. Źródło: ręcznie, z `.ksy` (podzbiór) lub adaptery (ELF, TFLite, fonty, PNG indeksowany). Schemat **nie jest interpretowany na MCU**; kompiluje się go do tablicy klas.

### 3. Kompresja świadoma formatu i słowniki

- **zstd dictionaries**: trening (`zstd --train`, COVER/fastCover; DOK/PAMIĘĆ), duży zysk dla małych próbek podobnych do siebie.
- **LZ4 z zewnętrznym słownikiem** (ŹRÓDŁO: `lz4/lib/lz4.h` ok. linii 584-596, `LZ4_decompress_safe_usingDict(src, dst, srcSize, dstCapacity, dictStart, dictSize)`): dopasowania mogą wskazywać bufor słownika poza wyjściem; słownik "musi pozostać dostępny i niezmieniony", więc flash XIP się nadaje. **Zastrzeżenie z tego samego nagłówka:** "Decompression speed can be substantially increased when dst == dictStart + dictSize", czyli szybka ścieżka wymaga słownika ułożonego tuż przed wyjściem. Słownik we flashu, rozłączny z oknem, używa wolniejszej ścieżki "external dict" (koszt do zmierzenia w probe; alternatywa: własny dekoder z dwiema tablicami źródeł lub kopia słownika do RAM przed slotem, co kosztuje RAM).
- **Brotli static dictionary** (RFC 7932, ok. 122 KB, PAMIĘĆ): dowód wartości wbudowanego słownika; za duży na MCU.
- **OpenZL** (Meta, 2025-10-06; arXiv 2510.03203; v0.2 w 2026-05): DOK engineering.fb.com + arXiv. Format opisuje użytkownik (preset/SDDL); **trener** offline szuka transformacji i daje **Plan** (może pokrywać zakres kompromisów szybkość/ratio lub cel szybkościowy); w ramce zapisany "resolved graph"; **uniwersalny dekoder** z egzekwowaniem limitów. Na SAO ratio 2,06 vs 1,31 (zstd -3) i 1,64 (xz -9); dekompresja 1200 MB/s (M1) vs 850 MB/s zstd (DOK). Bez zysku dla tekstu niestrukturalnego. ŹRÓDŁO (klon `openzl/`): `src/openzl/decompress` ok. 7 000 linii, `src/openzl/codecs` ok. 66 000 linii, więc nie jest to dekoder dla MCU; **README nie wspomina o dostępie swobodnym ani strumieniowaniu** (grep). Relewancja: **koncepcyjnie bardzo wysoka** (schemat -> graf transformacji -> dekoder z limitami, plan zależny od celu szybkościowego), jako komponent niska. Użycie: host-side wyrocznia/trener łańcuchów transformacji, sprowadzanych potem do małego zestawu transformacji MCU.
- **Lepton/brunsli** (JPEG, ok. 22% oszczędności, PAMIĘĆ), **precomp**: format-aware lossless, ciężkie CPU/RAM; dowód wartości wiedzy o formacie.
- **PAQ/cmix**: najlepsze współczynniki, nieakceptowalne czasy na MCU (PAMIĘĆ).
- **Kodowania kolumnowe**: delta, RLE, dictionary, bit-packing (Parquet), **FSST** (VLDB 2020), **ALP** (SIGMOD 2024), BtrBlocks (SIGMOD 2023) (PAMIĘĆ). Dekodują się w kilku cyklach na wartość, tańsze niż LZ77+entropia: dla tablic liczbowych na MCU zwykle najlepszy stosunek zysk/cykl (WNIOSEK).
- **Filtr ARM Thumb (BCJ)** z xz (PAMIĘĆ; zweryfikować).

### 4. Kompresja świadoma szybkości dekodowania (prior art dla "rate-matched")

**Oodle (RAD Game Tools, obecnie część Epic).** Rodzina: Selkie, Mermaid, Kraken, Leviathan (+ Hydra, Mermaid/Selkie, PAMIĘĆ).
- Publicznie (DOK: dokumentacja Epic, dev.epicgames.com/documentation/unreal-engine/API/Runtime/Core/FOodleDataCompression__ECompress-; radgametools.com/oodlekraken.htm, oodlemermaidselkie.htm, oodleleviathan.htm): kolejność od najszybszego dekodowania to Selkie, Mermaid, Kraken, Leviathan; **wybór kompresora ustala głównie kompromis szybkość dekodowania/ratio, a poziom kompresji ustala szybkość kodowania**; Mermaid jest zaprojektowany jako ok. 2-3x szybszy od Krakena, Selkie ok. 3-4x; Leviathan ok. 33% wolniejszy od Krakena przy wyższym ratio.
- Czego nie ma publicznie (nie znalazłem): modelu czasu dekodowania per platforma i kodu enkodera. W notach wydania występuje "target lambda" sterujący kompromisem rozmiar/wierność (DOK), ale nie potwierdziłem, że jest to lambda "szybkość vs rozmiar" dokładnie w sensie z README; pola typu `spaceSpeedTradeoffBytes` (PAMIĘĆ, nazwa z API Oodle: enkoder zamienia bajty na decyzje szybsze w dekodowaniu) nie zweryfikowałem. Reasumując: **idea "RD z lambdą na czas dekodowania" jest w Oodle, ale jako zamknięty produkt strojony pod platformy, a nie pod zmierzone urządzenie.**

**zstd** (DOK: github.com/facebook/zstd, tabela lzbench, Silesia, i7-9700K 4,9 GHz): zstd -1: ratio 2,896, dekompresja 1550 MB/s; `--fast=1`: 2,439 / 1850 MB/s; `--fast=4`: 2,146 / 2050 MB/s; lz4 1.10.0: 2,101 / 3850 MB/s; zlib -1: 2,743 / 390 MB/s; brotli -1: 2,883 / 425 MB/s; snappy 2,089 / 1500 MB/s; lzo1x -1 2,106 / 780 MB/s. (To tylko desktop, ale **względne proporcje** są użyteczne.) Poziomy zstd wyższe niż 3 prawie nie zmieniają prędkości dekompresji (kosztują kodowanie): to ważne, bo w rate-matched **moc kompresji kupuje się głównie czasem kodowania na hoście, a nie czasem dekodowania** (PAMIĘĆ/WNIOSEK; do potwierdzenia pomiarem). Prawdziwa zmiana prędkości dekodowania wynika ze zmiany **rodziny** (LZ4 vs entropia FSE/Huffman) oraz ze zmniejszenia okna/rozmiaru bloku.

**LZ4 vs LZ4-HC (ŹRÓDŁO: klon `lz4/lib/lz4hc.h`, `lz4.h`):** `lz4hc.h` linia 73: "Decompression functions are provided within lz4.h", czyli HC to tylko inny enkoder tego samego formatu; wyższy ratio kosztuje czas kodowania, nie zmienia dekodera (to zachowuje własność "ratio za darmo po stronie dekodera", choć gęstszy strumień ma inne proporcje literałów i dopasowań, więc `v_dec` per bajt wyjścia trzeba mierzyć probe'm). **Bezpośredni prior art dla rate-matched:** `LZ4_favorDecompressionSpeed()` (v1.8.2+, eksperymentalne, `lz4hc.h` ok. linii 359-365): "Opt. Parser will favor decompression speed over compression ratio" (poziomy >= LZ4HC_CLEVEL_OPT_MIN); w `lz4hc.c` (ok. linii 1116) tryb ten pomija dopasowania o offsecie < 8 ("favorDecSpeed intentionally skips matches with offset < 8"). Czyli parser wprost rozważający koszt dekodowania istnieje w upstreamie LZ4 (bez modelu platformy).

**lzav, lizard, brotli (PAMIĘĆ, niezweryfikowane):** lzav (Aleksey Vaneev) to szybki LZ77 z lepszym ratio niż LZ4 i zbliżoną prędkością dekodowania; lizard (dawniej LZ5) to rodzina z wariantami LZ4-podobnymi i z entropią Huffmana; brotli: dobre ratio, dekodowanie ok. 400 MB/s (DOK: tabela zstd) i duże tablice. Dla MCU nie badałem żadnego z nich w tej sesji; **do weryfikacji w probe-benchmarku.**

**Akademickie:**
- **Bicriteria data compression** (A. Farruggia, P. Ferragina, R. Venturini; arXiv 1307.3872, SODA 2014, wariant SIAM J. Comput.): minimalizacja rozmiaru LZ77 przy zadanym limicie czasu dekodowania (lub odwrotnie); algorytm O(n log^2 n) w czasie, liniowa pamięć, z małym addytywnym przybliżeniem (DOK: abstrakt). **Model czasu: pamięć hierarchiczna**: dla każdej frazy koszt dekodowania słowa kodowego plus losowy dostęp do skopiowania podciągu o długości l i odległości d; graf z dwiema wagami krawędzi (czas, rozmiar) (DOK). Praktyczny wariant: poster Farruggia-Ferragina, wagi czasowe szacowane korelacją z cechami parsowania (liczba fraz, znaków, kopii powodujących chybienia cache) (DOK). **Wniosek (WNIOSEK): to jest dokładnie ramy teoretyczne dla "probe -> model kosztu -> parsowanie"; na MCU bez cache model jest prostszy (koszt fraz i kopii liniowy w cyklach).**
- Wcześniej: bit-optimal parsing jako najkrótsza ścieżka (DOK, powołania w pracach powyżej).

Wniosek sekcji (WNIOSEK): pomysł właściciela jest uzasadniony, a ogniwa (rodzina o różnych szybkościach, optymalne parsowanie z limitem czasu) istnieją; nowością jest **pomiar na docelowym rdzeniu w czasie budowy i sprzężenie z tempem konsumenta i przepustowością nośnika**.

### 5. Sprzętowa dekompresja

- **Xbox Series X**: blok sprzętowy BCPack/DEFLATE, efektywnie 4,8 GB/s przy 2:1 (DOK: news.xbox.com 2020-07). **DirectStorage 1.1** i GDeflate: format do dekompresji na GPU (DOK: devblogs.microsoft.com/directx, developer.nvidia.com). GDeflate dzieli strumień na niezależne kafelki 64 KB (PAMIĘĆ). **PS5 Kraken**: sprzętowy dekoder, 8-9 GB/s typowo (PAMIĘĆ; niepotwierdzone w tej sesji).
- **IBM z15 DFLTCC**, **Intel QAT/IAA**, **AMD/Xilinx Vitis data_compression** (DOK: xilinx.github.io): serwerowe; wzorzec "akcelerator z deskryptorem zadania" jest istotny jako **interfejs** (jobs).
- **MCU**: wyszukiwanie datasheetów (STM32, NXP, Renesas, Espressif, Nordic, Infineon) **nie wskazało** ogólnego peryferiału dekompresji (DOK: wynik negatywny; zakres ograniczony). Są patenty "decompression engine for executable microcontroller code" (US 10931301, 10541708, 7861073, 8674858) i programowy LZ4 w bootloaderze Silicon Labs (DOK). **Arm Ethos-U55** ma sprzętowy "weight decoder"; Vela koduje wagi lossless; przykład 106,62 -> 93,17 KiB (ok. 1,14x; DOK, blog Arm); nie potwierdziłem, czy dekoduje strumień z flasha w locie.
- **Rdzenie IP/FPGA**: CAST LZ4SNP-D (komercyjny; DOK), `FarisHijazi/LZ4-Decompressor-Verilog` (ok. 17 gwiazdek, 2019, licencja niepotwierdzona; DOK), Yonga LZ4 (sky130, testy niedokończone; DOK), praca VT 2021 (DOK). WNIOSEK: LZ4 najłatwiejszy w sprzęcie (tokeny + kopiowanie, bez entropii).

### 6. Pamięć skompresowana i XIP

- **zram/zswap**, kompresja pamięci macOS/Windows (PAMIĘĆ): kompresują strony 4 KB lekkimi kodekami (LZ4/zstd), współczynnik ok. 2-3x.
- **IBM CodePack** (tablica indeksowa, bo bloki zmienne), **CCRP** Wolfe i Chanin (MICRO 1992; DOK przez przegląd Michigan), **Debray i Evans** (programowa dekompresja "zimnych" fragmentów, profilowanie; DOK, CACM-compr), **Lefurgy i in.** (dekompresja linii na miss), **Kirovski i in.** (cache procedur), **Özturk, Saputra, Kandemir** (bloki podstawowe z CFG), Piccininni i Kohler (ARM z programowo wspomaganą dekompresją) (DOK). WNIOSEK: profil wykonania ("zimny kod") jest kluczem; KOVAL ma ślad.
- **Thumb / MIPS16 / RVC**: ok. 25-35% oszczędności względem pełnych instrukcji (PAMIĘĆ), więc kompresja startuje z już gęstego materiału.
- **ESP32/S3**: flash mapowany przez cache MMU, XIP (DOK: ESP-IDF "Memory Management for MMU Supported Memory"); rozmiar strony (64 KB w PAMIĘCI) niepotwierdzony. MMU mapuje skompresowany flash 1:1, nie dekompresuje.
- **Cortex-M MPU**: PMSAv8: regiony bazą i limitem, bez nakładania, rejestry bankowane; liczba regionów 0/4/8/12/16 (DOK: blog Arm o MPU M23/M33; ST AN4838); M33 = 8, M55 = 16; STM32H5/U3 = 12 S / 8 NS (DOK). MemManage w M33/M55; **M0+ tylko HardFault** (DOK: ST AN4838). MMFAR ważny tylko przy MMARVALID=1 (DOK: Microchip). **RISC-V PMP**: do 16 wpisów (PAMIĘĆ).
- **Zephyr demand paging** (DOK: docs.zephyrproject.org/latest/kernel/memory_management/demand_paging.html): wymienne eviction (NRU przykładowy, LRU zalecany), wymienny **backing store**, sekcje `__ondemand_*`, jądro rezydentne, kod `__ondemand_*` nie może być na ścieżce obsługi błędu strony, `__pinned_*` usunięty w 4.4 jako niebezpieczny, strona scratch RW ma implikacje bezpieczeństwa. Wymaga tablic stron "lub ekwiwalentu" (MMU), więc **nie działa na M-class z samym MPU**. Wzorzec API: backing store jako interfejs, który można zaimplementować jako skompresowane archiwum; takiej implementacji nie znalazłem.
- **Overlay managery** (GNU ld `OVERLAY`, Keil/IAR; PAMIĘĆ): przodek trybu "widoków".

### 7. TinyML

- **MCUNet / MCUNetV2** (NeurIPS 2020/2021): patch-based inference zmniejsza szczytową SRAM 4-8x (3,7-8,0x w analizie), narzut obliczeń 8-17%; wagi częściowo pobierane z flasha, aktywacje w SRAM (DOK: arxiv.org/html/2110.15352v2, slajdy MIT). **Rozwiązuje RAM aktywacji, nie rozmiar wag.**
- **Kompresja wag na MCU**: TFLM pracuje nad kompresją wag (notatki SIG Micro, PR #2602; DOK pośrednio); weight pools/LUT (arXiv 2201.11651); Deep Microcompression (arXiv 2609.05081; 55,8x bit-packed + przycinanie, nie lossless); framework TFLM ze sprzętowym dekodowaniem 1 wagi/cykl, -75% FlatBuffer (academia.edu 84649341); HyperTinyPW (generowanie wag przy ładowaniu) (DOK). **Nie znalazłem pracy dekompresującej per warstwa z flasha do SRAM w pełni generycznie.**
- **Deep Compression** (Han i in., ICLR 2016, PAMIĘĆ): przycinanie + klastrowanie + Huffman, 35-49x.
- **ExecuTorch** (PyTorch): dokumentacja backendu Arm Ethos-U (docs.pytorch.org/executorch/stable/backends/arm-ethos-u/arm-ethos-u-overview.html) pojawiła się w wynikach wyszukiwania; **nie czytałem jej ani ścieżki strumieniowania/kompresji wag w ExecuTorch**. To luka (wskaźnik do dalszego badania), nie wniosek.

### 8. Prace pokrewne dla MCU

- **blaris** (arXiv 2611.22900, 2026-11-17, I. Lukianov): "windowless" LZSS z dostępem swobodnym do XIP; strumienie tokenów przechodnie w obie strony z checkpointami co potęgę dwójki; 548-784 B flash, 104-112 B RAM na RV32IMC; ratio "porównywalne" z heatshrink/tamp; **zakłada zaufany ładunek, bez kontroli błędów i granic** (DOK: abstrakt). Najbliższy "swobodny dostęp na MCU", ale bez schematu, słowników, okna, MPU.
- **SEGGER emCompress** (DEFLATE, LZMA, SMASH-2, LZPJ; DOK segger.com): komercyjna; strona bez tabel prędkości. Wyszukiwarka podała ok. 2-3 MB/s dla jednego wariantu na M4 @200 MHz (niepewne, które).
- **Silicon Labs Gecko Bootloader**: programowy LZ4 (DOK).
- **Jens Bauer: LZ4 dla Cortex-M0**: 42 instrukcje = 84 B (DOK: blog Arm); bez liczb prędkości.
- **Frontiers 2026 (fcomp.2026.1925314)**: LZW, Heatshrink, LZ4, FastLZ, Miniz na NUCLEO-U575ZI-Q (STM32U575, M33 @160 MHz, -O0, DWT, 1 pomiar); pełny tekst przeczytany (do znaku 100 000 z 141 134; tabele 3-20 częściowo): wyniki w tabeli sekcji 9 (DOK).
- **tamp / heatshrink**: biblioteka <5 KB; na enwik8 (100 MB, M3 MacBook Air) dekompresja tamp 0,544 s vs heatshrink 0,67 s, wyjście skompresowane 51,0 MB vs 56,1 MB (DOK: github.com/BrianPugh/tamp).

### 9. Opublikowane przepustowości dekodowania (referencje)

| Kodek | Urządzenie | Dekompresja | Źródło |
|---|---|---|---|
| tamp (okno 1 KB) | RP2040 M0+ @125 MHz | 1,48 MB/s (ok. 85 cykli/B) | ŹRÓDŁO `tamp/devices/BENCHMARKS.md` |
| tamp | ESP32 LX6 @160 MHz | 1,73 MB/s (ok. 93 cykli/B) | j.w. |
| tamp | ESP32-S3 LX7 @160 MHz | 2,19 MB/s (ok. 73 cykli/B); z PIE SIMD 2,10 MB/s (SIMD pomaga kompresji, nie dekompresji) | j.w. |
| tamp | ESP32-C3 RV32IMC @160 MHz | 3,20 MB/s (ok. 50 cykli/B) | j.w. |
| tamp | STM32H7B0 M7 @280 MHz, cache I+D | 8,65 MB/s (ok. 32 cykli/B) | j.w. (dane w SRAM; stopka tabeli) |
| tamp / heatshrink | M3 MacBook Air (C) | 100 MB/0,544 s = 184 MB/s / 149 MB/s | DOK github.com/BrianPugh/tamp |
| LZ4 / zstd -1 / --fast=4 / zlib -1 / brotli -1 / snappy | i7-9700K 4,9 GHz | 3850 / 1550 / 2050 / 390 / 425 / 1500 MB/s | DOK github.com/facebook/zstd (lzbench, Silesia) |
| OpenZL / zstd -3 / xz -9 (SAO) | Apple M1 | 1200 / 850 / 45 MB/s | DOK engineering.fb.com |
| **LZ4** (acc 1) CSV 104 067 B wyjścia | STM32U575 M33 @160 MHz, **-O0**, 1 pomiar | 15,08 ms = **6,9 MB/s** (ok. 23 cykli/B); strumień 31% | DOK Frontiers 2026 (pełny tekst) |
| LZ4 (acc 1) binarne 33 576 B | j.w. | 4,98 ms = 6,7 MB/s (ok. 24 cykle/B); strumień 54% | j.w. |
| LZ4 (acc 12) binarne | j.w. | 1,59 ms = 21 MB/s, ale strumień 89% (prawie same literały = memcpy) | j.w. |
| FastLZ L1 CSV | j.w. | 14,28 ms = 7,3 MB/s; strumień 27% | j.w. |
| Miniz (DEFLATE) CSV | j.w. | 21,99 ms = 4,7 MB/s; strumień 15% | j.w. |
| LZW (14-bit) CSV | j.w. | 87,5 ms = 1,2 MB/s; strumień 48% | j.w. |
| Heatshrink (okno 12, lookahead 5) CSV | j.w. | 139,2 ms = **0,75 MB/s** (ok. 214 cykli/B); strumień 21% | j.w. |
| Heatshrink binarne (okno 7) | j.w. | 67,1 ms = 0,50 MB/s; strumień 39% | j.w. |
| Snappy / zstd / zlib / heatshrink / brotli, **bloki 512 B**, 8 syntetycznych wektorów | RP2040 M0+ **@250 MHz (przetaktowany)** | decompress (µs): snappy 34-243; zstd 63-654 (zimny start 307); zlib 86-501; heatshrink 123-824; brotli 408-568 (ALL_ZERO..SAWTOOTH). Przykład: zstd na ALL_RANDOM 512 B = 63 µs = 8 MB/s; zstd ALTERNATING_RANDOM_ZERO 654 µs = 0,78 MB/s; heatshrink ALL_RANDOM 824 µs = 0,62 MB/s | ŹRÓDŁO `rp2040-compressiontest/README.md` (dane syntetyczne, nieprzydatne do ratio) |
| emCompress (wariant?) | Cortex-M4 @200 MHz | ok. 2-3 MB/s | DOK, niepewne |

**Zastrzeżenia do liczb Frontiers:** kompilacja `-O0` (pesymistyczna, produkcyjnie -O2/-Os da zwykle znacznie więcej, PAMIĘĆ), pojedynczy pomiar bez statystyki, jeden zbiór (CSV 1400 wpisów + binarne), bufory I/O w SRAM; heatshrink liczone bez optymalizacji też, więc **względne proporcje (LZ4 ok. 9x szybszy od heatshrink na tym samym MCU i tych samych danych: CSV 6,9 vs 0,75 MB/s) są bardziej wiarygodne niż wartości bezwzględne**. Liczby kripton: M0+ przetaktowany do 250 MHz (dla 125 MHz podziel przez ok. 2), wektory syntetyczne (zera, piła, losowe), małe bloki, więc dominuje narzut inicjalizacji (zstd: 307 µs przy pierwszym wywołaniu).

WNIOSEK (zastępuje wcześniejszą hipotezę): na tej klasie MCU **bajtowy LZ4/FastLZ daje ok. 5-7 MB/s już przy -O0 na M33 @160 MHz, tj. ok. 3,5-5x więcej niż tamp (ok. 1,9 MB/s przeliczone z M0+ do tego zegara w skali cykli: 85 cykli/B vs 23 cykle/B = 3,7x)**, a zstd na małych blokach na M0+ mieści się w zakresie ok. 0,4-4 MB/s przy 125 MHz (połowa liczb kripton). Hipoteza "3-10x" potwierdzona w dolnej części zakresu; wartość do ustalenia probe'm na docelowym kompilatorze i flagach. Liczby LZ4 na M0+ i M4 -O2 nadal brak (luka).

---

## Najbliższe istniejące systemy i czego im brakuje

Ogniwa: S = schemat formatu, P = podział na części, K = kodek/słownik per część, I = indeks swobodnego dostępu, D = dekompresja w locie, W = okno RAM chronione, R = dobór mocy kompresji do szybkości dekodowania celu.

| System | S | P | K | I | D | W | R | Główny brak |
|---|---|---|---|---|---|---|---|---|
| ZIM | - | tak | częściowo | tak | SW (host) | - | - | schemat, MCU, okno |
| EROFS | - | tak (stały wyjściowy) | per plik | tak | SW (jądro) | page cache (MMU) | - | schemat, Linux/MMU |
| Parquet/ORC, HDF5/Zarr | tak | tak | tak (per kolumna/chunk) | tak | SW (host) | - | - | nie MCU, ciężkie metadane |
| OpenZL | tak (SDDL) | nie (ramka) | tak (graf + trener) | **nie** | SW (host) | - | częściowo (plan pod cel szybkości) | brak swobodnego dostępu; dekoder 7 tys. + 66 tys. LOC (ŹRÓDŁO) |
| Oodle | - | blok | rodzina kodeków | - | SW/**HW (konsole)** | - | **tak (zamknięty, per platforma)** | zamknięte, brak schematu, nie pod zmierzone MCU |
| Bicriteria LZ77 (SODA 2014) | - | - | LZ77 | - | - | - | **tak (formalnie)** | akademicki, brak implementacji MCU w mojej wiedzy |
| blaris | - | tak (checkpointy) | nie | tak | SW (MCU) | - | - | schemat, granice bezpieczeństwa, okno |
| emCompress | - | ręcznie | tak (kilka) | częściowo | SW (MCU) | - | - | zamknięte, brak schematu i MPU |
| Zephyr demand paging | - | strona | nie | backing store | - | **tak (MMU)** | - | brak kompresji, wymaga MMU |
| CodePack/CCRP | - | linia cache | stały słownik | tablica indeksu | **HW** | cache | - | tylko kod, bez schematu |
| Ethos-U weight decoder | częściowo | bloki wag | tak | tak | **HW** | - | - | tylko wagi NPU Arm |
| Xbox/DirectStorage | częściowo | kafle | tak | tak | **HW/GPU** | VRAM | - | nie MCU |

WNIOSEK: **nie znalazłem systemu łączącego S+P+K+I+D+W+R.** Moja luka: nie przeszukiwałem IEEE Xplore/ACM DL frazami "compressed XIP", "software demand paging MPU"; wynik to "nie znalazłem", nie "nie istnieje".

---

## Spójny projekt (robocza nazwa: KPA, "Koval Paged Archive")

### Zasady

1. **Trzy poziomy, każdy działa sam:**
   - **L0: kontener** (host i MCU): indeks + części + słowniki; bez zależności od MPU.
   - **L1: menedżer okna, tryb jawny**: `kpa_acquire(unit) -> ptr`, `kpa_release()`; pin-count; polityka wymiany. Każdy MCU, także M0+.
   - **L2: egzekwowanie MPU** (opcjonalnie): okno jest jedynym obszarem RAM dla danych/kodu z archiwum; opcjonalnie MemManage dla widoków.
2. **Schemat jest narzędziem czasu budowy.** Na MCU trafia skompilowana tablica klas.
3. **Dekoder to mały, ograniczony, zaufany automat**, nie ogólny dekompresor.
4. **Kompresja jest dopasowana do szybkości (rate-matched):** moc kompresji dobiera build z zmierzonych liczb.

### Podział (część vs współczynnik)

- **Granula** G (domyślnie 512 B, zakres 256-4096 z profilu). Rozmiar wyjściowy części = k x G, k w {1,2,4,8,16}.
- **Cięcie**: packer przyciąga granice do najbliższego *punktu tnącego* ze schematu (początek rekordu, glifu, kafla, funkcji, kanału wyjściowego tensora) w tolerancji +/- 25% rozmiaru docelowego; w przeciwnym razie tnie twardo na k x G. Jednostka większa niż 16 G dzielona na wiele części z flagą "kontynuacja".
- **Dlaczego hybryda:** same logiczne granice fragmentują okno (ZIM-owe klastry różnych rozmiarów wymagają alokatora ogólnego); same stałe tną przez środek rekordu (dwie dekompresje na rekord, psują kodowania kolumnowe). Alokacja slotów w klasach rozmiaru rozwiązuje to deterministycznie (WNIOSEK; EROFS = wartość stałego wyjścia, ZIM/Parquet = wartość granic logicznych).

### Dopasowanie do szybkości (rate-matched): probe, wybór i rdzeń dekodujący

**Warunki (z README):**
```
B_eff = min( B_flash x ratio , v_dec(rdzeń, kodek, dane) )         (1)
B_eff >= R_konsumenta   (np. bajty wag warstwy / czas obliczeń warstwy;
                          bajty zasobów klatki / czas klatki)       (2)
```
Wzór (1) jest ścisły tylko dla dekodowania ciągłego, w pełni nakładającego odczyt i dekodowanie (potok: DMA/odczyt XIP -> dekoder -> okno). Przy dostępie losowym, per miss: `t_miss = t_flash(clen) + t_decode(clen -> ulen) + t_narzut` (bez nakładania, jeśli ten sam rdzeń). Dla dobrze zaprojektowanego potoku (prefetch na drugim rdzeniu) dominuje `max(t_flash, t_decode)` (WNIOSEK).

**Probe (mikrobenchmark, uruchamiany przez KOVAL na rdzeniu docelowym lub jego wiernym modelu):**
1. **Zestaw próbek per klasa formatu** (z faktycznych danych użytkownika, ok. 8-64 KB, reprezentatywne dla klasy: `code-thumb2`, `font-bitmap`, `lut`, `weights`, `log-text`), po transformacjach klasy.
2. **Siatka:** kodek x poziom/parametr (STORE, LZ4B, LZ4B-HC, LZSS/tamp-like, FSE+LZ; okno i rozmiar części) x rozmiar części (256 B ... 16 KB) x słownik (brak/mały/duży).
3. **Pomiary na urządzeniu** (nie symulacja, bo cache, XIP i wait states zmieniają wynik): `cykle/bajt wyjścia` i `cykle/bajt wejścia` licznikiem cykli (DWT CYCCNT na M3+, systick na M0+, mcycle na RISC-V) dla każdej próbki, rozdzielnie: (a) dane i kod z SRAM, (b) dane z flasha XIP (pierwszy odczyt, zimny cache) i (c) w obecności aktywnego konsumenta, jeśli współdzielą magistralę/rdzeń. Mediana i P95. Rozmiar kodu i RAM dekodera.
4. **Wyjście probe'u:** tabela `(klasa, kodek, poziom, rozmiar_części, słownik) -> (ratio, v_dec [B/s], RAM, ROM, narzut indeksu)`, w pliku `probe.json` (proponowane rozszerzenie profilu urządzenia KOVAL; obecny format KHP v0, `docs/hardware-profile.md`, opisuje maszyny z Linuxem i nie zawiera takich pól, więc byłaby to zmiana addytywna wg jego rozdziału 9.1). Ratio liczy się na hoście (kompresja nie na MCU), prędkość dekodowania na urządzeniu. **Kompresja per klasa jest niezależna od urządzenia; prędkość dekodowania zależy od urządzenia**, więc można ją przeliczać dla rodziny rdzeni modelem cykli/bajt (np. M4 vs M33: ten sam kod, podobne cykle; M0+: ok. 2-3x więcej cykli bez instrukcji 32-bit i bez barrel shifter, PAMIĘĆ).

**Wybór w buildzie (per klasa/część):**
1. Odrzuć kandydatów, dla których `v_dec < R_wymagane(klasa)` (wymaganie z konsumenta (2), z marginesem np. 1,5x na wariancję i współdzielenie rdzenia) lub RAM/ROM dekodera przekracza budżet.
2. Z pozostałych wybierz kandydata o najwyższym `ratio_efektywny = ratio / (1 + indeks% + słownik%)`; przy remisie (np. w granicach 3%) o większej `v_dec` lub mniejszej energii.
3. Wybierz rozmiar części jako minimum `E[t_dostępu]` przy zadanym oknie (symulator na śladzie): małe części = niższe opóźnienie i większe pole słowników we flashu, duże = lepsze ratio; **wymagane `t_miss <= budżet opóźnienia konsumenta`** (np. deadline klatki).
4. Zastosuj **parsowanie rate-aware** po stronie enkodera: z `v_dec` mierzonego per kandydat wylicz wagę czasową fraz (koszt tokenu + koszt kopii w cyklach, liniowy na MCU bez cache; model hierarchiczny z pamięcią stosować tylko dla rdzeni z cache) i użyj schematu bicriteria (Farruggia i in.; DOK) lub prostej lambdy Lagrange'a: minimalizuj `bity + lambda x cykle`, z bisekcją po `lambda` do spełnienia (2). Dla LZ4/LZ4-HC najprostszy wariant: ograniczenie długości łańcuchów dopasowań i minimalnej długości dopasowania (mniej, dłuższe tokeny = szybsze dekodowanie; PAMIĘĆ).
5. Jeśli żaden kandydat nie spełnia (2): fallback `STORE` dla części gorących lub zwiększenie rezerwacji okna/prefetchu; KOVAL **zgłasza** niemożliwe do spełnienia ograniczenie, zamiast cicho obniżać wydajność.
6. Wynik wpisuje się do `CLASSTAB`; manifest zapisuje liczby z probe'u i użyte założenia (odtwarzalność).

**Ważna asymetria (WNIOSEK):** moc kompresji kupuje się głównie czasem kodowania na hoście (LZ4-HC, parser optymalny, trening słownika, wybór transformacji), który **nie obciąża dekodera**; zmiana prędkości dekodowania pochodzi z rodziny kodeka (LZ4 vs entropia), rozmiaru okna/części i długości tokenów. Dlatego typowo najpierw wyczerpuje się "darmowe" ratio (HC, słownik, transformacje, optymalne parsowanie), a dopiero potem schodzi się po drabinie kodeków kosztujących cykle dekodera.

**Rdzeń dekodujący jako "DSP":**
- **Architektura:** kolejka zadań `job = {src, clen, dst, ulen_max, class_id, tag}` w pamięci współdzielonej (SPSC ring), dekoder zwraca `{tag, status, ulen}`; ten sam interfejs obsługuje rdzeń, DMA-engine lub FPGA (podmiana wykonawcy bez zmiany formatu).
- **RP2040 / RP2350 (dwurdzeniowe M0+ / M33 lub Hazard3):** core1 uruchamia pętlę dekodera, core0 aplikację; komunikacja przez sprzętowe **FIFO między rdzeniami** (jednokierunkowe, głębokość 8 słów w RP2040) i muteksy SIO (PAMIĘĆ; zweryfikować), kolejka zadań w SRAM. Uwaga: **oba rdzenie dzielą magistralę SRAM i XIP cache**, więc dekoder czytający słownik z XIP przeszkadza core0 (strojenie: słownik w SRAM-bank dla core1 lub unikanie rywalizacji o bank; WNIOSEK). Na RP2040 dekoder to M0+: `v_dec` rzędu pojedynczych MB/s (patrz tabela).
- **ESP32-S3 (dwa rdzenie LX7):** core1 (APP_CPU) jako dekoder zadań; kolejki FreeRTOS lub ring w IRAM/DRAM; **uwaga na cache flasha współdzielony przez oba rdzenie** (kolizje przy XIP; DOK: ESP-IDF memory docs) oraz brak przyspieszenia SIMD PIE dla dekodowania tamp (ŹRÓDŁO: BENCHMARKS.md; PIE pomaga kompresji), więc rachunek dekodowania zakłada wersję skalarną.
- **STM32H7 dwurdzeniowe (M7 + M4, np. H745/H747; PAMIĘĆ):** M4 jako dekoder lub M7 jako dekoder dla ciężkich kodeków; kolejka w SRAM współdzielonej (D2/D3, zależnie od domeny; uważać na cache M7 i koherencję: pamięć współdzielona jako non-cacheable w MPU albo ręczne maintenance cache; PAMIĘĆ), sygnalizacja przez **HSEM** i IPCC/przerwania (PAMIĘĆ). W STM32H7B0 (jednordzeniowym) tamp daje 8,65 MB/s (ŹRÓDŁO).
- **Jednordzeniowe MCU ("logiczny proces"):** dekoder jako zadanie o wyższym priorytecie lub wątek z limitem czasu (budżet CPU %, np. <= 30%), uwzględniony w (2) jako `v_dec_eff = v_dec x udział_CPU`; opcjonalnie dekodowanie w idle lub między ramkami, co wymaga prefetchu opartego o schemat (znany następnik).
- **Sprzęt dedykowany:** ten sam `job`, inny wykonawca (Ethos-U jako dekoder wag, IP LZ4 na FPGA, jeśli dostępne); probe mierzy go jak każdego innego "rdzenia".

### Słowniki

- **Słownik na klasę**, nie na część. Klasa = (rodzaj danych, transformacja, kodek, słownik): `code-thumb2`, `font-bitmap`, `tile-indexed`, `lut-int16`, `weights-int8-conv`, `log-text`.
- 2-32 KB, **we flashu, nigdy kopiowane do RAM**; dekoder LZ czyta je jako "bufor sprzed bufora wyjściowego" (XIP: RP2040/2350 z QSPI, ESP32 przez cache MMU, STM32 flash wewnętrzny). Koszt RAM = 0, koszt flash = rozmiar słownika; KOVAL liczy opłacalność (suma oszczędności > rozmiar słownika). **Zastrzeżenie (ŹRÓDŁO: `lz4.h`):** standardowy `LZ4_decompress_safe_usingDict` ma szybką ścieżkę tylko, gdy `dst == dictStart + dictSize`; słownik we flashu używa wolniejszej ścieżki external-dict. Dlatego "0 B RAM" jest prawdziwe, ale **kosztuje prędkość dekodowania, którą trzeba zmierzyć** (probe: wariant A słownik we flashu, wariant B kopia słownika do RAM przed slotem).
- **Trening** (host): zstd COVER/fastCover na próbkach klasy; surowa zawartość słownika jako prefiks LZ4 (WNIOSEK: potwierdzić w prototypie, że słownik wytrenowany pod zstd działa dla LZ4 tak samo dobrze). Dla klas bez powtórzeń (wagi, LUT): **tablice entropii** (FSE/Huffman 256 B-1 KB) i transformacje zamiast słownika.
- Słownik globalny (np. 4 KB) + słownik klasy; max 2 odwołania na część (stała złożoność dekodera).
- **Wpływ słownika na rate-matching:** słownik zwykle zwiększa ratio dla małych części bez zmiany prędkości dekodowania na bajt (prefiks tylko wydłuża zasięg dopasowań; PAMIĘĆ), więc jest "darmowym" źródłem ratio dla rate-matched.

### Zestaw kodeków

| Kodek | Rola | RAM dekodera poza wyjściem | Uwagi |
|---|---|---|---|
| `STORE` | dane niekompresowalne/gorące | 0 | zawsze dostępny |
| `LZ4B` (+dict we flashu, także HC) | **domyślny** | ok. 0 | prosty, szybki, odpowiedni dla M0+ |
| `LZSS/tamp-like` | małe części, tekst | okno = wyjście | alternatywa przy ścisłym limicie kodu |
| `XFORM+LZ4B` | tablice liczbowe, kod | stała | delta, transpozycja bajtów/płaszczyzn, ARM-Thumb BCJ, bit-pack |
| `FSE/Huffman+LZ` (zstd-lite) | M4+/M7/M33 z zapasem kodu | 1-4 KB tablice | lepsze ratio (typowo 10-20% mniej niż LZ4, PAMIĘĆ), wolniejszy |
| `HWJOB` | DMA/rdzeń/FPGA | zależnie | ten sam format części |

Start: LZ4B + 3 transformacje; resztę dodać, gdy probe/Etap 0 pokaże zysk >10% przy spełnionym (2).

### Okno RAM i polityka wymiany

- Okno = sloty w klasach rozmiaru (512 B ... 16 KB; udziały dobiera KOVAL ze śladu). Metadane slotu: 8 B (id części, stan, pin-count, bit CLOCK).
- **Tryb jawny (L1):** **CLOCK z pinowaniem** plus podpowiedzi schematu o następniku (prefetch).
- **Tryb MemManage (L2):** MPU nie dostarcza bitu "accessed" (trafienia niewidoczne), więc **FIFO/second-chance z okresowym odjęciem uprawnień** (próbkowanie; PAMIĘĆ) albo polityka **statyczna** ze śladu budowy.
- **TinyML/dane sekwencyjne:** **statyczny harmonogram Belady'ego** znany z grafu (warstwa n+1 dekodowana, gdy n liczy); podwójne buforowanie; tu rate-matching (2) jest najostrzejszy.

### Przepływ błędu MemManage (L2) na Cortex-M33/M7

1. Aplikacja odwołuje się do adresu widoku V, którego slot nie jest rezydentny (region lub subregion wyłączony).
2. MemManage (włączony `SHCSR.MEMFAULTENA`, inaczej HardFault; PAMIĘĆ). Dane: `MMFSR.DACCVIOL`, adres w MMFAR gdy `MMARVALID` (DOK: Microchip). Instrukcje: `IACCVIOL`, adres z **zapisanego PC** ze stosu (MMFAR niewiarygodny; PAMIĘĆ).
3. Handler (uprzywilejowany): mapuje adres na widok/część, wybiera ofiarę, **odbiera jej uprawnienia**, zleca dekodowanie (na tym samym rdzeniu lub core1 z oczekiwaniem), nie dotyka okna ścieżką, która by znów faultowała (ta sama pułapka co `__ondemand_*` w Zephyrze; DOK).
4. Dla kodu: **DSB/ISB**, na M7/M33 z cache unieważnić I-cache i oczyścić D-cache dla zakresu (PAMIĘĆ). **W^X**: slot zapisywalny tylko dla handlera, potem RX.
5. Włączyć region/subregion slotu, wrócić; instrukcja jest powtarzana (błąd precyzyjny). LDM/STM z write-back: weryfikacja w ARM ARM (PAMIĘĆ).

**Wykonalność z limitami regionów:**
- **PMSAv8 (M33/M55/M85):** 8-16 regionów, bez subregionów (PAMIĘĆ). Po rezerwacjach (kod, peryferia, stos, dane jądra) zostaje zwykle **3-5 regionów na okno** = 3-5 widoków-zasobników.
- **PMSAv7 (M3/M4/M7):** region >= 256 B jest dzielony na **8 równych subregionów**, bit w polu SRD rejestru `MPU_RASR` wyłącza dany subregion; wyłączony subregion przepuszcza dopasowanie do nakładającego się regionu lub daje błąd, jeśli żaden nie pokrywa; dla rozmiarów 32/64/128 B subregionów nie ma (DOK: Microchip, onlinedocs.microchip.com "Subregions"). **PMSAv8 bez subregionów:** tabela porównawcza ST AN4838 pokazuje "Subregion disable: 8 bits, 8 bits, 8 bits, NA, NA" (nagłówki kolumn nie przeszły w streszczeniu, więc przypisanie "NA" do M33/M55 to WNIOSEK); Arm potwierdza "inny model programisty" v8-M (DOK ST). Do twardego potwierdzenia: Armv8-M ARM, rozdział MPU. Jeden region 8 KB + SRD = 8 slotów po 1 KB; dwa regiony = 16 slotów, więc **dla L2 v7-M jest lepsze niż v8-M** (WNIOSEK oparty na powyższych źródłach).
- **M0+/ARMv6-M:** tylko HardFault (DOK ST AN4838), brak MMFAR; **tylko L1**.
- **RISC-V PMP:** do 16 wpisów, wyjątki precyzyjne, `mtval` = adres (PAMIĘĆ).
- **MPU nie tłumaczy adresów**: część ma stały adres = overlay, z konfliktami (dwie części współdzielące widok wypychają się mimo wolnego RAM). Łagodzenie: kolorowanie konfliktów ze śladu w linkerze KOVAL.
- **DMA omija MPU** (WNIOSEK): "tylko okno" dotyczy CPU; dla DMA potrzebne TrustZone/GTZC/SAU lub bramki magistrali.

**Wniosek:** L2 jest wykonalne, ale gruboziarniste; **L1 jest jedynym trybem dającym elastyczne okno na każdym MCU**; L2 to dodatek (izolacja + przezroczystość dla kodu w overlayach).

### Bezpieczeństwo

- Indeks jest niezaufany, dopóki niezweryfikowany: podpis nagłówka+indeksu (np. Ed25519) lub HMAC; hasz indeksu (BLAKE2s-128 lub SHA-256 sprzętowy) przy mount; **lazy** per część: CRC16/32 (wykrywa uszkodzenia, nie atak) + opcjonalnie Merkle (korzeń w podpisanym nagłówku).
- **Dekoder ograniczony**: `decode(src, clen, dst, dst_cap, dict, dict_len)` sprawdza `src_ptr <= src_end`, `dst_ptr + len <= dst_end`, offset <= wyprodukowane + dict_len; pętle ograniczone przez `dst_cap`; brak rekurencji i alokacji. Bomby dekompresji nie istnieją, bo `ulen` jest w indeksie, `ulen <= rozmiar slotu`.
- **Kontrast**: blaris pomija kontrole granic przy zaufanym ładunku (DOK). KPA: **dwa warianty dekodera** (`trusted` dla ładunków z podpisem, `checked` zawsze dostępny); koszt kontroli kilka % (WNIOSEK, do zmierzenia). Uwaga dla rate-matched: **probe musi mierzyć wariant `checked`**, bo to on działa, gdy podpis nie obejmuje danej części.
- Fuzzing dekodera i walidatora indeksu na hoście (ASan; CPU wg reguły projektu: `taskset -c 0,1 nice -n 19 ionice -c3`). W^X i XN w MPU. Anti-rollback: licznik monotoniczny.

---

## Szkic formatu

Little-endian, wyrównanie 4 B, offsety bezwzględne od początku archiwum.

```
KPA1 archiwum
+---------------------------------------------------+
| HEADER (64 B)                                     |
|   magic "KPA1", ver_major.minor (u16 x2)          |
|   flags (u32): bit0 signed, bit1 merkle,          |
|                bit2 has_hw_jobs, bit3 big_offsets |
|   profile_id (u32)  ; hash profilu urządzenia     |
|   probe_id (u32)    ; hash probe.json (rate-match)|
|   granule_log2 (u8) ; np. 9 => 512 B              |
|   max_part_granules_log2 (u8) ; np. 4 => 16 G     |
|   window_slots_hint (u16)                         |
|   n_files (u32), n_parts (u32)                    |
|   n_classes (u16), n_dicts (u16)                  |
|   sections_off (u32), sections_n (u16)            |
|   index_hash (16 B, BLAKE2s-128 sekcji indeksu)   |
+---------------------------------------------------+
| SECTIONS: tablica (id u16, off u32, len u32)      |
+---------------------------------------------------+
| DIRIDX : minimalny perfect hash (CHD) lub         |
|          posortowane (hash32, file_id) 8 B/wpis   |
+---------------------------------------------------+
| FILETAB: 16 B / plik                              |
|   name_hash32 | name_off(STRTAB) u32              |
|   usize u32   | first_part u32                    |
|   n_parts u16 | unit_tab_id u16 | schema_ref u8   |
|   flags u8                                        |
+---------------------------------------------------+
| UNITTAB: opis pod-części (jednostek logicznych)   |
|   typ 0 FIXED   : stride u16, count u32           |
|   typ 1 OFFSETS : delta-varint z kotwicą co 16    |
|   typ 2 KEYED   : posortowane klucze (np. zakresy |
|                   kodów znaków) -> (część, off)   |
|   adres jednostki = (part_index, off_in_part)     |
|   (jak BGZF: wirtualny offset)                    |
+---------------------------------------------------+
| PARTTAB: 8 B / część                              |
|   in_off  u32  ; offset skompresowanych danych    |
|                 (jednostka 4 B)                   |
|   clen_m1 u16  ; długość skompresowana MINUS 1     |
|                 (1..65536; STORE 16 x 4096 mieści) |
|   ulen_g  u8   ; rozmiar wyjściowy w granulach    |
|                 (kod: 1,2,4,8,16)                 |
|   class   u8   ; indeks w CLASSTAB                |
|   + PARTCRC (2 B/część, sekcja równoległa)        |
|   out_off = suma prefiksowa ulen w pliku;         |
|   kotwica u32 co 16 części (styl EROFS compacted) |
+---------------------------------------------------+
| CLASSTAB: 24 B / klasa (pola poniżej = 19 B +     |
|           5 B zapasu/wyrównanie)                  |
|   codec u8   (0 STORE,1 LZ4B,2 LZSS,3 FSELZ,..)   |
|   level_param u8 (parametr enkodera; informacyjny)|
|   xform u8   (0 none,1 delta,2 transp,3 bcj,      |
|               4 bitpack,..) ; xform_arg u16       |
|   dict_id u16 (0 = brak) ; dict2_id u16 (global)  |
|   slot_class u8 ; flags u8 (executable,           |
|                prefetch_next, pinnable)           |
|   vdec_min_Bps u32 (zmierzone v_dec w probe, do   |
|                audytu rate-matched)               |
|   class_name (STRTAB) u32                         |
+---------------------------------------------------+
| DICTTAB: 16 B / słownik                           |
|   id u16, kind u8 (RAW_PREFIX, FSE_TABLE,         |
|   HUFF_TABLE, XFORM_PARAMS), flags u8,            |
|   off u32, len u32, crc32 u32                     |
|   (dane we flashu, czytane w miejscu)             |
+---------------------------------------------------+
| STRTAB, DICTDATA, PARTDATA                        |
+---------------------------------------------------+
| SIG: podpis nad HEADER+SECTIONS+indeksami         |
|      (+ opcjonalnie MERKLE)                       |
+---------------------------------------------------+
```
(Rozmiary są roboczą propozycją; w indeksie PARTTAB/FILETAB `clen_m1` czytamy jako `clen = clen_m1 + 1`.)

**Odwołanie do schematu (`schema_ref`)**: 8-bitowy indeks do `{ schema_id, schema_hash32 }` w STRTAB. Pełny schemat (JSON/CBOR) jest w artefakcie budowy KOVAL (odtwarzalność, weryfikacja zgodności z archiwum i profilem), nie na urządzeniu. `probe_id` wiąże archiwum z konkretnym zestawem pomiarów, na których oparto wybór (audyt rate-matched).

**Przykład schematu** (hostowy):
```json
{
  "schema": "lvgl-bitmap-font@1",
  "units": {
    "glyph_range": { "stride": "var", "key": "codepoint", "min_part_g": 2, "target_part_g": 4 }
  },
  "classes": {
    "glyph_bitmaps": { "xform": ["bitplane(bpp=4)"], "codec": "auto", "dict": "train:font-cjk-16kb",
                       "consumer_rate": "frame:16ms" },
    "glyph_meta":    { "xform": ["delta(u16)"], "codec": "auto" }
  },
  "cut_points": ["glyph_boundary"],
  "prefetch": "next_range"
}
```
(`codec: "auto"` oznacza wybór przez probe i ograniczenie `consumer_rate`.)

**Rozmiar indeksu (WNIOSEK, rachunek):** PARTTAB 8 B + PARTCRC 2 B + kotwica ok. 0,25 B = ok. 10,3 B/część. Część 2 KB wyjścia przy ratio 2:1 (1 KB skompresowane) = ok. **1,0%**; część 512 B ok. **4%**; 8 KB ok. **0,25%**. FILETAB 16 B + DIRIDX 8 B = 24 B/plik (1000 plików = 24 KB; dlatego małe pliki grupować w pliki wirtualne). Wersja zwarta (u16 clen, 24-bitowy in_off względem sekcji) ok. 6 B/część.

---

## Kompromisy

| Decyzja | Wybór | Uzasadnienie | Cena |
|---|---|---|---|
| Rozmiar części vs ratio | siatka k x G + przyciąganie do granic logicznych; domyślnie ok. 2 KB wyjścia | słownik we flashu odbudowuje historię; duże części kosztują RAM i opóźnienie | wymaga pomiaru; krzywa ratio vs rozmiar to pierwszy wynik Etapu 0 |
| Część stała vs logiczna | hybryda | patrz wyżej | złożoność packera |
| Słownik | per klasa, 2-32 KB, we flashu, w miejscu | 0 B RAM | musi się opłacać; KOVAL liczy |
| Indeks | tablica stałej szerokości + sumy prefiksowe | O(1), brak parsowania, mały | clen <= 64 KB; big_offsets jako flaga |
| Polityka wymiany | CLOCK + pin (L1); Belady (sekwencyjny/ML); FIFO + próbkowanie (L2) | MPU nie widzi trafień | L2 uboższe |
| MemManage | opcjonalny L2, 3-5 widoków (v8) lub 8-24 sloty (v7) | patrz wyżej | overlay: konflikty; M0+ wykluczone; DMA omija MPU |
| Dekompresor | programowy LZ4B domyślnie, na dedykowanym rdzeniu, jeśli jest | brak sprzętu w zwykłych MCU | M0+ kilka MB/s |
| Rate-matching | probe na urządzeniu + wybór z ograniczeniem (1)-(2), parsowanie z lambdą | zgodność z README; podstawy w bicriteria LZ77 i Oodle | złożoność buildu, wymaga dostępu do celu lub modelu cykli; wariancja (współdzielone magistrale) |
| Moc kompresji | najpierw "darmowa" (HC, słownik, transformacje), potem wyższa rodzina kodeka | koszt tylko po stronie enkodera | zakres ograniczony strukturą danych |
| Sprzęt | stały interfejs `decode(job)` | DMA/rdzeń/FPGA/Ethos-U opcjonalnie | brak gotowego MCU z peryferiałem (DOK negatywne) |
| Bezpieczeństwo | dekoder sprawdzający + podpis indeksu | niezaufany nośnik/OTA | kilka % czasu |

**Programowy dekompresor: liczby publiczne.** Patrz tabela w sekcji 9 (przegląd). Dla porównania część 2 KB wyjścia: tamp/RP2040 2048/1,48 MB/s = 1,4 ms; tamp/H7B0 0,24 ms (ŹRÓDŁO); **LZ4/M33 @160 MHz -O0: 2048/6,8 MB/s = 0,30 ms; heatshrink/M33: 2,7-4,1 ms** (DOK Frontiers, przeliczenie WNIOSEK). Odczyt flasha: QSPI XIP rzędu 20-100 MB/s (PAMIĘĆ; zależy od układu i trybu) to ok. 10-50 µs na 1 KB skompresowanego. **Rachunek nie zaprzecza tezie "v_dec dominuje":** dla LZ4 0,30 ms dekodowania vs 10-50 µs odczytu = dekodowanie 6-30x większe; dla heatshrink 100x. Wyjątek: wolny flash zewnętrzny SPI (np. 1-4 MB/s, tryb 1-bit) lub bardzo szybki dekoder w sprzęcie; wtedy dominuje B_flash i warto mocniej kompresować (wzór (1) rozstrzyga). Wniosek obowiązuje, ale jest uwarunkowany klasą flasha; probe ma mierzyć też `B_flash`. Zstd-lite (ok. kilkadziesiąt KB kodu, PAMIĘĆ) wykluczony z M0+/małych M4.

---

## Szacunki zysków

Zakresy to **PAMIĘĆ/WNIOSEK** (żaden korpus nie został zmierzony); Etap 0 je zastąpi.

| Obciążenie | Oczekiwane ratio (dostęp losowy, część ok. 2 KB, słownik) | Uwagi |
|---|---|---|
| Kod Thumb-2 | 1,4-1,7x z LZ4B+BCJ+słownik; 1,8-2,2x z entropią | kod już gęsty; profil "zimnego kodu" decyduje o zakresie |
| Czcionki bitmapowe (CJK, 4 bpp) | 2-4x | bit-plane + słownik |
| Grafika indeksowana / UI | 2-6x | zdjęcia nie |
| Tablice LUT | 3-10x (delta + bit-pack) | kodowania kolumnowe tanie |
| Wagi ML int8 | 1,1-1,4x lossless; 2-5x po przycięciu/klastrowaniu | Ethos-U: 1,14x (DOK); Deep Microcompression 55,8x to kwantyzacja+przycinanie (DOK) |
| Logi tekstowe/szablonowe | 4-10x | szablony zdarzeń w słowniku klasy |

**Mnożnik efektywnej pojemności:** `ratio_efektywny = ratio / (1 + indeks% + słowniki%)`. Dla mieszanki "aplikacja z czcionkami/grafiką/LUT": **1,6-2,5x** dla danych, **1,3-1,6x** dla zimnego kodu, **<= 1,3x** dla wag bez przycinania.

**Wpływ rate-matched na zyski:** jeśli konsument wymaga B większego niż `v_dec` kodeka najmocniejszego, ratio spada do poziomu kodeka dopuszczalnego. Przykład (WNIOSEK z liczb ŹRÓDŁO/DOK): konsument 1 MB/s na RP2040 @125 MHz core1: tamp (1,48 MB/s, ŹRÓDŁO) mieści się z marginesem 1,5x ledwo; heatshrink (ok. 0,3-0,4 MB/s po przeliczeniu liczb Frontiers z M33 @160 na M0+ @125, rząd wielkości, PAMIĘĆ/WNIOSEK) już nie; zstd na blokach 512 B zależnie od danych 0,4-4 MB/s (połowa liczb kripton @250 MHz), więc mieści się tylko dla "łatwych" danych i wymaga mierzenia **per klasa, nie per kodek**; LZ4 jest tu naturalnym kandydatem. Na H7 (tamp 8,6 MB/s, ŹRÓDŁO) mieści się ok. 6x większy budżet.

**Koszty (WNIOSEK):** RAM okna 16-64 KB (10-25% RAM MCU 128-256 KB); miss 0,2-1,5 ms (2 KB); energia: dekodowanie kosztuje cykle (30-90 cykli/B tamp, mniej LZ4B), zysk energetyczny tylko przy wolnym zewnętrznym flashu, przy wewnętrznym raczej koszt (zmierzyć). **Zysk pojemności jest realny tylko wtedy, gdy flash jest ograniczeniem**: RP2040/RP2350 z tanim 16 MB QSPI rzadko; STM32 1-2 MB, nRF52/53 0,5-1 MB, ESP32-C3 tak.

### TinyML: ocena "killer use case"

- **Za:** deterministyczny dostęp (prefetch bez pudeł, brak polityki wymiany); schemat TFLite/ONNX daje granice "tensor/kanał wyjściowy"; wagi to największy konsument flasha; konsument ma znane tempo (2), więc **rate-matching jest tu najczystszy**; wzorce istnieją (Ethos-U, TFLM compression; DOK).
- **Przeciw:** (1) słabe lossless int8 (ok. 1,1-1,4x), więc zysk wymaga przycinania/klastrowania (można jako preprocess KOVAL); (2) **przepustowość**: warstwy FC/attention zużywają ok. 1 B wag/MAC, M4 SIMD int8 ma rząd 1-2 MAC/cykl (PAMIĘĆ), czyli dekoder musiałby dawać setki MB/s przy 1-10 MB/s programowo; **opłaca się dla splotów** (każdy bajt wag użyty H x W razy). Wzór (2) policzony dla warstwy to natychmiast pokaże: probe odrzuci FC. (3) MCUNet rozwiązuje RAM aktywacji, nie flash (DOK); dopiero kombinacja patch-based + kompresja wag + okno daje model "większy niż flash i RAM".
- **Werdykt (WNIOSEK):** dobry drugi demo, nie pierwszy; pierwszy: **czcionki + grafika**.

---

## Pierwszy prototyp

**Etap 0 (host, bez sprzętu, 1-2 tygodnie):** packer + symulator okna (Rust/Python).
- Wejścia: czcionka CJK (BDF/PCF/LVGL), ikony/kafle, ELF Cortex-M (próbki Zephyr), model TFLite int8, logi.
- Wyniki: ratio vs rozmiar części (256 B-16 KB) z/bez słownika; narzut indeksu; ślad dostępu -> miss rate przy oknie N KB; **tabela ratio per kodek/poziom** (połowa probe'u; reszta wymaga sprzętu).
- Wyrocznia: zstd + słownik, xz+BCJ, OpenZL jako górna granica. CPU wg reguły projektu.

**Etap 1 (sprzęt, tryb jawny L1 + probe):**
- **Płytka:** **RP2350** (M33 z MPU, 520 KB SRAM, dwa rdzenie, XIP, tania; PAMIĘĆ: 8 regionów MPU na stan zabezpieczeń, zweryfikować) albo **STM32U575/U585** (M33, 2 MB flash, ok. 786 KB SRAM; DOK: Frontiers 2026 użył U575 do LZ4/FastLZ/Heatshrink, więc jest punkt odniesienia). Obie umożliwiają mierzenie na rdzeniu M33; RP2350 daje **core1 jako DSP dekodujący**. ESP32-S3 odradzam na start (inny model MMU/cache, flash zewnętrzny).
- **Kodek:** `LZ4B` + słownik we flashu; porównawczo `tamp` (<5 KB, komponent ESP-IDF; DOK).
- **Probe:** mikrobenchmark siatki kodek x poziom x rozmiar części x klasa (opisany w "Spójny projekt"); wynik `probe.json` jako pierwszy produkt wymierny dla KOVAL.
- **Demo:** przeglądarka czcionek CJK + kafli; metryki: flash zajęty (raw vs KPA), miss rate, ms/miss, `B_eff` vs `R_konsumenta` (np. 60 klatek/s), energia.

**Etap 2 (L2): wybór płytki przepuszczony przez kryteria z tego dokumentu.** Etap 1 na M33 (PMSAv8, brak subregionów, 3-5 widoków) testowałby *najgorszy przypadek* L2, więc dla Etapu 2 oceniam trzy opcje:

| Kryterium | RP2350/STM32U5 (M33, PMSAv8) | STM32H745/H747 (M7 + M4, PMSAv7; PAMIĘĆ) | STM32H7B0 (jeden M7, PMSAv7) |
|---|---|---|---|
| Sloty L2 (subregiony) | 3-5 widoków | 8-16+ slotów (SRD), WNIOSEK z DOK Microchip | j.w. |
| MemManage z adresem | tak (M33) | tak (M7/M4) | tak |
| Drugi rdzeń jako DSP dekodujący | RP2350 tak (core1); U5 nie | **tak** (M4 dekoduje, M7 aplikacja lub odwrotnie) | nie |
| Zmierzona referencja dekodera | U575: LZ4 itd. (DOK Frontiers) | H7B0: tamp 8,65 MB/s (ŹRÓDŁO) | tamp 8,65 MB/s |
| Koherencja pamięci | prosta (M33 bez D-cache w RP2350/U575, PAMIĘĆ) | **trudna**: cache M7, pamięć współdzielona, HSEM | cache M7 (I+D) |
| Koszt/ryzyko | niski | wyższe | średnie |

Rekomendacja: **Etap 2 na STM32H745/H747 (lub podobnym H7 dwurdzeniowym)**, bo spełnia jednocześnie trzy kryteria projektu: PMSAv7 z subregionami (więcej slotów L2), drugi rdzeń jako dekoder (rate-matched), znana referencja tamp 8,65 MB/s (ŹRÓDŁO). Cena: złożoność koherencji cache M7 (okno jako non-cacheable lub ręczne maintenance, PAMIĘĆ). Jeśli ta złożoność okaże się zbyt duża, Etap 2 może zostać na M33 i **jawnie** zaakceptować ograniczenie 3-5 widoków jako test najgorszego przypadku. Zakres: MemManage-overlay dla zimnego kodu + izolacja okna; ocena kosztu złożoności.

**Etap 3 (TinyML):** wagi per warstwa konwolucyjna z harmonogramem statycznym i rate-matched; porównanie z TFLM-compression i patch-based inference.

### Miejsce KOVAL

KOVAL zna profil urządzenia, więc w buildzie:
1. czyta profil (rdzenie, MPU: regiony, RAM, flash, XIP, prędkość flasha, cache, rdzeń dekodujący);
2. **uruchamia probe** (lub używa zapisanego `probe.json` dla rodziny rdzeni) i wyznacza `v_dec` per kandydat;
3. uruchamia **tuner**: granula, rozmiar części, sloty okna, słowniki, kodek i poziom per klasa, minimalizując `miss_rate x t_miss` przy ograniczeniach (1), (2), RAM, flash;
4. ładuje ślad (symulator/uruchomienie) dla widoków (kolorowanie konfliktów), polityki i prefetchu;
5. generuje: archiwum KPA, tablice klas w C (`const`), linker script z widokami, konfigurację MPU, kod kolejki zadań dla rdzenia dekodującego, oraz **manifest** (schema_hash, profile_id, probe_id, parametry) dla weryfikowalności i buildów odtwarzalnych;
6. weryfikuje po budowie: round trip każdej części na hoście, testy graniczne indeksu, audyt `B_eff >= R_konsumenta` z liczb probe'u.

---

## Ryzyka

1. **Ratio niższe od oczekiwanego** (kod Thumb, wagi int8). Bramka: Etap 0; jeśli ratio < 1,3x dla docelowego obciążenia, dla niego nie warto.
2. **Gruboziarnistość MPU (overlay, 3-5 widoków)**: L2 może być za kruche; L1 jako fundament.
3. **M0+ bez MemManage**: RP2040 wykluczony z L2.
4. **DMA omija MPU**: "tylko okno" jest niepełne bez zabezpieczeń platformy.
5. **Przepustowość programowego dekodera** (1-10 MB/s) wyklucza obciążenia o wysokim stosunku bajtów na cykl (FC/attention); rate-matched to wykrywa, ale nie naprawia.
6. **Rate-matched: wariancja pomiaru.** Współdzielone magistrale i cache XIP między rdzeniami (RP2040/RP2350, ESP32-S3), I-cache, wait states zmieniają v_dec w czasie; margines 1,5x i pomiar P95 w obecności konsumenta; probe może nie odtworzyć obciążenia produkcyjnego.
7. **Złożoność obsługi błędu** (cache I/D, LDM/STM, wyjątki zagnieżdżone). Zephyr dokumentuje tę klasę problemów (DOK).
8. **Bezpieczeństwo OTA/nośnika**: zaufany dekoder bez granic (jak blaris) to ryzyko; wymagany wariant sprawdzający i podpis.
9. **Luki badania:** brak liczb LZ4 na M0+ i na M4 przy -O2 (są: M33 -O0 z Frontiers, zstd/heatshrink na M0+ @250 MHz z kripton na danych syntetycznych); niepotwierdzone: liczby Kraken, rozmiar strony MMU ESP32-S3, brak subregionów w PMSAv8 (jest tylko pośrednio z tabeli ST), regiony MPU w RP2350, ExecuTorch (nieczytany), FIFO rdzeni RP2040, szczegóły HSEM STM32H7, wznawianie LDM/STM, nazwa i semantyka parametrów speed/size w API Oodle. Wyszukiwanie sprzętowych peryferiali dekompresji było szerokie, ale nie obejmowało czytania manuali producentów.
10. **Dojrzałość źródeł:** preprinty 2026 (blaris, Deep Microcompression, Frontiers) znam ze streszczeń; zweryfikować przed publicznym cytowaniem.
11. **Licencje:** OpenZL i tamp sklonowane do czytania; licencji nie sprawdzano przed ewentualnym użyciem kodu.

---

## Źródła

**ŹRÓDŁO (przeczytane lokalnie):**
- `ideas/streamed-paged-archive/README.md` (w tym "Rate-matched compression", linie 50-76).
- `<shallow clone>/tamp/devices/BENCHMARKS.md` (klon `https://github.com/BrianPugh/tamp`).
- `<shallow clone>/rp2040-compressiontest/README.md` (klon `https://github.com/kripton/rp2040-compressiontest`; wyniki heatshrink/zlib/zstd/snappy/brotli @250 MHz).
- `<shallow clone>/lz4/lib/lz4.h`, `lz4hc.h` (klon `https://github.com/lz4/lz4`): `LZ4_decompress_safe_usingDict`, `LZ4_favorDecompressionSpeed`.
- `<shallow clone>/zstd/contrib/seekable_format/zstd_seekable_compression_format.md` (klon `https://github.com/facebook/zstd`).
- `<shallow clone>/openzl/` (klon `https://github.com/facebook/openzl`; `src/openzl/decompress` ok. 7 000 linii, `src/openzl/codecs` ok. 66 000 linii; README bez wzmianki o swobodnym dostępie).

**DOK (web w tej sesji; streszczenia wyszukiwarki lub fetch):**
- OpenZL: https://engineering.fb.com/2025/10/06/developer-tools/openzl-open-source-format-aware-compression-framework ; https://arxiv.org/abs/2510.03203 ; https://www.phoronix.com/news/openzl-0.2-released ; https://github.com/facebook/openzl
- Oodle: https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Core/FOodleDataCompression__ECompress- ; https://www.radgametools.com/oodlekraken.htm ; https://radgametools.com/oodlemermaidselkie.htm ; https://radgametools.com/oodleleviathan.htm ; https://www.radgametools.com/oodlecompressors.htm ; https://radgametools.com/oodlewhatsnew.htm
- Bicriteria LZ77: https://arxiv.org/abs/1307.3872 ; https://arpi.unipi.it/bitstream/11568/486470/2/bczip_soda14.pdf ; poster https://cs.au.dk/~gerth/madalgo/old-madalgo.au.dk/img/SS2012/Posters/Andrea%20Farruggia.pdf
- zstd (tabela lzbench): https://github.com/facebook/zstd
- tamp vs heatshrink: https://github.com/BrianPugh/tamp ; https://tamp.readthedocs.io
- blaris: https://arxiv.org/abs/2611.22900
- EROFS: https://docs.kernel.org/filesystems/erofs.html
- ZIM: https://openzim.org/wiki/ZIM_File_Format/4 ; https://en.wikipedia.org/wiki/ZIM_(file_format)
- Zephyr demand paging: https://docs.zephyrproject.org/latest/kernel/memory_management/demand_paging.html
- ARM MPU: https://developer.arm.com/community/arm-community-blogs/b/architectures-and-processors-blog/posts/what-s-new-with-the-memory-protection-unit-mpu-in-cortex-m23-and-cortex-m33 ; ST AN4838 https://www.st.com/resource/en/application_note/dm00272912-managing-memory-protection-unit-stm32-mcus-stmicroelectronics.pdf
- MMFAR: https://onlinedocs.microchip.com/oxy/GUID-199548F4-607C-436B-80C7-E4F280C1CAD2-en-US-1/GUID-28271667-21CE-45CC-9597-36CBFE058B7D.html
- LZ4 dla Cortex-M0: https://developer.arm.com/community/arm-community-blogs/b/architectures-and-processors-blog/posts/lz4-decompression-routine-for-cortex-m0-and-later
- SEGGER emCompress: https://www.segger.com/products/compression/emcompress/emcompress-embed/
- Silicon Labs LZ4: https://docs.silabs.com/mcu-bootloader/3.2.1/gecko-bootloader-api/lz4-decompressor
- kripton RP2040 compression test: https://awesome.ecosyste.ms/projects/github.com%2Fkripton%2Frp2040-compressiontest
- Frontiers (STM32U575, pełny tekst, tabele): https://www.frontiersin.org/journals/computer-science/articles/10.3389/fcomp.2026.1925314/full
- MPU subregiony v7-M: https://onlinedocs.microchip.com/oxy/GUID-199548F4-607C-436B-80C7-E4F280C1CAD2-en-US-1/GUID-69149496-AB05-4451-A33D-C4651C81B1BA.html ; ST AN4838 (tabela porównawcza): https://www.st.com/content/st_com/en/technical-documents/an4838-introduction-to-memory-protection-unit-management-on-stm32-mcus-stmicroelectronics_asset/chunk-003-topic-an4838-mpu-features-comparison-between-cortex-cores.html
- ExecuTorch Arm Ethos-U (nieczytane): https://docs.pytorch.org/executorch/stable/backends/arm-ethos-u/arm-ethos-u-overview.html
- Kaitai/ImHex: https://lwn.net/SubscriberLink/924133/6e25149bb7fa09ca/ ; https://arxiv.org/pdf/1812.01324
- Xbox/DirectStorage: https://news.xbox.com/en-us/2020/07/14/a-closer-look-at-xbox-velocity-architecture/ ; https://devblogs.microsoft.com/directx/directstorage-1-1-now-available/ ; https://developer.nvidia.com/blog/accelerating-load-times-for-directx-games-and-apps-with-gdeflate-for-directstorage
- Rdzenie LZ4 HW: https://github.com/FarisHijazi/LZ4-Decompressor-Verilog ; https://www.altera.com/asap/offering/po-1678/lz4snp-d-lz4snappy-data-decompressor ; https://xilinx.github.io/Vitis_Libraries/data_compression/2021.1/source/L2/lz4.html
- Kompresja kodu: https://www.cs.ubc.ca/~will/papers/CACM-compr.pdf ; https://tnm.engin.umich.edu/wp-content/uploads/sites/353/2017/12/charlesl.pdf
- Patenty: US 10931301, 10541708, 7861073, 8674858 (image-ppubs.uspto.gov)
- MCUNetV2: https://arxiv.org/html/2110.15352v2
- Wagi/TinyML: https://arxiv.org/pdf/2609.05081 ; https://www.arxiv.org/pdf/2201.11651 ; https://arxiv.org/pdf/2401.09068
- Arm Ethos-U / Vela: https://developer.arm.com/community/arm-community-blogs/b/ai-blog/posts/pruning-clustering-arm-ethos-u-npu ; https://pypi.org/project/ethos-u-vela
- ESP-IDF MMU: https://docs.espressif.com/projects/esp-idf/en/v5.3/esp32s3/api-reference/system/mm.html

**PAMIĘĆ (do zweryfikowania, nie czytane w tej sesji):** squashfs, zstd seekable format, BGZF/htslib, xz BCJ, WARC/CDX, Parquet/ORC, HDF5/Zarr, SQLite VFS kompresji, Brotli (RFC 7932), FSST (VLDB 2020), ALP (SIGMOD 2024), BtrBlocks (SIGMOD 2023), Lepton/brunsli/precomp, PAQ/cmix, IBM CodePack, Deep Compression (ICLR 2016), CCRP (MICRO 1992), PS5 Kraken, IBM z15 DFLTCC, Intel QAT/IAA, ARMv7-M subregiony MPU, RISC-V PMP, 010 Editor, Construct, Spicy, DFDL, GNU ld OVERLAY, LZ4-HC/lzav/lizard (własności), liczby regionów MPU RP2350, FIFO RP2040, HSEM STM32H7, rozmiar strony MMU ESP32-S3, parametry speed/size w API Oodle.
