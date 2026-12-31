#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The generated tests of the AMX tile intrinsics, which gentest.py and rust_gentest.py leave out: a tile operation needs
a configuration, and a tile is larger than their operands.

  amx_gentest.py c    --clang CLANG --plugin SO --catalog intrinsics-llvm<N>.json --states states-llvm<N>.json
                      --work DIR --rung core2,... --sde sde64 --result FILE [--only REGEX] [--break REGEX]
  amx_gentest.py rust --rustc RUSTC --clang CLANG --plugin SO --catalog rust-llvm<N>.json --states ... (the same)

One wrapper per function: it configures the tiles, loads them, calls the function under test once, stores the result and
reads the configuration back. The rest of a wrapper is made of other tile functions, so a fault in a load shows in every
function. amx_runtime.h gives 840 cases per function: every kind of value under every MXCSR mode, shapes from 1 x 1 to full,
strides of both signs, all tile numbers. The reference is the same source without the pass at two optimization levels under
Intel SDE as its newest chip; the lowered program runs under SDE as the old processor. Results are compared as raw bytes.

A row has the form of gentest.py. "cause" names a difference that is known to be the emulator's (cause_of), and only when
every differing element is of that kind. Run it on an Intel processor: SDE gives other NaNs of tiles on an AMD one.
"""
import argparse
import json
import os
import re
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import common  # noqa: E402
import gentest  # noqa: E402
import states as st  # noqa: E402

CASEN, TILE, OUT, MODES = 840, 1024, 1024 + 64 + 4, 7  # as in amx_runtime.h
TRIPLES = [(0, 1, 2), (3, 4, 5), (6, 7, 0), (1, 2, 3), (4, 5, 6), (7, 0, 1), (2, 3, 4), (5, 6, 7)]
ROWS = [(0, 0), (3, 15), (7, 8), (5, 1)]  # tile and row of the functions that take the row as a constant
PRODUCT = re.compile(r"^_?_tile_(dp|cmm)")


def kind_of(name):
    """(type of the factors, does the first tile hold floats) of amx_runtime.h."""
    if re.search(r"bf8|hf8", name):
        return "T_FP8", 1
    if "bf16ps" in name and PRODUCT.match(name):
        return "T_BF16", 1
    if re.search(r"dpfp16ps|cmm", name):
        return "T_FP16", 1
    if re.search(r"_dpb[su][su]d", name):
        return "T_INT8", 0
    if "cvtrowps" in name:
        return "T_ROW", 1
    return "T_ROW" if "row" in name else "T_BYTES", 0


def variants(name):
    """[(tile numbers of c, a, b; row constant or None)]"""
    if name.startswith("__") or name in ("_tile_loadconfig", "_tile_storeconfig", "_tile_release"):
        return [(TRIPLES[0], None)]
    if re.search(r"row\w*i$", name):
        return [((t, (t + 1) % 8, (t + 2) % 8), row) for t, row in ROWS]
    return [(t, None) for t in TRIPLES]


def steps(name, tiles, row):
    """The body of a wrapper in a small common language: (function, constants, arguments, target)."""
    c, a, b = tiles
    number = lambda f, t, p, s="STRIDE": (f, [t], [p, s], None)
    value = lambda f, v, p: (f, [], ["&" + v, p, "STRIDE"], None)
    if name.startswith("__"):
        load = name if re.search(r"load", name) else "__tile_loadd"
        body = [value(load, "vc", "C")]
        if PRODUCT.match(name):
            body += [value("__tile_loadd", "va", "A"), value("__tile_loadd", "vb", "B"), (name, [], ["&vc", "va", "vb"], None)]
        elif name == "__tile_zero":
            body.append((name, [], ["&vc"], None))
        elif "row" in name:
            return body + [(name, [], ["vc", "ROW"], "OUT")]
        return body + [("__tile_stored", [], ["OUT", "STRIDE", "vc"], None)]
    body = [("_tile_loadconfig", [], ["CFG"], None), number(name if "load" in name and "config" not in name else "_tile_loadd", c, "C")]
    if PRODUCT.match(name):
        body += [number("_tile_loadd", a, "A"), number("_tile_loadd", b, "B"), (name, [c, a, b], [], None)]
    elif name == "_tile_zero":
        body.append((name, [c], [], None))
    elif "row" in name:
        body.append((name, [c] + ([] if row is None else [row]), [] if row is not None else ["ROW"], "OUT"))
    if name == "_tile_release":
        body.append((name, [], [], None))
    elif "row" not in name:
        body.append(number("_tile_stored", c, "OUT"))
    body.append(("_tile_storeconfig", [], ["IMAGE"], None))
    return body + [("_tile_release", [], [], None)]


def c_wrapper(sym, name, tiles, row, feats, spoil):
    lines = []
    for f, consts, args, target in steps(name, tiles, row):
        text = {"CFG": "cfg", "C": "pc", "A": "pa", "B": "pb", "OUT": "po", "STRIDE": "stride", "IMAGE": "out + 1024", "ROW": "row"}
        args = [text.get(x, x) for x in args]
        if PRODUCT.match(f) and consts or f == "_tile_zero":
            args = [str(x) for x in consts]
        elif consts:
            args = [str(x) for x in consts] + args
        call = "%s(%s);" % (f, ", ".join(args))
        lines.append(call if not target else "__auto_type r = %s __builtin_memcpy(out, &r, sizeof r);" % call)
    values = "__tile1024i vc = {m, 4 * n}, va = {m, 4 * k}, vb = {k, 4 * n}; " if name.startswith("__") else ""
    # everything is read before the first tile: clang configures the tiles once, before their first use, and refuses a
    # function whose shapes are computed later ("please define the shape earlier")
    return ('__attribute__((noinline, target("%s"))) void %s(const u8 *cfg, const u8 *tiles, u8 *out, const struct shape *s) { '
            "int m = s->m, k = s->k, n = s->n, row = s->row; long stride = s->stride, last = stride < 0 ? 64 : 0; "
            "const u8 *pc = tiles + last * (m - 1), *pa = tiles + 1024 + last * (m - 1), *pb = tiles + 2048 + last * (k - 1); "
            "u8 *po = out + last * (m - 1); %s%s%s }" % (",".join(feats), sym, values, " ".join(lines), " out[0] ^= 1;" if spoil else ""))


def rust_wrapper(sym, name, tiles, row, feats, spoil):
    lines = []
    for f, consts, args, target in steps(name, tiles, row):
        text = {"CFG": "cfg", "C": "at(tiles, s.m, s)", "A": "at(tiles.add(1024), s.m, s)", "B": "at(tiles.add(2048), s.k, s)",
                "OUT": "at(out, s.m, s).cast_mut()", "STRIDE": "s.stride as usize", "IMAGE": "out.add(1024)", "ROW": "s.row as u32",
                "&vc": "&mut vc", "&va": "&mut va", "&vb": "&mut vb"}
        call = "%s%s(%s)" % (f, "::<%s>" % ", ".join(map(str, consts)) if consts else "", ", ".join(text.get(x, x) for x in args))
        lines.append(call + ";" if not target else "let r = %s; core::ptr::write_unaligned(out.cast(), r);" % call)
    values = "let (mut vc, mut va, mut vb) = (tile(s.m, s.n), tile(s.m, s.k), tile(s.k, s.n)); " if name.startswith("__") else ""
    return ('#[unsafe(no_mangle)] #[target_feature(enable = "%s")] pub unsafe extern "C" fn %s(cfg: *const u8, tiles: *const u8, out: *mut u8, '
            "s: &Shape) { %s%s%s }" % (",".join(feats), sym, values, " ".join(lines), " *out ^= 1;" if spoil else ""))


RUST_HEAD = """#![no_std]
#![allow(warnings)]
#![feature(%s)]
use core::arch::x86_64::*;
#[panic_handler] fn stop(_: &core::panic::PanicInfo) -> ! { loop {} }
#[repr(C)] pub struct Shape { m: i32, k: i32, n: i32, row: i32, stride: i64 }
unsafe fn at(p: *const u8, rows: i32, s: &Shape) -> *const u8 { if s.stride < 0 { p.add(64 * (rows as usize - 1)) } else { p } }
unsafe fn tile(rows: i32, n: i32) -> __tile1024i { let mut t: __tile1024i = core::mem::zeroed(); t.rows = rows as u16; t.colsb = 4 * n as u16; t }
"""
C_HEAD = """#include <immintrin.h>
typedef unsigned char u8;
struct shape { int m, k, n, row; long stride; };
"""


class Build:
    def __init__(self, a):
        self.a = a

    def sources(self, names, cat, spoil):
        rust = self.a.language == "rust"
        out, head = [RUST_HEAD % ", ".join(self.a.gates) if rust else C_HEAD], None
        for i, n in enumerate(names):
            feats = list(cat[n]["rust_features"] if rust else cat[n]["features"])
            feats += ["amx-tile"] if "amx-tile" not in feats else []
            for v, (tiles, row) in enumerate(variants(n)):
                out.append((rust_wrapper if rust else c_wrapper)("t%d_%d" % (i, v), n, tiles, row, feats, spoil and re.search(spoil, n)))
        return "\n".join(out) + "\n"

    def driver(self, names):
        out = ['#include "amx_runtime.h"']
        for i, n in enumerate(names):
            vs = variants(n)
            for v in range(len(vs)):
                out.append("void t%d_%d(const u8 *, const u8 *, u8 *, const struct shape *);" % (i, v))
            out.append("static const amx_fn f%d[] = {%s};" % (i, ", ".join("t%d_%d" % (i, v) for v in range(len(vs)))))
            out.append("static const u8 n%d[][3] = {%s};" % (i, ", ".join("{%d, %d, %d}" % t for t, _ in vs)))
        out.append("static const struct amx_test tests[] = {")
        for i, n in enumerate(names):
            kind, floats = kind_of(n)
            out.append('  {"%s", %s, %d, %d, f%d, n%d, %d},' % (n, kind, floats, len(variants(n)), i, i, any(r is not None for _, r in variants(n))))
        return "\n".join(out) + "\n};\nint main(int argc, char **argv) { return amx_drive(tests, %d, argc, argv); }\n" % len(names)

    def program(self, tag, names, cat, rung, opt):
        """The path of a program; rung None: the reference."""
        a, w = self.a, self.a.work
        base = os.path.join(w, tag)
        env = {k: v for k, v in os.environ.items() if not k.startswith("SWAROG_")}
        env.update(TMPDIR=w, LLVM_DISABLE_SYMBOLIZATION="1", RUSTC_BOOTSTRAP="1")
        if rung:
            env["SWAROG_TARGET_CPU"] = st.RUNGS[rung][0]
        src = base + (".rs" if a.language == "rust" else ".units.c")
        with open(src, "w") as f:
            f.write(self.sources(names, cat, a.spoil if rung else None))
        with open(base + ".driver.c", "w") as f:
            f.write(self.driver(names))
        if a.language == "rust":
            unit = os.path.join(w, "lib%s.a" % tag)
            cmd = [a.rustc, "--edition=2024", "--crate-type=staticlib", "--crate-name=u", "-Cpanic=abort", "-Copt-level=%d" % (3 if opt == 2 else 1),
                   "-Cdebug-assertions=off", "-Coverflow-checks=off", "-Ccodegen-units=1", "--error-format=short", "-o", unit, src]
            cmd += ["-Zllvm-plugins=" + a.plugin] if rung else []
        else:
            unit = base + ".units.o"
            # -mamx-int8: up to clang 19 __tile_loadd asks for amx-tile, but calls a function that asks for amx-int8
            cmd = [a.clang, "-O%d" % opt, "-w", "-mamx-tile", "-mamx-int8", "-c", src, "-o", unit] + (["-fpass-plugin=" + a.plugin] if rung else [])
        for c in (cmd, [a.clang, "-O1", "-w", "-I", common.HERE, base + ".driver.c", unit, "-o", base, "-lm"]):
            r = common.run(c, env=env)
            if r.returncode:
                raise gentest.BuildError("%s: %s" % (tag, r.stderr[-1500:]))
        return base


def run(runner, binary, chip, count):
    """(the raw results, {test number: why it stopped})"""
    path, broken, first = binary + ".out", {}, 0
    with open(path, "wb") as f:
        f.truncate(count * CASEN * OUT)
    while first < count:
        text, rc, err = runner.run([binary, path, str(first)], chip, 64, timeout=1800)
        if text.rstrip().endswith("END"):
            break
        began = [int(x.split()[1]) for x in text.splitlines() if x.startswith("B ")]
        if not began:
            raise gentest.BuildError("%s produced nothing under %s: rc %s %s" % (os.path.basename(binary), chip, rc, err))
        broken[began[-1]] = "crash or timeout (rc %s) %s" % (rc, err.strip().split("\n")[-1][:120])
        first = began[-1] + 1
    with open(path, "rb") as f:
        data = f.read()
    os.unlink(path)
    return data, broken


def operands(binary, wanted):
    """{(test, case): (m, k, n, row, stride, the three tiles)}; no tile function is called."""
    out = {}
    for k in range(0, len(wanted), 200):
        r = common.run([binary, "-i", *(str(x) for w in wanted[k:k + 200] for x in w)])
        for line in r.stdout.splitlines():
            w = line.split()
            out[(int(w[1]), int(w[2]))] = (*map(int, w[3:8]), bytes.fromhex(w[8]))
    return out


def fp8_products(name, tiles, m, k, n, i):
    """The products (as floats, infinite or not) that TDP*F8PS sums for element i of the result."""
    def number(x, fmt):
        e, f, bias, wide = (x >> 2 & 31, x & 3, 15, 2) if fmt == "bf8" else (x >> 3 & 15, x & 7, 7, 3)
        s = -1.0 if x & 0x80 else 1.0
        if fmt == "bf8" and e == 31:
            return s * float("inf") if f == 0 else float("nan")
        if fmt == "hf8" and x & 0x7f == 0x7f:
            return float("nan")
        return s * (f * 2.0 ** (1 - bias - wide) if e == 0 else (1 + f / (1 << wide)) * 2.0 ** (e - bias))
    fa, fb = {"dpbf8": ("bf8", "bf8"), "dpbhf8": ("bf8", "hf8"), "dphbf8": ("hf8", "bf8"), "dphf8": ("hf8", "hf8")}[re.search(r"dp\w*f8", name).group(0)]
    row, col = divmod(i, 16)
    return [number(tiles[1024 + 64 * row + 4 * j + b], fa) * number(tiles[2048 + 64 * j + 4 * col + b], fb) for j in range(k) for b in range(4)]


def cause_of(name, low, ref, op, i):
    """The known fault of the emulator that explains one differing 32-bit element (docs/stage6-amx.md), or None."""
    kind = kind_of(name)[0]
    m, k, n, _, _, tiles = op
    dest = struct.unpack_from("<I", tiles, 4 * i)[0]
    if kind == "T_FP16" and dest >> 31 and not dest & 0x7f800000 and dest & 0x7fffff:
        # the manual reads a denormal destination as zero; SDE keeps it, so a sum of +0 becomes -0
        return "emulden" if (low, ref) == (0, 0x80000000) else None
    if kind == "T_FP8" and low & 0x7f800000 == 0x7f800000 and low & 0x7fffff and ref & 0x7fffffff == 0x7f800000:
        p = fp8_products(name, tiles, m, k, n, i)
        return "emulinf" if float("inf") in p and float("-inf") in p else None
    return None


def nan(x):
    return x & 0x7fffffff > 0x7f800000


def compare(name, t, low, refs, binary):
    vs, size = len(variants(name)), CASEN * OUT
    at = lambda d, c: d[t * size + c * OUT:t * size + (c + 1) * OUT]
    if at(low, 0) and low[t * size:(t + 1) * size] == refs[0][t * size:(t + 1) * size] == refs[1][t * size:(t + 1) * size]:
        return {"r": "ok"}
    bad, unstable = [], 0
    for c in range(CASEN):
        x, y, z = at(low, c), at(refs[0], c), at(refs[1], c)
        unstable += y != z
        if x != y and x != z:
            diffs = [(i, *(struct.unpack_from("<I", d, 4 * i)[0] for d in (x, y, z))) for i in range(OUT // 4)]
            diffs = [d for d in diffs if d[1] != d[2] and d[1] != d[3]]
            if diffs:
                bad.append((c, diffs))
    if not bad:
        return {"r": "oracle-unstable", "unstable_cases": unstable} if unstable else {"r": "ok"}
    ops, causes, real, case = operands(binary, [(t, c) for c, _ in bad]), set(), set(), None
    floats = kind_of(name)[1] and "movrow" not in name
    for c, diffs in bad:
        for i, x, y, _ in diffs:
            if i < 256 and floats and nan(x) and nan(y):
                cause = "nan"
            else:
                cause = cause_of(name, x, y, ops[t, c], i) if i < 256 else None
                real.add((c % vs, c % MODES))
            causes.add(cause)
            if case is None or cause is None and case["cause"] is not None:
                m, k, n, row, stride, _ = ops[t, c]
                case = {"variant": c % vs, "mxcsr_mode": c % MODES, "case": c, "element": i, "lowered": "%08x" % x, "native": "%08x" % y,
                        "shape": [m, k, n, row, stride], "cause": cause}
    modes = sorted({c % MODES for c, _ in bad})
    row = {"r": "mismatch" if 0 in modes else "mismatch-mxcsr", "variants": sorted({c % vs for c, _ in bad}), "of": vs, "modes": modes,
           "failing_cases": len(bad), "real": [list(x) for x in sorted(real)], "case": case}
    case["nan_only"] = not real
    if real and None not in causes and len(causes - {"nan"}) == 1:
        row["cause"] = (causes - {"nan"}).pop()
    if unstable:
        row["unstable_cases"] = unstable
    return row


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("language", choices=["c", "rust"])
    for x in ("--clang", "--plugin", "--catalog", "--states", "--work", "--rung", "--sde", "--result"):
        ap.add_argument(x, required=True)
    ap.add_argument("--rustc")
    ap.add_argument("--only", default="")
    ap.add_argument("--break", dest="spoil")
    a = ap.parse_args()
    a.plugin, a.work = os.path.abspath(a.plugin), os.path.abspath(a.work)
    common.limit()
    os.makedirs(a.work, exist_ok=True)
    catalog, states = common.load(a.catalog), common.load(a.states)
    cat, a.gates, result = catalog["intrinsics"], catalog.get("gates", []), {}
    if a.language == "rust":
        release = dict(x.split(": ", 1) for x in common.run([a.rustc, "-vV"]).stdout.splitlines() if ": " in x)
        if release["release"] != catalog["rustc"]:
            sys.exit("rustc %s, but the catalogue is of %s" % (release["release"], catalog["rustc"]))
        result.update(rustc=release["release"], commit=release["commit-hash"])
    names = sorted(n for n, e in cat.items() if any(f.startswith("amx") for f in e["features"]) and not n.endswith("_internal") and re.search(a.only, n))
    build, runner, failed = Build(a), gentest.Runner(a.sde), False
    # The second reference of Rust is built at opt-level 1, not 0: there LLVM (18, 19, 23) puts tiles of different shapes into one
    # register under one configuration, so the native __tile_dp* are wrong (seen 2026-12-31; a scalar sum agrees with the others).
    refs = [run(runner, build.program("ref%d" % o, names, cat, None, o), gentest.NEWEST, len(names)) for o in (2, 0)]
    for rung in a.rung.split(","):
        idx = [r["name"] for r in states["rungs"]].index(rung)
        binary = build.program("low-" + rung, names, cat, rung, 2)
        low, broken = run(runner, binary, gentest.RUNG_CHIP[rung], len(names))
        rows = result[rung] = {}
        for t, n in enumerate(names):
            why = refs[0][1].get(t) or refs[1][1].get(t)
            rows[n] = {"r": "no-oracle", "why": "reference: " + why} if why else {"r": "crash", "why": broken[t]} if t in broken else \
                compare(n, t, low, (refs[0][0], refs[1][0]), binary)
            rows[n]["origin"] = states["codes"][states["intrinsics"][n]["s"][idx]]
            if rows[n]["r"] != "ok":
                failed |= rows[n]["r"] != "oracle-unstable" and "cause" not in rows[n] and not rows[n].get("case", {}).get("nan_only")
                print("  %s %s %s" % (rung, n, json.dumps(rows[n])))
        count = [x["r"] for x in rows.values()]
        print("%s: %s" % (rung, " ".join("%s=%d" % (k, count.count(k)) for k in sorted(set(count)))))
    with open(a.result, "w") as f:
        json.dump(result, f, indent=1, sort_keys=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
