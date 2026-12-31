# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Why a function is not "sure" on a processor: exactly one reason for every such cell (imported by compat.py).

Everything comes from the data: the states files say why a build stops, the tests say what was compared and
how it differed. A message that no rule here knows is an error (Unknown), never a vague default, so that
compat.py --check fails until somebody has given it words. A reason has a key; "c+" in front of a key
means that the finding is that of the C function, which this Rust function turns into the same calls.
"""
import re

import x86why

LONE = {"own", "ok", "okc", "na"}  # cells that need no reason: sure, or not there

TEXT = {
    # compared, and different in a known way: "almost"
    "nan": ("Equal for all numbers. Only the bits of a “not a number” value (NaN) can be others.",
            "Zgodne dla wszystkich liczb. Inne mogą być tylko bity wartości „nie-liczba” (NaN)."),
    "round": ("Equal in ordinary use. It differs when the program itself has switched the processor to another rounding (down, up or towards zero).",
              "Zgodne w zwykłym użyciu. Różni się, gdy program sam przełączy procesor na inne zaokrąglanie (w dół, w górę albo do zera)."),
    "tiny": ("Equal in ordinary use. It differs when the program itself lets the processor treat extremely small (subnormal) numbers as zero.",
             "Zgodne w zwykłym użyciu. Różni się, gdy program sam każe procesorowi traktować skrajnie małe (subnormalne) liczby jak zero."),
    "round+tiny": ("Equal in ordinary use. It differs when the program itself has switched the processor to another rounding, or lets it treat extremely small numbers as zero.",
                   "Zgodne w zwykłym użyciu. Różni się, gdy program sam przełączy zaokrąglanie albo każe traktować skrajnie małe liczby jak zero."),
    "emulator": ("Equal in ordinary use. With extremely small numbers treated as zero Intel's emulator gives another result, but Intel's manual agrees with ours; not tried on a real processor.",
                 "Zgodne w zwykłym użyciu. Gdy skrajnie małe liczby mają być zerem, emulator Intela daje inny wynik, ale instrukcja Intela zgadza się z naszym; nie próbowano na prawdziwym procesorze."),
    "emulzero": ("Right, but this comparison ran against Intel's emulator, which is wrong in one case: when it subtracts 256 or 512 bits with a mask that puts zeros in, rounding down, it gives −0 in the elements left out. A real processor (AMD EPYC Genoa) gives 0, as SWARog does.",
                 "Wynik jest dobry, ale to porównanie szło z emulatorem Intela, który myli się w jednym przypadku: przy odejmowaniu 256 albo 512 bitów z maską wstawiającą zera i zaokrąglaniu w dół daje w pominiętych elementach −0. Prawdziwy procesor (AMD EPYC Genoa) daje 0, tak jak SWARog."),
    "emulnan": ("Right, but this comparison ran against Intel's emulator, which is wrong in one case of 16-bit floats: zero times infinity, plus a “not a number” value (NaN). It answers with a new NaN. Real Xeon processors and Intel's manual return the NaN that was added, as SWARog does.",
                "Wynik jest dobry, ale to porównanie szło z emulatorem Intela, który myli się w jednym przypadku liczb 16-bitowych: zero razy nieskończoność plus wartość „nie-liczba” (NaN). Odpowiada nowym NaN. Prawdziwe procesory Xeon i instrukcja Intela oddają ten NaN, który dodano, tak jak SWARog."),
    "emulnancx": ("Equal in ordinary use. Complex numbers of 16-bit floats: for zero times infinity plus NaN Intel's emulator gives another NaN than SWARog. Intel's manual agrees with ours, and in the simpler functions real processors do too; the complex ones have not been tried on a real processor for this case.",
                  "Zgodne w zwykłym użyciu. Liczby zespolone z liczb 16-bitowych: dla zera razy nieskończoność plus NaN emulator Intela daje inny NaN niż SWARog. Instrukcja Intela zgadza się z naszym, a w prostszych funkcjach także prawdziwe procesory; zespolonych w tym przypadku nie próbowano na prawdziwym procesorze."),
    "emulden": ("Right, but this comparison ran against Intel's emulator, which is wrong in one case of this AMX product: when an extremely small negative number is already in the result and nothing is added to it. The emulator gives −0. Five real Xeon processors and Intel's manual give 0, as SWARog does.",
                "Wynik jest dobry, ale to porównanie szło z emulatorem Intela, który myli się w jednym przypadku tego mnożenia AMX: gdy w wyniku leży już skrajnie mała liczba ujemna i nic się do niej nie dodaje. Emulator daje −0. Pięć prawdziwych procesorów Xeon i instrukcja Intela dają 0, tak jak SWARog."),
    "emuldencx": ("Equal in ordinary use. When an extremely small negative number is already in the result and nothing is added to it, Intel's emulator gives −0 and SWARog 0, as Intel's manual says. This AMX product of complex numbers has not been tried on a real processor.",
                  "Zgodne w zwykłym użyciu. Gdy w wyniku leży już skrajnie mała liczba ujemna i nic się do niej nie dodaje, emulator Intela daje −0, a SWARog 0, tak jak mówi instrukcja Intela. Tego mnożenia AMX na liczbach zespolonych nie próbowano na prawdziwym procesorze."),
    "emulinf": ("Equal in ordinary use. When plus infinity and minus infinity meet in one sum, SWARog gives “not a number” (NaN) and Intel's emulator sometimes minus infinity. Which of the two a real processor gives is not known: no processor at hand has this part of AMX.",
                "Zgodne w zwykłym użyciu. Gdy w jednej sumie spotkają się plus i minus nieskończoność, SWARog daje „nie-liczbę” (NaN), a emulator Intela czasem minus nieskończoność. Co daje prawdziwy procesor, nie wiadomo: nie mamy żadnego z tą częścią AMX."),
    "order": ("Equal for ordinary numbers. This function adds, multiplies or compares all elements in an order that is not fixed, so a list with NaN in it can end differently.",
              "Zgodne dla zwykłych liczb. Ta funkcja łączy wszystkie elementy w kolejności, która nie jest ustalona, więc lista z NaN w środku może dać inny wynik."),
    # builds, but not surely compared
    "elsewhere": ("Compared on another processor and fine there; on this one not yet.", "Porównane na innym procesorze i tam dobre; na tym jeszcze nie."),
    "never": ("Not compared on any processor yet; it is waiting for its turn.", "Nie porównane jeszcze na żadnym procesorze; czeka na swoją kolej."),
    "noemu": ("Only some AMD processors have it. We have none of them, and Intel's emulator does not know it, so there is nothing to compare with.",
              "Mają to tylko niektóre procesory AMD. Nie mamy takiego, a emulator Intela tego nie zna, więc nie ma z czym porównać."),
    "unstable": ("Compared, without a verdict: the real instruction itself gives two answers for some values (mostly NaN), depending on how the compiler arranges it.",
                 "Porównane, bez werdyktu: sama prawdziwa instrukcja daje dla niektórych wartości (głównie NaN) dwie odpowiedzi, zależnie od tego, jak ułoży ją kompilator."),
    "noresult": ("Has no result that could be compared: it is a hint to the processor, or its value is undefined on purpose.",
                 "Nie ma wyniku, który dałoby się porównać: to podpowiedź dla procesora albo wartość celowo nieokreślona."),
    "changing": ("Gives another value every time (random number, clock, processor number), so two runs cannot be compared.",
                 "Za każdym razem daje inną wartość (liczba losowa, zegar, numer procesora), więc nie da się porównać dwóch przebiegów."),
    "address": ("The test cannot choose safe addresses for it by itself.", "Test nie umie sam dobrać dla niej bezpiecznych adresów."),
    "compiler": ("The compiler of the tests (LLVM 18) cannot build the real form, so there is nothing to compare with. The server uses a newer one.",
                 "Kompilator testów (LLVM 18) nie umie zbudować prawdziwej wersji, więc nie ma z czym porównać. Serwer używa nowszego."),
    "newer": ("The compiler of the tests (LLVM 18) does not have it yet, or cannot build the replacement; the server uses a newer one.",
              "Kompilator testów (LLVM 18) jeszcze jej nie ma albo nie umie zbudować zamiennika; serwer używa nowszego."),
    "othercalls": ("Compared in C only. In Rust the function turns into other calls, so that result does not count for it.",
                   "Porównane tylko w C. W Ruście ta funkcja zamienia się w inne wywołania, więc tamten wynik się dla niej nie liczy."),
    "nocalls": ("Compared in C only. The compilers of C and Rust build this one from ordinary operations, each in its own way, so the result of C does not count for Rust.",
                "Porównane tylko w C. Kompilatory C i Rusta składają ją ze zwykłych operacji, każdy po swojemu, więc wynik z C nie liczy się dla Rusta."),
    "rustonly": ("Not compared in Rust yet, and C has no function of this name.", "Nie porównane jeszcze w Ruście, a C nie ma funkcji o tej nazwie."),
    # not measured at all
    "inline": ("Written in assembly inside Rust's library. SWARog does not see it there, so we say nothing.",
               "Napisana asemblerem w bibliotece Rusta. SWARog jej tam nie widzi, więc nic nie twierdzimy."),
    "outside": ("The compiler does not put it into the place of the call, so our measurement does not see it.",
                "Kompilator nie wstawia jej w miejsce wywołania, więc nasz pomiar jej nie widzi."),
    "cppdiffers": ("The C++ compiler makes something else of it than the C compiler, and that was not measured.",
                   "Kompilator C++ robi z niej coś innego niż kompilator C, a tego nie zmierzono."),
    # does not work: only what x86why does not say already
    "wrong": ("A test found another result than that of the real instruction. A fault to repair.", "Test znalazł inny wynik niż z prawdziwej instrukcji. Błąd do naprawienia."),
    "nocode": ("The program builds, but stopped in the test. A fault to repair.", "Program się buduje, ale zatrzymał się w teście. Błąd do naprawienia."),
    "cmpccxadd": ("Compares and changes memory in one step that no other core can interrupt; a replacement for that is not written.",
                  "Porównuje i zmienia pamięć w jednym kroku, którego nie przerwie inny rdzeń; zamiennika jeszcze nie ma."),
    "raoint": ("Changes memory in one step without waiting for the old value; a replacement is not written.",
               "Zmienia pamięć w jednym kroku, bez czekania na starą wartość; zamiennika jeszcze nie ma."),
    "lwp": ("Measures programs on a few old AMD processors; new ones do not have it either.", "Mierzy programy na kilku starych procesorach AMD; nowe też już jej nie mają."),
}
C_PREFIX = ("Measured in C, with the same calls: ", "Zmierzone w C, na tych samych wywołaniach: ")


assert not set(TEXT) & set(x86why.REASONS)


class Unknown(Exception):
    pass


def text(key, l):
    if key.startswith("c+"):
        return C_PREFIX[l] + text(key[2:], l)
    return TEXT[key][l] if key in TEXT else x86why.title(key, l) + "."


NO_TEST = [  # what gentest.py says of a function it does not run -> key
    ("no hardware or SDE reference", "noemu"), ("cache hints", "noresult"), ("no result", "noresult"), ("undefined by definition", "noresult"),
    ("MXCSR read or write", "noresult"), ("memory management", "noresult"), ("system, random or time", "changing"), ("bit index used as an address", "address"),
    ("the reference does not compile", "compiler"), ("never lowered", "newer"), ("no lowering", "newer"), ("llc cannot compile", "newer"),
    ("no test values for the type", "address"),
]


def only_there(where, row):
    """Does the row differ only where a known difference is known to be? "daz": subnormal numbers read as zero;
    "down": rounding down, by the mode of the processor or by the immediate 9, the third of [4, 8, 9, 10, 11]."""
    pairs = [tuple(x) for x in row.get("real", [])] or [(v, m) for v in row.get("variants", []) for m in row.get("modes", [])]
    if where is None:
        return True
    return bool(pairs) and all(m in (4, 6) if where == "daz" else m == 1 or v == 2 for v, m in pairs)


def of_result(name, row, known):
    """The key for a row of the tests that is not "ok"."""
    r, why = row["r"], row.get("why", "")
    if "cause" in row:  # every differing element is a known fault of the emulator (gentest.py, amx_gentest.py)
        never_on_hardware = re.search(r"_[ps]ch$|_cmm(im|rl)fp16ps$", name) and row["cause"] in ("emulnan", "emulden")
        return row["cause"] + ("cx" if never_on_hardware else "")
    if r in ("mismatch", "mismatch-mxcsr", "oracle-unstable"):
        for k in known:
            if "reason" in k and r in k["results"] and only_there(k.get("only"), row) and (k.get("name") == name or "match" in k and re.search(k["match"], name)):
                return k["reason"]
    if r in ("mismatch", "mismatch-mxcsr"):
        modes = {m for _, m in row["real"]} if "real" in row else set(row["modes"]) if r == "mismatch-mxcsr" else \
            set() if row.get("case", {}).get("nan_only") else {0}
        if 0 in modes:
            return "wrong"
        kinds = [k for k, some in (("round", {1, 2, 3}), ("tiny", {4, 5, 6})) if modes & some]
        return "+".join(kinds) or "nan"
    if r == "crash":
        return "nocode"
    if r == "oracle-unstable":
        return "unstable"
    for words, key in NO_TEST:
        if words in why:
            return key
    raise Unknown("%s: the tests say %s: %s" % (name, r, why))


def of_state(name, code, messages):
    """The key for a build that stops or works on request only."""
    key = x86why.reason(code, messages)
    if key in ("todo", "refused"):
        joined = " | ".join(messages)
        for words, better in (("CMPccXADD", "cmpccxadd"), ("RAO-INT", "raoint"), ("AMD LWP", "lwp")):
            if words in joined:
                return better
        raise Unknown("%s: %s %s" % (name, code, joined or "no message"))
    return key
