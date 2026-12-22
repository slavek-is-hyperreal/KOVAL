# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The expandable instruction map of the compatibility page (imported by compat.py).

Group -> feature -> every C function of the clang headers, for five processors. Data: swarog/matrix/x86/
(states: what happens when the function is compiled, LLVM 19; tested: results compared with real
hardware or Intel SDE, LLVM 18). Plain <details>: the site has no scripts.
"""
import collections
import html
import json
import os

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
        ("CD", ["avx512cd"]), ("DQ", ["avx512dq"]), ("BW", ["avx512bw"]), ("F, VL", ["avx512f", "avx512vl"])]),
    (("Newer AVX", "Nowsze AVX"), [("AVX-VNNI", ["avxvnni", "avxvnniint8", "avxvnniint16"]), ("AVX-IFMA", ["avxifma"]), ("AVX-NE-CONVERT", ["avxneconvert"])]),
    (("AMX",) * 2, [("AMX", ["amx-tile", "amx-int8", "amx-bf16", "amx-fp16", "amx-complex"])]),
    (("Cryptography", "Kryptografia"), [
        ("AES, VAES", ["aes", "vaes"]), ("PCLMULQDQ, VPCLMULQDQ", ["pclmul", "vpclmulqdq"]), ("SHA-1, SHA-256", ["sha"]), ("SHA-512", ["sha512"]),
        ("GFNI", ["gfni"]), ("SM3, SM4", ["sm3", "sm4"]), ("Key Locker", ["kl", "widekl"])]),
    (("Bits and integers", "Bity i liczby całkowite"), [
        ("BMI1, BMI2", ["bmi", "bmi2"]), ("LZCNT, POPCNT", ["lzcnt", "popcnt"]), ("MOVBE", ["movbe"]), ("ADX", ["adx"]), ("CMPccXADD, RAO-INT", ["cmpccxadd", "raoint"])]),
    (("Random numbers and time", "Losowość i czas"), [("RDRAND, RDSEED", ["rdrnd", "rdseed"]), ("RDPID, RDPRU", ["rdpid", "rdpru"])]),
    (("AMD only", "Tylko AMD"), [("XOP", ["xop"]), ("FMA4", ["fma4"]), ("TBM", ["tbm"]), ("SSE4a", ["sse4a"]), ("LWP, CLZERO, MWAITX", ["lwp", "clzero", "mwaitx"])]),
    (("System", "Systemowe"), [("cache, transactions, protection, virtualisation", None)]),
]
WIDTHS = {"evex512", "avx512vl", "avx512f", "avx", "avx2", "ssse3"}  # only decide when nothing else does


def feature_of(feats):
    """(group, feature) indices for a function that needs `feats`."""
    order = [(g, i, f) for g, (_, subs) in enumerate(GROUPS) for i, (_, fs) in enumerate(subs) for f in fs or []]
    if not feats:
        return 0, 0
    crypto = [f for f in feats if any(f == o and GROUPS[g][0][0] == "Cryptography" for g, _, o in order)]
    for wanted in (crypto, [f for f in feats if f not in WIDTHS], [f for f in feats if f.startswith("avx512")], feats):
        hits = [(g, i) for g, i, f in order if f in wanted]
        if hits:
            return hits[0]
    return len(GROUPS) - 1, 0


# state of one function on one processor -> (class, English, Polish)
STATES = {
    "own": ("own", "built in", "ma sam"),
    "ok": ("ok", "works", "działa"),
    "diff": ("part", "works, differs in rare cases", "działa, w rzadkich przypadkach inny wynik"),
    "unt": ("part", "builds, result not compared", "buduje się, wyniku nie porównano"),
    "opt": ("part", "on request", "na życzenie"),
    "no": ("no", "not yet", "jeszcze nie"),
    "never": ("no", "refused", "odmowa"),
    "na": ("own", "does not exist here", "tu nie istnieje"),
}
WORKS = ("own", "ok", "diff", "unt")


def load(data):
    read = lambda n: json.load(open(os.path.join(data, n), encoding="utf-8"))
    states, tested = read("states-llvm19.json"), read("tested-llvm18.json")["rungs"]
    at = [[r["name"] for r in states["rungs"]].index(r) for r, _ in RUNGS]
    tree = collections.defaultdict(lambda: collections.defaultdict(list))  # (g, i) -> vector -> names
    for name, x in read("intrinsics-llvm19.json")["intrinsics"].items():
        results = {t[name]["r"] for t in tested.values() if name in t}
        built = "diff" if results & {"mismatch", "mismatch-mxcsr"} else "ok" if "ok" in results else "unt"
        s = states["intrinsics"][name]["s"]
        kind = {"N": "own", "L": built, "H": built, "G": built, "O": "opt", ".": "na", "R": "never"}
        tree[feature_of(x["features"])][tuple(kind.get(s[i], "no") for i in at)].append(name)
    return tree


def share(vectors, i, l):
    """The cell of a group or feature: how many of its functions a program can use there."""
    n = collections.Counter()
    for v, names in vectors:
        n[v[i]] += len(names)
    total = sum(n.values()) - n["na"]
    if not total:
        return "own", "–"
    if n["own"] == total:
        return STATES["own"][0], STATES["own"][1 + l]
    if n["opt"] == total:
        return STATES["opt"][0], STATES["opt"][1 + l]
    works = sum(n[s] for s in WORKS)
    return ("no", STATES["never" if n["never"] == total else "no"][1 + l]) if not works else ("ok" if works == total else "part", "%d%%" % (100 * works // total))


def cells(values, l):
    return "".join('<span class="cell"><i>%s</i> <b class="mark mark-%s">%s</b></span>' % (RUNGS[i][1][l], c, w) for i, (c, w) in enumerate(values))


def count(n, l):
    if l == 0:
        return "%d function%s" % (n, "" if n == 1 else "s")
    word = "funkcja" if n == 1 else "funkcje" if n % 10 in (2, 3, 4) and n % 100 not in (12, 13, 14) else "funkcji"
    return "%d %s" % (n, word)


def row(name, vectors, l):
    n = sum(len(x) for _, x in vectors)
    return '<summary><span class="name">%s <small>%s</small></span>%s</summary>' % (name, count(n, l), cells([share(vectors, i, l) for i in range(len(RUNGS))], l))


def render(data, l):
    tree = load(data)
    out = ['<div class="x86map">', '<div class="head"><span></span>%s</div>' % "".join("<span>%s</span>" % r[1][l] for r in RUNGS)]
    for g, (title, subs) in enumerate(GROUPS):
        parts = [(sub, sorted(tree.pop((g, i), {}).items(), key=lambda x: -len(x[1]))) for i, (sub, _) in enumerate(subs)]
        parts = [p for p in parts if p[1]]
        out += ["<details>", row(title[l], [v for _, vs in parts for v in vs], l)]
        for sub, vectors in parts:
            if len(parts) > 1:
                out += ['<details class="sub">', row(sub, vectors, l)]
            for v, names in vectors:
                same = len(set(v)) == 1
                out.append('<div class="same"><p>%s</p>' % (
                    '<b class="mark mark-%s">%s</b>' % (STATES[v[0]][0], (("on all five: ", "na wszystkich pięciu: ")[l]) + STATES[v[0]][1 + l]) if same else
                    " · ".join('%s: <b class="mark mark-%s">%s</b>' % (RUNGS[i][1][l], STATES[s][0], STATES[s][1 + l]) for i, s in enumerate(v))))
                out.append('<p class="names">%s</p></div>' % " ".join("<code>%s</code>" % html.escape(n) for n in sorted(names)))
            if len(parts) > 1:
                out.append("</details>")
        out.append("</details>")
    assert not tree, tree.keys()
    return "\n".join(out + ["</div>"])


if __name__ == "__main__":
    import sys
    for key, vs in sorted(load(sys.argv[1]).items()):
        print(GROUPS[key[0]][0][0], "/", GROUPS[key[0]][1][key[1]][0], sum(map(len, vs.values())), [share(list(vs.items()), i, 0)[1] for i in range(5)])
