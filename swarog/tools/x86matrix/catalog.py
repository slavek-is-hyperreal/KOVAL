#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Catalogue of the C intrinsics of one LLVM major, derived by running its clang.

  catalog.py --llvm 18 [--llvm-bin DIR] --work DIR -o matrix/x86/intrinsics-llvm18.json

Names, parameter and return types come from the clang headers (AST and preprocessor). Which
parameters are immediates and their allowed values, and the target features each intrinsic needs,
come from compiling calls and reading clang's diagnostics. Which llvm.x86.* intrinsics it becomes is
read from the front-end IR. Intel's documentation is not used. Python standard library only.
"""
import argparse
import concurrent.futures
import json
import itertools
import os
import random
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
import common  # noqa: E402

# Immediates tried before 0..255 is assumed.
FIRST_PROBE = 1000000
MAX_COMBOS = 256
# The last immediate has fewer meaningful values than clang accepts: it does not check the condition of
# cmpccxadd (4 bits), nor (LLVM 18) the element number of pinsrw on an MMX register.
LAST_IMMEDIATE = {"_cmpccxadd_epi32": 16, "_cmpccxadd_epi64": 16, "_mm_insert_pi16": 4, "_m_pinsrw": 4}


def top_level(path):
    """The declarations of a JSON AST one at a time: the whole tree does not fit the memory limit."""
    with open(path, encoding="utf-8") as f:
        text = f.read()
    os.unlink(path)
    pos = text.index('"inner": [') + len('"inner": [')
    decoder, space = json.JSONDecoder(), re.compile(r"[\s,]*")
    while True:
        pos = space.match(text, pos).end()
        if text[pos] == "]":
            return
        item, pos = decoder.raw_decode(text, pos)
        yield item


def functions_from_ast(clang, work):
    src = os.path.join(work, "all.c")
    with open(src, "w") as f:
        f.write(common.PRELUDE)
    ast = os.path.join(work, "ast.json")
    with open(ast, "w") as out:
        import subprocess
        subprocess.run([clang, "-fsyntax-only", "-w", "-ffreestanding", "-Xclang", "-ast-dump=json", src],
                       stdout=out, check=True, preexec_fn=common.limit)
    out = {}
    for d in top_level(ast):
        name = d.get("name", "")
        if d.get("kind") != "FunctionDecl" or not name.startswith("_") or name.startswith("__builtin"):
            continue
        inner = d.get("inner", [])
        if d.get("isImplicit") or (name in out and not any(c.get("kind") == "CompoundStmt" for c in inner)):
            continue
        params = [c["type"]["qualType"] for c in inner if c.get("kind") == "ParmVarDecl"]
        ret = d["type"]["qualType"].split("(")[0].strip()
        out[name] = {"name": name, "macro": False, "ret": ret, "params": [{"type": t} for t in params]}
    return out


def macros_of(clang, work):
    r = common.run([clang, "-dM", "-E", "-ffreestanding", os.path.join(work, "all.c")])
    out = {}
    for line in r.stdout.splitlines():
        m = re.match(r"#define (_\w+)\(([^)]*)\) (.*)$", line)
        if m and not m.group(1).startswith(("__builtin", "__DEFAULT", "_MM_SHUFFLE", "_MM_TRANSPOSE")):
            params = [p.strip() for p in m.group(2).split(",") if p.strip()]
            out[m.group(1)] = (params, m.group(3))
    return out


def aliases_of(clang, work, entries):
    """'#define _tzcnt_u64 __tzcnt_u64': another name of the same intrinsic."""
    r = common.run([clang, "-dM", "-E", "-ffreestanding", os.path.join(work, "all.c")])
    out = {}
    for line in r.stdout.splitlines():
        m = re.match(r"#define (_\w+) (_\w+)$", line)
        if m and m.group(2) in entries and m.group(1) not in entries:
            e = entries[m.group(2)]
            out[m.group(1)] = dict(e, name=m.group(1), alias=m.group(2), params=[dict(p) for p in e["params"]])
    return out


def cast_before(text, pos):
    """The type of the innermost cast that ends right before position pos: '(T)(' ... """
    m = re.search(r"\(\s*((?:const\s+)?(?:unsigned\s+)?(?:long\s+long|\w+)(?:\s+const)?\s*\**)\s*\)\s*\(*\s*$",
                  text[:pos])
    return re.sub(r"\s+", " ", m.group(1)).strip() if m else None


def forwarded_type(exp, pos, functions):
    """The parameter type of the function call that the token at pos is a direct argument of."""
    depth, arg = 0, 0
    for k in range(pos - 1, -1, -1):
        c = exp[k]
        if c in ")]":
            depth += 1
        elif c in "([":
            if depth:
                depth -= 1
                continue
            m = re.search(r"(_\w+)\s*$", exp[:k])
            if m and m.group(1) in functions:
                params = functions[m.group(1)]["params"]
                return params[arg]["type"] if arg < len(params) else None
            if m or exp[k + 1:pos].strip(" ("):
                return None
            arg = 0  # a plain parenthesis around the argument
        elif c == "," and not depth:
            arg += 1
    return None


def macro_entries(clang, work, functions):
    macros = macros_of(clang, work)
    src = os.path.join(work, "exp.c")
    names = sorted(macros)
    with open(src, "w") as f:
        f.write(common.PRELUDE)
        for n in names:
            f.write("@@%s@@ %s(%s);\n" % (n, n, ", ".join("__P%d" % i for i in range(len(macros[n][0])))))
    r = common.run([clang, "-E", "-P", "-ffreestanding", src])
    text = r.stdout
    out = {}
    chunks = re.split(r"@@(_\w+)@@", text)
    for name, exp in zip(chunks[1::2], chunks[2::2]):
        exp = " ".join(exp.split())
        called = set(re.findall(r"\b(_\w+)\s*\(", exp))
        if not ("__builtin_ia32" in exp or called & set(functions) or "__builtin" in exp):
            continue
        params = []
        for i in range(len(macros[name][0])):
            types = [cast_before(exp, m.start()) for m in re.finditer(r"__P%d\b" % i, exp)]
            types = [t for t in types if t]
            if not types:
                types = [t for t in (forwarded_type(exp, m.start(), functions)
                                     for m in re.finditer(r"__P%d\b" % i, exp)) if t]
            params.append({"type": types[0] if types else None})
        out[name] = {"name": name, "macro": True, "ret": None, "params": params}
    return out


def compile_lines(clang, work, lines, args=("-fsyntax-only",), name="probe.c"):
    """Syntax-check a list of one-line functions; {index: [error messages]}."""
    src = os.path.join(work, name)
    head = common.PRELUDE
    with open(src, "w") as f:
        f.write(head + "\n".join(lines) + "\n")
    r = common.run([clang, *common.FRONT, *args, src])
    errs, other = common.errors_by_line(r.stderr, name)
    if other or (r.returncode and not errs):
        sys.exit("unattributed compile errors: %s %s" % (other[:5], r.stderr[:1000]))
    base = head.count("\n") + 1
    return {line - base: msgs for line, msgs in errs.items()}


def probe_line(k, e, imms, features, fill=0):
    n = sum(p["kind"] == "imm" for p in e["params"])
    imms = list(imms) + [fill] * (n - len(imms))
    return common.wrapper("p%d" % k, e, imms, features, qualifier="")


# complaints about the value of an immediate, not about the call
IMM_VALUE = re.compile(r"outside the valid range|invalid rounding|must be a multiple|invalid scale|scale argument must|must be (a )?power")


def precompiled(clang, work, m32=False):
    """A precompiled header of the intrinsic headers: one compile per intrinsic becomes cheap."""
    pch = os.path.join(work, "intrin%d.pch" % (32 if m32 else 64))
    src = os.path.join(work, "pre.h")
    with open(src, "w") as f:
        f.write(common.PRELUDE)
    r = common.run([clang, *common.FRONT, *(common.M32 if m32 else []), "-x", "c-header", src, "-o", pch])
    if r.returncode:
        sys.exit("precompiled header: %s" % r.stderr[:1000])
    return pch





def compile_one(clang, pch, line, m32=False):
    """Errors of code generation of one wrapper (clang stops after the first such error)."""
    r = common.run([clang, *common.FRONT, *(common.M32 if m32 else []), "-include-pch", pch, "-S", "-emit-llvm",
                    "-o", "/dev/null", "-x", "c", "-"], input=line + "\n")
    if not r.returncode:
        return []
    # one wrapper per translation unit: every error is about it, wherever clang points
    msgs = [m.group(1) for m in re.finditer(r"^(?:[^:\n]+:\d+:\d+: )?(?:fatal )?error: (.*)$", r.stderr, re.M)]
    if not msgs:
        sys.exit("unattributed compile error: %s\n%s" % (r.stderr[:1000], line))
    return msgs


def adjust(e, msgs):
    """Change the features, immediate kinds or voidness of an entry as the errors say."""
    changed = False
    for msg in msgs:
        m = re.search(r"requires target feature '([^']+)'", msg) or re.search(r"needs target feature (\S+)", msg)
        if m:
            for f in m.group(1).split("|")[0].split(","):
                f = f.strip("()'")
                if f and f not in e["features"]:
                    e["features"].append(f)
                    changed = True
            continue
        if "constant integer" in msg or "must be a constant" in msg or "not an integer constant" in msg \
                or "compile-time constant" in msg:
            here = False
            # untyped parameters of a macro first, then its integer ones
            for p in e["params"]:
                if e["macro"] and p["kind"] == "val" and p.get("untyped"):
                    p["kind"], here = "imm", True
            # a mask register is data; it is taken for an immediate only when nothing else is left
            for types in (r"(const )?(unsigned )?(int|char|long|short|_MM_\w+_ENUM)|enum \w+", r"__mmask\d+"):
                for p in e["params"] if not here else ():
                    if e["macro"] and p["kind"] == "val" and re.fullmatch(types, p["type"]):
                        p["kind"], here = "imm", True
            changed |= here
            continue
        if ("__auto_type" in msg or "void" in msg) and not e["void"]:
            e["void"] = changed = True
    return changed


def classify_one(clang, pch, e):
    """None, or why the intrinsic cannot be called."""
    fills = [0, 4, 1, 8]
    for _ in range(20):
        msgs = compile_one(clang, pch, probe_line(0, e, [], e["features"], fills[0]))
        real = [m for m in msgs if not IMM_VALUE.search(m)]
        if not real:
            # only the placeholder value of an immediate is wrong: another one lets the other
            # errors (a void result) show
            if msgs and len(fills) > 1:
                fills.pop(0)
                continue
            return None
        if not adjust(e, real):
            return real[0]
    return "classification did not converge: %s" % real[0]


def classify(clang, work, entries):
    """Fill kind (val, ptr, imm), void and features of every entry. Returns {name: reason} of the
    entries that could not be called."""
    for e in entries.values():
        e["features"] = []
        e["void"] = e.get("ret") == "void"
        for p in e["params"]:
            t = p["type"]
            p["kind"] = "ptr" if t and t.endswith("*") else "val"
            if t is None:
                p["type"], p["kind"] = "int", "val"
                p["untyped"] = True
    pch = precompiled(clang, work)
    names = sorted(entries)
    with concurrent.futures.ThreadPoolExecutor(common.jobs()) as pool:
        why = list(pool.map(lambda n: classify_one(clang, pch, entries[n]), names))
    return {n: w for n, w in zip(names, why) if w}


def sampled(name, lists):
    """MAX_COMBOS combinations with every value of every list in them. An even stride through the product
    does not do that: with 256 x 5 values it always meets the same one of the five."""
    columns = []
    for i, values in enumerate(lists):
        column = [values[j % len(values)] for j in range(MAX_COMBOS)]
        random.Random("%s %d" % (name, i)).shuffle(column)
        columns.append(column)
    return sorted(set(zip(*columns)))


def immediates(clang, work, entries):
    """The allowed values of every immediate parameter (each parameter probed with the others at
    an allowed value), then the combinations."""
    imm_names = sorted(n for n, e in entries.items() if any(p["kind"] == "imm" for p in e["params"]))
    jobs = [(n, i) for n in imm_names for i in range(sum(p["kind"] == "imm" for p in entries[n]["params"]))]
    base = {n: [0] * sum(p["kind"] == "imm" for p in entries[n]["params"]) for n in imm_names}
    # the values of the other immediates while one is probed: clang rejects 0 for some (rounding,
    # scale, two tile numbers), so a few combinations are tried
    tries = {n: list(itertools.product((0, 4, 8, 1, 2), repeat=len(base[n]))) for n in imm_names}
    left = list(imm_names)
    for round_ in range(125):
        left = [n for n in left if round_ < len(tries[n])]
        if not left:
            break
        lines = [probe_line(k, entries[n], tries[n][round_], entries[n]["features"]) for k, n in enumerate(left)]
        bad = compile_lines(clang, work, lines)
        for k, n in enumerate(left):
            if k not in bad:
                base[n] = list(tries[n][round_])
        left = [n for k, n in enumerate(left) if k in bad]
    values = {}
    lines, keys = [], []
    for n, i in jobs:
        for v in range(256):
            imms = list(base[n])
            imms[i] = v
            keys.append((n, i, v))
            lines.append(probe_line(len(lines), entries[n], imms, entries[n]["features"]))
    def accepted(start):
        errs = compile_lines(clang, work, lines[start:start + 5000], name="probe%d.c" % start)
        return [(key, k not in errs) for k, key in enumerate(keys[start:start + 5000])]

    with concurrent.futures.ThreadPoolExecutor(common.jobs()) as pool:
        for part in pool.map(accepted, range(0, len(lines), 5000)):
            for key, ok in part:
                if ok:
                    values.setdefault(key[:2], []).append(key[2])
    failed = {}
    for n in imm_names:
        lists = [values.get((n, i), []) for i in range(len(base[n]))]
        if n in LAST_IMMEDIATE:
            lists[-1] = [v for v in lists[-1] if v < LAST_IMMEDIATE[n]]
        if any(not v for v in lists):
            failed[n] = "no accepted value of an immediate in 0..255"
            continue
        total = 1
        for v in lists:
            total *= len(v)

        if total > MAX_COMBOS:
            combos = sampled(n, lists)
            entries[n]["imm_sampled"] = total
        else:
            combos = list(itertools.product(*lists))
        entries[n]["imms"] = [list(c) for c in combos]
    # drop combinations that only fail together
    lines, keys = [], []
    for n in imm_names:
        if n not in failed:
            for c in entries[n]["imms"]:
                keys.append((n, c))
                lines.append(probe_line(len(lines), entries[n], c, entries[n]["features"]))
    for start in range(0, len(lines), 20000):
        errs = compile_lines(clang, work, lines[start:start + 20000])
        for k in errs:
            n, c = keys[start + k]
            entries[n]["imms"].remove(c)
    for n in imm_names:
        if n not in failed and not entries[n]["imms"]:
            failed[n] = "no accepted combination of immediates"
    return failed


def symbol(i):
    return "t%d" % i


def callees(clang, work, entries, names):
    """{name: sorted llvm.x86.* callees} from the front-end IR of one translation unit."""
    src = os.path.join(work, "ir.c")
    with open(src, "w") as f:
        f.write(common.PRELUDE)
        for i, n in enumerate(names):
            e = entries[n]
            imms = e.get("imms", [[]])
            picks = sorted({0, len(imms) - 1, len(imms) // 2, min(len(imms) - 1, 8), min(len(imms) - 1, 31)})
            for j, k in enumerate(picks):
                f.write(common.wrapper("%s_%d" % (symbol(i), j), e, imms[k]) + "\n")
    ir = os.path.join(work, "ir.ll")
    r = common.run([clang, "-O2", "-Xclang", "-disable-llvm-passes", "-S", "-emit-llvm", *common.FRONT, src, "-o", ir])
    if r.returncode:
        sys.exit("front end: %s" % r.stderr[:2000])
    with open(ir) as f:
        text = f.read()
    # calls of the inlined intrinsic functions are followed through the static functions
    bodies = {}
    for m in re.finditer(r"^define [^@]*@([\w.]+)\(.*?^}", text, re.M | re.S):
        bodies[m.group(1)] = set(re.findall(r"@([\w.]+)\(", m.group(0).split("{", 1)[1]))
    out = {}
    for i, n in enumerate(names):
        seen, todo, x86 = set(), ["%s_%d" % (symbol(i), j) for j in range(5)], set()
        while todo:
            for c in bodies.get(todo.pop(), ()):
                if c in bodies and c not in seen:
                    seen.add(c)
                    todo.append(c)
                elif c.startswith(("llvm.x86.", "llvm.fma", "llvm.pdep", "llvm.pext")):
                    x86.add(c)
        out[n] = sorted(x86)
    return out


def value_wrapper(symbol, e, imms):
    params, args, it = [], [], iter(imms)
    for i, p in enumerate(e["params"]):
        if p["kind"] == "imm":
            args.append(str(next(it)))
        else:
            params.append("%s a%d" % (p["type"], i))
            args.append("a%d" % i)
    call = "%s(%s)" % (e["name"], ", ".join(args))
    if e["void"]:
        body = call + ";"
    else:
        params.append("void *out")
        body = "__auto_type r = %s; __builtin_memcpy(out, &r, sizeof r);" % call
    return "%svoid %s(%s) { %s }" % (common.attr(e["features"]), symbol, ", ".join(params) or "void", body)


NOT_THE_INSTRUCTION = {"RET", "NOP", "DATA16", "VZEROUPPER", "INT3", "UD2"}


def drop_boilerplate(items):
    """Prologue, epilogue and the loads and stores around a vector instruction."""
    out = [i for i in items if i[0] not in ("PUSH", "POP")]
    vector = [i for i in out if i[1] not in ("I86", "I186", "I386", "I486REAL", "PPRO", "LONGMODE", "CMOV")]
    if vector:
        core = [i for i in vector if not re.fullmatch(r"V?MOV(DQ[AU]|[AU]P[SD])(32|64)?", i[0])]
        out = core or vector
    return out


def instructions(clang, xed, work, entries, names):
    """{name: [[mnemonic, isa set], ...]} selected by LLVM for the wrapper, decoded by XED."""
    def decode(chunk, tag):
        src, obj = os.path.join(work, tag + ".c"), os.path.join(work, tag + ".o")
        with open(src, "w") as f:
            f.write(common.PRELUDE)
            for i, n in enumerate(chunk):
                imms = entries[n].get("imms", [[]])
                f.write(value_wrapper(symbol(i), entries[n], imms[min(len(imms) - 1, 5)]) + "\n")
        r = common.run([clang, "-O2", "-c", *common.FRONT, src, "-o", obj])
        if r.returncode:
            if len(chunk) == 1:
                return {}  # the backend cannot compile the lone call: no instruction known
            out = {}
            for i, n in enumerate(chunk):
                out.update(decode([n], "%s_%d" % (tag, i)))
            return out
        r = common.run([xed, "-i", obj, "-isa-set"])
        out, cur = {}, None
        for line in r.stdout.splitlines():
            if line.startswith("SYM "):
                m = re.match(r"SYM t(\d+):", line)
                cur = chunk[int(m.group(1))] if m else None
                if cur:
                    out.setdefault(cur, [])
            elif line.startswith("XDIS") and cur:
                w = line.split()
                # XDIS <addr>: <category> <extension> <isa set> <bytes> <mnemonic> ...
                item = [w[6].upper(), w[4]]
                if item[0] not in NOT_THE_INSTRUCTION and item not in out[cur]:
                    out[cur].append(item)
        for p in (src, obj):
            os.unlink(p)
        return out

    chunks = [names[i:i + 100] for i in range(0, len(names), 100)]
    out = {}
    with concurrent.futures.ThreadPoolExecutor(common.jobs()) as pool:
        for part in pool.map(lambda k: decode(chunks[k], "isa%d" % k), range(len(chunks))):
            out.update(part)
    return {n: drop_boilerplate(v) for n, v in out.items()}


def refresh_callees(a):
    """Recompute only the llvm column of an existing catalogue."""
    clang = common.tool(a.llvm_bin, a.llvm, "clang")
    obj = common.load(a.output)
    entries = {n: dict(row, name=n, params=[{"type": t, "kind": k} for t, k in row["params"]])
               for n, row in obj["intrinsics"].items()}
    names = sorted(entries)
    x86 = {}
    for i in range(0, len(names), 500):
        x86.update(callees(clang, a.work, entries, names[i:i + 500]))
    changed = sum(obj["intrinsics"][n]["llvm"] != x86[n] for n in names)
    for n in names:
        obj["intrinsics"][n]["llvm"] = x86[n]
    with open(a.output, "w", encoding="utf-8") as f:
        f.write(common.dump_lines(obj, "intrinsics"))
    print("callees changed for %d of %d" % (changed, len(names)))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--llvm", type=int, required=True)
    ap.add_argument("--llvm-bin")
    ap.add_argument("--work", required=True)
    ap.add_argument("--refresh-callees", action="store_true", help="only update the llvm column of -o")
    ap.add_argument("--resume", action="store_true", help="reuse stage.json of --work")
    ap.add_argument("--only", help="regular expression of names (for debugging)")
    ap.add_argument("--xed64", help="xed64 of the Intel SDE kit (instruction column)")
    ap.add_argument("-o", "--output", required=True)
    a = ap.parse_args()
    common.limit()
    if a.refresh_callees:
        refresh_callees(a)
        return
    clang = common.tool(a.llvm_bin, a.llvm, "clang")
    os.makedirs(a.work, exist_ok=True)
    stage = os.path.join(a.work, "stage.json")
    if a.resume and os.path.exists(stage):
        entries, dropped, x86, bad32 = common.load(stage)
        names = sorted(entries)
    else:
        functions = functions_from_ast(clang, a.work)
        entries = dict(functions)
        entries.update(macro_entries(clang, a.work, functions))
        entries.update(aliases_of(clang, a.work, entries))
        print("functions %d, macros %d" % (len(functions), len(entries) - len(functions)), flush=True)
        if a.only:
            entries = {n: e for n, e in entries.items() if re.search(a.only, n)}
        dropped = classify(clang, a.work, entries)
        for n in dropped:
            entries.pop(n)
        print("classified, not callable: %d" % len(dropped), flush=True)
        bad = immediates(clang, a.work, entries)
        for n, why in bad.items():
            dropped[n] = why
            entries.pop(n)
        print("immediates done, failed: %d" % len(bad), flush=True)
        names = sorted(entries)
        pch = precompiled(clang, a.work)

        def check(n):
            # a feature may depend on the immediate (compare predicates above 7 need AVX), so a
            # spread of the immediates is compiled, not only the first
            e = entries[n]
            imms = e.get("imms", [[]])
            for k in sorted({0, len(imms) - 1, len(imms) // 2, min(len(imms) - 1, 8), min(len(imms) - 1, 31)}):
                for _ in range(8):
                    msgs = compile_one(clang, pch, common.wrapper("w", e, imms[k]))
                    if not msgs or not adjust(e, msgs):
                        break
                if msgs:
                    return msgs[0]
            return None

        with concurrent.futures.ThreadPoolExecutor(common.jobs()) as pool:
            for n, why in zip(names, list(pool.map(check, names))):
                if why:
                    dropped[n] = why
                    entries.pop(n)
        names = sorted(entries)
        x86 = {}
        for i in range(0, len(names), 500):
            x86.update(callees(clang, a.work, entries, names[i:i + 500]))
        pch32 = precompiled(clang, a.work, m32=True)
        with concurrent.futures.ThreadPoolExecutor(common.jobs()) as pool:
            res = list(pool.map(lambda n: compile_one(clang, pch32, common.wrapper(
                "w", entries[n], entries[n].get("imms", [[]])[0]), m32=True), names))
        bad32 = {n: m[0] for n, m in zip(names, res) if m}
        print("IR done, 64-bit only: %d" % len(bad32), flush=True)
        with open(stage, "w") as f:
            json.dump([entries, dropped, x86, bad32], f)
    isa = instructions(clang, a.xed64, a.work, entries, names) if a.xed64 else {}
    out = {}
    for n in names:
        e = entries[n]
        row = {"params": [[p["type"], p["kind"]] for p in e["params"]], "features": e["features"],
               "llvm": x86[n]}
        if e["void"]:
            row["void"] = True
        if e["macro"]:
            row["macro"] = True
        if e.get("alias"):
            row["alias"] = e["alias"]
        if "imms" in e:
            row["imms"] = e["imms"]
        if "imm_sampled" in e:
            row["imm_sampled"] = e["imm_sampled"]
        if n in bad32:
            row["x64_only"] = True
        if n in isa:
            row["instructions"] = isa[n]
        out[n] = row
    obj = {"format": "swarog-x86-intrinsics", "version": 0, "llvm": a.llvm,
           "dropped": {n: dropped[n] for n in sorted(dropped)}, "intrinsics": out}
    with open(a.output, "w", encoding="utf-8") as f:
        f.write(common.dump_lines(obj, "intrinsics"))
    print("catalogue: %d intrinsics, %d dropped" % (len(out), len(dropped)))


if __name__ == "__main__":
    main()
