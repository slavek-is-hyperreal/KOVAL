#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""State of every core::arch x86 function of Rust on some rungs, by running the pass and llc.

  rust_states.py front --rustc RUSTC --llvm-bin DIR --stdarch library/stdarch --work DIR -o rust-llvm<N>.json
  rust_states.py rungs --llvm N --llvm-bin DIR --plugin SO --catalog rust-llvm<N>.json
                       --c-catalog intrinsics-llvm<N>.json --work DIR --rungs a,b -o FILE
  rust_states.py merge -o FILE PART...

`front` reads the names, target features and const generics of the public functions from the source of
stdarch (doc comments are dropped unread), writes one call per function and immediate, and lets rustc
make optimised LLVM bitcode for x86_64 and i686 (RUSTC_BOOTSTRAP for unstable ones). `rungs` then
does what states.py does for C. A function that rustc cannot compile for i686 is n/a there; a function
made of inline assembly on a CPU without its feature is '?' (not checked): the pass does not see it.
X86TOOLS names the directory of states.py when this file is not next to it. FRONT bitcode in --work
is shared by the rung runs.
"""
import argparse
import glob
import itertools
import json
import os
import re
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.environ.get("X86TOOLS") or os.path.dirname(os.path.abspath(__file__)))
import common  # noqa: E402
import states  # noqa: E402

CHUNK = 1000
TARGETS = {64: ("x86_64-unknown-linux-gnu", "x86_64"), 32: ("i686-unknown-linux-gnu", "x86")}
# Rust's feature names that LLVM spells differently
LLVM_FEATURE = {"bmi1": "bmi", "pclmulqdq": "pclmul", "rdrand": "rdrnd", "cmpxchg16b": "cx16"}
FN = re.compile(r"^((?:[ \t]*#\[(?:[^\[\]]|\[(?:[^\[\]]|\[[^\[\]]*\])*\])*\][ \t]*\n)*)"
                r"[ \t]*pub (?:(?:const|unsafe) )*(?:extern \"\w+\" )?fn (\w+)\s*(<[^>]*>)?\s*\(", re.M)
ASSERTS = {"rounding": [4, 8, 9, 10, 11], "sae": [4, 8], "imm8_scale": [1, 2, 4, 8], "round_mode": [0, 1, 2, 3, 4],
           "extended_rounding": [0, 1, 2, 3, 4, 8, 9, 10, 11, 12], "mantissas_sae": [4, 8, 12]}


def balanced(text, start, open_="(", close=")"):
    depth = 0
    for k in range(start, len(text)):
        if text[k] == open_:
            depth += 1
        elif text[k] == close:
            depth -= 1
            if not depth:
                return k
    raise ValueError("unbalanced")


def split_top(s):
    out, depth, cur = [], 0, ""
    for c in s:
        depth += c in "([<{"
        depth -= c in ")]>}"
        if c == "," and not depth:
            out.append(cur)
            cur = ""
        else:
            cur += c
    return [x.strip() for x in out + [cur] if x.strip()]


def candidates(body, name, type_):
    # conditions that only stdarch's own assertions state
    if "must be an even number in the range `0..=62`" in body:
        return list(range(0, 64, 2))
    if name in ("LEN", "IDX"):
        return [8]
    m = re.search(r"static_assert_uimm_bits!\(\s*%s\s*,\s*(\d+)" % name, body)
    if m:
        return list(range(1 << int(m.group(1))))
    for kind, values in ASSERTS.items():
        if re.search(r"static_assert_%s!\(\s*%s\s*\)" % (kind, name), body):
            return values
    # no assertion in the body: it forwards the constant, whose name says what it takes
    if name == "SAE":
        return ASSERTS["sae"]
    if name == "ROUNDING":
        return ASSERTS["rounding"]
    if name == "SCALE":
        return ASSERTS["imm8_scale"]
    if "CMPINT" in type_:
        return list(range(8))
    if "MANTISSA_NORM" in type_:
        return list(range(4))
    if "MANTISSA_SIGN" in type_:
        return list(range(3))
    # nothing limits it (shift counts, _mm512_alignr_epi8, the masked fpclass): every value of the immediate byte
    return list(range(32 if name == "IMM5" else 256))


def parse(stdarch):
    """{name: entry} of the public functions of core_arch's x86 and x86_64 modules, and the crate
    features their unstable items name."""
    # features that no item's #[unstable] names: of target features and of single methods
    out, gates, guide = {}, {"avx10_target_feature", "rtm_target_feature", "clflushopt_target_feature",
                             "stdarch_x86_avx512_vl_u32_to_f32_conversions"}, set()
    src = os.path.join(stdarch, "crates", "core_arch", "src")
    for mod in ("x86", "x86_64"):
        for path in sorted(glob.glob(os.path.join(src, mod, "*.rs"))):
            if os.path.basename(path) in ("test.rs", "macros.rs", "mod.rs"):
                continue
            with open(path, encoding="utf-8") as f:
                text = f.read()
            text = text.split("\n#[cfg(test)]\nmod tests")[0]
            # of the doc comments only the names that they link to are kept: evidence that Intel's
            # guide has a function of that name
            guide |= set(re.findall(r"intrinsics-guide/index\.html#[^)\s]*?text=(\w+)", text))
            # comments, doc comments first of all, are not read
            text = "\n".join(line for line in text.split("\n") if not line.lstrip().startswith("//"))
            text = re.sub(r"(?m)(\)\]|^[ \t]*#\[.*\])[ \t]*//.*$", r"\1", text)
            gates |= set(re.findall(r'#\[unstable\(feature = "(\w+)"', text))
            for m in FN.finditer(text):
                attrs, name, generics = m.groups()
                if name in ("from_bits", "to_bits") or name in out:
                    continue
                end = balanced(text, m.end() - 1)
                params = [p.split(":", 1)[1].strip() for p in split_top(text[m.end():end]) if ":" in p]
                open_ = text.index("{", end)
                body = text[open_:balanced(text, open_, "{", "}")]
                ret = re.search(r"->\s*(.+?)\s*(?:where\b.*)?$", text[end + 1:open_].strip(), re.S)
                ret = " ".join(ret.group(1).split()) if ret else None
                params = [" ".join(p.split()) for p in params]
                consts = []
                for g in split_top((generics or "<>")[1:-1]):
                    c = re.match(r"const (\w+)\s*:\s*(\w+)", g)
                    consts.append([c.group(1), candidates(body, c.group(1), c.group(2))])
                feats = []
                for f in re.findall(r'target_feature\(enable = "([^"]+)"', attrs):
                    feats += [x.strip() for x in f.split(",")]
                u = re.search(r'#\[unstable\(feature = "(\w+)"', attrs)
                out[name] = {"module": mod, "rust_features": feats,
                             "features": [LLVM_FEATURE.get(f, f) for f in feats],
                             "params": ["ptr" if p.startswith("*") else "val" for p in params], "types": params,
                             "ret": ret,
                             "consts": consts, "asm": bool(re.search(r"\basm!\s*\(", body)),
                             "unstable": u.group(1) if u else None}
    for n, e in out.items():
        e["intel"] = n in guide
    return out, gates


def picks(entry):
    """A spread of the immediate combinations, as states.representative."""
    lists = [v for _, v in entry["consts"]]
    total = 1
    for v in lists:
        total *= len(v)
    idx = sorted({0, total - 1, total // 2} | {min(total - 1, k) for k in (7, 8, 17, 31)})
    out = []
    for k in idx:
        combo = []
        for v in reversed(lists):
            k, r = divmod(k, len(v))
            combo.append(v[r])
        out.append(combo[::-1])
    return out


def wrapper(sym, name, entry, imms, mod):
    feats = '#[target_feature(enable = "%s")] ' % ",".join(entry["rust_features"]) if entry["rust_features"] else ""
    args, k = [], 0
    for i, kind in enumerate(entry["params"]):
        if kind == "ptr":
            args.append("mem.add(%d).cast()" % (256 * min(k, 2)))
            k += 1
        else:
            args.append("core::ptr::read_unaligned(inp.add(%d).cast())" % (64 * i))
    fish = "::<%s>" % ",".join("{%d}" % v for v in imms) if imms else ""
    return ('#[unsafe(no_mangle)] %spub unsafe extern "C" fn %s(inp: *const u8, out: *mut u8, mem: *mut u8) '
            "{ let r = core::arch::%s::%s%s(%s); core::ptr::write_unaligned(out.cast(), r); }"
            % (feats, sym, mod, name, fish, ", ".join(args)))


def inline_all(llvm_bin, bc):
    """rustc leaves a few of core::arch out of line; the pass is asked about the wrapper, so they go in."""
    ll = bc + ".ll"
    r = common.run([os.path.join(llvm_bin, "opt"), "-S", bc, "-o", ll])
    if r.returncode:
        sys.exit(r.stderr[:500])
    with open(ll) as f:
        text, n = re.subn(r"^(define (?![^\n]*@t\d+_\d+\()[^\n]*?)((?: #\d+)?(?: ![^\n{]*)? \{)$", r"\1 alwaysinline\2",
                          f.read(), flags=re.M)
    if n:
        text = text.replace(" noinline ", " ")
        with open(ll, "w") as f:
            f.write(text)
        r = common.run([os.path.join(llvm_bin, "opt"), "-passes=always-inline,globaldce,instcombine,sroa", ll, "-o", bc])
        if r.returncode:
            sys.exit("inlining: %s" % r.stderr[:1000])
    os.unlink(ll)


def compile_bits(rustc, llvm_bin, work, cat, gates, bits):
    """[(bitcode, symbols)], and {name: first error} of those rustc cannot compile."""
    target, mod = TARGETS[bits]
    names, files, missing = sorted(cat), [], {}
    head = "#![no_std]\n#![allow(warnings)]\n#![feature(%s)]\n" % ", ".join(sorted(gates))
    for start in range(0, len(names), CHUNK):
        todo = [("t%d_%d" % (start + i, j), n, imms) for i, n in enumerate(names[start:start + CHUNK])
                for j, imms in enumerate(picks(cat[n]))]
        src = os.path.join(work, "u%d_%d.rs" % (bits, start // CHUNK))
        bc = src[:-3] + ".bc"

        def build(units, out=bc):
            with open(src, "w") as f:
                f.write(head + "".join(wrapper(s, n, cat[n], i, mod) + "\n" for s, n, i in units))
            return common.run([rustc, "--edition=2024", "--crate-type=lib", "--crate-name=u", "--target", target,
                               "-Copt-level=3", "-Cpanic=abort", "-Ccodegen-units=1", "-Zmerge-functions=disabled",
                               "-Cllvm-args=--inline-threshold=100000", "--emit=llvm-bc", "--error-format=json",
                               "-o", out, src], env=dict(os.environ, RUSTC_BOOTSTRAP="1"))

        def culprits(units):
            """{name: error} by halving, for errors that point into core::arch only."""
            r = build(units)
            if not r.returncode:
                return {}
            if len({u[1] for u in units}) == 1:
                msgs = [json.loads(x)["message"] for x in r.stderr.splitlines() if x.startswith("{")]
                return {units[0][1]: msgs[0] if msgs else "rustc fails"}
            names_ = sorted({u[1] for u in units})
            first = set(names_[:len(names_) // 2])
            out = culprits([u for u in units if u[1] in first])
            out.update(culprits([u for u in units if u[1] not in first]))
            return out

        while True:
            r = build(todo)
            if not r.returncode:
                break
            first = head.count("\n") + 1
            bad, other = {}, []
            for line in r.stderr.splitlines():
                if not line.startswith("{"):
                    other.append(line)
                    continue
                d = json.loads(line)
                if d.get("level") != "error":
                    continue
                found, stack = set(), [d]
                while stack:
                    x = stack.pop()
                    stack += x.get("children", [])
                    for span in x.get("spans", []):
                        while span:
                            if os.path.basename(span["file_name"]) == os.path.basename(src):
                                found.add(span["line_start"] - first)
                            span = (span.get("expansion") or {}).get("span")
                for k in found:
                    if 0 <= k < len(todo):
                        bad.setdefault(todo[k][1], d["message"])
                if not found and not d["message"].startswith("aborting due"):
                    other.append(d.get("rendered") or d["message"])
            if not bad:
                bad = culprits(todo)
            if not bad:
                sys.exit("rustc %d: %s" % (bits, "\n".join(other)[:3000]))
            missing.update(bad)
            todo = [u for u in todo if u[1] not in missing]
        inline_all(llvm_bin, bc)
        files.append((bc, [u[0] for u in todo]))
        print("front", bits, start, "missing", len(missing), flush=True)
    return files, missing


def calls_of(llvm_bin, files, cat):
    """{name: llvm.x86.* callees}; fails if a wrapper still calls a function: not inlined."""
    names, out, outside = sorted(cat), {}, {}
    for bc, _ in files:
        ll = bc + ".ll"
        r = common.run([os.path.join(llvm_bin, "opt"), "-S", bc, "-o", ll])
        if r.returncode:
            sys.exit(r.stderr[:500])
        with open(ll) as f:
            text = f.read()
        os.unlink(ll)
        defined = set(re.findall(r"^define [^@]*@\"?([\w.$]+)", text, re.M))
        for m in re.finditer(r"^define [^@]*@(t(\d+)_\d+)\(.*?^}", text, re.M | re.S):
            called = set(re.findall(r"(?:call|invoke) [^@\n]*@\"?([\w.$]+)", m.group(0)))
            n = names[int(m.group(2))]
            if called & defined:
                outside[n] = sorted(called & defined)
            out.setdefault(n, set()).update(
                c for c in called if c.startswith(("llvm.x86.", "llvm.fma", "llvm.pdep", "llvm.pext")))
    return {n: sorted(c) for n, c in out.items()}, outside


def front(a):
    cat, gates = parse(a.stdarch)
    if a.only:
        cat = {n: cat[n] for n in a.only.split(",")}
    os.makedirs(a.work, exist_ok=True)
    meta, calls, outside = {}, {}, {}
    for bits in (64, 32):
        files, missing = compile_bits(a.rustc, a.llvm_bin, a.work, cat, gates, bits)
        c, o = calls_of(a.llvm_bin, files, cat)
        for n in c:
            calls.setdefault(n, c[n])
        outside.update(o)
        meta[bits] = {"files": files, "missing": missing}
    release = common.run([a.rustc, "-vV"]).stdout
    release = dict(line.split(": ", 1) for line in release.splitlines() if ": " in line)
    for n, e in cat.items():
        e["llvm"] = calls.get(n, [])
        # a call that stayed out of line is not measured
        e["outside"] = n in outside
    with open(os.path.join(a.work, "front.json"), "w") as f:
        json.dump({str(k): v for k, v in meta.items()}, f)
    with open(a.output, "w") as f:
        f.write(common.dump_lines({"format": "swarog-rust-intrinsics", "version": 0, "rustc": release["release"],
                                   "llvm": int(release["LLVM version"].split(".")[0]), "gates": sorted(gates), "intrinsics": cat},
                                  "intrinsics"))
    print("functions", len(cat), "not on 64", len(meta[64]["missing"]), "not on 32", len(meta[32]["missing"]),
          "not inlined", len(outside), sorted(outside)[:20])
    for n, m in sorted(meta[64]["missing"].items()):
        print("  64:", n, cat[n]["module"], m[:100])


NAMED = re.compile(r"(?:[Ii]|o)n function:? '?@?([\w.]+)")


def name_llc_failures(tools, work):
    """llc names no function for an impossible inline-asm constraint: find one wrapper by halving and
    put its name into the message, as states.lower_rung expects."""
    run = common.run

    def named(cmd, *args, **kw):
        r = run(cmd, *args, **kw)
        if cmd[0] != tools["llc"] or not r.returncode or cmd[-1] == "/dev/null" or NAMED.search(r.stderr):
            return r
        ll = os.path.join(work, "asm.ll")
        if run([tools["opt"], "-S", cmd[-1], "-o", ll]).returncode:
            return r
        with open(ll) as f:
            syms = re.findall(r"^define [^@]*@(t\d+_\d+)\(", f.read(), re.M)
        part = os.path.join(work, "asm.bc")
        while len(syms) > 1:
            half = syms[:len(syms) // 2]
            states.extract(tools, cmd[-1], part, half, work)
            syms = half if run([*cmd[:-1], part]).returncode else syms[len(half):]
        if syms:
            r.stderr = "error: %s\nin function %s" % (r.stderr.strip().splitlines()[0][:100], syms[0])
        return r

    common.run = named


def rungs(a):
    common.limit()
    cat = common.load(a.catalog)["intrinsics"]
    c_cat = common.load(a.c_catalog)["intrinsics"]
    with open(os.path.join(a.work, "front.json")) as f:
        meta = json.load(f)
    full = {n: dict(e, name=n, instructions=c_cat.get(n, {}).get("instructions", [])) for n, e in cat.items()}
    names = sorted(cat)
    states.representative = lambda entry: [tuple(i) for i in picks(entry)]
    states.front_end = lambda clang, opt, work, cat_, units, bits: (
        [tuple(x) for x in meta[str(bits)]["files"]],
        {"t%d_%d" % (names.index(n), j) for n in meta[str(bits)]["missing"] for j in range(len(picks(cat_[n])))})
    wanted = a.rungs.split(",")
    work = os.path.join(a.work, "low-" + wanted[0])
    tools = states.tools_of(a.llvm_bin, a.llvm)
    os.makedirs(work, exist_ok=True)
    name_llc_failures(tools, work)
    result, features = states.compute(tools, os.path.abspath(a.plugin), a.llvm,
                                      full, wanted, work)
    rows, reasons, index = {}, [], {}
    codes = dict(states.CODE, unchecked="?")
    for n in names:
        s, why = "", set()
        for r in wanted:
            st, d = result[n][r]
            lacks = [f for f in cat[n]["features"] if f not in features[r]]
            if cat[n]["outside"] and st != "n/a" or st in ("generic", "not-covered") and cat[n]["asm"] and lacks:
                st = "unchecked"
            s += codes[st]
            if d and st in ("refused", "not-covered", "opt-in", "crash"):
                d = re.sub(r" in function \w+", "", d)
                if d not in index:
                    index[d] = len(reasons)
                    reasons.append(d)
                why.add(index[d])
        rows[n] = {"s": s, **({"why": sorted(why)} if why else {})}
    obj = {"format": "swarog-x86-states", "version": 0, "llvm": a.llvm, "codes": {v: k for k, v in codes.items()},
           "rungs": [{"name": r, "cpu": states.RUNGS[r][0], "bits": states.RUNGS[r][1]} for r in wanted],
           "reasons": reasons, "intrinsics": rows}
    with open(a.output, "w") as f:
        f.write(common.dump_lines(obj, "intrinsics"))
    for i, r in enumerate(wanted):
        count = {}
        for row in rows.values():
            count[row["s"][i]] = count.get(row["s"][i], 0) + 1
        print(r, " ".join("%s=%d" % (obj["codes"][k], v) for k, v in sorted(count.items())), features[r] if a.only_features else "")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="what", required=True)
    p = sub.add_parser("front")
    for x in ("--rustc", "--llvm-bin", "--stdarch", "--work", "-o"):
        p.add_argument(x, required=True, **({"dest": "output"} if x == "-o" else {}))
    p.add_argument("--only")
    p = sub.add_parser("rungs")
    for x in ("--llvm-bin", "--plugin", "--catalog", "--c-catalog", "--work", "--rungs"):
        p.add_argument(x, required=True)
    p.add_argument("--llvm", type=int, required=True)
    p.add_argument("-o", dest="output", required=True)
    p.add_argument("--only-features", action="store_true")
    p = sub.add_parser("merge")
    p.add_argument("-o", dest="output", required=True)
    p.add_argument("parts", nargs="+")
    a = ap.parse_args()
    if a.what == "front":
        front(a)
    elif a.what == "rungs":
        rungs(a)
    else:
        states.merge(a.parts, a.output)


if __name__ == "__main__":
    main()
