# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""What an x86 instruction does, in a few plain words of our own, English and Polish (imported by instructions.py).

The text is made from the name in the catalogue of Intel XED by the rules below; written once, it does not depend on what
SWARog can do. Nothing is taken from Intel's or anybody's documentation. A name that no rule covers gets no text, never
a guess: compat.py prints how many there are.
"""
import re

# the kind of number at the end of a name
T = {
    "PS": ("several 32-bit fractions", "kilka ułamków 32-bitowych"), "PD": ("several 64-bit fractions", "kilka ułamków 64-bitowych"),
    "PH": ("several 16-bit fractions", "kilka ułamków 16-bitowych"), "BF16": ("several BF16 fractions (16 bits, for AI)", "kilka ułamków BF16 (16 bitów, dla AI)"),
    "SS": ("one 32-bit fraction", "jeden ułamek 32-bitowy"), "SD": ("one 64-bit fraction", "jeden ułamek 64-bitowy"), "SH": ("one 16-bit fraction", "jeden ułamek 16-bitowy"),
    "B": ("several 8-bit numbers", "kilka liczb 8-bitowych"), "W": ("several 16-bit numbers", "kilka liczb 16-bitowych"),
    "D": ("several 32-bit numbers", "kilka liczb 32-bitowych"), "Q": ("several 64-bit numbers", "kilka liczb 64-bitowych"),
    "X4": ("four at a time", "po cztery"),
}
UT = {k: ("several %s-bit numbers without a sign" % n, "kilka liczb %s-bitowych bez znaku" % n) for k, n in (("B", 8), ("W", 16), ("D", 32), ("Q", 64))}
F, I = "(PS|PD|PH|SS|SD|SH|BF16)", "([BWDQ])"
BITS = {"B": 8, "W": 16, "D": 32, "Q": 64}
COND = {
    "B": ("smaller, without a sign", "mniejsze, bez znaku"), "BE": ("smaller or equal, without a sign", "mniejsze lub równe, bez znaku"),
    "NB": ("not smaller, without a sign", "nie mniejsze, bez znaku"), "NBE": ("larger, without a sign", "większe, bez znaku"),
    "L": ("smaller", "mniejsze"), "LE": ("smaller or equal", "mniejsze lub równe"), "NL": ("not smaller", "nie mniejsze"), "NLE": ("larger", "większe"),
    "O": ("too large for the register", "za duże na rejestr"), "NO": ("fits into the register", "mieści się w rejestrze"),
    "P": ("an even number of ones", "parzysta liczba jedynek"), "NP": ("an odd number of ones", "nieparzysta liczba jedynek"),
    "S": ("negative", "ujemne"), "NS": ("not negative", "nieujemne"), "Z": ("equal", "równe"), "NZ": ("not equal", "różne"),
    "E": ("equal", "równe"), "NE": ("not equal", "różne"), "U": ("cannot be compared", "nie da się porównać"), "NU": ("can be compared", "da się porównać"),
}
CC = "(N?BE?|N?LE?|N?[OPSZ])"
STRING = {"MOVS": ("Copies %s from one place in memory to another", "Kopiuje %s z jednego miejsca pamięci w drugie"),
          "CMPS": ("Compares %s at two places in memory", "Porównuje %s w dwóch miejscach pamięci"),
          "SCAS": ("Compares %s in memory with a register", "Porównuje %s w pamięci z rejestrem"),
          "LODS": ("Reads %s from memory and moves on", "Czyta %s z pamięci i przechodzi dalej"),
          "STOS": ("Writes %s to memory and moves on", "Zapisuje %s do pamięci i przechodzi dalej"),
          "INS": ("Reads %s from a device into memory", "Czyta %s z urządzenia do pamięci"),
          "OUTS": ("Sends %s from memory to a device", "Wysyła %s z pamięci do urządzenia")}
SIZE = {"B": ("one byte", "jeden bajt"), "W": ("2 bytes", "2 bajty"), "D": ("4 bytes", "4 bajty"), "Q": ("8 bytes", "8 bajtów")}
REPEAT = {"REP": ("; repeats it as often as a counter says", "; powtarza to tyle razy, ile mówi licznik"),
          "REPE": ("; repeats it as long as they are equal", "; powtarza to, dopóki są równe"),
          "REPNE": ("; repeats it until they are equal", "; powtarza to, aż będą równe")}

# The names without a rule. A text ends without a full stop.
EXACT = {k: (en, pl) for line in """
AAA|Corrects an addition of decimal digits|Poprawia dodawanie cyfr dziesiętnych
AAS|Corrects a subtraction of decimal digits|Poprawia odejmowanie cyfr dziesiętnych
AAM|Splits a product into two decimal digits|Rozkłada iloczyn na dwie cyfry dziesiętne
AAD|Prepares two decimal digits for a division|Przygotowuje dwie cyfry dziesiętne do dzielenia
DAA|Corrects an addition of packed decimal digits|Poprawia dodawanie spakowanych cyfr dziesiętnych
DAS|Corrects a subtraction of packed decimal digits|Poprawia odejmowanie spakowanych cyfr dziesiętnych
ADD|Adds two whole numbers|Dodaje dwie liczby całkowite
ADC|Adds two whole numbers and the carry of the last addition|Dodaje dwie liczby całkowite i przeniesienie z poprzedniego dodawania
SUB|Subtracts whole numbers|Odejmuje liczby całkowite
SBB|Subtracts whole numbers and the borrow of the last subtraction|Odejmuje liczby całkowite i pożyczkę z poprzedniego odejmowania
AND|Keeps the bits that are 1 in both numbers|Zostawia bity, które są jedynką w obu liczbach
OR|Keeps the bits that are 1 in at least one number|Zostawia bity, które są jedynką choć w jednej liczbie
XOR|Keeps the bits that differ|Zostawia bity, którymi liczby się różnią
NOT|Turns every bit round|Odwraca każdy bit
NEG|Changes the sign of a number|Zmienia znak liczby
INC|Adds one|Dodaje jeden
DEC|Subtracts one|Odejmuje jeden
MUL|Multiplies whole numbers without a sign|Mnoży liczby całkowite bez znaku
IMUL|Multiplies whole numbers|Mnoży liczby całkowite
DIV|Divides whole numbers without a sign|Dzieli liczby całkowite bez znaku
IDIV|Divides whole numbers|Dzieli liczby całkowite
CMP|Compares two numbers|Porównuje dwie liczby
TEST|Looks which bits two numbers share|Sprawdza, które bity są wspólne dla dwóch liczb
MOV|Copies a value|Kopiuje wartość
MOV_CR|Reads or sets a control register of the processor|Czyta albo ustawia rejestr sterujący procesora
MOV_DR|Reads or sets a register for debugging|Czyta albo ustawia rejestr do szukania błędów
MOVZX|Copies a small number into a larger place and fills up with zeros|Kopiuje małą liczbę w większe miejsce i dopełnia zerami
MOVSX|Copies a small number into a larger place and keeps its sign|Kopiuje małą liczbę w większe miejsce i zachowuje znak
MOVSXD|Copies a 32-bit number into 64 bits and keeps its sign|Kopiuje liczbę 32-bitową w 64 bity i zachowuje znak
XCHG|Swaps two values|Zamienia dwie wartości miejscami
XADD|Adds and hands back the old value|Dodaje i oddaje starą wartość
CMPXCHG|Replaces a value in memory, but only if it is still the expected one|Podmienia wartość w pamięci, ale tylko gdy jest nadal taka, jak oczekiwano
CMPXCHG8B|The same with 8 bytes: replaces them only if they are still as expected|To samo na 8 bajtach: podmienia je tylko, gdy są nadal takie, jak oczekiwano
CMPXCHG16B|The same with 16 bytes: replaces them only if they are still as expected|To samo na 16 bajtach: podmienia je tylko, gdy są nadal takie, jak oczekiwano
LEA|Calculates an address without reading from it|Oblicza adres, ale z niego nie czyta
XLAT|Looks a byte up in a table|Odszukuje bajt w tabeli
PUSH|Puts a value on the stack|Odkłada wartość na stos
POP|Takes a value from the stack|Zdejmuje wartość ze stosu
PUSHA|Puts all registers on the stack|Odkłada wszystkie rejestry na stos
PUSHAD|Puts all 32-bit registers on the stack|Odkłada wszystkie rejestry 32-bitowe na stos
POPA|Takes all registers from the stack|Zdejmuje wszystkie rejestry ze stosu
POPAD|Takes all 32-bit registers from the stack|Zdejmuje wszystkie rejestry 32-bitowe ze stosu
ENTER|Prepares the stack at the start of a function|Przygotowuje stos na początku funkcji
LEAVE|Clears the stack at the end of a function|Sprząta stos na końcu funkcji
BOUND|Checks that an index lies within a table|Sprawdza, czy indeks mieści się w tabeli
CALL_NEAR|Calls a function|Woła funkcję
CALL_FAR|Calls a function in another segment of memory|Woła funkcję w innym segmencie pamięci
RET_NEAR|Returns from a function|Wraca z funkcji
RET_FAR|Returns from a function into another segment of memory|Wraca z funkcji do innego segmentu pamięci
JMP|Jumps to another place in the program|Skacze w inne miejsce programu
JMP_FAR|Jumps into another segment of memory|Skacze do innego segmentu pamięci
JMPABS|Jumps to a full 64-bit address|Skacze pod pełny adres 64-bitowy
LOOP|Counts down and jumps while the counter is not zero|Odlicza i skacze, dopóki licznik nie jest zerem
LOOPE|Counts down and jumps while the counter is not zero and the values are equal|Odlicza i skacze, dopóki licznik nie jest zerem, a wartości są równe
LOOPNE|Counts down and jumps while the counter is not zero and the values differ|Odlicza i skacze, dopóki licznik nie jest zerem, a wartości są różne
JCXZ|Jumps if the 16-bit counter is zero|Skacze, gdy 16-bitowy licznik jest zerem
JECXZ|Jumps if the 32-bit counter is zero|Skacze, gdy 32-bitowy licznik jest zerem
JRCXZ|Jumps if the 64-bit counter is zero|Skacze, gdy 64-bitowy licznik jest zerem
INT|Calls the operating system or a handler by number|Woła system operacyjny albo obsługę o danym numerze
INT1|Stops for a debugger, meant for hardware|Zatrzymuje dla debuggera, pomyślane dla sprzętu
INT3|Stops for a debugger|Zatrzymuje dla debuggera
INTO|Calls the system if a result was too large|Woła system, gdy wynik był za duży
IRET|Returns from an interruption|Wraca z przerwania
IRETD|Returns from an interruption, 32-bit|Wraca z przerwania, wersja 32-bitowa
IRETQ|Returns from an interruption, 64-bit|Wraca z przerwania, wersja 64-bitowa
HLT|Lets the processor sleep until something happens|Usypia procesor, aż coś się wydarzy
IN|Reads from a device|Czyta z urządzenia
OUT|Sends to a device|Wysyła do urządzenia
CLC|Clears the carry|Kasuje przeniesienie
STC|Sets the carry|Ustawia przeniesienie
CMC|Turns the carry round|Odwraca przeniesienie
CLD|Text and tables are walked forwards|Napisy i tabele będą czytane do przodu
STD|Text and tables are walked backwards|Napisy i tabele będą czytane do tyłu
CLI|No interruptions from now on|Od teraz bez przerwań
STI|Allows interruptions again|Znów pozwala na przerwania
LAHF|Copies the flags into a register|Kopiuje flagi do rejestru
SAHF|Copies a register into the flags|Kopiuje rejestr do flag
SALC|Fills a byte with the carry; never officially described|Wypełnia bajt przeniesieniem; nigdy oficjalnie nieopisana
UDB|Always fails, on purpose|Zawsze kończy się błędem, celowo
UD0|Always fails, on purpose|Zawsze kończy się błędem, celowo
UD1|Always fails, on purpose|Zawsze kończy się błędem, celowo
UD2|Always fails, on purpose: marks a place that must never be reached|Zawsze kończy się błędem, celowo: oznacza miejsce, do którego nie wolno dojść
CBW|Widens 8 bits to 16 and keeps the sign|Poszerza 8 bitów do 16 i zachowuje znak
CWDE|Widens 16 bits to 32 and keeps the sign|Poszerza 16 bitów do 32 i zachowuje znak
CDQE|Widens 32 bits to 64 and keeps the sign|Poszerza 32 bity do 64 i zachowuje znak
CWD|Fills a second 16-bit register with the sign, before a division|Wypełnia drugi rejestr 16-bitowy znakiem, przed dzieleniem
CDQ|Fills a second 32-bit register with the sign, before a division|Wypełnia drugi rejestr 32-bitowy znakiem, przed dzieleniem
CQO|Fills a second 64-bit register with the sign, before a division|Wypełnia drugi rejestr 64-bitowy znakiem, przed dzieleniem
ROL|Rotates bits to the left|Obraca bity w lewo
ROR|Rotates bits to the right|Obraca bity w prawo
RCL|Rotates bits to the left through the carry|Obraca bity w lewo przez przeniesienie
RCR|Rotates bits to the right through the carry|Obraca bity w prawo przez przeniesienie
SHL|Shifts bits to the left|Przesuwa bity w lewo
SHR|Shifts bits to the right|Przesuwa bity w prawo
SAR|Shifts bits to the right and keeps the sign|Przesuwa bity w prawo i zachowuje znak
SHLD|Shifts to the left and fills up from a second number|Przesuwa w lewo i dopełnia z drugiej liczby
SHRD|Shifts to the right and fills up from a second number|Przesuwa w prawo i dopełnia z drugiej liczby
BSF|Finds the lowest bit that is 1|Znajduje najniższy bit równy 1
BSR|Finds the highest bit that is 1|Znajduje najwyższy bit równy 1
BT|Looks at one bit|Sprawdza jeden bit
BTS|Looks at one bit and sets it|Sprawdza jeden bit i ustawia go
BTR|Looks at one bit and clears it|Sprawdza jeden bit i kasuje go
BTC|Looks at one bit and turns it round|Sprawdza jeden bit i odwraca go
BSWAP|Turns the order of the bytes round|Odwraca kolejność bajtów
ARPL|Corrects a level of permission|Poprawia poziom uprawnień
LAR|Reads the permissions of a segment|Czyta uprawnienia segmentu
LSL|Reads the size of a segment|Czyta rozmiar segmentu
VERR|Asks whether a segment may be read|Pyta, czy segment wolno czytać
VERW|Asks whether a segment may be written; today also clears traces of data|Pyta, czy do segmentu wolno pisać; dziś także czyści ślady danych
CLTS|Clears the mark of a program change|Kasuje znacznik zmiany programu
INVD|Empties the cache without saving it|Opróżnia pamięć podręczną bez zapisywania
WBINVD|Saves the whole cache to memory and empties it|Zapisuje całą pamięć podręczną do pamięci i opróżnia ją
WBNOINVD|Saves the whole cache to memory and keeps it|Zapisuje całą pamięć podręczną do pamięci i zostawia ją
INVLPG|Forgets one stored translation of an address|Zapomina jedno zapamiętane tłumaczenie adresu
INVPCID|Forgets stored translations of addresses of one program|Zapomina zapamiętane tłumaczenia adresów jednego programu
INVLPGB|Forgets translations of addresses on all cores|Zapomina tłumaczenia adresów na wszystkich rdzeniach
TLBSYNC|Waits until all cores have forgotten them|Czeka, aż wszystkie rdzenie je zapomną
CPUID|Asks the processor what it can do|Pyta procesor, co umie
RSM|Returns from the firmware’s own mode|Wraca z własnego trybu oprogramowania płyty
RDTSC|Reads the clock counter|Czyta licznik zegara
RDTSCP|Reads the clock counter and the number of the core|Czyta licznik zegara i numer rdzenia
RDPID|Reads the number of the core|Czyta numer rdzenia
RDPMC|Reads a counter of the performance measurement|Czyta licznik pomiaru wydajności
RDPRU|Reads a performance register|Czyta rejestr wydajności
RDMSR|Reads a setting of the processor|Czyta ustawienie procesora
WRMSR|Changes a setting of the processor|Zmienia ustawienie procesora
WRMSRNS|Changes a setting of the processor without waiting for everything else|Zmienia ustawienie procesora bez czekania na resztę
RDMSRLIST|Reads a list of settings of the processor|Czyta listę ustawień procesora
WRMSRLIST|Changes a list of settings of the processor|Zmienia listę ustawień procesora
URDMSR|Reads a setting that the system has opened to programs|Czyta ustawienie, które system udostępnił programom
UWRMSR|Changes a setting that the system has opened to programs|Zmienia ustawienie, które system udostępnił programom
NOP|Does nothing, on purpose|Nic nie robi, celowo
PAUSE|Tells the processor that the program is waiting in a loop|Mówi procesorowi, że program czeka w pętli
SYSCALL|Calls the operating system|Woła system operacyjny
SYSRET|Returns from the system to the program|Wraca z systemu do programu
SYSRET64|Returns from the system to a 64-bit program|Wraca z systemu do programu 64-bitowego
SYSCALL_AMD|Calls the operating system, AMD’s 32-bit form|Woła system operacyjny, 32-bitowa postać AMD
SYSRET_AMD|Returns from the system to the program, AMD’s 32-bit form|Wraca z systemu do programu, 32-bitowa postać AMD
SYSENTER|Calls the operating system, fast way of 32-bit programs|Woła system operacyjny, szybka droga programów 32-bitowych
SYSEXIT|Returns from the system, fast way of 32-bit programs|Wraca z systemu, szybka droga programów 32-bitowych
SWAPGS|Exchanges the base address of the program for that of the system|Wymienia adres bazowy programu na adres systemu
CLFLUSH|Sends one line of the cache back to memory|Odsyła jedną linię pamięci podręcznej do pamięci
CLFLUSHOPT|Sends one line of the cache back to memory, faster|Odsyła jedną linię pamięci podręcznej do pamięci, szybciej
CLWB|Saves one line of the cache to memory and keeps it|Zapisuje jedną linię pamięci podręcznej do pamięci i zostawia ją
CLDEMOTE|Moves a line of the cache to where other cores reach it faster|Przesuwa linię pamięci podręcznej tam, gdzie szybciej sięgną inne rdzenie
CLZERO|Fills one line of the cache with zeros|Wypełnia jedną linię pamięci podręcznej zerami
MCOMMIT|Waits until everything written has arrived in memory|Czeka, aż wszystko, co zapisano, dotrze do pamięci
MOVDIRI|Writes a number past the cache|Zapisuje liczbę z pominięciem pamięci podręcznej
MOVDIR64B|Writes 64 bytes at once past the cache|Zapisuje 64 bajty naraz z pominięciem pamięci podręcznej
ENQCMD|Hands a job to a device and learns whether it was taken|Oddaje zadanie urządzeniu i dowiaduje się, czy je przyjęło
ENQCMDS|The same for the operating system|To samo dla systemu operacyjnego
PREFETCHNTA|Hint: read this memory soon, it is needed only once|Podpowiedź: zaraz przeczytaj tę pamięć, potrzebna będzie tylko raz
PREFETCHT0|Hint: fetch this memory into the nearest cache|Podpowiedź: ściągnij tę pamięć do najbliższej pamięci podręcznej
PREFETCHT1|Hint: fetch this memory into the second cache|Podpowiedź: ściągnij tę pamięć do drugiej pamięci podręcznej
PREFETCHT2|Hint: fetch this memory into a farther cache|Podpowiedź: ściągnij tę pamięć do dalszej pamięci podręcznej
PREFETCHW|Hint: fetch this memory, it will be written|Podpowiedź: ściągnij tę pamięć, będzie zapisywana
PREFETCHWT1|Hint: fetch this memory into the second cache, it will be written|Podpowiedź: ściągnij tę pamięć do drugiej pamięci podręcznej, będzie zapisywana
PREFETCH_EXCLUSIVE|Hint: fetch this memory for this core alone|Podpowiedź: ściągnij tę pamięć tylko dla tego rdzenia
PREFETCH_RESERVED|A hint kept free; does nothing|Podpowiedź zostawiona na zapas; nic nie robi
PREFETCHIT0|Hint: fetch this part of the program soon|Podpowiedź: zaraz ściągnij tę część programu
PREFETCHIT1|Hint: fetch this part of the program into the second cache|Podpowiedź: ściągnij tę część programu do drugiej pamięci podręcznej
PREFETCHRST2|Hint: fetch this memory, other cores read it too|Podpowiedź: ściągnij tę pamięć, czytają ją też inne rdzenie
MOVRS|Reads a value that other cores read too|Czyta wartość, którą czytają też inne rdzenie
SFENCE|Everything written before must arrive before what follows|Wszystko zapisane wcześniej ma dotrzeć przed tym, co dalej
LFENCE|Everything read before must be there before what follows|Wszystko czytane wcześniej ma być gotowe przed tym, co dalej
MFENCE|Finishes all reading and writing before going on|Kończy wszystkie odczyty i zapisy, zanim pójdzie dalej
SERIALIZE|Finishes everything begun before going on|Kończy wszystko, co zaczęte, zanim pójdzie dalej
MONITOR|Watches a place in memory|Pilnuje miejsca w pamięci
MONITORX|Watches a place in memory, AMD’s form for programs|Pilnuje miejsca w pamięci, postać AMD dla programów
MWAIT|Sleeps until the watched place changes|Śpi, aż pilnowane miejsce się zmieni
MWAITX|Sleeps until the watched place changes or time is up|Śpi, aż pilnowane miejsce się zmieni albo minie czas
UMONITOR|Watches a place in memory, for programs|Pilnuje miejsca w pamięci, dla programów
UMWAIT|Sleeps until the watched place changes, for programs|Śpi, aż pilnowane miejsce się zmieni, dla programów
TPAUSE|Waits until a given time|Czeka do podanej chwili
HRESET|Makes the processor forget what it learned about the running program|Każe procesorowi zapomnieć, czego nauczył się o programie
PTWRITE|Writes a value into the record of a running program|Wpisuje wartość do zapisu przebiegu programu
MOVBE|Copies a number and turns the order of its bytes round|Kopiuje liczbę i odwraca kolejność jej bajtów
POPCNT|Counts the bits that are 1|Liczy bity równe 1
LZCNT|Counts the zeros before the first 1|Liczy zera przed pierwszą jedynką
TZCNT|Counts the zeros after the last 1|Liczy zera za ostatnią jedynką
CRC32|Adds to a checksum|Dolicza do sumy kontrolnej
ANDN|Keeps the bits of one number that are 0 in the other|Zostawia bity jednej liczby, które w drugiej są zerem
BEXTR|Cuts a piece out of a number|Wycina kawałek liczby
BEXTR_XOP|Cuts a piece out of a number, AMD’s form|Wycina kawałek liczby, postać AMD
BZHI|Clears all bits above a given place|Kasuje wszystkie bity powyżej podanego miejsca
BLSI|Keeps only the lowest 1|Zostawia tylko najniższą jedynkę
BLSR|Clears the lowest 1|Kasuje najniższą jedynkę
BLSMSK|Fills with ones up to the lowest 1|Wypełnia jedynkami aż do najniższej jedynki
MULX|Multiplies without touching the flags|Mnoży, nie ruszając flag
PDEP|Spreads bits over chosen places|Rozkłada bity na wybrane miejsca
PEXT|Gathers bits from chosen places|Zbiera bity z wybranych miejsc
RORX|Rotates bits to the right without touching the flags|Obraca bity w prawo, nie ruszając flag
SARX|Shifts to the right, keeps the sign, does not touch the flags|Przesuwa w prawo, zachowuje znak, nie rusza flag
SHLX|Shifts to the left without touching the flags|Przesuwa w lewo, nie ruszając flag
SHRX|Shifts to the right without touching the flags|Przesuwa w prawo, nie ruszając flag
ADCX|Adds with a carry of its own, for one of two chains|Dodaje z własnym przeniesieniem, dla jednego z dwóch łańcuchów
ADOX|Adds with a second carry, for the other chain|Dodaje z drugim przeniesieniem, dla drugiego łańcucha
BLCFILL|Clears the ones at the lower end|Kasuje jedynki na dolnym końcu
BLCI|Keeps all but the lowest 0, turned round|Zostawia wszystko oprócz najniższego zera, w odwróceniu
BLCIC|Keeps only the lowest 0, as a 1|Zostawia tylko najniższe zero, jako jedynkę
BLCMSK|Fills with ones up to the lowest 0|Wypełnia jedynkami aż do najniższego zera
BLCS|Sets the lowest 0|Ustawia najniższe zero
BLSFILL|Sets all bits below the lowest 1|Ustawia wszystkie bity pod najniższą jedynką
BLSIC|Keeps all but the lowest 1, turned round|Zostawia wszystko oprócz najniższej jedynki, w odwróceniu
T1MSKC|Marks everything above the ones at the lower end|Zaznacza wszystko ponad jedynkami na dolnym końcu
TZMSK|Marks the zeros at the lower end|Zaznacza zera na dolnym końcu
AADD|Adds to a number in memory without reading the old one|Dodaje do liczby w pamięci bez czytania starej
AAND|AND on a number in memory without reading the old one|AND na liczbie w pamięci bez czytania starej
AOR|OR on a number in memory without reading the old one|OR na liczbie w pamięci bez czytania starej
AXOR|XOR on a number in memory without reading the old one|XOR na liczbie w pamięci bez czytania starej
RDRAND|Gives a random number|Daje liczbę losową
RDSEED|Gives a random number straight from the source of randomness|Daje liczbę losową prosto ze źródła losowości
EMMS|Finishes work with MMX, so that x87 can use the registers|Kończy pracę z MMX, żeby x87 mógł użyć rejestrów
FEMMS|Finishes work with MMX, faster|Kończy pracę z MMX, szybciej
MASKMOVQ|Writes chosen bytes of 8 to memory|Zapisuje do pamięci wybrane bajty z 8
MASKMOVDQU|Writes chosen bytes of 16 to memory|Zapisuje do pamięci wybrane bajty z 16
MOVD|Copies 32 bits between ordinary and wide registers|Kopiuje 32 bity między zwykłymi a szerokimi rejestrami
MOVQ|Copies 64 bits between ordinary and wide registers|Kopiuje 64 bity między zwykłymi a szerokimi rejestrami
MOVW|Copies 16 bits between ordinary and wide registers|Kopiuje 16 bitów między zwykłymi a szerokimi rejestrami
MOVNTQ|Writes 8 bytes past the cache|Zapisuje 8 bajtów z pominięciem pamięci podręcznej
MOVNTDQ|Writes a whole wide register past the cache|Zapisuje cały szeroki rejestr z pominięciem pamięci podręcznej
MOVNTDQA|Reads a whole wide register past the cache|Czyta cały szeroki rejestr z pominięciem pamięci podręcznej
MOVNTI|Writes an ordinary number past the cache|Zapisuje zwykłą liczbę z pominięciem pamięci podręcznej
MOVDQ2Q|Copies 64 bits from an SSE register to an MMX register|Kopiuje 64 bity z rejestru SSE do rejestru MMX
MOVQ2DQ|Copies 64 bits from an MMX register to an SSE register|Kopiuje 64 bity z rejestru MMX do rejestru SSE
MOVDQA|Copies a whole wide register; the address must be a round one|Kopiuje cały szeroki rejestr; adres musi być okrągły
MOVDQU|Copies a whole wide register from or to any address|Kopiuje cały szeroki rejestr z dowolnego adresu lub pod dowolny adres
LDDQU|Reads a whole wide register from any address|Czyta cały szeroki rejestr z dowolnego adresu
MOVHLPS|Copies the upper half of one register into the lower half of another|Kopiuje górną połowę rejestru do dolnej połowy innego
MOVLHPS|Copies the lower half of one register into the upper half of another|Kopiuje dolną połowę rejestru do górnej połowy innego
MOVHPS|Copies two 32-bit fractions to or from the upper half|Kopiuje dwa ułamki 32-bitowe do górnej połowy albo z niej
MOVLPS|Copies two 32-bit fractions to or from the lower half|Kopiuje dwa ułamki 32-bitowe do dolnej połowy albo z niej
MOVHPD|Copies one 64-bit fraction to or from the upper half|Kopiuje jeden ułamek 64-bitowy do górnej połowy albo z niej
MOVLPD|Copies one 64-bit fraction to or from the lower half|Kopiuje jeden ułamek 64-bitowy do dolnej połowy albo z niej
MOVDDUP|Copies the even 64-bit fractions twice|Powiela parzyste ułamki 64-bitowe
MOVSHDUP|Copies the odd 32-bit fractions twice|Powiela nieparzyste ułamki 32-bitowe
MOVSLDUP|Copies the even 32-bit fractions twice|Powiela parzyste ułamki 32-bitowe
LDMXCSR|Sets the rules for fractions, such as rounding|Ustawia zasady dla ułamków, na przykład zaokrąglanie
STMXCSR|Saves the rules for fractions, such as rounding|Zapisuje zasady dla ułamków, na przykład zaokrąglanie
PAND|Keeps the bits that are 1 in both registers|Zostawia bity, które są jedynką w obu rejestrach
PANDN|Keeps the bits of one register that are 0 in the other|Zostawia bity jednego rejestru, które w drugim są zerem
POR|Keeps the bits that are 1 in at least one register|Zostawia bity, które są jedynką choć w jednym rejestrze
PXOR|Keeps the bits in which two registers differ|Zostawia bity, którymi dwa rejestry się różnią
PTEST|Asks whether two registers share any 1|Pyta, czy dwa rejestry mają wspólną jedynkę
PSADBW|Adds up the differences of 8 bytes|Sumuje różnice 8 bajtów
MPSADBW|Compares a small block of bytes with several places, by the sum of differences|Porównuje mały blok bajtów z kilkoma miejscami, sumą różnic
DBPSADBW|Compares small blocks of bytes in chosen places, by the sum of differences|Porównuje małe bloki bajtów w wybranych miejscach, sumą różnic
PMADDWD|Multiplies 16-bit numbers and adds neighbouring products|Mnoży liczby 16-bitowe i dodaje sąsiednie iloczyny
PMADDUBSW|Multiplies bytes and adds neighbouring products|Mnoży bajty i dodaje sąsiednie iloczyny
PMULHRSW|Multiplies 16-bit fractions of whole numbers and rounds|Mnoży 16-bitowe ułamki zapisane jako liczby całkowite i zaokrągla
PMULHRW|Multiplies 16-bit numbers, keeps the upper half, rounded|Mnoży liczby 16-bitowe, zostawia górną połowę z zaokrągleniem
PMULHW|Multiplies 16-bit numbers and keeps the upper half|Mnoży liczby 16-bitowe i zostawia górną połowę
PMULHUW|Multiplies 16-bit numbers without a sign and keeps the upper half|Mnoży liczby 16-bitowe bez znaku i zostawia górną połowę
PMULUDQ|Multiplies 32-bit numbers without a sign into 64 bits|Mnoży liczby 32-bitowe bez znaku, wynik w 64 bitach
PMULDQ|Multiplies 32-bit numbers into 64 bits|Mnoży liczby 32-bitowe, wynik w 64 bitach
PHMINPOSUW|Finds the smallest of eight 16-bit numbers and its place|Znajduje najmniejszą z ośmiu liczb 16-bitowych i jej miejsce
PSHUFB|Puts bytes into any order, also in place of a small table|Układa bajty w dowolnej kolejności, zastępuje też małą tabelę
PALIGNR|Takes 16 bytes from the seam of two registers|Bierze 16 bajtów ze styku dwóch rejestrów
PMOVMSKB|Collects the top bit of every byte|Zbiera najwyższy bit każdego bajtu
PSLLDQ|Shifts a whole register to the left by bytes|Przesuwa cały rejestr w lewo o bajty
PSRLDQ|Shifts a whole register to the right by bytes|Przesuwa cały rejestr w prawo o bajty
PSHUFHW|Puts the upper four 16-bit numbers into any order|Układa górne cztery liczby 16-bitowe w dowolnej kolejności
PSHUFLW|Puts the lower four 16-bit numbers into any order|Układa dolne cztery liczby 16-bitowe w dowolnej kolejności
EXTRACTPS|Takes one 32-bit fraction out of a register|Wyjmuje jeden ułamek 32-bitowy z rejestru
INSERTPS|Puts one 32-bit fraction into a register|Wstawia jeden ułamek 32-bitowy do rejestru
PEXTRW_SSE4|Takes one 16-bit number out of a register into memory|Wyjmuje jedną liczbę 16-bitową z rejestru do pamięci
PEXTRW_C5|Takes one 16-bit number out of a register, older form|Wyjmuje jedną liczbę 16-bitową z rejestru, starsza postać
EXTRQ|Cuts bits out of a 64-bit number|Wycina bity z liczby 64-bitowej
INSERTQ|Puts bits into a 64-bit number|Wstawia bity do liczby 64-bitowej
MOVNTSS|Writes one 32-bit fraction past the cache|Zapisuje jeden ułamek 32-bitowy z pominięciem pamięci podręcznej
MOVNTSD|Writes one 64-bit fraction past the cache|Zapisuje jeden ułamek 64-bitowy z pominięciem pamięci podręcznej
MOVSD_XMM|Copies one 64-bit fraction|Kopiuje jeden ułamek 64-bitowy
CMPSD_XMM|Compares one 64-bit fraction, the kind of comparison is chosen|Porównuje jeden ułamek 64-bitowy, rodzaj porównania do wyboru
ZEROALL|Clears all wide registers|Czyści wszystkie szerokie rejestry
ZEROUPPER|Clears the upper halves of the wide registers|Czyści górne połowy szerokich rejestrów
PCLMULQDQ|Multiplies without carrying, for checksums and encryption|Mnoży bez przenoszenia, dla sum kontrolnych i szyfrowania
AESENC|One round of AES encryption|Jedna runda szyfrowania AES
AESENCLAST|The last round of AES encryption|Ostatnia runda szyfrowania AES
AESDEC|One round of AES decryption|Jedna runda odszyfrowania AES
AESDECLAST|The last round of AES decryption|Ostatnia runda odszyfrowania AES
AESIMC|Prepares an AES key for decryption|Przygotowuje klucz AES do odszyfrowania
AESKEYGENASSIST|Helps to make the keys of the AES rounds|Pomaga wytworzyć klucze rund AES
ENCODEKEY128|Turns a 128-bit key into a handle that does not show it|Zamienia klucz 128-bitowy w uchwyt, który go nie zdradza
ENCODEKEY256|Turns a 256-bit key into a handle that does not show it|Zamienia klucz 256-bitowy w uchwyt, który go nie zdradza
LOADIWKEY|Loads the hidden key that protects all others|Wczytuje ukryty klucz, który chroni wszystkie inne
GF2P8AFFINEINVQB|Finds the inverse of bytes in a special number system, then mixes their bits|Znajduje odwrotność bajtów w specjalnym systemie liczb, potem miesza ich bity
GF2P8AFFINEQB|Mixes the bits of every byte as a table says|Miesza bity każdego bajtu według tabeli
GF2P8MULB|Multiplies bytes in the number system of AES|Mnoży bajty w systemie liczb, którego używa AES
SHA1MSG1|Prepares the next words for SHA-1, first half|Przygotowuje następne słowa dla SHA-1, pierwsza połowa
SHA1MSG2|Prepares the next words for SHA-1, second half|Przygotowuje następne słowa dla SHA-1, druga połowa
SHA1NEXTE|Calculates the next state of SHA-1|Oblicza następny stan SHA-1
SHA1RNDS4|Four rounds of SHA-1|Cztery rundy SHA-1
SHA256MSG1|Prepares the next words for SHA-256, first half|Przygotowuje następne słowa dla SHA-256, pierwsza połowa
SHA256MSG2|Prepares the next words for SHA-256, second half|Przygotowuje następne słowa dla SHA-256, druga połowa
SHA256RNDS2|Two rounds of SHA-256|Dwie rundy SHA-256
SHA512MSG1|Prepares the next words for SHA-512, first half|Przygotowuje następne słowa dla SHA-512, pierwsza połowa
SHA512MSG2|Prepares the next words for SHA-512, second half|Przygotowuje następne słowa dla SHA-512, druga połowa
SHA512RNDS2|Two rounds of SHA-512|Dwie rundy SHA-512
SM3MSG1|Prepares the next words for SM3, first half|Przygotowuje następne słowa dla SM3, pierwsza połowa
SM3MSG2|Prepares the next words for SM3, second half|Przygotowuje następne słowa dla SM3, druga połowa
SM3RNDS2|Two rounds of SM3|Dwie rundy SM3
SM4KEY4|Makes four keys for the SM4 rounds|Wytwarza cztery klucze rund SM4
SM4RNDS4|Four rounds of SM4|Cztery rundy SM4
FXSAVE|Saves the registers for fractions and SSE|Zapisuje rejestry ułamków i SSE
FXSAVE64|Saves the registers for fractions and SSE, 64-bit form|Zapisuje rejestry ułamków i SSE, postać 64-bitowa
FXRSTOR|Brings the registers for fractions and SSE back|Przywraca rejestry ułamków i SSE
FXRSTOR64|Brings the registers for fractions and SSE back, 64-bit form|Przywraca rejestry ułamków i SSE, postać 64-bitowa
XGETBV|Asks which registers the system saves|Pyta, które rejestry zapisuje system
XSETBV|Sets which registers the system saves|Ustala, które rejestry zapisuje system
VMASKMOVDQU|Writes chosen bytes of 16 to memory|Zapisuje do pamięci wybrane bajty z 16
LLWPCB|Starts the measuring of a program, old AMD processors|Zaczyna mierzyć program, stare procesory AMD
SLWPCB|Ends the measuring of a program, old AMD processors|Kończy mierzyć program, stare procesory AMD
LWPINS|Writes an entry into the measuring record, old AMD processors|Dopisuje wpis do pomiaru, stare procesory AMD
LWPVAL|Counts a value for the measuring record, old AMD processors|Zlicza wartość do pomiaru, stare procesory AMD
XBEGIN|Starts a group of changes in memory that count together or not at all|Zaczyna grupę zmian w pamięci, które liczą się razem albo wcale
XEND|Finishes the group: all changes count now|Kończy grupę: teraz liczą się wszystkie zmiany
XABORT|Gives the group up: none of the changes counts|Porzuca grupę: żadna zmiana się nie liczy
XTEST|Asks whether such a group is running|Pyta, czy taka grupa trwa
XSUSLDTRK|Stops watching what is read within the group|Przestaje pilnować tego, co czyta się w grupie
XRESLDTRK|Watches again what is read within the group|Znów pilnuje tego, co czyta się w grupie
CLUI|No messages from other programs from now on|Od teraz bez komunikatów od innych programów
STUI|Allows messages from other programs again|Znów pozwala na komunikaty od innych programów
TESTUI|Asks whether messages are allowed|Pyta, czy komunikaty są dozwolone
UIRET|Returns from handling such a message|Wraca z obsługi takiego komunikatu
SENDUIPI|Sends a message to another program without the system|Wysyła komunikat do innego programu bez udziału systemu
ERETS|Returns from an event within the system, new way|Wraca ze zdarzenia wewnątrz systemu, nowa droga
ERETU|Returns from an event to the program, new way|Wraca ze zdarzenia do programu, nowa droga
LKGS|Loads the segment of the program while the system runs|Wczytuje segment programu, gdy działa system
CLAC|Forbids the system to touch the memory of programs|Zabrania systemowi dotykać pamięci programów
STAC|Allows the system to touch the memory of programs|Pozwala systemowi dotykać pamięci programów
RDPKRU|Reads which groups of memory are locked|Czyta, które grupy pamięci są zamknięte
WRPKRU|Locks or opens groups of memory|Zamyka albo otwiera grupy pamięci
PCONFIG|Sets up the encryption of memory|Ustawia szyfrowanie pamięci
PBNDKB|Binds a key to this very computer|Wiąże klucz z tym jednym komputerem
IBHF|Keeps what the processor learned about jumps apart|Oddziela to, czego procesor nauczył się o skokach
GETSEC|Starts a protected start of the system|Rozpoczyna chroniony start systemu
ENCLS|Manages closed boxes of memory, for the system|Zarządza zamkniętymi skrzynkami pamięci, dla systemu
ENCLU|Enters and leaves a closed box of memory|Wchodzi do zamkniętej skrzynki pamięci i z niej wychodzi
ENCLV|Manages closed boxes of memory in a virtual machine|Zarządza zamkniętymi skrzynkami pamięci w maszynie wirtualnej
ENDBR32|Marks a place where a jump may land, 32-bit|Oznacza miejsce, w którym wolno wylądować skokiem, 32-bitowa
ENDBR64|Marks a place where a jump may land, 64-bit|Oznacza miejsce, w którym wolno wylądować skokiem, 64-bitowa
CLRSSBSY|Marks the protected copy of return addresses as free|Oznacza chronioną kopię adresów powrotu jako wolną
SETSSBSY|Marks the protected copy of return addresses as in use|Oznacza chronioną kopię adresów powrotu jako zajętą
RSTORSSP|Changes to another protected copy of return addresses|Przechodzi na inną chronioną kopię adresów powrotu
SAVEPREVSSP|Notes the previous protected copy of return addresses|Zapamiętuje poprzednią chronioną kopię adresów powrotu
BNDCL|Checks the lower end of an allowed range|Sprawdza dolny koniec dozwolonego zakresu
BNDCU|Checks the upper end of an allowed range|Sprawdza górny koniec dozwolonego zakresu
BNDCN|Checks the upper end of an allowed range, other form|Sprawdza górny koniec dozwolonego zakresu, inna postać
BNDMK|Notes an allowed range of memory|Zapamiętuje dozwolony zakres pamięci
BNDMOV|Copies an allowed range|Kopiuje dozwolony zakres
BNDLDX|Loads the allowed range of an address|Wczytuje dozwolony zakres adresu
BNDSTX|Saves the allowed range of an address|Zapisuje dozwolony zakres adresu
VMCALL|Calls the manager from inside a virtual machine|Woła zarządcę z wnętrza maszyny wirtualnej
VMMCALL|Calls the manager from inside a virtual machine, AMD|Woła zarządcę z wnętrza maszyny wirtualnej, AMD
VMFUNC|Asks for a service of the manager without leaving the virtual machine|Prosi o usługę zarządcy bez wychodzenia z maszyny wirtualnej
VMLAUNCH|Starts a virtual machine|Uruchamia maszynę wirtualną
VMRESUME|Goes on with a virtual machine|Wznawia maszynę wirtualną
VMRUN|Runs a virtual machine, AMD|Uruchamia maszynę wirtualną, AMD
VMLOAD|Loads part of the state of a virtual machine, AMD|Wczytuje część stanu maszyny wirtualnej, AMD
VMSAVE|Saves part of the state of a virtual machine, AMD|Zapisuje część stanu maszyny wirtualnej, AMD
VMCLEAR|Prepares the description of a virtual machine|Przygotowuje opis maszyny wirtualnej
VMPTRLD|Chooses the description of a virtual machine|Wybiera opis maszyny wirtualnej
VMPTRST|Notes which description is chosen|Zapisuje, który opis jest wybrany
VMREAD|Reads from the description of a virtual machine|Czyta z opisu maszyny wirtualnej
VMWRITE|Writes into the description of a virtual machine|Pisze w opisie maszyny wirtualnej
VMXON|Switches the support of virtual machines on|Włącza obsługę maszyn wirtualnych
VMXOFF|Switches the support of virtual machines off|Wyłącza obsługę maszyn wirtualnych
INVEPT|Forgets translations of addresses of a virtual machine|Zapomina tłumaczenia adresów maszyny wirtualnej
INVVPID|Forgets translations of addresses of one virtual processor|Zapomina tłumaczenia adresów jednego wirtualnego procesora
INVLPGA|Forgets one translation of an address of a virtual machine, AMD|Zapomina jedno tłumaczenie adresu maszyny wirtualnej, AMD
CLGI|No interruptions at all from now on, AMD|Od teraz żadnych przerwań, AMD
STGI|Allows interruptions again, AMD|Znów pozwala na przerwania, AMD
SKINIT|Starts a protected start of the system, AMD|Rozpoczyna chroniony start systemu, AMD
SEAMCALL|Calls the guard of protected virtual machines|Woła strażnika chronionych maszyn wirtualnych
SEAMRET|Returns from this guard|Wraca od tego strażnika
SEAMOPS|Works for this guard|Pracuje dla tego strażnika
TDCALL|Calls the guard from inside a protected virtual machine|Woła strażnika z wnętrza chronionej maszyny wirtualnej
PSMASH|Splits a large page of protected memory into small ones|Dzieli dużą stronę chronionej pamięci na małe
PVALIDATE|Accepts a page of memory in a protected virtual machine|Przyjmuje stronę pamięci w chronionej maszynie wirtualnej
RMPADJUST|Changes the permissions of a page of protected memory|Zmienia uprawnienia strony chronionej pamięci
RMPUPDATE|Changes the owner of a page of protected memory|Zmienia właściciela strony chronionej pamięci
FWAIT|Waits for the calculator of fractions|Czeka na układ liczący ułamki
FNOP|Does nothing, on purpose|Nic nie robi, celowo
F2XM1|Calculates 2 to the power of x, minus 1|Oblicza 2 do potęgi x, minus 1
FABS|Drops the sign of a fraction|Usuwa znak ułamka
FCHS|Changes the sign of a fraction|Zmienia znak ułamka
FCOS|Cosine|Cosinus
FSIN|Sine|Sinus
FSINCOS|Sine and cosine together|Sinus i cosinus naraz
FPTAN|Tangent|Tangens
FPATAN|The angle that belongs to a tangent|Kąt, do którego należy dany tangens
FSQRT|Square root of a fraction|Pierwiastek z ułamka
FSCALE|Multiplies by a power of two|Mnoży przez potęgę dwójki
FPREM|Remainder of a division|Reszta z dzielenia
FPREM1|Remainder of a division, by today’s standard|Reszta z dzielenia według dzisiejszej normy
FRNDINT|Rounds to a whole number|Zaokrągla do liczby całkowitej
FXTRACT|Splits a fraction into size and digits|Rozkłada ułamek na wielkość i cyfry
FYL2X|Logarithm to the base 2, multiplied by y|Logarytm o podstawie 2, pomnożony przez y
FYL2XP1|The same for numbers close to 1|To samo dla liczb bliskich 1
FXAM|Asks what kind of number it is|Pyta, jaki to rodzaj liczby
FTST|Compares a fraction with zero|Porównuje ułamek z zerem
FXCH|Swaps two registers for fractions|Zamienia miejscami dwa rejestry ułamków
FBLD|Reads a decimal number|Czyta liczbę dziesiętną
FBSTP|Writes a decimal number|Zapisuje liczbę dziesiętną
FILD|Reads a whole number as a fraction|Czyta liczbę całkowitą jako ułamek
FIST|Writes a fraction as a whole number, rounded|Zapisuje ułamek jako liczbę całkowitą, z zaokrągleniem
FISTP|Writes a fraction as a whole number, rounded, and drops it|Zapisuje ułamek jako liczbę całkowitą, z zaokrągleniem, i zdejmuje go
FISTTP|Writes a fraction as a whole number, digits after the point cut off|Zapisuje ułamek jako liczbę całkowitą, z obciętą częścią po przecinku
FLD|Reads a fraction|Czyta ułamek
FLD1|Loads the number 1|Wczytuje liczbę 1
FLDZ|Loads the number 0|Wczytuje liczbę 0
FLDPI|Loads the number pi|Wczytuje liczbę pi
FLDL2E|Loads the logarithm of e to the base 2|Wczytuje logarytm z e o podstawie 2
FLDL2T|Loads the logarithm of 10 to the base 2|Wczytuje logarytm z 10 o podstawie 2
FLDLG2|Loads the logarithm of 2 to the base 10|Wczytuje logarytm z 2 o podstawie 10
FLDLN2|Loads the natural logarithm of 2|Wczytuje logarytm naturalny z 2
FLDCW|Sets the rules for x87, such as rounding|Ustawia zasady x87, na przykład zaokrąglanie
FNSTCW|Saves the rules for x87|Zapisuje zasady x87
FNSTSW|Saves the state of x87|Zapisuje stan x87
FLDENV|Loads the settings of x87|Wczytuje ustawienia x87
FNSTENV|Saves the settings of x87|Zapisuje ustawienia x87
FNSAVE|Saves everything of x87|Zapisuje całe x87
FRSTOR|Brings everything of x87 back|Przywraca całe x87
FNINIT|Starts x87 afresh|Uruchamia x87 od nowa
FNCLEX|Forgets the errors of x87|Zapomina błędy x87
FFREE|Marks a register for fractions as empty|Oznacza rejestr ułamków jako pusty
FFREEP|Marks a register for fractions as empty and drops it|Oznacza rejestr ułamków jako pusty i zdejmuje go
FINCSTP|Turns the ring of registers one step on|Obraca krąg rejestrów o krok naprzód
FDECSTP|Turns the ring of registers one step back|Obraca krąg rejestrów o krok wstecz
FST|Writes a fraction|Zapisuje ułamek
FSTP|Writes a fraction and drops it|Zapisuje ułamek i zdejmuje go
FSTPNCE|Writes a fraction and drops it, odd old form|Zapisuje ułamek i zdejmuje go, dziwna stara postać
FDISI8087_NOP|Had a meaning only for the 8087; does nothing today|Miała znaczenie tylko dla 8087; dziś nic nie robi
FENI8087_NOP|Had a meaning only for the 8087; does nothing today|Miała znaczenie tylko dla 8087; dziś nic nie robi
FSETPM287_NOP|Had a meaning only for the 80287; does nothing today|Miała znaczenie tylko dla 80287; dziś nic nie robi
PF2ID|Turns two 32-bit fractions into 32-bit whole numbers|Zamienia dwa ułamki 32-bitowe na 32-bitowe liczby całkowite
PF2IW|Turns two 32-bit fractions into 16-bit whole numbers|Zamienia dwa ułamki 32-bitowe na 16-bitowe liczby całkowite
PI2FD|Turns two 32-bit whole numbers into fractions|Zamienia dwie 32-bitowe liczby całkowite na ułamki
PI2FW|Turns two 16-bit whole numbers into fractions|Zamienia dwie 16-bitowe liczby całkowite na ułamki
PFACC|Adds neighbouring fractions|Dodaje sąsiednie ułamki
PFNACC|Subtracts neighbouring fractions|Odejmuje sąsiednie ułamki
PFPNACC|Subtracts one pair of neighbouring fractions, adds the other|Jedną parę sąsiednich ułamków odejmuje, drugą dodaje
PFADD|Adds two pairs of fractions|Dodaje dwie pary ułamków
PFSUB|Subtracts two pairs of fractions|Odejmuje dwie pary ułamków
PFSUBR|Subtracts two pairs of fractions the other way round|Odejmuje dwie pary ułamków w odwrotnej kolejności
PFMUL|Multiplies two pairs of fractions|Mnoży dwie pary ułamków
PFMAX|Picks the larger of two pairs of fractions|Wybiera większe z dwóch par ułamków
PFMIN|Picks the smaller of two pairs of fractions|Wybiera mniejsze z dwóch par ułamków
PFCMPEQ|Compares two pairs of fractions: equal|Porównuje dwie pary ułamków: równe
PFCMPGE|Compares two pairs of fractions: larger or equal|Porównuje dwie pary ułamków: większe lub równe
PFCMPGT|Compares two pairs of fractions: larger|Porównuje dwie pary ułamków: większe
PFRCP|Approximates 1/x|Przybliża 1/x
PFRCPIT1|First step to an exact 1/x|Pierwszy krok do dokładnego 1/x
PFRCPIT2|Last step to an exact 1/x or 1/√x|Ostatni krok do dokładnego 1/x albo 1/√x
PFRSQRT|Approximates 1/√x|Przybliża 1/√x
PFRSQIT1|First step to an exact 1/√x|Pierwszy krok do dokładnego 1/√x
PAVGUSB|Averages of bytes, rounded up|Średnie bajtów, zaokrąglone w górę
PSWAPD|Swaps two 32-bit numbers|Zamienia miejscami dwie liczby 32-bitowe
REP_MONTMUL|Multiplies very long numbers for encryption, VIA|Mnoży bardzo długie liczby dla szyfrowania, VIA
REP_XSHA1|Calculates SHA-1 of a whole block, VIA|Oblicza SHA-1 całego bloku, VIA
REP_XSHA256|Calculates SHA-256 of a whole block, VIA|Oblicza SHA-256 całego bloku, VIA
XSTORE|Stores random bytes, VIA|Zapisuje losowe bajty, VIA
REP_XSTORE|Stores many random bytes, VIA|Zapisuje wiele losowych bajtów, VIA
LDTILECFG|Says how large the tables (tiles) are|Ustala, jak duże są tabele (kafelki)
STTILECFG|Notes how large the tables are|Zapisuje, jak duże są tabele
TILERELEASE|Gives all tables free|Zwalnia wszystkie tabele
TILEZERO|Fills a table with zeros|Wypełnia tabelę zerami
TILELOADD|Reads a table from memory|Czyta tabelę z pamięci
TILELOADDT1|Reads a table from memory that is needed only once|Czyta z pamięci tabelę potrzebną tylko raz
TILELOADDRS|Reads a table from memory that other cores read too|Czyta z pamięci tabelę, którą czytają też inne rdzenie
TILELOADDRST1|The same, for a table needed only once|To samo, dla tabeli potrzebnej tylko raz
TILESTORED|Writes a table to memory|Zapisuje tabelę do pamięci
TILEMOVROW|Copies one row of a table into a register|Kopiuje jeden wiersz tabeli do rejestru
TILEMOVCOL|Copies one column of a table into a register|Kopiuje jedną kolumnę tabeli do rejestru
TCVTROWD2PS|Copies one row of a table and turns whole numbers into fractions|Kopiuje jeden wiersz tabeli i zamienia liczby całkowite na ułamki
TCMMIMFP16PS|Multiplies tables of complex numbers, imaginary part|Mnoży tabele liczb zespolonych, część urojona
TCMMRLFP16PS|Multiplies tables of complex numbers, real part|Mnoży tabele liczb zespolonych, część rzeczywista
BSRINIT|Starts the additional registers of ACE afresh|Uruchamia dodatkowe rejestry ACE od nowa
BSRMOVF|Fills an additional register of ACE|Wypełnia dodatkowy rejestr ACE
BSRMOVH|Copies the upper half of an additional register of ACE|Kopiuje górną połowę dodatkowego rejestru ACE
BSRMOVL|Copies the lower half of an additional register of ACE|Kopiuje dolną połowę dodatkowego rejestru ACE
PUSH2|Puts two values on the stack|Odkłada na stos dwie wartości
PUSH2P|Puts two values on the stack and notes that they belong together|Odkłada na stos dwie wartości i zaznacza, że są parą
POP2|Takes two values from the stack|Zdejmuje ze stosu dwie wartości
POP2P|Takes two values from the stack that belong together|Zdejmuje ze stosu dwie wartości, które są parą
PUSHP|Puts a value on the stack and notes that it will be fetched again|Odkłada wartość na stos i zaznacza, że zostanie zdjęta
POPP|Takes such a value from the stack|Zdejmuje taką wartość ze stosu
PMULTISHIFTQB|Cuts bytes out of 64-bit numbers at chosen bits|Wycina bajty z liczb 64-bitowych od wybranych bitów
PSHUFBITQMB|Picks single bits out of 64-bit numbers|Wybiera pojedyncze bity z liczb 64-bitowych
PCMOV|Mixes two registers, a third one chooses for every bit|Miesza dwa rejestry, trzeci wybiera dla każdego bitu
PPERM|Picks bytes from two registers and can change them on the way|Wybiera bajty z dwóch rejestrów i może je po drodze zmienić
BITREV|Turns the order of the bits in every byte round|Odwraca kolejność bitów w każdym bajcie
BMACOR16X16X16|Multiplies tables of single bits, joins the results with OR|Mnoży tabele pojedynczych bitów, wyniki łączy przez OR
BMACXOR16X16X16|Multiplies tables of single bits, joins the results with XOR|Mnoży tabele pojedynczych bitów, wyniki łączy przez XOR
PMLDSABFLYDQ|One step of the multiplications in ML-DSA, a signature safe from quantum computers|Jeden krok mnożeń w ML-DSA, podpisie odpornym na komputery kwantowe
DPPHPS|Multiplies 16-bit fractions, adds neighbouring products to 32-bit fractions|Mnoży ułamki 16-bitowe, sąsiednie iloczyny dodaje do ułamków 32-bitowych
DPBF16PS|Multiplies BF16 fractions, adds neighbouring products to 32-bit fractions|Mnoży ułamki BF16, sąsiednie iloczyny dodaje do ułamków 32-bitowych
""".strip().splitlines() for k, en, pl in [line.split("|")]}

FLOAT = {  # operation before a type of fractions
    "ADD": ("Adds", "Dodaje"), "SUB": ("Subtracts", "Odejmuje"), "MUL": ("Multiplies", "Mnoży"), "DIV": ("Divides", "Dzieli"),
    "MAX": ("Picks the larger", "Wybiera większe"), "MIN": ("Picks the smaller", "Wybiera mniejsze"), "MINMAX": ("Picks the larger or smaller, by today’s standard", "Wybiera większe albo mniejsze, według dzisiejszej normy"),
    "SQRT": ("Square root", "Pierwiastek"), "RCP": ("Approximates 1/x", "Przybliża 1/x"), "RSQRT": ("Approximates 1/√x", "Przybliża 1/√x"),
    "RCP14": ("Approximates 1/x to 14 bits", "Przybliża 1/x do 14 bitów"), "RSQRT14": ("Approximates 1/√x to 14 bits", "Przybliża 1/√x do 14 bitów"),
    "RCP28": ("Approximates 1/x to 28 bits", "Przybliża 1/x do 28 bitów"), "RSQRT28": ("Approximates 1/√x to 28 bits", "Przybliża 1/√x do 28 bitów"),
    "EXP2": ("Approximates 2 to the power of x", "Przybliża 2 do potęgi x"), "CMP": ("Compares, the kind of comparison is chosen", "Porównuje, rodzaj porównania do wyboru"),
    "COMI": ("Compares and sets the flags for a jump", "Porównuje i ustawia flagi dla skoku"), "UCOMI": ("Compares and sets the flags for a jump, quiet for “not a number”", "Porównuje i ustawia flagi dla skoku, cicho dla „nie-liczby”"),
    "COMX": ("Compares and sets the flags in the new way", "Porównuje i ustawia flagi w nowy sposób"), "UCOMX": ("Compares and sets the flags in the new way, quiet for “not a number”", "Porównuje i ustawia flagi w nowy sposób, cicho dla „nie-liczby”"),
    "ADDSUB": ("Subtracts and adds in turns", "Na przemian odejmuje i dodaje"), "HADD": ("Adds neighbours", "Dodaje sąsiadów"), "HSUB": ("Subtracts neighbours", "Odejmuje sąsiadów"),
    "ROUND": ("Rounds to whole numbers", "Zaokrągla do liczb całkowitych"), "RNDSCALE": ("Rounds to a chosen number of digits", "Zaokrągla do wybranej liczby cyfr"),
    "REDUCE": ("Keeps what rounding would drop", "Zostawia to, co obcięłoby zaokrąglenie"), "RANGE": ("Picks the larger or smaller, with a chosen sign", "Wybiera większe albo mniejsze, z wybranym znakiem"),
    "SCALEF": ("Multiplies by a power of two", "Mnoży przez potęgę dwójki"), "GETEXP": ("Takes the size of the number (its exponent)", "Bierze wielkość liczby (wykładnik)"), "GETMANT": ("Takes the digits of the number (its mantissa)", "Bierze cyfry liczby (mantysę)"),
    "FIXUPIMM": ("Replaces special values as a table says", "Podmienia wartości specjalne według tabeli"), "FPCLASS": ("Asks for special values such as zero or infinity", "Pyta o wartości specjalne, jak zero albo nieskończoność"),
    "AND": ("Keeps the bits that are 1 in both", "Zostawia bity, które są jedynką w obu"), "ANDN": ("Keeps the bits of one that are 0 in the other", "Zostawia bity jednego, które w drugim są zerem"),
    "OR": ("Keeps the bits that are 1 in at least one", "Zostawia bity, które są jedynką choć w jednym"), "XOR": ("Keeps the bits that differ", "Zostawia bity, którymi się różnią"),
    "DP": ("Multiplies pairwise and adds everything up", "Mnoży parami i wszystko sumuje"), "BLEND": ("Mixes two registers, a constant chooses", "Miesza dwa rejestry, wybiera stała"),
    "BLENDV": ("Mixes two registers, a third one chooses", "Miesza dwa rejestry, wybiera trzeci"), "BLENDM": ("Mixes two registers, a mask chooses", "Miesza dwa rejestry, wybiera maska"),
    "SHUF": ("Picks from two registers into a new order", "Wybiera z dwóch rejestrów w nowej kolejności"), "UNPCKH": ("Interleaves the upper halves", "Przeplata górne połowy"), "UNPCKL": ("Interleaves the lower halves", "Przeplata dolne połowy"),
    "MOVA": ("Copies; the address must be a round one", "Kopiuje; adres musi być okrągły"), "MOVU": ("Copies from or to any address", "Kopiuje z dowolnego adresu lub pod dowolny adres"), "MOVMSK": ("Collects the signs", "Zbiera znaki"),
    "MOVNT": ("Writes past the cache", "Zapisuje z pominięciem pamięci podręcznej"), "MOV": ("Copies", "Kopiuje"), "PERM": ("Any order", "Dowolna kolejność"), "PERMIL": ("New order within each 128 bits", "Nowa kolejność w obrębie każdych 128 bitów"),
    "PERMIL2": ("Picks from two registers within each 128 bits", "Wybiera z dwóch rejestrów w obrębie każdych 128 bitów"), "TEST": ("Looks at the signs of two registers", "Sprawdza znaki w dwóch rejestrach"),
    "MASKMOV": ("Reads or writes only the chosen elements", "Czyta albo zapisuje tylko wybrane elementy"), "COMPRESS": ("Pushes the chosen elements together", "Zsuwa wybrane elementy razem"), "EXPAND": ("Spreads elements over the chosen places", "Rozkłada elementy na wybrane miejsca"),
    "FRCZ": ("Keeps only the part after the point", "Zostawia tylko część po przecinku"), "BROADCAST": ("Fills the register with one value", "Wypełnia rejestr jedną wartością"),
}
WHOLE = {  # operation (after P) before a size of whole numbers
    "ADD": ("Adds", "Dodaje"), "SUB": ("Subtracts", "Odejmuje"), "ADDS": ("Adds and stops at the largest value", "Dodaje i zatrzymuje się na największej wartości"), "SUBS": ("Subtracts and stops at the smallest value", "Odejmuje i zatrzymuje się na najmniejszej wartości"),
    "ABS": ("Drops the sign", "Usuwa znak"), "SIGN": ("Takes the sign from another register", "Bierze znak z drugiego rejestru"), "AVG": ("Averages, rounded up", "Średnie, zaokrąglone w górę"), "MULL": ("Multiplies and keeps the lower half", "Mnoży i zostawia dolną połowę"),
    "CMPEQ": ("Asks which are equal", "Pyta, które są równe"), "CMPGT": ("Asks which are larger", "Pyta, które są większe"), "CMP": ("Compares, the kind of comparison is chosen", "Porównuje, rodzaj porównania do wyboru"), "COM": ("Compares, AMD’s form", "Porównuje, postać AMD"),
    "SLL": ("Shifts to the left", "Przesuwa w lewo"), "SRL": ("Shifts to the right", "Przesuwa w prawo"), "SRA": ("Shifts to the right and keeps the sign", "Przesuwa w prawo i zachowuje znak"),
    "SLLV": ("Shifts to the left, each by its own count", "Przesuwa w lewo, każdą o jej własną liczbę bitów"), "SRLV": ("Shifts to the right, each by its own count", "Przesuwa w prawo, każdą o jej własną liczbę bitów"),
    "SRAV": ("Shifts to the right, keeps the sign, each by its own count", "Przesuwa w prawo, zachowuje znak, każdą o jej własną liczbę bitów"),
    "ROL": ("Rotates bits to the left", "Obraca bity w lewo"), "ROR": ("Rotates bits to the right", "Obraca bity w prawo"), "ROLV": ("Rotates bits to the left, each by its own count", "Obraca bity w lewo, każdą o jej własną liczbę"),
    "RORV": ("Rotates bits to the right, each by its own count", "Obraca bity w prawo, każdą o jej własną liczbę"), "ROT": ("Rotates bits, AMD’s form", "Obraca bity, postać AMD"), "SHA": ("Shifts and keeps the sign, AMD’s form", "Przesuwa i zachowuje znak, postać AMD"), "SHL": ("Shifts, AMD’s form", "Przesuwa, postać AMD"),
    "SHLD": ("Shifts to the left and fills up from a second register", "Przesuwa w lewo i dopełnia z drugiego rejestru"), "SHRD": ("Shifts to the right and fills up from a second register", "Przesuwa w prawo i dopełnia z drugiego rejestru"),
    "SHLDV": ("Shifts to the left, fills up from a second register, each by its own count", "Przesuwa w lewo, dopełnia z drugiego rejestru, każdą o jej własną liczbę bitów"),
    "SHRDV": ("Shifts to the right, fills up from a second register, each by its own count", "Przesuwa w prawo, dopełnia z drugiego rejestru, każdą o jej własną liczbę bitów"),
    "HADD": ("Adds neighbours", "Dodaje sąsiadów"), "HSUB": ("Subtracts neighbours", "Odejmuje sąsiadów"), "HADDS": ("Adds neighbours and stops at the largest value", "Dodaje sąsiadów i zatrzymuje się na największej wartości"),
    "HSUBS": ("Subtracts neighbours and stops at the smallest value", "Odejmuje sąsiadów i zatrzymuje się na najmniejszej wartości"), "SHUF": ("Any order", "Dowolna kolejność"), "PERM": ("Any order over the whole register", "Dowolna kolejność w całym rejestrze"),
    "BROADCAST": ("Fills the register with one value", "Wypełnia rejestr jedną wartością"), "BLENDM": ("Mixes two registers, a mask chooses", "Miesza dwa rejestry, wybiera maska"), "BLENDV": ("Mixes two registers, a third one chooses", "Miesza dwa rejestry, wybiera trzeci"),
    "BLEND": ("Mixes two registers, a constant chooses", "Miesza dwa rejestry, wybiera stała"), "AND": ("Keeps the bits that are 1 in both", "Zostawia bity, które są jedynką w obu"), "ANDN": ("Keeps the bits of one that are 0 in the other", "Zostawia bity jednej, które w drugiej są zerem"),
    "OR": ("Keeps the bits that are 1 in at least one", "Zostawia bity, które są jedynką choć w jednej"), "XOR": ("Keeps the bits that differ", "Zostawia bity, którymi się różnią"), "TERNLOG": ("Any logic of three registers at once", "Dowolna logika trzech rejestrów naraz"),
    "TESTM": ("Marks where two registers share a 1", "Zaznacza, gdzie dwa rejestry mają wspólną jedynkę"), "TESTNM": ("Marks where two registers share no 1", "Zaznacza, gdzie dwa rejestry nie mają wspólnej jedynki"),
    "COMPRESS": ("Pushes the chosen elements together", "Zsuwa wybrane elementy razem"), "EXPAND": ("Spreads elements over the chosen places", "Rozkłada elementy na wybrane miejsca"), "CONFLICT": ("Marks elements that occurred before", "Zaznacza elementy, które już wystąpiły"),
    "LZCNT": ("Counts the zeros before the first 1", "Liczy zera przed pierwszą jedynką"), "OPCNT": ("Counts the bits that are 1", "Liczy bity równe 1"), "MASKMOV": ("Reads or writes only the chosen elements", "Czyta albo zapisuje tylko wybrane elementy"),
    "EXTR": ("Takes one element out of the register", "Wyjmuje jeden element z rejestru"), "INSR": ("Puts one element into the register", "Wstawia jeden element do rejestru"),
}
KMASK = {"ADD": ("Adds two masks", "Dodaje dwie maski"), "AND": ("AND of two masks", "AND dwóch masek"), "ANDN": ("AND with the first mask turned round", "AND z odwróconą pierwszą maską"), "OR": ("OR of two masks", "OR dwóch masek"),
         "XOR": ("XOR of two masks", "XOR dwóch masek"), "XNOR": ("Marks where two masks agree", "Zaznacza, gdzie dwie maski się zgadzają"), "NOT": ("Turns a mask round", "Odwraca maskę"), "MOV": ("Copies a mask", "Kopiuje maskę"),
         "SHIFTL": ("Shifts a mask to the left", "Przesuwa maskę w lewo"), "SHIFTR": ("Shifts a mask to the right", "Przesuwa maskę w prawo"), "TEST": ("Asks what two masks share, for a jump", "Pyta, co wspólnego mają dwie maski, dla skoku"),
         "ORTEST": ("Asks whether a mask is empty or full, for a jump", "Pyta, czy maska jest pusta albo pełna, dla skoku")}
NUM = {"PS": ("32-bit fractions", "ułamki 32-bitowe"), "PD": ("64-bit fractions", "ułamki 64-bitowe"), "PH": ("16-bit fractions", "ułamki 16-bitowe"), "PSX": ("32-bit fractions", "ułamki 32-bitowe"), "PHX": ("16-bit fractions", "ułamki 16-bitowe"),
       "SS": ("one 32-bit fraction", "jeden ułamek 32-bitowy"), "SD": ("one 64-bit fraction", "jeden ułamek 64-bitowy"), "SH": ("one 16-bit fraction", "jeden ułamek 16-bitowy"), "BF16": ("BF16 fractions", "ułamki BF16"),
       "DQ": ("32-bit whole numbers", "32-bitowe liczby całkowite"), "QQ": ("64-bit whole numbers", "64-bitowe liczby całkowite"), "UDQ": ("32-bit whole numbers without a sign", "32-bitowe liczby całkowite bez znaku"), "UQQ": ("64-bit whole numbers without a sign", "64-bitowe liczby całkowite bez znaku"),
       "W": ("16-bit whole numbers", "16-bitowe liczby całkowite"), "UW": ("16-bit whole numbers without a sign", "16-bitowe liczby całkowite bez znaku"), "SI": ("one whole number", "jedną liczbę całkowitą"), "USI": ("one whole number without a sign", "jedną liczbę całkowitą bez znaku"),
       "PI": ("two whole numbers of MMX", "dwie liczby całkowite z MMX"), "IBS": ("8-bit whole numbers", "8-bitowe liczby całkowite"), "IUBS": ("8-bit whole numbers without a sign", "8-bitowe liczby całkowite bez znaku"),
       "BF8": ("BF8 fractions of 8 bits", "8-bitowe ułamki BF8"), "HF8": ("HF8 fractions of 8 bits", "8-bitowe ułamki HF8"), "UF8": ("UF8 fractions of 8 bits", "8-bitowe ułamki UF8"), "BF6": ("fractions of 6 bits (BF6)", "ułamki 6-bitowe (BF6)"), "HF6": ("fractions of 6 bits (HF6)", "ułamki 6-bitowe (HF6)"),
       "BF4": ("fractions of 4 bits (BF4)", "ułamki 4-bitowe (BF4)"), "SN": ("whole numbers of 4 bits", "4-bitowe liczby całkowite"), "UN": ("whole numbers of 4 bits without a sign", "4-bitowe liczby całkowite bez znaku")}
FMA = {"MADD": ("a × b + c", "a × b + c"), "MSUB": ("a × b − c", "a × b − c"), "NMADD": ("c − a × b", "c − a × b"), "NMSUB": ("−(a × b) − c", "−(a × b) − c"),
       "MADDSUB": ("a × b, then in turns − c and + c", "a × b, potem na przemian − c i + c"), "MSUBADD": ("a × b, then in turns + c and − c", "a × b, potem na przemian + c i − c")}
SIGNS = {"SS": ("both with a sign", "obie ze znakiem"), "SU": ("the first with a sign, the second without", "pierwsza ze znakiem, druga bez"), "US": ("the first without a sign, the second with", "pierwsza bez znaku, druga ze znakiem"), "UU": ("both without a sign", "obie bez znaku")}
FP8 = {"BF8": ("BF8 fractions", "ułamki BF8"), "HF8": ("HF8 fractions", "ułamki HF8"), "BHF8": ("BF8 and HF8 fractions", "ułamki BF8 i HF8"), "HBF8": ("HF8 and BF8 fractions", "ułamki HF8 i BF8")}


def join(a, b, sep=": "):
    return a[0] + sep + b[0], a[1] + sep + b[1]


def pair(en, pl, *args):
    return en % tuple(a[0] if isinstance(a, tuple) else a for a in args), pl % tuple(a[1] if isinstance(a, tuple) else a for a in args)


def bits(n):
    return "%d bits" % n, "%d %s" % (n, "bity" if n % 10 in (2, 3, 4) and n % 100 not in (12, 13, 14) else "bitów")


def rules():
    """(regular expression, function of its groups). The first that fits the whole name decides."""
    chunk = {"32X2": (32, 2), "32X4": (32, 4), "32X8": (32, 8), "64X2": (64, 2), "64X4": (64, 4), "128": (128, 1)}
    part = lambda c: ("%d bits" % (chunk[c][0] * chunk[c][1]), "%d %s" % (chunk[c][0] * chunk[c][1], "bity" if chunk[c][0] * chunk[c][1] == 64 else "bitów"))
    size = "(32X2|32X4|32X8|64X2|64X4|128)"
    return [
        (r"J" + CC, lambda c: pair("Jumps if the last result was: %s", "Skacze, gdy ostatni wynik był: %s", COND[c])),
        (r"SET" + CC, lambda c: pair("Notes 1 if the last result was: %s, else 0", "Zapisuje 1, gdy ostatni wynik był: %s, inaczej 0", COND[c])),
        (r"CMOV" + CC, lambda c: pair("Copies only if the last result was: %s", "Kopiuje tylko, gdy ostatni wynik był: %s", COND[c])),
        (r"CFCMOV" + CC, lambda c: pair("Copies only if the last result was: %s; otherwise does not even touch the address", "Kopiuje tylko, gdy ostatni wynik był: %s; inaczej nawet nie dotyka adresu", COND[c])),
        (r"FCMOV(NBE|NB|NE|NU|BE|B|E|U)", lambda c: pair("Copies a fraction only if the last result was: %s", "Kopiuje ułamek tylko, gdy ostatni wynik był: %s", COND[c])),
        (r"CCMP([TF])", lambda c: ("Compares two numbers, or sets given flags: here %s" % ("always the first", "always the second")[c == "F"], "Porównuje dwie liczby albo ustawia podane flagi: tu zawsze %s" % ("to pierwsze", "to drugie")[c == "F"])),
        (r"CCMP(N?BE?|N?LE?|N?[OSZ])", lambda c: pair("Compares two numbers, but only if an earlier result was: %s", "Porównuje dwie liczby, ale tylko gdy wcześniejszy wynik był: %s", COND[c])),
        (r"CTEST([TF])", lambda c: ("Compares bits of two numbers, or sets given flags: here %s" % ("always the first", "always the second")[c == "F"], "Porównuje bity dwóch liczb albo ustawia podane flagi: tu zawsze %s" % ("to pierwsze", "to drugie")[c == "F"])),
        (r"CTEST(N?BE?|N?LE?|N?[OSZ])", lambda c: pair("Compares bits of two numbers, but only if an earlier result was: %s", "Porównuje bity dwóch liczb, ale tylko gdy wcześniejszy wynik był: %s", COND[c])),
        (r"CMP" + CC + "XADD", lambda c: pair("Compares a number in memory and adds to it if the result is: %s; in one step", "Porównuje liczbę w pamięci i dodaje do niej, gdy wynik to: %s; w jednym kroku", COND[c])),
        (r"NOP\d", lambda: EXACT["NOP"]),
        (r"(REP|REPE|REPNE)_(MOVS|CMPS|SCAS|LODS|STOS|INS|OUTS)([BWDQ])", lambda r, s, b: tuple(STRING[s][l] % SIZE[b][l] + REPEAT[r][l] for l in (0, 1))),
        (r"(MOVS|CMPS|SCAS|LODS|STOS|INS|OUTS)([BWDQ])", lambda s, b: tuple(STRING[s][l] % SIZE[b][l] for l in (0, 1))),
        (r"L([DEFGS])S", lambda s: pair("Loads an address together with the segment register %sS", "Wczytuje adres razem z rejestrem segmentu %sS", s)),
        (r"(L|S)(GDT|IDT|LDT|TR|MSW)", lambda w, t: join(("Loads", "Wczytuje") if w == "L" else ("Saves", "Zapisuje"), {
            "GDT": ("the table of all segments", "tabelę wszystkich segmentów"), "IDT": ("the table of interruptions", "tabelę przerwań"), "LDT": ("the table of segments of one program", "tabelę segmentów jednego programu"),
            "TR": ("the description of a task", "opis zadania"), "MSW": ("the state of the machine", "stan maszyny")}[t], " ")),
        (r"STR", lambda: ("Saves the description of a task", "Zapisuje opis zadania")),
        (r"PUSHF([DQ]?)", lambda b: ("Puts the flags on the stack", "Odkłada flagi na stos")), (r"POPF([DQ]?)", lambda b: ("Takes the flags from the stack", "Zdejmuje flagi ze stosu")),
        (r"(RD|WR)(FS|GS)BASE", lambda w, s: pair("%s the base address of the segment %s", "%s adres bazowy segmentu %s", ("Reads", "Czyta") if w == "RD" else ("Sets", "Ustawia"), s)),
        (r"XSAVE(C|OPT|S)?(64)?", lambda k, b: join(("Saves the wide registers", "Zapisuje szerokie rejestry"), {
            None: ("all chosen ones", "wszystkie wybrane"), "C": ("without gaps", "bez przerw"), "OPT": ("only what has changed", "tylko to, co się zmieniło"), "S": ("for the operating system", "dla systemu operacyjnego")}[k])),
        (r"XRSTOR(S)?(64)?", lambda k, b: join(("Brings the wide registers back", "Przywraca szerokie rejestry"), ("for the operating system", "dla systemu operacyjnego") if k else ("all chosen ones", "wszystkie wybrane"))),
        (r"(RD|INC|WR|WRU)SS(P?)([DQ])", lambda w, p, b: {"RD": ("Reads where the protected copy of return addresses is", "Czyta, gdzie jest chroniona kopia adresów powrotu"), "INC": ("Drops entries of the protected copy of return addresses", "Porzuca wpisy chronionej kopii adresów powrotu"),
            "WR": ("Writes into the protected copy of return addresses", "Pisze w chronionej kopii adresów powrotu"), "WRU": ("Writes into the protected copy of a program, for the system", "Pisze w chronionej kopii programu, dla systemu")}[w]),
        (r"AES(ENC|DEC)(WIDE)?(128|256)KL", lambda d, w, k: pair("%s %s with a hidden %s-bit key", "%s %s ukrytym kluczem %s-bitowym", ("Encrypts", "Szyfruje") if d == "ENC" else ("Decrypts", "Odszyfrowuje"), ("8 blocks at once", "8 bloków naraz") if w else ("one block", "jeden blok"), k)),
        (r"REP_XCRYPT(\w+)", lambda m: pair("Encrypts whole blocks with AES, mode %s, VIA", "Szyfruje całe bloki AES-em, tryb %s, VIA", m)),
        # x87
        (r"F(I?)(ADD|SUBR?|MUL|DIVR?)(P?)", lambda i, o, p: tuple({"ADD": ("Adds", "Dodaje"), "SUB": ("Subtracts", "Odejmuje"), "SUBR": ("Subtracts the other way round", "Odejmuje w odwrotnej kolejności"), "MUL": ("Multiplies", "Mnoży"), "DIV": ("Divides", "Dzieli"),
            "DIVR": ("Divides the other way round", "Dzieli w odwrotnej kolejności")}[o][l] + ((": a fraction and a whole number", ": ułamek i liczbę całkowitą") if i else (": two fractions", ": dwa ułamki"))[l] + (("; drops one", "; jeden zdejmuje")[l] if p else "") for l in (0, 1))),
        (r"F(U?)(I?)COM(I?)(P{0,2})", lambda u, i, f, p: tuple(("Compares two fractions", "Porównuje dwa ułamki")[l] + (("; quiet for “not a number”", "; cicho dla „nie-liczby”")[l] if u else "") + (("; the second is a whole number", "; drugi to liczba całkowita")[l] if i else "") + (("; sets the flags for a jump", "; ustawia flagi dla skoku")[l] if f else "")
            + ({1: ("; drops one", "; jeden zdejmuje"), 2: ("; drops both", "; oba zdejmuje")}[len(p)][l] if p else "") for l in (0, 1))),
        # tables of AMX and ACE
        (r"TDPB(SS|SU|US|UU)D", lambda s: join(("Multiplies tables of 8-bit numbers and adds the products to 32 bits", "Mnoży tabele liczb 8-bitowych i dodaje iloczyny do 32 bitów"), SIGNS[s])),
        (r"TDP(BF16|FP16)PS", lambda t: pair("Multiplies tables of %s and adds the products to 32-bit fractions", "Mnoży tabele: %s, iloczyny dodaje do ułamków 32-bitowych", NUM["BF16"] if t == "BF16" else NUM["PH"])),
        (r"TDP(BF8|HF8|BHF8|HBF8)PS", lambda t: pair("Multiplies tables of 8-bit fractions (%s) and adds the products to 32-bit fractions", "Mnoży tabele ułamków 8-bitowych (%s), iloczyny dodaje do ułamków 32-bitowych", FP8[t])),
        (r"TCVTROWPS2(BF16|PH)([HL])", lambda t, h: pair("Copies one row of a table and shortens the fractions to %s, %s half", "Kopiuje jeden wiersz tabeli i skraca ułamki: %s, %s połowa", ("BF16", "BF16") if t == "BF16" else ("16 bits", "16 bitów"), ("upper", "górna") if h == "H" else ("lower", "dolna"))),
        (r"TOP([1248])(F?)(MX)?(\w+?)(PS|PD|D)", lambda n, f, m, k, t: pair("Multiplies every element of one register with every element of another and adds to a table (ACE)", "Mnoży każdy element jednego rejestru przez każdy element drugiego i dodaje do tabeli (ACE)")),
        (r"TOP1P[SD]", lambda: ("Multiplies every element of one register with every element of another and adds to a table (ACE)", "Mnoży każdy element jednego rejestru przez każdy element drugiego i dodaje do tabeli (ACE)")),
        # masks of AVX-512
        (r"K(ADD|ANDN|AND|XNOR|XOR|ORTEST|OR|NOT|MOV|SHIFTL|SHIFTR|TEST)([BWDQ])", lambda o, b: join(KMASK[o], bits(BITS[b]), ", ")),
        (r"KUNPCK(BW|WD|DQ)", lambda b: ("Joins two masks into one twice as long", "Łączy dwie maski w jedną dwa razy dłuższą")),
        # from here on the V of the wide forms is gone
        (r"4FN?MADD(PS|SS)", lambda t: join(("Four times in a row a × b + c", "Cztery razy z rzędu a × b + c"), T[t])), (r"P4DPWSSD(S?)", lambda s: ("Four times in a row: multiplies 16-bit numbers and adds the products", "Cztery razy z rzędu: mnoży liczby 16-bitowe i dodaje iloczyny")),
        (r"F(N?MADDSUB|MSUBADD|N?MADD|N?MSUB)(132|213|231)?" + F, lambda o, n, t: tuple(FMA[o][l] + ("; one rounding: ", "; jedno zaokrąglenie: ")[l] + T[t][l] + ((", order %s", ", kolejność %s")[l] % n if n else "") for l in (0, 1))),
        (r"F(C?)(MADD|MUL)C(PH|SH)", lambda c, o, t: join(("Multiplies complex numbers" + (", one mirrored" if c else "") + (", and adds" if o == "MADD" else ""), "Mnoży liczby zespolone" + (", jedną sprzężoną" if c else "") + (" i dodaje" if o == "MADD" else "")), T[t])),
        (r"PDPB(US|SS|SU|UU)D(S?)", lambda k, s: tuple(("Multiplies 8-bit numbers, adds four products at a time to 32 bits", "Mnoży liczby 8-bitowe, dodaje po cztery iloczyny do 32 bitów")[l] + ": " + SIGNS[k][l] + (("; stops at the limit", "; zatrzymuje się na granicy")[l] if s else "") for l in (0, 1))),
        (r"PDPW(US|SS|SU|UU)D(S?)", lambda k, s: tuple(("Multiplies 16-bit numbers, adds two products at a time to 32 bits", "Mnoży liczby 16-bitowe, dodaje po dwa iloczyny do 32 bitów")[l] + ": " + SIGNS[k][l] + (("; stops at the limit", "; zatrzymuje się na granicy")[l] if s else "") for l in (0, 1))),
        (r"PMADD52([HL])UQ", lambda h: pair("Multiplies 52-bit numbers and adds the %s half", "Mnoży liczby 52-bitowe i dodaje %s połowę", ("upper", "górną") if h == "H" else ("lower", "dolną"))),
        (r"PMA(DC)?C?(S?)S(WW|WD|DD|DQH|DQL)", lambda d, s, t: tuple(("Multiplies whole numbers and adds, AMD’s form", "Mnoży liczby całkowite i dodaje, postać AMD")[l] + (("; stops at the limit", "; zatrzymuje się na granicy")[l] if s else "") for l in (0, 1))),
        (r"P(MAX|MIN)([SU])" + I, lambda o, u, b: join(("Picks the larger", "Wybiera większe") if o == "MAX" else ("Picks the smaller", "Wybiera mniejsze"), (UT if u == "U" else T)[b])),
        (r"P(CMP|COM|ADDS|SUBS|ADDUS|SUBUS)U?" + I, lambda o, b: join(WHOLE[o.replace("US", "S")], T[b])),
        (r"PMOV([SZ])X(BW|BD|BQ|WD|WQ|DQ)", lambda s, t: pair("Widens %d-bit numbers to %d bits and %s", "Poszerza liczby %d-bitowe do %d bitów i %s", BITS[t[0]], BITS[t[1]], ("keeps the sign", "zachowuje znak") if s == "S" else ("fills up with zeros", "dopełnia zerami"))),
        (r"PMOV(S|US|SS)?(WB|DB|DW|QB|QW|QD)", lambda s, t: tuple(("Shortens %d-bit numbers to %d bits", "Skraca liczby %d-bitowe do %d bitów")[l] % (BITS[t[0]], BITS[t[1]]) + ((": too large ones become the largest possible", ": za duże stają się największą możliwą")[l] if s else (": the rest is cut off", ": reszta zostaje odcięta")[l]) for l in (0, 1))),
        (r"PMOVM2" + I, lambda b: join(("Turns a mask into whole elements", "Zamienia maskę na całe elementy"), T[b])), (r"PMOV" + I + "2M", lambda b: join(("Turns the signs into a mask", "Zamienia znaki na maskę"), T[b])),
        (r"PACK([SU])S(WB|DW)", lambda s, t: pair("Shortens %d-bit numbers to %d bits, too large ones become the largest possible", "Skraca liczby %d-bitowe do %d bitów, za duże stają się największą możliwą", BITS[t[0]], BITS[t[1]])),
        (r"PUNPCK([HL])(BW|WD|DQ|QDQ)", lambda h, t: join(("Interleaves the upper halves", "Przeplata górne połowy") if h == "H" else ("Interleaves the lower halves", "Przeplata dolne połowy"), T[t[0]])),
        (r"PINTERLEAVE([HL])([BW])", lambda h, t: join(("Interleaves the upper halves", "Przeplata górne połowy") if h == "H" else ("Interleaves the lower halves", "Przeplata dolne połowy"), T[t])),
        (r"PH(ADD|SUB)(U?)(BW|BD|BQ|WD|WQ|DQ)", lambda o, u, t: pair("%s neighbouring %d-bit numbers into %d bits, AMD’s form", "%s sąsiednie liczby %d-bitowe, wynik w %d bitach, postać AMD", ("Adds", "Dodaje") if o == "ADD" else ("Subtracts", "Odejmuje"), BITS[t[0]], BITS[t[1]])),
        (r"PCMP([EI])STR([IM])(64)?", lambda e, m, b: pair("Searches in text, %s; the answer is %s", "Szuka w tekście, %s; odpowiedzią jest %s", ("lengths given", "z podanymi długościami") if e == "E" else ("up to the end mark", "do znaku końca"), ("a place", "miejsce") if m == "I" else ("a mask", "maska"))),
        (r"PERM([IT])2(PS|PD|[BWDQ])", lambda i, t: join(("Picks from two registers in any order", "Wybiera z dwóch rejestrów w dowolnej kolejności"), T[t])),
        (r"PERM([BWDQ])", lambda b: join(WHOLE["PERM"], T[b])), (r"COMISBF16", lambda: join(FLOAT["COMI"], ("one BF16 fraction", "jeden ułamek BF16"))),
        (r"PERM2[FI]128", lambda: ("Picks two halves of 128 bits from two registers", "Wybiera dwie połowy po 128 bitów z dwóch rejestrów")),
        (r"SHUF[FI]" + size, lambda c: pair("Picks pieces of 128 bits from two registers", "Wybiera kawałki po 128 bitów z dwóch rejestrów")),
        (r"BROADCAST[FI]" + size, lambda c: pair("Repeats a piece of %s across the register", "Powtarza kawałek (%s) w całym rejestrze", part(c))),
        (r"INSERT[FI]" + size, lambda c: pair("Puts a piece of %s into the register", "Wstawia kawałek (%s) do rejestru", part(c))),
        (r"EXTRACT[FI]" + size, lambda c: pair("Takes a piece of %s out of the register", "Wyjmuje kawałek (%s) z rejestru", part(c))),
        (r"PBROADCASTM(B2Q|W2D)", lambda t: ("Fills the register with a mask", "Wypełnia rejestr maską")),
        (r"ALIGN([DQ])", lambda b: join(("Takes a register from the seam of two others", "Bierze rejestr ze styku dwóch innych"), T[b])),
        (r"P?GATHER([DQ])(PS|PD|D|Q)", lambda i, t: join(("Reads from many addresses at once", "Czyta spod wielu adresów naraz"), T[t])), (r"P?SCATTER([DQ])(PS|PD|D|Q)", lambda i, t: join(("Writes to many addresses at once", "Zapisuje pod wiele adresów naraz"), T[t])),
        (r"(GATHER|SCATTER)PF([01])([DQ])(PS|PD)", lambda g, n, i, t: ("Hint: fetch many addresses at once", "Podpowiedź: ściągnij wiele adresów naraz")),
        (r"P2INTERSECT([DQ])", lambda b: join(("Marks what two lists have in common", "Zaznacza, co wspólnego mają dwie listy"), T[b])), (r"POPCNT" + I, lambda b: join(WHOLE["OPCNT"], T[b])),
        (r"BCSTNEBF162PS", lambda: ("Reads one BF16 fraction and fills the register with it, as 32-bit fractions", "Czyta jeden ułamek BF16 i wypełnia nim rejestr, jako ułamki 32-bitowe")), (r"BCSTNESH2PS", lambda: ("Reads one 16-bit fraction and fills the register with it, as 32-bit fractions", "Czyta jeden ułamek 16-bitowy i wypełnia nim rejestr, jako ułamki 32-bitowe")),
        (r"CVTNE([EO])(BF16|PH)2PS", lambda e, t: pair("Turns every second fraction of 16 bits (%s) into 32 bits, starting with the %s", "Zamienia co drugi ułamek 16-bitowy (%s) na 32 bity, zaczynając od %s", ("BF16", "BF16") if t == "BF16" else ("FP16", "FP16"), ("first", "pierwszego") if e == "E" else ("second", "drugiego"))),
        (r"CVTNE2PS2BF16", lambda: convert("PS", "BF16", "2")), (r"CVTNEPS2BF16", lambda: convert("PS", "BF16")),
        (r"CVT(T|BIAS|RO)?(2?)(BF16|PSX|PS|PD|PHX|PH|SS|SD|SH|DQ|QQ|UDQ|UQQ|UW|W|USI|SI|PI|HF8|BF8|BF6|HF6|BF4)2(BF16|PSX|PS|PD|PHX|PH|SS|SD|SH|DQ|QQ|UDQ|UQQ|UW|W|USI|SI|PI|IBS|IUBS|HF8|BF8|UF8|BF6|HF6|BF4|SN|UN)(S?)",
         lambda how, two, a, b, s: convert(a, b, two, how, s)),
        (r"MOVDQ([AU])(8|16|32|64)", lambda a, b: pair("Copies %s-bit numbers, a mask can leave some out%s", "Kopiuje liczby %s-bitowe, maska może część pominąć%s", b, ("; the address must be a round one", "; adres musi być okrągły") if a == "A" else ("", ""))),
        (r"MOVRS" + I, lambda b: join(("Reads data that other cores read too", "Czyta dane, które czytają też inne rdzenie"), T[b])), (r"P(EXTR|INSR)" + I, lambda o, b: pair("%s: %d bits", "%s: %d bitów" if b != "D" else "%s: %d bity", WHOLE[o], BITS[b])),
        (r"P(\w+?)" + I, lambda o, b: join(WHOLE[o], T[b]) if o in WHOLE else None),
        (r"(\w+?)" + F, lambda o, t: join(FLOAT[o], T[t]) if o in FLOAT else None),
    ]


def convert(a, b, two="", how=None, stop=""):
    en, pl = pair("Turns %s into %s", "Zamienia %s na %s", NUM[a], NUM[b])
    if two:
        en, pl = en + ", from two registers", pl + ", z dwóch rejestrów"
    if how == "T":
        en, pl = en + ", digits after the point cut off", pl + ", z obciętą częścią po przecinku"
    if how == "BIAS":
        en, pl = en + ", with chosen rounding for every element", pl + ", z zaokrąglaniem wybranym dla każdego elementu"
    if how == "RO":
        en, pl = en + ", rounded in a way that later rounding does not spoil", pl + ", zaokrąglone tak, że późniejsze zaokrąglenie tego nie zepsuje"
    if stop or b in ("IBS", "IUBS"):
        en, pl = en + "; stops at the largest value", pl + "; zatrzymuje się na największej wartości"
    return en, pl


RULES = [(re.compile(r), f) for r, f in rules()]


def describe(name):
    """(English, Polish), or None."""
    if name.endswith("_LOCK"):
        base = describe(name[:-5])
        return base and (base[0] + "; in one step that no other core can interrupt", base[1] + "; w jednym kroku, którego nie przerwie inny rdzeń")
    for x in (name, name[1:] if name.startswith("V") else None):
        if not x:
            continue
        if x in EXACT:
            return EXACT[x]
        for r, f in RULES:
            m = r.fullmatch(x)
            got = m and f(*m.groups())
            if got:
                return got
    return None
