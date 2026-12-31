#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The generated tests of gentest.py for the functions of Rust's core::arch, in Rust itself.

  rust_gentest.py --rustc RUSTC --plugin SO --catalog rust-llvm<N>.json --states states-rust-llvm<N>.json
                  --work DIR --rung core2 --result FILE [--sde sde64] [--only REGEX] [--shard I/N]
                  [--skip-features REGEX] [--break REGEX]

The same operand values, MXCSR modes and comparison as for C (gen_runtime.h, gentest.py); only the calls
are Rust. The lowered program is built the way the server builds: by rustc with the plugin loaded through
-Z llvm-plugins, so RUSTC must be of the commit the plugin was built for. The reference is the same Rust
without the plugin at opt-level 3 and 0, on this processor where it has the feature, else under Intel SDE.
Every immediate that core::arch accepts (its assertions; without one the whole byte) is tried, or 256
spread evenly over them (`immediates` in the row says how many of how many). --break spoils the result of the functions it matches: they must fail.
"""
import argparse
import json
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import common  # noqa: E402
import gentest  # noqa: E402
import rust_states  # noqa: E402
import states as st  # noqa: E402

MAX_IMMEDIATES = 256
C_TYPES = {"i8": "signed char", "u8": "unsigned char", "i16": "short", "u16": "unsigned short", "i32": "int",
           "u32": "unsigned int", "i64": "long long", "u64": "unsigned long long", "f32": "float", "f64": "double",
           "f16": "_Float16", "bool": "unsigned char"}
TARGETS = {64: "x86_64-unknown-linux-gnu", 32: "i686-unknown-linux-gnu"}


def immediates(entry):
    lists = [v for _, v in entry["consts"]]
    total = 1
    for v in lists:
        total *= len(v)
    keep = range(total) if total <= MAX_IMMEDIATES else [k * total // MAX_IMMEDIATES for k in range(MAX_IMMEDIATES)]
    out = []
    for k in keep:
        combo = []
        for v in reversed(lists):
            k, r = divmod(k, len(v))
            combo.append(v[r])
        out.append(combo[::-1])
    return out, total


def as_c(name, e):
    """The catalogue entry in the form gentest.py knows; ValueError for a type it has no values for."""
    params = []
    for t in e["types"]:
        if t.startswith(("*", "&")):
            params.append({"type": "void *", "kind": "ptr"})
        elif t in C_TYPES or re.match(r"__m\w+$", t):
            params.append({"type": C_TYPES.get(t, t), "kind": "val"})
        else:
            raise ValueError("no test values for the type %s" % t)
    return {"name": name, "params": params, "imms": immediates(e)[0], "features": e["features"], "void": e["ret"] is None,
            "x64_only": e["module"] == "x86_64", "rust": e}


def wrapper(sym, name, e, imms, mod, spoil):
    args, pointers = [], 0
    for i, t in enumerate(e["types"]):
        if t.startswith(("*", "&")):
            args.append("%smem.add(%d).cast()" % ({"*": "", "&": "&mut *" if t.startswith("&mut") else "&*"}[t[0]], 256 * min(pointers, 2)))
            pointers += 1
        else:
            args.append("core::ptr::read_unaligned(inp.add(%d).cast::<%s>())" % (64 * i, t))
    fish = "::<%s>" % ",".join("{%d}" % v for v in imms) if imms else ""
    feats = '#[target_feature(enable = "%s")] ' % ",".join(e["rust_features"]) if e["rust_features"] else ""
    return ('#[unsafe(no_mangle)] %spub unsafe extern "C" fn %s(inp: *const u8, out: *mut u8, mem: *mut u8) '
            "{ let r = core::arch::%s::%s%s(%s); core::ptr::write_unaligned(out.cast(), r); %s}"
            % (feats, sym, mod, name, fish, ", ".join(args), "*out ^= 1; " if spoil else ""))


class Build(gentest.Build):
    """Compiles Rust wrappers and links them with the C driver of gentest.py."""

    def compile(self, work, tag, names, rung, opt, excluded):
        bits = st.RUNGS[rung][1] if rung else 64
        excluded, src, out = dict(excluded), os.path.join(work, tag + ".rs"), os.path.join(work, tag + ".bin")
        lib = os.path.join(work, "lib%s.a" % tag)
        env = {k: v for k, v in os.environ.items() if not k.startswith("SWAROG_")}
        env.update(RUSTC_BOOTSTRAP="1", TMPDIR=work, LLVM_DISABLE_SYMBOLIZATION="1")
        cmd = [self.a.rustc, "--edition=2024", "--crate-type=staticlib", "--crate-name=u", "--target", TARGETS[bits],
               "-Cpanic=abort", "-Copt-level=%d" % (3 if opt else 0), "-Cdebug-assertions=off", "-Coverflow-checks=off",
               "-Ccodegen-units=1", "--error-format=short", "-o", lib, src]
        if rung:
            env["SWAROG_TARGET_CPU"] = st.RUNGS[rung][0]
            cmd.append("-Zllvm-plugins=" + self.a.plugin)
        for _ in range(60):
            units = [("t%d_%d" % (i, v), n, v, imms) for i, n in enumerate(names)
                     for v, imms in enumerate(self.cat[n]["imms"]) if (n, v) not in excluded]
            head = ["#![no_std]", "#![allow(warnings)]", "#![feature(%s)]" % ", ".join(self.a.gates),
                    "use core::arch::%s::*;" % ("x86_64" if bits == 64 else "x86"),
                    "#[panic_handler] fn stop(_: &core::panic::PanicInfo) -> ! { loop {} }"]
            with open(src, "w") as f:
                f.write("\n".join(head + [wrapper(s, n, self.cat[n]["rust"], imms, "x86_64" if bits == 64 else "x86",
                                                   rung and self.a.spoil and re.search(self.a.spoil, n)) for s, n, _, imms in units]) + "\n")
            r = common.run(cmd, env=env)
            if not r.returncode:
                return self.program(work, tag, names, excluded, lib, out, bits), excluded
            bad = {}
            for m in re.finditer(r"cannot lower (\S+) in function (\S+?)(?: \(via [^)]*\))?: (.*) \(target [\w.-]+\)", r.stderr):
                w = re.fullmatch(r"t(\d+)_(\d+)", m.group(2))
                why = "%s: %s" % (m.group(1), m.group(3))
                if w:
                    bad[(names[int(w.group(1))], int(w.group(2)))] = why
                else:  # a function of core::arch that was not inlined into its wrapper
                    for n in names:
                        if re.search(r"\d_?%s(?!\w*%s\w)" % (re.escape(n), re.escape(n)), m.group(2)):
                            bad.update({(n, v): why for v in range(len(self.cat[n]["imms"]))})
            for m in re.finditer(r"%s:(\d+):\d+: error(?:\[\w+\])?: (.*)" % re.escape(os.path.basename(src)), r.stderr):
                k = int(m.group(1)) - len(head) - 1
                if 0 <= k < len(units):
                    bad.setdefault((units[k][1], units[k][2]), "rustc: " + m.group(2)[:200])
            bad = {k: v for k, v in bad.items() if k not in excluded}
            if not bad:
                bad = self.halve(cmd, env, src, head, units, bits, rung)
            if not bad or any("cannot find" in why for why in bad.values()):
                raise gentest.BuildError("rustc %s: %s" % (tag, r.stderr[-1500:]))
            excluded.update(bad)
        raise gentest.BuildError("build %s does not converge" % tag)

    def halve(self, cmd, env, src, head, units, bits, rung):
        """{(name, variant): why} of the wrappers that rustc cannot compile and does not name."""
        def fails(part):
            with open(src, "w") as f:
                f.write("\n".join(head + [wrapper(s, n, self.cat[n]["rust"], imms, "x86_64" if bits == 64 else "x86", False)
                                          for s, n, _, imms in part]) + "\n")
            r = common.run(cmd, env=env)
            return (r.stderr.strip().splitlines() or ["rc %d" % r.returncode])[-1][:200] if r.returncode else None

        def search(part):
            why = fails(part)
            if not why:
                return {}
            if len(part) == 1:
                return {(part[0][1], part[0][2]): "rustc stops: " + why}
            half = len(part) // 2
            return {**search(part[:half]), **search(part[half:])}
        return search(units)

    def program(self, work, tag, names, excluded, lib, out, bits):
        """The driver of gentest.py with declarations in place of the C wrappers."""
        keep, common.wrapper = common.wrapper, lambda sym, e, combo: "void %s(const u8 *, u8 *, u8 *);" % sym
        src = os.path.join(work, tag + ".c")
        try:
            with open(src, "w") as f:
                f.write(gentest.source(self.cat, names, excluded, bits))
        finally:
            common.wrapper = keep
        obj = src[:-2] + ".o"
        r = common.run([self.clang, "-O1", *common.FRONT, "-I", common.HERE, *(common.M32 if bits == 32 else []), src, "-c", "-o", obj])
        if not r.returncode and bits == 64:
            r = common.run([self.clang, obj, lib, "-o", out, "-Wl,--gc-sections", "-lm"])
        elif not r.returncode:
            start = obj + ".start.o"
            r = common.run([self.clang, "-m32", "-c", os.path.join(gentest.TESTDIR, "start32.s"), "-o", start])
            r = r if r.returncode else common.run(["ld", "-m", "elf_i386", "--gc-sections", "-dynamic-linker", "/lib32/ld-linux.so.2",
                                                   start, obj, lib, *gentest.LIB32, "-o", out])
        if r.returncode:
            raise gentest.BuildError("link %s: %s" % (tag, r.stderr[-1500:]))
        os.unlink(lib)
        return out


def main():
    ap = argparse.ArgumentParser()
    for x in ("--rustc", "--plugin", "--catalog", "--states", "--work", "--rung", "--result", "--clang"):
        ap.add_argument(x, required=True)
    ap.add_argument("--sde", default="")
    ap.add_argument("--only")
    ap.add_argument("--shard")
    ap.add_argument("--skip-features")
    ap.add_argument("--break", dest="spoil")
    ap.add_argument("--native-rung", action="store_true", help="run the lowered program on this processor where it can")
    ap.add_argument("--no-host", action="store_true", help="every reference from SDE, none from this processor")
    ap.add_argument("--jobs", type=int, default=common.jobs())
    a = ap.parse_args()
    a.opt, a.options, a.plugin = 2, [], os.path.abspath(a.plugin)
    a.rung_features = {"pentium-m-m32": ["sse2"], "x86-64": ["sse2"], "core2": ["ssse3"]}  # others: under SDE
    common.limit()
    catalog, states = common.load(a.catalog), common.load(a.states)
    release = dict(x.split(": ", 1) for x in common.run([a.rustc, "-vV"]).stdout.splitlines() if ": " in x)
    if release["release"] != catalog["rustc"]:
        sys.exit("rustc %s, but the catalogue is of %s" % (release["release"], catalog["rustc"]))
    a.gates = sorted({*catalog["gates"], "f16"})  # the wrappers name the type itself
    if a.no_host:
        gentest.host_features = lambda: set()
    gentest.Build = Build
    idx = [r["name"] for r in states["rungs"]].index(a.rung)
    cat, rows, names = {}, {}, []
    for n, e in sorted(catalog["intrinsics"].items()):
        row = states["intrinsics"].get(n)
        if not row or a.only and not re.search(a.only, n) or a.skip_features and any(re.search(a.skip_features, f) for f in e["features"]):
            continue
        reserved = [states["reasons"][k] for k in row.get("why", [])]
        if states["codes"][row["s"][idx]] not in ("lowered", "helper", "generic") and not (
                row["s"][idx] == "R" and reserved and all("is reserved" in t for t in reserved)):
            continue
        try:
            cat[n] = as_c(n, e)
            why = gentest.unsupported_class(n, cat[n])
        except ValueError as err:
            why = str(err)
        if why:
            rows[n] = {"r": "unsupported", "why": why}
        else:
            names.append(n)
    if a.shard:
        i, n = map(int, a.shard.split("/"))
        names, rows = names[i::n], rows if not i else {}
    os.makedirs(a.work, exist_ok=True)
    got = gentest.run_rung(a, {"clang": a.clang}, cat, a.rung, names, a.work)
    for n, row in got.items():
        total = immediates(catalog["intrinsics"][n])[1]
        if total > MAX_IMMEDIATES:
            row["immediates"] = [MAX_IMMEDIATES, total]
        rows[n] = {k: v for k, v in row.items() if k != "_failing"}
        rows[n]["origin"] = states["codes"][states["intrinsics"][n]["s"][idx]]
    with open(a.result, "w") as f:
        json.dump({a.rung: rows, "rustc": release["release"], "commit": release["commit-hash"]}, f, indent=1, sort_keys=True)
    count = {}
    for row in rows.values():
        count[row["r"]] = count.get(row["r"], 0) + 1
    print("%s: %s" % (a.rung, " ".join("%s=%d" % kv for kv in sorted(count.items()))))
    for n, row in sorted(rows.items()):
        if row["r"] in ("mismatch", "crash", "build-failed") or any(m == 0 for _, m in row.get("real", [])):
            print("  %s %s real %s %s" % (row["r"].upper(), n, row.get("real", "")[:6], row.get("why", "")[:200] or json.dumps(row.get("real_case") or row.get("case"))[:600]))


if __name__ == "__main__":
    main()
