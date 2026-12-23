# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Why a processor has not 100%: the note under each row of the instruction maps (imported by x86map.py).

The reasons of the states files are compiler messages; here they become a few plain words.
"""
import html
import re

# key -> (English, Polish); the order is the order in the note
REASONS = {
    "todo": ("Nobody has written a replacement yet; nothing is known that would prevent one", "Nikt jeszcze nie napisał zamiennika; nie znamy przeszkody"),
    "fp16": ("Arithmetic on 16-bit floats (FP16) needs a set of its own, because every result must be rounded to 16 bits exactly as the processor does it. That set is not written yet; the older extensions came first",
             "Rachunki na liczbach 16-bitowych (FP16) wymagają osobnego zestawu, bo każdy wynik trzeba zaokrąglić do 16 bitów dokładnie tak jak procesor. Tego zestawu jeszcze nie ma, najpierw powstały starsze rozszerzenia"),
    "bf16": ("These work with 16-bit number formats for AI (BF16, partly FP16), which have rounding rules of their own; the replacements are not written yet",
             "Te funkcje używają 16-bitowych formatów liczb dla AI (BF16, częściowo FP16), które mają własne zasady zaokrąglania; zamienników jeszcze nie ma"),
    "scatter": ("These read or write many addresses at once. A replacement has to go one by one and must not touch an address that the mask leaves out; it is not written yet",
                "Te funkcje czytają albo zapisują wiele adresów naraz. Zamiennik musi robić to po kolei i nie może ruszyć adresu, który maska pomija; jeszcze go nie ma"),
    "half": ("Conversion between 32-bit and 16-bit floats in the AVX-512 form, with a mask or with rounding of its own. The simpler F16C form works, this one is not written yet",
             "Zamiana liczb 32-bitowych na 16-bitowe i odwrotnie w wersji AVX-512, z maską albo z własnym zaokrąglaniem. Prostsza wersja z F16C działa, tej jeszcze nie ma"),
    "int2fp": ("Rust asks the compiler for this conversion with another internal operation than C, and SWARog does not know that one yet",
               "Rust prosi kompilator o tę zamianę inną operacją wewnętrzną niż C, a tej SWARog jeszcze nie zna"),
    "amd": ("Only AMD processors have or had these, and few programs use them, so they come later",
            "Mają je albo miały tylko procesory AMD i używa ich mało programów, więc przyjdzie na nie czas później"),
    "movrs": ("Reads memory with a hint that other cores use the data too; an ordinary read could replace it, but that is not written yet",
              "Czyta pamięć z podpowiedzią, że danych używają też inne rdzenie; mógłby to zastąpić zwykły odczyt, ale jeszcze tego nie ma"),
    "rounding": ("Only rounding by the current mode is written; these ask for another one in the instruction",
                 "Napisane jest tylko zaokrąglanie według bieżącego trybu; te żądają innego w samej instrukcji"),
    "mode": ("Some compare modes of the string instruction are not written", "Niektóre tryby porównywania tekstu nie są napisane"),
    "llc": ("A replacement exists, but the compiler cannot compile the result yet", "Zamiennik jest, ale kompilator nie umie jeszcze skompilować wyniku"),
    "crash": ("SWARog stops with its own error on these, a fault to fix", "SWARog przerywa na nich pracę własnym błędem, do naprawienia"),
    "amx": ("Refused: AMX keeps its data in special processor registers that code cannot imitate",
            "Odmowa: AMX trzyma dane w specjalnych rejestrach procesora, których kod nie zastąpi"),
    "keys": ("Refused: Key Locker keys are held inside the processor", "Odmowa: klucze Key Locker są trzymane wewnątrz procesora"),
    "system": ("Refused: the instruction controls the processor or the operating system, for example saved state, protection or devices",
               "Odmowa: instrukcja steruje procesorem albo systemem operacyjnym, na przykład zapisanym stanem, ochroną pamięci albo urządzeniami"),
    "refused": ("Refused: SWARog has no replacement that would behave the same", "Odmowa: SWARog nie ma zamiennika, który zachowywałby się tak samo"),
}
ORDER = list(REASONS)
OPT_INS = {
    "rtm-abort": ("transactions are then never started", "transakcje nigdy się wtedy nie zaczynają"),
    "clflush-nop": ("the order of writes to persistent memory is then lost", "traci się wtedy kolejność zapisów do pamięci trwałej"),
    "rdtscp-lfence": ("the processor number is then 0", "numer procesora wynosi wtedy 0"),
    "rdseed-getrandom": ("the numbers then come from the system's random generator, not raw entropy",
                         "liczby pochodzą wtedy z generatora losowego systemu, a nie z surowej entropii"),
    "aes-table": ("the run time then depends on the data", "czas działania zależy wtedy od danych"),
    "fma-unfused": ("results then differ, with two roundings", "wyniki wtedy się różnią, bo są dwa zaokrąglenia"),
}
SYSTEM = re.compile(r"CET shadow|XSAVE state|FS/GS|privileged|MSR|Processor Trace|protection keys|user interrupts|TSX|direct store|ENQCMD|WAITPKG|MONITORX|MWAITX|CLZERO|SERIALIZE|RDPRU|RDPID")
SHOWN = 8
# what an operation without a replacement needs, by its name in the compiler
TODO = (
    (re.compile(r"avx512fp16|v\d+f16|\.v?\d*f16"), "fp16"), (re.compile(r"bf16|vbcstnesh|vcvtnee|vcvtneo"), "bf16"),
    (re.compile(r"\.gather|\.scatter"), "scatter"), (re.compile(r"vcvtps2ph|vcvtph2ps"), "half"),
    (re.compile(r"[su]itofp\.round"), "int2fp"), (re.compile(r"\.(xop|sse4a)\."), "amd"), (re.compile(r"movrs|prefetchrs"), "movrs"),
)


def reason(code, texts):
    """The key for a state code ("-" not covered, "R" refused, "O" opt-in, "X" crash) and its messages."""
    joined = " | ".join(texts)
    if code == "X":
        return "crash"
    if code == "O":
        m = re.search(r"opt-in '([\w-]+)'", joined)
        return "opt:" + m.group(1) if m else "refused"
    if code == "-":
        return "llc" if "llc cannot" in joined else next((key for p, key in TODO if p.search(joined)), "todo")
    if "rounding operand" in joined:
        return "rounding"
    if "pcmp" in joined and "not implemented" in joined:
        return "mode"
    for pattern, key in (("AMX", "amx"), ("Key Locker", "keys")):
        if pattern in joined:
            return key
    return "system" if SYSTEM.search(joined) else "refused"


def title(key, l):
    if key.startswith("opt:"):
        name = key[4:]
        note = OPT_INS.get(name, ("", ""))[l]
        ask = ("Only on request (<code>[swarog] allow = [\"%s\"]</code> in koval.toml)",
               "Tylko na życzenie (<code>[swarog] allow = [\"%s\"]</code> w koval.toml)")[l] % name
        return ask + ("; " + note if note else "")
    return REASONS[key][l]


def missing(names, functions, i):
    """(how many exist and were checked, [(reason key, names)]) for processor i."""
    total, why = 0, {}
    for n in names:
        cell, key = functions[n][1][i], functions[n][3][i]
        if cell in ("na", "unk"):
            continue
        total += 1
        if cell in ("no", "never", "opt"):
            why.setdefault(key or "todo", []).append(n)
    order = sorted(why, key=lambda k: (ORDER.index(k) if k in ORDER else len(ORDER), k))
    return total, tuple((k, tuple(sorted(why[k]))) for k in order)


def block(prefix, cpus, l, content):
    """The nested <details> with one paragraph per group of processors that share a content.
    `content(i)` is the text for processor i, or None where nothing is missing there."""
    same = {}
    for i in range(len(cpus)):
        text = content(i)
        if text:
            same.setdefault(text, []).append(i)
    if not same:
        return ""
    paragraphs = "".join("<p>%s<b>%s</b>: %s</p>" % (
        "".join('<span id="w-%s-%d"></span>' % (prefix, i) for i in at), ", ".join(cpus[i] for i in at), text)
        for text, at in same.items())
    return '<details class="gap"><summary>%s</summary>%s</details>' % (("What is missing and why", "Czego brakuje i dlaczego")[l], paragraphs)


def functions_note(prefix, names, functions, cpus, l):
    def content(i):
        total, why = missing(names, functions, i)
        if not why:
            return None
        lack = sum(len(n) for _, n in why)
        out = [("usable %d of %d.", "można użyć %d z %d.")[l] % (total - lack, total)]
        for key, got in why:
            shown = ", ".join("<code>%s</code>" % html.escape(n) for n in got[:SHOWN])
            if len(got) > SHOWN:
                shown += (" and %d more, marked in the list below", " i jeszcze %d, oznaczone na liście niżej")[l] % (len(got) - SHOWN)
            out.append("%s (%d): %s." % (title(key, l), len(got), shown))
        return " ".join(out)
    return block(prefix, cpus, l, content)


def parts_note(prefix, parts, functions, cpus, l):
    """For a family or a whole language: how many in each part, with links to the notes of the parts.
    `parts` is [(label, id prefix of the part, names)]."""
    def content(i):
        total, lack, links = 0, 0, []
        for label, part, names in parts:
            n, why = missing(names, functions, i)
            m = sum(len(x) for _, x in why)
            total, lack = total + n, lack + m
            if m:
                links.append('<a href="#w-%s-%d">%s</a>: %s' % (part, i, label, ("%d of %d missing", "brakuje %d z %d")[l] % (m, n)))
        if not lack:
            return None
        return "%s %s." % (("usable %d of %d.", "można użyć %d z %d.")[l] % (total - lack, total), "; ".join(links))
    return block(prefix, cpus, l, content)
