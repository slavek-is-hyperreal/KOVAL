# Doktor

Czyta gotowe programy i biblioteki z budowania i mówi, których rozkazów
docelowy procesor nie wykona. Rozkaz, który działa dopiero po tym, jak program
zapytał o niego procesor, liczy się jako chroniony, jeśli da się to udowodnić.

Działa po budowaniu, we własnej maszynie, bez sieci. Dostaje gotowe pliki i
cechy docelowego procesora, a ze źródeł nic. Czyta programy x86, biblioteki
współdzielone i statyczne. Skryptów, archiwów i programów na inne procesory nie
czyta; KOVAL wymienia je w zapisie zadania.

Doktor tylko zgłasza. Co z tego wynika, rozstrzyga KOVAL według ustawień
projektu. Gdy doktor nie dojdzie do końca albo nie da poprawnej odpowiedzi,
budowanie się nie udaje.

To, co znalazł, może później przeczytać każdy, kto ma prawo `doctor.report.read`:

    koval plugin call doctor report ZADANIE
    koval plugin call doctor findings ZADANIE --filter needs=avx2

`report` ma jeden wiersz na plik. Wynik to `fits` (wszystko, czego procesor nie
ma, stoi za udowodnionym sprawdzeniem), `needs_action` (coś nie stoi),
`incomplete` (nie przeczytano w całości), `not_read` (nie przeczytano) albo
`left_out` (KOVAL wyjął bibliotekę z wyniku). `findings` podaje pierwszych 20
rozkazów z każdego pliku.
