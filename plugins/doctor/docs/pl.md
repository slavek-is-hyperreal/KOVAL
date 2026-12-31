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
