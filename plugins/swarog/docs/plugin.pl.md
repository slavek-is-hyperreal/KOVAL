# SWARog

Podczas kompilacji zastępuje rozkazy x86, których docelowy procesor nie ma:
rozkazy wektorowe nowszych procesorów tymi, które on ma, a niektóre inne małą
funkcją, która robi to samo.

Ładują go kompilatory wtyczek C i C++ (LLVM 19) oraz Rust (LLVM 23), tylko
w budowaniach, które KOVAL robi ze SWARogiem: gdy prosi o to projekt albo gdy
gotowy program ma rozkazy, których docelowy procesor nie wykona. Czyta i zmienia
źródła podczas kompilacji. Jego pliki leżą na osobnym dysku, który budowanie
może tylko czytać.

To, co mówi o swojej pracy, jest deklaracją: KOVAL i tak bada gotowy program.
`data/instructions.json` wymienia, co się dzieje z każdym rozkazem na pięciu
procesorach.
