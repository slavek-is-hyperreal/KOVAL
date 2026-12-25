# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The expandable instruction maps of the compatibility pages (imported by compat.py).

One map per language (LANGUAGES below: a language is added there and nowhere else). Group ->
feature -> every function, for five processors. Data in plugins/swarog/matrix/x86/ (X86_MATRIX names another
directory, a file it lacks is read from the repository): states say what happens when the function
is compiled, tested says whether results were compared with real hardware or Intel SDE. Plain
<details>: the site has no scripts.
"""
import collections
import functools
import html
import json
import os
import re

import x86desc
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
    "diff": ("part", "~ almost", "~ prawie"),
    "unt": ("part", "~ builds", "~ buduje się"),
    "opt": ("part", "~ on request", "~ na życzenie"),
    "no": ("no", "✗ not yet", "✗ jeszcze nie"),
    "never": ("no", "✗ refused", "✗ odmowa"),
    "na": ("own", "–", "–"),
    "unk": ("own", "? not checked", "? nie sprawdzono"),
}
WORKS = ("own", "ok", "diff", "unt")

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


def tested_results(data):
    """{name: set of results} over every processor the tests ran on."""
    out = collections.defaultdict(set)
    for t in need(data, "tested-llvm18.json")["rungs"].values():
        for name, x in t.items():
            out[name].add(x["r"])
    return out


def verdict(results):
    return "diff" if results & {"mismatch", "mismatch-mxcsr"} else "ok" if "ok" in results else "unt"


def kinds_of(states, name, built):
    """The five cells of a function from a states file; "unk" for what the file does not have."""
    if states is None or name not in states["intrinsics"]:
        return ["unk"] * len(RUNGS)
    rungs = [r["name"] for r in states["rungs"]]
    row = states["intrinsics"][name]
    s = row["s"]
    if reserved_mode_only(states, row):
        s = s.replace("R", "L")
    kind = {"N": "own", "L": built, "H": built, "G": built, "O": "opt", ".": "na", "R": "never", "?": "unk"}
    return [kind.get(s[rungs.index(r)], "no") if r in rungs else "unk" for r, _ in RUNGS]


def reserved_mode_only(states, row):
    """Refused only for a mode number with the bit that Intel reserves: every defined mode works."""
    texts = [states["reasons"][k] for k in row.get("why", [])]
    return bool(texts) and all("is reserved" in t for t in texts)


def reasons_of(states, name):
    """Why the function is missing, per processor: a key of x86why, or None."""
    if states is None or name not in states["intrinsics"]:
        return [None] * len(RUNGS)
    rungs = [r["name"] for r in states["rungs"]]
    row = states["intrinsics"][name]
    texts = [states["reasons"][k] for k in row.get("why", [])]
    if reserved_mode_only(states, row):
        return [None] * len(RUNGS)
    return [x86why.reason(row["s"][rungs.index(r)], texts) if r in rungs and row["s"][rungs.index(r)] in "-ROX" else None
            for r, _ in RUNGS]


def current_rounding_only(name, entry):
    """The catalogue knows only "current rounding mode" (4) as the rounding argument of some functions
    with a mask, so only that was compiled and tested."""
    imms = entry.get("imms")
    return bool("_round" in name and imms and {c[-1] for c in imms} == {4}
                and entry["params"][-1][0] == "int" and entry["params"][-1][1] == "imm")


def public(names):
    return (n for n in names if not n.endswith("_internal"))


def load_c(data):
    """{name: (features, cells, catalogue entry, reasons)}"""
    states, tested = need(data, "states-llvm19.json"), tested_results(data)
    cat = need(data, "intrinsics-llvm19.json")["intrinsics"]
    return {n: (cat[n]["features"], kinds_of(states, n, verdict(tested.get(n, set()))), cat[n], reasons_of(states, n))
            for n in public(cat)}


def load_cpp(data):
    """The C states, but only for what the C++ comparison (cpp_check.py) found to be the same."""
    out, cmp = load_c(data), read(data, "cpp-llvm19.json")
    for name, (feats, cells, entry, why) in out.items():
        if cmp is None:
            out[name] = (feats, ["unk"] * len(RUNGS), entry, why)
            continue
        for i, (rung, _) in enumerate(RUNGS):
            r = cmp["bits"]["32" if rung.endswith("m32") else "64"]
            if name in r["cpp_only_fails"]:
                cells[i] = "na"
            elif name in r["calls_differ"] or name in r["c_only_fails"]:
                cells[i] = "unk"
    return out


def load_rust(data):
    cat = read(data, "rust-llvm23.json")
    if cat is None:
        return {}
    cat, states = cat["intrinsics"], read(data, "states-rust-llvm23.json")
    c, c18 = need(data, "intrinsics-llvm19.json")["intrinsics"], need(data, "intrinsics-llvm18.json")["intrinsics"]
    tested = tested_results(data)
    out = {}
    for n in public(cat):
        # a C test result counts only for the same llvm.x86.* calls; no calls on both sides is no evidence
        same = cat[n]["llvm"] and n in c18 and sorted(cat[n]["llvm"]) == sorted(c18[n]["llvm"])
        feats = c[n]["features"] if n in c else cat[n]["features"]
        out[n] = (feats, kinds_of(states, n, verdict(tested.get(n, set()) if same else set())), c.get(n, {}), reasons_of(states, n))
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
    ("<b>~ Almost</b>: it works, but the result can differ with unusual rounding settings or with values that are not numbers (NaN).",
     "<b>~ Prawie</b>: działa, ale wynik może się różnić przy nietypowych ustawieniach zaokrąglania albo dla wartości, które nie są liczbami (NaN)."),
    ("<b>~ Builds</b>: the program builds, but the result has not been compared reliably yet.",
     "<b>~ Buduje się</b>: program się buduje, ale wyniku jeszcze pewnie nie porównano."),
    ("<b>~ On request</b>: only when the project asks for it.", "<b>~ Na życzenie</b>: tylko gdy projekt o to poprosi."),
    ("<b>✗ Not yet</b> and <b>✗ refused</b>: the build stops with a message that names the function. A dash: the function does not exist for that processor.",
     "<b>✗ Jeszcze nie</b> i <b>✗ odmowa</b>: budowanie zatrzymuje się z komunikatem, który podaje nazwę funkcji. Kreska: funkcja nie istnieje dla tego procesora."),
    ("<b>? Not checked</b>: we have not measured it, so we say nothing.", "<b>? Nie sprawdzono</b>: nie zmierzyliśmy tego, więc nic nie twierdzimy."),
]


def note_c(data, l):
    return ("Every x86 function a C program can call from the headers of LLVM 19, the compiler for C and C++ on the server. The results were compared with LLVM 18: on Core 2 for all functions that work there, and for SWARog's own replacements also on Pentium M and Ivy Bridge. Inline assembly is not covered.",
            "Każda funkcja x86, którą program w C może wywołać z nagłówków LLVM 19, czyli kompilatora C i C++ na serwerze. Wyniki porównano w LLVM 18: na Core 2 dla wszystkich działających tam funkcji, a dla zamienników SWARoga także na Pentium M i Ivy Bridge. Wstawki asemblera nie są objęte.")[l]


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
    return ("The functions of <code>core::arch</code> for x86 and x86-64 under Rust %s (LLVM %d), %d of them only in nightly Rust. They were compiled with optimisation, one call each, not inside a real program. The tests of results come from C programs, so <b>works</b> is shown only when the Rust function becomes the same processor-specific calls as the tested C function; otherwise, also when neither has such calls, it says <b>builds</b>. Not checked: functions written in inline assembly, on processors without the instruction, and a few that the compiler does not inline.",
            "Funkcje <code>core::arch</code> dla x86 i x86-64 w Ruście %s (LLVM %d), w tym %d tylko w wersji nightly. Skompilowano je z optymalizacją, po jednym wywołaniu, a nie w prawdziwym programie. Testy wyników pochodzą z programów w C, więc <b>działa</b> pokazujemy tylko wtedy, gdy funkcja w Ruście zamienia się w te same wywołania zależne od procesora co sprawdzona funkcja w C; w przeciwnym razie, także gdy żadna takich nie ma, piszemy <b>buduje się</b>. Nie sprawdzono funkcji napisanych wstawką asemblera na procesorach bez danej instrukcji ani kilku, których kompilator nie wstawia w miejsce wywołania."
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


# ---- HTML ------------------------------------------------------------------------------------
def tree_of(functions):
    tree = collections.defaultdict(lambda: collections.defaultdict(list))  # (g, i) -> cells -> names
    for name, (feats, cells_, entry, _) in functions.items():
        tree[feature_of(name, feats, entry)][tuple(cells_)].append(name)
    return tree


def share(vectors, i, l):
    """The cell of a group or feature: how many of its functions a program can use there."""
    n = collections.Counter()
    for v, names in vectors:
        n[v[i]] += len(names)
    total = sum(n.values()) - n["na"] - n["unk"]
    if not total:
        return "own", "?" if n["unk"] else "–"
    if n["own"] == total:
        return STATES["own"][0], STATES["own"][1 + l]
    if n["opt"] == total:
        return STATES["opt"][0], STATES["opt"][1 + l]
    works = sum(n[s] for s in WORKS)
    return ("no", STATES["never" if n["never"] == total else "no"][1 + l]) if not works else ("ok" if works == total else "part", "%d%%" % (100 * works // total))


def totals(functions, l):
    """For the summary: per processor (class, text, is something missing)."""
    vectors = [(tuple(x[1]), [n]) for n, x in functions.items()]
    return [share(vectors, i, l) + (bool(x86why.missing(functions, functions, i)[1]),) for i in range(len(RUNGS))]


def mark(href, l):
    """The footnote mark that opens the explanation."""
    return '<a class="why" href="%s" aria-label="%s">*</a>' % (href, ("why not 100%", "dlaczego nie 100%")[l])


def cells(values, l, marks=("",) * len(RUNGS)):
    return "".join('<span class="cell"><i>%s</i> <b class="mark mark-%s">%s</b>%s</span>' % (RUNGS[i][1][l], c, w, marks[i])
                   for i, (c, w) in enumerate(values))


def count(n, l):
    if l == 0:
        return "%d function%s" % (n, "" if n == 1 else "s")
    word = "funkcja" if n == 1 else "funkcje" if n % 10 in (2, 3, 4) and n % 100 not in (12, 13, 14) else "funkcji"
    return "%d %s" % (n, word)


def summary(name, vectors, l, prefix, functions):
    names = [x for _, got in vectors for x in got]
    marks = [mark("#w-%s-%d" % (prefix, i), l) if x86why.missing(names, functions, i)[1] else "" for i in range(len(RUNGS))]
    return '<summary><span class="name">%s <small>%s</small></span>%s</summary>' % (
        name, count(len(names), l), cells([share(vectors, i, l) for i in range(len(RUNGS))], l, marks))


def function_row(data, lang, name, feats, entry, vector, l):
    text = x86desc.describe(name)
    links = []
    intel = intel_link(data, name, feats)
    if intel:
        links.append('<a href="%s">Intel</a>' % intel)
    if lang["docs"]:
        links.append('<a href="%s">Rust</a>' % (lang["docs"] % name))
    if not lang["docs"] and set(vector) & {"ok", "diff", "unt"} and current_rounding_only(name, entry):
        links.insert(0, "<em>%s</em>" % ("Checked only with the current rounding mode.",
                                           "Sprawdzone tylko dla bieżącego trybu zaokrąglania.")[l])
    if re.match(r"_mm_cmp[ei]str", name):
        links.insert(0, "<em>%s</em>" % ("All modes that Intel defines; a mode number of 128 or more stops the build.",
                                           "Wszystkie tryby, które definiuje Intel; numer trybu od 128 w górę zatrzymuje budowanie.")[l])
    if lang["docs"] and name in rust_unstable(data):
        links.insert(0, "<em>%s</em>" % ("Nightly Rust only.", "Tylko Rust nightly.")[l])
    about = " ".join(([html.escape(text[l])] if text else []) + links)
    marks = "".join('<b class="mark-%s">%s</b>' % (STATES[x][0], re.sub(r"^(\S) (.*)", r"\1 <i>\2</i>", STATES[x][1 + l])) for x in vector)
    return "<p><span><code>%s</code>%s</span>%s</p>" % (html.escape(name), "<small>%s</small>" % about if about else "", marks)


def render(data, lang, functions, l):
    tree = tree_of(functions)
    cpus = [r[1][l] for r in RUNGS]
    order = list(x86desc.CATEGORIES)
    families, everything = [], []
    for g, (title, subs) in enumerate(GROUPS):
        parts = [(sub if isinstance(sub, str) else sub[l], "%d-%d" % (g, i),
                  sorted(tree.pop((g, i), {}).items(), key=lambda x: -len(x[1]))) for i, (sub, _) in enumerate(subs)]
        parts = [p for p in parts if p[2]]
        if not parts:
            continue
        named = [(sub, prefix, [n for _, got in vectors for n in got]) for sub, prefix, vectors in parts]
        everything.append((title[l], str(g), [n for _, _, got in named for n in got]))
        families += ["<details>", summary(title[l], [v for _, _, vs in parts for v in vs], l, g, functions),
                     x86why.parts_note(g, named, functions, cpus, l)]
        for (sub, prefix, vectors), (_, _, names) in zip(parts, named):
            families += ['<details class="sub">', summary(sub, vectors, l, prefix, functions),
                         x86why.functions_note(prefix, names, functions, cpus, l)]
            # one row per function, one column per processor, under the headings of the categories
            rows = sorted((order.index(x86desc.category(n)), n, v) for v, got in vectors for n in got)
            families.append('<div class="list"><p class="cpus"><span></span>%s</p>' % "".join("<span>%s</span>" % c for c in cpus))
            last = None
            for c, n, v in rows:
                if c != last:
                    families.append("<h4>%s</h4>" % x86desc.CATEGORIES[order[c]][l])
                    last = c
                families.append(function_row(data, lang, n, functions[n][0], functions[n][2], v, l))
            families.append("</div></details>")
        families.append("</details>")
    assert not tree, tree.keys()
    head = '<div class="head"><span></span>%s</div>' % "".join("<span>%s</span>" % c for c in cpus)
    return "\n".join(['<div class="x86map">', x86why.parts_note("all", everything, functions, cpus, l), head] + families + ["</div>"])
