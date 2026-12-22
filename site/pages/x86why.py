# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Why a processor has not 100%: the note under each row of the instruction maps (imported by x86map.py).

The reasons of the states files are compiler messages; here they become a few plain words.
"""
import html
import re

# key -> (English, Polish); the order is the order in the note
REASONS = {
    "todo": ("Not written yet", "Jeszcze nie napisane"),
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


def reason(code, texts):
    """The key for a state code ("-" not covered, "R" refused, "O" opt-in, "X" crash) and its messages."""
    joined = " | ".join(texts)
    if code == "X":
        return "crash"
    if code == "O":
        m = re.search(r"opt-in '([\w-]+)'", joined)
        return "opt:" + m.group(1) if m else "refused"
    if "rounding operand" in joined:
        return "rounding"
    if "pcmp" in joined and "not implemented" in joined:
        return "mode"
    if code == "-":
        return "llc" if "llc cannot" in joined else "todo"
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
