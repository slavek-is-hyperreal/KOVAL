# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The data of the compatibility pages and the rows of their function lists (imported by compat.py).

A language is added in LANGUAGES below and nowhere else. Family -> extension -> every function, for
five processors. Data in plugins/swarog/matrix/x86/ (X86_MATRIX names another directory, a file it
lacks is read from the repository): states say what happens when the function is compiled, tested
says on which processor its result was compared with the real instruction (hardware or Intel SDE).
"""
import collections
import functools
import html
import json
import os
import re

import x86desc
import x86reason
import x86why

REPO_DATA = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "plugins", "swarog", "matrix", "x86"))

RUNGS = [("pentium-m-m32", ("Pentium M",) * 2), ("x86-64", ("any x86-64", "każdy x86-64")), ("core2", ("Core 2",) * 2),
         ("ivybridge", ("Ivy Bridge",) * 2), ("haswell", ("Haswell",) * 2)]

# The layout of Intel's Intrinsics Guide: family -> extension -> the CPU features that put a function
# there, most specific first within a family; the first match in this order decides. MMX, SSE, SSE2
# and the basic x86 functions need no feature on x86-64: baseline_of() tells them apart.
SYSTEM = ("cache, transactions, protection, virtualisation", "pamięć podręczna, transakcje, ochrona, wirtualizacja")
GROUPS = [
    (("MMX",) * 2, [("MMX", ["mmx"])]),
    (("SSE family", "Rodzina SSE"), [("SSE", ["sse"]), ("SSE2", ["sse2"]), ("SSE3", ["sse3"]), ("SSSE3", ["ssse3"]), ("SSE4.1", ["sse4.1"]), ("SSE4.2", ["sse4.2", "crc32"])]),
    (("AVX family", "Rodzina AVX"), [("AVX", ["avx"]), ("AVX2", ["avx2"]), ("FMA", ["fma"]), ("F16C", ["f16c"]),
                                      ("AVX-VNNI", ["avxvnni", "avxvnniint8", "avxvnniint16"]), ("AVX-IFMA", ["avxifma"]), ("AVX-NE-CONVERT", ["avxneconvert"])]),
    (("AVX-512 family", "Rodzina AVX-512"), [
        ("F, VL", ["avx512f", "avx512vl"]), ("BW", ["avx512bw"]), ("DQ", ["avx512dq"]), ("CD", ["avx512cd"]), ("VBMI", ["avx512vbmi"]),
        ("VBMI2", ["avx512vbmi2"]), ("VNNI", ["avx512vnni"]), ("IFMA", ["avx512ifma"]), ("BITALG", ["avx512bitalg"]),
        ("VPOPCNTDQ", ["avx512vpopcntdq"]), ("VP2INTERSECT", ["avx512vp2intersect"]), ("BF16", ["avx512bf16"]), ("FP16", ["avx512fp16"]),
        ("BMM", ["avx512bmm"]), ("AVX10.2", ["avx10.2"])]),
    (("AMX family", "Rodzina AMX"), [("AMX", ["amx-tile", "amx-int8", "amx-bf16", "amx-fp16", "amx-complex", "amx-fp8", "amx-avx512", "amx-movrs"])]),
    (("Other", "Inne"), [
        (("basic x86", "podstawowe x86"), ["x86"]), ("AES, VAES", ["aes", "vaes"]), ("PCLMULQDQ, VPCLMULQDQ", ["pclmul", "vpclmulqdq"]),
        ("SHA-1, SHA-256", ["sha"]), ("SHA-512", ["sha512"]), ("GFNI", ["gfni"]), ("SM3, SM4", ["sm3", "sm4"]), ("Key Locker", ["kl", "widekl"]),
        ("BMI1, BMI2", ["bmi", "bmi2"]), ("LZCNT, POPCNT", ["lzcnt", "popcnt"]), ("MOVBE", ["movbe"]), ("ADX", ["adx"]),
        ("CMPccXADD, RAO-INT", ["cmpccxadd", "raoint"]), ("RDRAND, RDSEED", ["rdrnd", "rdseed"]), ("RDPID", ["rdpid"]), (SYSTEM, ["system"])]),
    (("AMD only", "Tylko AMD"), [("XOP", ["xop"]), ("FMA4", ["fma4"]), ("TBM", ["tbm"]), ("SSE4a", ["sse4a"]),
                                  ("LWP, CLZERO, MWAITX, RDPRU", ["lwp", "clzero", "mwaitx", "rdpru"])]),
]
WIDTHS = {"evex512", "avx512vl", "avx512f", "avx", "avx2", "ssse3"}  # only decide when nothing else does
CRYPTO = {"aes", "vaes", "pclmul", "vpclmulqdq", "sha", "sha512", "gfni", "sm3", "sm4", "kl", "widekl"}
BASELINE = {"mmx", "sse", "sse2"}
AMD_ONLY = {f for title, subs in GROUPS if title[0] == "AMD only" for _, fs in subs for f in fs}
# the SSE additions that work on MMX registers, and the SSE2 ones
MMX_SSE = {"PAVGB", "PAVGW", "PEXTRW", "PINSRW", "PMAXSW", "PMAXUB", "PMINSW", "PMINUB", "PMOVMSKB", "PMULHUW", "PSADBW",
           "PSHUFW", "MASKMOVQ", "MOVNTQ", "CVTPS2PI", "CVTTPS2PI", "CVTPI2PS"}
MMX_SSE2 = {"PADDQ", "PSUBQ", "PMULUDQ", "CVTPD2PI", "CVTTPD2PI", "CVTPI2PD"}

# state of one function on one processor -> (class, English, Polish)
STATES = {
    "own": ("own", "✓ built in", "✓ wbudowana"),
    "ok": ("ok", "✓ works", "✓ działa"),
    "okc": ("ok", "✓ as in C", "✓ jak w C"),  # Rust: the C function with the same calls was compared
    "diff": ("part", "≈ almost", "≈ prawie"),
    "far": ("part", "~ builds", "~ buduje się"),  # compared, but on another processor only
    "unt": ("part", "~ builds", "~ buduje się"),
    "bad": ("no", "✗ wrong result", "✗ zły wynik"),
    "opt": ("part", "! on request", "! na życzenie"),
    "no": ("no", "✗ not yet", "✗ jeszcze nie"),
    "never": ("no", "✗ refused", "✗ odmowa"),
    "na": ("own", "–", "–"),
    "unk": ("own", "? not checked", "? nie sprawdzono"),
}
WORKS = ("own", "ok", "okc", "diff", "far", "unt")

INTEL = "https://www.intel.com/content/www/us/en/docs/intrinsics-guide/index.html#text="
RUSTDOC = "https://doc.rust-lang.org/core/arch/x86_64/fn.%s.html"


def read(data, name):
    """The JSON file `name` of the data directory or of the repository; None where neither has it."""
    for d in (data, REPO_DATA):
        path = os.path.join(d, name)
        if os.path.exists(path):
            with open(path, encoding="utf-8") as f:
                return json.load(f)
    return None


def need(data, name):
    got = read(data, name)
    if got is None:
        raise SystemExit("%s not found in %s or %s" % (name, data, REPO_DATA))
    return got


def baseline_of(name, entry):
    """"mmx", "sse", "sse2" or "x86" for a function that needs no feature on x86-64: by its registers,
    and for MMX registers by the instructions clang makes of it (the XED names of the C catalogue)."""
    params = [p[0] for p in entry.get("params", []) if isinstance(p, list)]
    used = {m for m, _ in entry.get("instructions", [])}
    sets = {s for _, s in entry.get("instructions", [])}
    if not name.startswith(("_mm_", "_m_", "_MM_")):
        return "x86"
    mmx = "__m64" in params or name.startswith("_m_") or re.search(r"_(pi|pu)(8|16|32)(_|$)|_si64_m64|setzero_si64$|_si32_si64$|_si64_si32$|_empty$", name)
    if mmx:
        return "sse" if used & MMX_SSE else "sse2" if used & MMX_SSE2 or "SSE2MMX" in sets else "mmx"
    if re.search(r"_(pd|sd|ep[iu]\w+|si128)(_|$)|_pd1$", name):
        return "sse2"
    if re.search(r"_(ps|ss)(_|$)|_ps1$|^_MM_|csr$|_sfence$|_prefetch$", name):
        return "sse"
    if sets & {"SSE2"} or re.search(r"fence$|_pause$|clflush$|_si32$|_si64$|_si64x$", name):
        return "sse2"
    return "sse" if sets & {"SSE", "SSEMXCSR", "SSE_PREFETCH"} else "sse2"


def feature_of(name, feats, entry):
    """(family, extension) indices for a function."""
    declared = feats
    feats = [f for f in feats if f not in BASELINE]
    order = [(g, i, f) for g, (_, subs) in enumerate(GROUPS) for i, (_, fs) in enumerate(subs) for f in fs]
    if not feats:
        if entry.get("params") is not None and "instructions" in entry:
            base = baseline_of(name, entry)
        else:  # only Rust has it: what it declares
            base = next((f for f in ("sse2", "sse", "mmx") if f in declared), "x86")
        if base == "x86" and "tzcnt" in name:
            base = "bmi"
        feats = [base]
    for wanted in ([f for f in feats if f in CRYPTO], [f for f in feats if f not in WIDTHS], [f for f in feats if f.startswith("avx512")], feats):
        hits = [(g, i) for g, i, f in order if f in wanted]
        if hits:
            return hits[0]
    return next((g, i) for g, i, f in order if f == "system")


class Tests:
    """What the generated tests found, per processor: a result counts for the processor it was measured on.
    `file` holds the tests of one language, tested-llvm18.json (C) or tested-rust-llvm23.json."""

    def __init__(self, data, file="tested-llvm18.json"):
        self.rungs = (need(data, file) if file == "tested-llvm18.json" else read(data, file) or {"rungs": {}})["rungs"]
        self.same_compiler = file != "tested-llvm18.json"
        self.known = need(data, "known-mismatches-llvm18.json")["mismatches"]

    def ran(self, name, rung):
        return name in self.rungs.get(rung, {})

    def verdict(self, name, rung, feats):
        """(cell, key of the reason or None) of a replaced function."""
        row = self.rungs.get(rung, {}).get(name)
        if row is not None:
            if row["r"] == "ok":
                return "ok", None
            if row["r"] == "refused" and self.same_compiler:  # what the build really does, not a gap of the test
                return "no", x86reason.of_state(name, "-", [row["why"]])
            key = x86reason.of_result(name, row, self.known)
            if row["r"] in ("mismatch", "mismatch-mxcsr", "crash") or key.startswith("emul"):
                return ("bad" if key in ("wrong", "nocode") else "diff"), key
            return "unt", key
        others = [t[name] for t in self.rungs.values() if name in t]
        keys = [x86reason.of_result(name, x, self.known) for x in others if x["r"] not in ("ok", "refused")]
        if "wrong" in keys or "nocode" in keys:
            return "bad", "wrong"
        if any(x["r"] in ("ok", "mismatch", "mismatch-mxcsr") for x in others):
            return "far", "elsewhere"
        if keys:
            return "unt", keys[0]
        return "unt", "fp16late" if "avx512fp16" in feats else "never"


def cells_of(states, name, verdict):
    """(five cells, five keys of reasons) of a function. `verdict(rung)` says what is known about the
    result where a replacement is used."""
    if states is None or name not in states["intrinsics"]:
        return ["unk"] * len(RUNGS), ["unmeasured"] * len(RUNGS)
    rungs, row = [r["name"] for r in states["rungs"]], states["intrinsics"][name]
    messages, cells, keys = [states["reasons"][k] for k in row.get("why", [])], [], []
    for rung, _ in RUNGS:
        code = row["s"][rungs.index(rung)]
        if code == "R" and reserved_mode_only(states, row):
            code = "L"
        if code in "LHG":
            cell, key = verdict(rung)
        elif code in "N.":
            cell, key = {"N": "own", ".": "na"}[code], None
        elif code == "?":
            cell, key = "unk", "inline"
        else:
            cell, key = {"O": "opt", "R": "never"}.get(code, "no"), x86reason.of_state(name, code, messages)
        cells.append(cell)
        keys.append(key)
    return cells, keys


def reserved_mode_only(states, row):
    """Refused only for a mode number with the bit that Intel reserves: every defined mode works."""
    texts = [states["reasons"][k] for k in row.get("why", [])]
    return bool(texts) and all("is reserved" in t for t in texts)


def current_rounding_only(name, entry):
    """The catalogue knows only "current rounding mode" (4) as the rounding argument of some functions
    with a mask, so only that was compiled and tested."""
    imms = entry.get("imms")
    return bool("_round" in name and imms and {c[-1] for c in imms} == {4}
                and entry["params"][-1][0] == "int" and entry["params"][-1][1] == "imm")


def public(names):
    return (n for n in names if not n.endswith("_internal"))


def load_c(data):
    """{name: (features, cells, catalogue entry, keys of the reasons)}"""
    states, tests = need(data, "states-llvm19.json"), Tests(data)
    cat, c18 = need(data, "intrinsics-llvm19.json")["intrinsics"], need(data, "intrinsics-llvm18.json")["intrinsics"]
    s18 = need(data, "states-llvm18.json")
    rungs18, out = [r["name"] for r in s18["rungs"]], {}
    for n in public(cat):
        def verdict(rung, n=n):
            if n not in c18:
                return "unt", "newer"
            row = s18["intrinsics"][n]
            if row["s"][rungs18.index(rung)] not in "LHG" and not reserved_mode_only(s18, row):
                return "unt", "newer"
            return tests.verdict(n, rung, cat[n]["features"])
        cells, keys = cells_of(states, n, verdict)
        out[n] = (cat[n]["features"], cells, cat[n], keys)
    return out


def load_cpp(data):
    """The C states, but only for what the C++ comparison (cpp_check.py) found to be the same."""
    out, cmp = load_c(data), need(data, "cpp-llvm19.json")
    for name, (_, cells, _, keys) in out.items():
        for i, (rung, _) in enumerate(RUNGS):
            r = cmp["bits"]["32" if rung.endswith("m32") else "64"]
            if name in r["cpp_only_fails"]:
                cells[i], keys[i] = "na", None
            elif name in r["calls_differ"] or name in r["c_only_fails"]:
                cells[i], keys[i] = "unk", "cppdiffers"
    return out


def load_rust(data):
    """Rust's own tests decide. Where they have not run, the result of the C function with the same calls
    stands in for them, under its own name."""
    cat, states = need(data, "rust-llvm23.json")["intrinsics"], need(data, "states-rust-llvm23.json")
    c, c18 = need(data, "intrinsics-llvm19.json")["intrinsics"], need(data, "intrinsics-llvm18.json")["intrinsics"]
    tests, in_c, out = Tests(data, "tested-rust-llvm23.json"), Tests(data), {}
    for n in public(cat):
        feats, calls = c[n]["features"] if n in c else cat[n]["features"], cat[n]["llvm"]

        def verdict(rung, n=n, feats=feats, calls=calls):
            cell, key = tests.verdict(n, rung, feats)
            if tests.ran(n, rung) or cell == "bad":
                return cell, key
            # a C test result counts only for the same llvm.x86.* calls; no calls on both sides is no evidence
            if calls and n in c18 and sorted(calls) == sorted(c18[n]["llvm"]) and (key == "never" or key == "elsewhere" and in_c.ran(n, rung)):
                other, why = in_c.verdict(n, rung, feats)
                if key == "never" or other in ("ok", "diff", "bad"):  # C on this processor before Rust on another one
                    return ("okc", None) if other == "ok" else (other, why if why in ("never", "fp16late") else "c+" + why)
            if key != "never":
                return cell, key
            if n not in c18:
                return "unt", "rustonly"
            return ("unt", "never") if not any(n in t for t in in_c.rungs.values()) else ("unt", "othercalls" if calls or c18[n]["llvm"] else "nocalls")
        cells, keys = cells_of(states, n, verdict)
        if cat[n].get("outside"):
            keys = ["outside" if k == "inline" else k for k in keys]
        out[n] = (feats, cells, c.get(n, {}), keys)
    return out


@functools.lru_cache(maxsize=None)
def rust_guide_names(data):
    """Names that stdarch links to in Intel's guide: evidence that the guide has them."""
    cat = read(data, "rust-llvm23.json")
    return frozenset(n for n, e in cat["intrinsics"].items() if e.get("intel")) if cat else frozenset()


@functools.lru_cache(maxsize=None)
def rust_unstable(data):
    cat = read(data, "rust-llvm23.json")
    return frozenset(n for n, e in cat["intrinsics"].items() if e["unstable"]) if cat else frozenset()


def intel_link(data, name, feats):
    """The address of the function in Intel's guide, or None where it may not be there."""
    if set(feats) & AMD_ONLY or name.startswith(("__", "_MM_", "_m_")):
        return None
    if name in rust_guide_names(data) or name.startswith(("_mm_", "_mm256_", "_mm512_", "_tile_", "_k", "_cvtmask", "_cvtu", "_load_mask", "_store_mask")):
        return INTEL + name
    return None


# ---- the languages: add one here -------------------------------------------------------------
LEGEND = [
    ("<b>✓ Built in</b>: the CPU has the instruction.", "<b>✓ Wbudowana</b>: procesor sam zna tę instrukcję."),
    ("<b>✓ Works</b>: SWARog or the compiler replaces it, and the tested results equal those of the real instruction.",
     "<b>✓ Działa</b>: zamienia ją SWARog albo kompilator, a sprawdzone wyniki są takie same jak z prawdziwej instrukcji."),
    ("<b>✓ As in C</b>: not compared in Rust itself yet, but the C function that turns into exactly the same calls was, with the same result as the real instruction.",
     "<b>✓ Jak w C</b>: w samym Ruście jeszcze nie porównana, ale porównano funkcję z C, która zamienia się w dokładnie te same wywołania, i wynik był taki jak z prawdziwej instrukcji."),
    ("<b>≈ Almost</b>: it works, but the result can differ with unusual floating-point settings or with values that are not numbers (NaN).",
     "<b>≈ Prawie</b>: działa, ale wynik może się różnić przy nietypowych ustawieniach liczb zmiennoprzecinkowych albo dla wartości, które nie są liczbami (NaN)."),
    ("<b>~ Builds</b>: the program builds, but on this processor the result has not been compared reliably yet.",
     "<b>~ Buduje się</b>: program się buduje, ale na tym procesorze wyniku jeszcze pewnie nie porównano."),
    ("<b>! On request</b>: only when the project asks for it.", "<b>! Na życzenie</b>: tylko gdy projekt o to poprosi."),
    ("<b>✗ Not yet</b> and <b>✗ refused</b>: the build stops with a message that names the function. A dash: the function does not exist for that processor.",
     "<b>✗ Jeszcze nie</b> i <b>✗ odmowa</b>: budowanie zatrzymuje się z komunikatem, który podaje nazwę funkcji. Kreska: funkcja nie istnieje dla tego procesora."),
    ("<b>✗ Wrong result</b>: the program builds, but a test found another result than that of the real instruction.",
     "<b>✗ Zły wynik</b>: program się buduje, ale test znalazł inny wynik niż z prawdziwej instrukcji."),
    ("<b>? Not checked</b>: we have not measured it, so we say nothing.", "<b>? Nie sprawdzono</b>: nie zmierzyliśmy tego, więc nic nie twierdzimy."),
]


def note_c(data, l):
    rungs = need(data, "tested-llvm18.json")["rungs"]
    on = ", ".join(name[l] for r, name in RUNGS if r in rungs)
    return ("Every x86 function a C program can call from the headers of LLVM 19, the compiler for C and C++ on the server. The results were compared with LLVM 18, on: %s. Inline assembly is not covered.",
            "Każda funkcja x86, którą program w C może wywołać z nagłówków LLVM 19, czyli kompilatora C i C++ na serwerze. Wyniki porównano w LLVM 18, na: %s. Wstawki asemblera nie są objęte.")[l] % on


def note_cpp(data, l):
    cmp = read(data, "cpp-llvm19.json")
    if cmp is None:
        return ("The C++ comparison has not been run yet.", "Porównania z C++ jeszcze nie wykonano.")[l]
    r = cmp["bits"]["64"]
    fails = sorted({n for b in cmp["bits"].values() for n in b["cpp_only_fails"]})
    differ = sorted({n for b in cmp["bits"].values() for n in b["calls_differ"]})
    text = ("C++ uses the same headers as C. Each call was compiled with clang 19 both as C and as C++: %d functions were compared, %d compile only as C, and %d become other instructions of the compiler. Where nothing differs, the state shown is the one measured for C.",
            "C++ korzysta z tych samych nagłówków co C. Każde wywołanie skompilowano w clang 19 jako C i jako C++: porównano %d funkcji, %d kompiluje się tylko w C, a %d zamienia się w inne instrukcje kompilatora. Gdzie nie ma różnic, pokazujemy stan zmierzony dla C.")[l] % (r["compared"], len(fails), len(differ))
    for label, names in ((("Only C:", "Tylko w C:"), fails), (("Different:", "Różne:"), differ)):
        if names:
            text += " %s %s." % (label[l], ", ".join("<code>%s</code>" % n for n in names[:40]) + (" …" if len(names) > 40 else ""))
    return text


def note_rust(data, l):
    cat = read(data, "rust-llvm23.json")
    if cat is None:
        return ("Rust has not been measured yet.", "Rusta jeszcze nie zmierzono.")[l]
    unstable = sum(bool(e["unstable"]) for n, e in cat["intrinsics"].items() if not n.endswith("_internal"))
    return ("The functions of <code>core::arch</code> for x86 and x86-64 under Rust %s (LLVM %d), %d of them only in nightly Rust. They were compiled with optimisation, one call each, not inside a real program. Not checked: functions written in inline assembly, on processors without the instruction, and a few that the compiler does not inline.",
            "Funkcje <code>core::arch</code> dla x86 i x86-64 w Ruście %s (LLVM %d), w tym %d tylko w wersji nightly. Skompilowano je z optymalizacją, po jednym wywołaniu, a nie w prawdziwym programie. Nie sprawdzono funkcji napisanych wstawką asemblera na procesorach bez danej instrukcji ani kilku, których kompilator nie wstawia w miejsce wywołania."
            )[l] % (cat_release(data), read(data, "rust-llvm23.json")["llvm"], unstable)


def cat_release(data):
    return read(data, "rust-llvm23.json")["rustc"]


FREESTANDING = ("freestanding and kernel code", "w kodzie freestanding i w jądrze")
LANGUAGES = [
    {"slug": "rust", "title": "Rust", "load": load_rust, "note": note_rust, "docs": RUSTDOC,
     "refused_in": ("kernel code; a <code>#![no_std]</code> program for Linux gets the system call too",
                    "w kodzie jądra; program <code>#![no_std]</code> pod Linuksem też dostaje wywołanie systemowe")},
    {"slug": "c", "title": "C", "load": load_c, "note": note_c, "docs": None, "refused_in": FREESTANDING},
    {"slug": "cpp", "title": "C++", "load": load_cpp, "note": note_cpp, "docs": None, "refused_in": FREESTANDING},
]


# ---- the four tables, equal in rank -----------------------------------------------------------
def four_tables(languages, m, here, l, p, full=False):
    """Links to the four tables: C, C++, Rust and all of x86. `here` is the one whose page this is, `full` its page with
    everything. @weight:...@ is filled in when all pages are there (compat.py)."""
    rows = [(x.slug, x.title, ("%s functions", "Funkcji: %s")[l] % number(len(x.functions), l)) for x in languages]
    rows.append(("x86", ("All of x86", "Cały x86")[l], ("%s instructions", "Instrukcji: %s")[l] % number(len(m.counter.catalogue), l)))
    out = []
    for slug, title, size in rows:
        at = "%s/compat/%s/" % (p, "instructions" if slug == "x86" else slug)
        now = lambda this: ' aria-current="page"' if slug == here and full == this else ""
        out.append('<li><a class="k-table" href="%s"%s><b>%s</b> <span>%s</span></a><a href="%sall/"%s>%s</a></li>' % (
            at, now(False), title, size, at, now(True), ("On one page<span class=\"sr\">, %s</span>, @weight:%s@", "Na jednej stronie<span class=\"sr\">, %s</span>, @weight:%s@")[l] % (title, slug)))
    return '<nav class="k-four" aria-label="%s"><ul>%s</ul></nav>' % (("The four full tables", "Cztery pełne tabele")[l], "".join(out))


def heavy(slug, lists, l, p):
    return '<p class="draft">%s</p>' % ("This page weighs @weight:%s@. An old computer has a hard time with it; the <a href=\"%s%s\">short lists</a> hold the same.",
                                        "Ta strona waży @weight:%s@. Stary komputer się z nią namęczy; w <a href=\"%s%s\">krótkich listach</a> jest to samo.")[l] % (slug, p, lists)


# ---- HTML ------------------------------------------------------------------------------------
def tree_of(functions):
    tree = collections.defaultdict(lambda: collections.defaultdict(list))  # (g, i) -> cells -> names
    for name, (feats, cells_, entry, _) in functions.items():
        tree[feature_of(name, feats, entry)][tuple(cells_)].append(name)
    return tree


def count(n, l):
    if l == 0:
        return "%s function%s" % (number(n, l), "" if n == 1 else "s")
    return "%s %s" % (number(n, l), plural(n, "funkcja", "funkcje", "funkcji"))


def plural(n, one, few, many):
    return one if n == 1 else few if n % 10 in (2, 3, 4) and n % 100 not in (12, 13, 14) else many


def number(n, l):
    """1234 -> 1,234 in English; Polish groups only numbers of five digits and more."""
    return "{:,}".format(n) if l == 0 else str(n) if n < 10000 else "{:,}".format(n).replace(",", "\u00a0")


def function_row(data, lang, name, feats, entry, vector, l, notes=(), letters=("",) * len(RUNGS), ids=False):
    text = x86desc.describe(name)
    links = list(notes)
    intel = intel_link(data, name, feats)
    if intel:
        links.append('<a href="%s">Intel</a>' % intel)
    if lang["docs"]:
        links.append('<a href="%s">Rust</a>' % (lang["docs"] % name))
    if not lang["docs"] and set(vector) & {"ok", "diff", "far", "unt"} and current_rounding_only(name, entry):
        links.insert(0, "<em>%s</em>" % ("Checked only with the current rounding mode.",
                                           "Sprawdzone tylko dla bieżącego trybu zaokrąglania.")[l])
    if re.match(r"_mm_cmp[ei]str", name):
        links.insert(0, "<em>%s</em>" % ("All modes that Intel defines; a mode number of 128 or more stops the build.",
                                           "Wszystkie tryby, które definiuje Intel; numer trybu od 128 w górę zatrzymuje budowanie.")[l])
    if lang["docs"] and name in rust_unstable(data):
        links.insert(0, "<em>%s</em>" % ("Nightly Rust only.", "Tylko Rust nightly.")[l])
    about = " ".join(([html.escape(text[l])] if text else []) + links)
    marks = "".join('<b class="mark-%s">%s%s</b>' % (STATES[x][0], re.sub(r"^(\S) (.*)", r"\1 <i>\2</i>", STATES[x][1 + l]), "<sup>%s</sup>" % a if a else "")
                    for x, a in zip(vector, letters))
    return "<p%s><span><code>%s</code>%s</span>%s</p>" % (' id="%s"' % name if ids else "", html.escape(name), "<small>%s</small>" % about if about else "", marks)
