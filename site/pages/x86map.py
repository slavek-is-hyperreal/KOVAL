# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The expandable instruction maps of the compatibility pages (imported by compat.py).

One map per language (LANGUAGES below: a language is added there and nowhere else). Group ->
feature -> every function, for five processors. Data in swarog/matrix/x86/ (X86_MATRIX names another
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

REPO_DATA = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "swarog", "matrix", "x86"))

RUNGS = [("pentium-m-m32", ("Pentium M",) * 2), ("x86-64", ("any x86-64", "każdy x86-64")), ("core2", ("Core 2",) * 2),
         ("ivybridge", ("Ivy Bridge",) * 2), ("haswell", ("Haswell",) * 2)]

# group -> features, most specific first within a group; the first match in this order decides
GROUPS = [
    (("Baseline: MMX, SSE, SSE2", "Podstawa: MMX, SSE, SSE2"), [("MMX, SSE, SSE2", [""])]),
    (("SSE3 to SSE4.2", "SSE3 do SSE4.2"), [("SSE3", ["sse3"]), ("SSSE3", ["ssse3"]), ("SSE4.1", ["sse4.1"]), ("SSE4.2, CRC32", ["sse4.2", "crc32"])]),
    (("AVX and AVX2", "AVX i AVX2"), [("AVX2", ["avx2"]), ("AVX", ["avx"]), ("FMA", ["fma"]), ("F16C", ["f16c"])]),
    (("AVX-512",) * 2, [
        ("FP16", ["avx512fp16"]), ("BF16", ["avx512bf16"]), ("VBMI", ["avx512vbmi"]), ("VBMI2", ["avx512vbmi2"]), ("VNNI", ["avx512vnni"]),
        ("IFMA", ["avx512ifma"]), ("BITALG", ["avx512bitalg"]), ("VPOPCNTDQ", ["avx512vpopcntdq"]), ("VP2INTERSECT", ["avx512vp2intersect"]),
        ("BMM", ["avx512bmm"]), ("CD", ["avx512cd"]), ("DQ", ["avx512dq"]), ("BW", ["avx512bw"]), ("F, VL", ["avx512f", "avx512vl"])]),
    (("Newer AVX", "Nowsze AVX"), [("AVX10.2", ["avx10.2"]), ("AVX-VNNI", ["avxvnni", "avxvnniint8", "avxvnniint16"]), ("AVX-IFMA", ["avxifma"]), ("AVX-NE-CONVERT", ["avxneconvert"])]),
    (("AMX",) * 2, [("AMX", ["amx-tile", "amx-int8", "amx-bf16", "amx-fp16", "amx-complex", "amx-fp8", "amx-avx512", "amx-movrs"])]),
    (("Cryptography", "Kryptografia"), [
        ("AES, VAES", ["aes", "vaes"]), ("PCLMULQDQ, VPCLMULQDQ", ["pclmul", "vpclmulqdq"]), ("SHA-1, SHA-256", ["sha"]), ("SHA-512", ["sha512"]),
        ("GFNI", ["gfni"]), ("SM3, SM4", ["sm3", "sm4"]), ("Key Locker", ["kl", "widekl"])]),
    (("Bits and integers", "Bity i liczby całkowite"), [
        ("BMI1, BMI2", ["bmi", "bmi2"]), ("LZCNT, POPCNT", ["lzcnt", "popcnt"]), ("MOVBE", ["movbe"]), ("ADX", ["adx"]), ("CMPccXADD, RAO-INT", ["cmpccxadd", "raoint"])]),
    (("Random numbers and time", "Losowość i czas"), [("RDRAND, RDSEED", ["rdrnd", "rdseed"]), ("RDPID, RDPRU", ["rdpid", "rdpru"])]),
    (("AMD only", "Tylko AMD"), [("XOP", ["xop"]), ("FMA4", ["fma4"]), ("TBM", ["tbm"]), ("SSE4a", ["sse4a"]), ("LWP, CLZERO, MWAITX", ["lwp", "clzero", "mwaitx"])]),
    (("System", "Systemowe"), [(("cache, transactions, protection, virtualisation", "pamięć podręczna, transakcje, ochrona, wirtualizacja"), None)]),
]
WIDTHS = {"evex512", "avx512vl", "avx512f", "avx", "avx2", "ssse3"}  # only decide when nothing else does
BASELINE = {"mmx", "sse", "sse2"}
AMD_ONLY = {f for _, fs in next(subs for title, subs in GROUPS if title[0] == "AMD only") for f in fs} | {"rdpru"}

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


def feature_of(feats):
    """(group, feature) indices for a function that needs `feats`."""
    feats = [f for f in feats if f not in BASELINE]
    order = [(g, i, f) for g, (_, subs) in enumerate(GROUPS) for i, (_, fs) in enumerate(subs) for f in fs or []]
    if not feats:
        return 0, 0
    crypto = [f for f in feats if any(f == o and GROUPS[g][0][0] == "Cryptography" for g, _, o in order)]
    for wanted in (crypto, [f for f in feats if f not in WIDTHS], [f for f in feats if f.startswith("avx512")], feats):
        hits = [(g, i) for g, i, f in order if f in wanted]
        if hits:
            return hits[0]
    return len(GROUPS) - 1, 0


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
    s = states["intrinsics"][name]["s"]
    kind = {"N": "own", "L": built, "H": built, "G": built, "O": "opt", ".": "na", "R": "never", "?": "unk"}
    return [kind.get(s[rungs.index(r)], "no") if r in rungs else "unk" for r, _ in RUNGS]


def public(names):
    return (n for n in names if not n.endswith("_internal"))


def load_c(data):
    """{name: (features, cells)}"""
    states, tested = need(data, "states-llvm19.json"), tested_results(data)
    cat = need(data, "intrinsics-llvm19.json")["intrinsics"]
    return {n: (cat[n]["features"], kinds_of(states, n, verdict(tested.get(n, set())))) for n in public(cat)}


def load_cpp(data):
    """The C states, but only for what the C++ comparison (cpp_check.py) found to be the same."""
    out, cmp = load_c(data), read(data, "cpp-llvm19.json")
    for name, (feats, cells) in out.items():
        if cmp is None:
            out[name] = (feats, ["unk"] * len(RUNGS))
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
        out[n] = (feats, kinds_of(states, n, verdict(tested.get(n, set()) if same else set())))
    return out


@functools.lru_cache(maxsize=None)
def rust_guide_names(data):
    """Names that stdarch links to in Intel's guide: evidence that the guide has them."""
    cat = read(data, "rust-llvm23.json")
    return frozenset(n for n, e in cat["intrinsics"].items() if e.get("intel")) if cat else frozenset()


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
    return ("The functions of <code>core::arch</code> for x86 and x86-64 under Rust %s (LLVM %d), %d of them only in nightly Rust. They were compiled with optimisation, one call each, not inside a real program. The tests of results come from C programs, so <b>works</b> is shown only when the Rust function becomes the same processor-specific calls as the tested C function; otherwise, also when neither has such calls, it says <b>builds</b>.",
            "Funkcje <code>core::arch</code> dla x86 i x86-64 w Ruście %s (LLVM %d), w tym %d tylko w wersji nightly. Skompilowano je z optymalizacją, po jednym wywołaniu, a nie w prawdziwym programie. Testy wyników pochodzą z programów w C, więc <b>działa</b> pokazujemy tylko wtedy, gdy funkcja w Ruście zamienia się w te same wywołania zależne od procesora co sprawdzona funkcja w C; w przeciwnym razie, także gdy żadna takich nie ma, piszemy <b>buduje się</b>."
            )[l] % (cat_release(data), read(data, "rust-llvm23.json")["llvm"], unstable)


def cat_release(data):
    return read(data, "rust-llvm23.json")["rustc"]


LANGUAGES = [
    {"slug": "rust", "title": "Rust", "load": load_rust, "note": note_rust, "docs": RUSTDOC},
    {"slug": "c", "title": "C", "load": load_c, "note": note_c, "docs": None},
    {"slug": "cpp", "title": "C++", "load": load_cpp, "note": note_cpp, "docs": None},
]


# ---- HTML ------------------------------------------------------------------------------------
def tree_of(functions):
    tree = collections.defaultdict(lambda: collections.defaultdict(list))  # (g, i) -> cells -> names
    for name, (feats, cells_) in functions.items():
        tree[feature_of(feats)][tuple(cells_)].append(name)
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
    """For the summary: the share of each processor over all functions of a language."""
    vectors = [(tuple(c), [n]) for n, (_, c) in functions.items()]
    return [share(vectors, i, l) for i in range(len(RUNGS))]


def cells(values, l):
    return "".join('<span class="cell"><i>%s</i> <b class="mark mark-%s">%s</b></span>' % (RUNGS[i][1][l], c, w) for i, (c, w) in enumerate(values))


def count(n, l):
    if l == 0:
        return "%d function%s" % (n, "" if n == 1 else "s")
    word = "funkcja" if n == 1 else "funkcje" if n % 10 in (2, 3, 4) and n % 100 not in (12, 13, 14) else "funkcji"
    return "%d %s" % (n, word)


def summary(name, vectors, l):
    n = sum(len(x) for _, x in vectors)
    return '<summary><span class="name">%s <small>%s</small></span>%s</summary>' % (name, count(n, l), cells([share(vectors, i, l) for i in range(len(RUNGS))], l))


def function_row(data, lang, name, feats, vector, l):
    text = x86desc.describe(name)
    links = []
    intel = intel_link(data, name, feats)
    if intel:
        links.append('<a href="%s">Intel</a>' % intel)
    if lang["docs"]:
        links.append('<a href="%s">Rust</a>' % (lang["docs"] % name))
    about = " ".join(([html.escape(text[l])] if text else []) + links)
    marks = "".join('<b class="mark-%s">%s</b>' % (STATES[x][0], re.sub(r"^(\S) (.*)", r"\1 <i>\2</i>", STATES[x][1 + l])) for x in vector)
    return "<p><span><code>%s</code>%s</span>%s</p>" % (html.escape(name), "<small>%s</small>" % about if about else "", marks)


def render(data, lang, functions, l):
    tree = tree_of(functions)
    out = ['<div class="x86map">', '<div class="head"><span></span>%s</div>' % "".join("<span>%s</span>" % r[1][l] for r in RUNGS)]
    for g, (title, subs) in enumerate(GROUPS):
        parts = [(sub if isinstance(sub, str) else sub[l], sorted(tree.pop((g, i), {}).items(), key=lambda x: -len(x[1]))) for i, (sub, _) in enumerate(subs)]
        parts = [p for p in parts if p[1]]
        if not parts:
            continue
        out += ["<details>", summary(title[l], [v for _, vs in parts for v in vs], l)]
        for sub, vectors in parts:
            if len(parts) > 1:
                out += ['<details class="sub">', summary(sub, vectors, l)]
            # one row per function, one column per processor
            rows = sorted((n, v) for v, names in vectors for n in names)
            out.append('<div class="list"><p class="cpus"><span></span>%s</p>' % "".join("<span>%s</span>" % r[1][l] for r in RUNGS))
            out += [function_row(data, lang, n, functions[n][0], v, l) for n, v in rows]
            out.append("</div>")
            if len(parts) > 1:
                out.append("</details>")
        out.append("</details>")
    assert not tree, tree.keys()
    return "\n".join(out + ["</div>"])
