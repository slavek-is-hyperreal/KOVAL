#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Read, check and compile .automagicon rule files (docs/rules.md).

  automagicon.py generate --llvm <major> [-o <out.inc>] <file>...
      C++ tables for one LLVM major, included by lib/SWARogLower.cpp
  automagicon.py check --tests <run-tests.sh> <file>...
      all checks of 'generate'; every oracle must name an existing test, every helper a function in helpers/src
  automagicon.py cover --llvm <major> --oracle <name> --ir <file.ll> <file>...
      every intrinsic whose rule names this oracle must be called in the IR of the oracle's program
  automagicon.py asm [-o <out.inc>] <file>...
      the rules of layer asm as the C++ table of swarog-as
  automagicon.py needs [-o <out.inc>] matrix/x86/inventory.json
      the features of the instructions without a rule, for the report of swarog-as
  automagicon.py link [-o <out.json>] <file>...
      the rules of layer link (SWARog Ext) as the build server applies them: symbols, conditions,
      compiler and linker flags, the files of the replacement and the oracle with their sha256

The ir commands use only rules of layer ir, so link rules may be passed to them too.

Python standard library only: it runs inside the image builds. Any problem in
a rule file is an error (exit 1) that names the file and the rule.
"""
import argparse
import glob
import hashlib
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SCHEMA = os.path.join(HERE, "..", "..", "rules", "automagicon.v0.schema.json")
LAYERS_DONE = ("ir", "asm", "link")
REWRITES = ("lower", "opt-in")
# Rules for instructions, not intrinsics: their names and how they appear in IR text.
INSTRUCTIONS = {"llvm.fpext.half": r"= fpext (<\d+ x )?half\b", "llvm.fptrunc.half": r"= fptrunc (<\d+ x )?float [^\n]* to (<\d+ x )?half\b", "llvm.fptrunc.double.half": r"= fptrunc (<\d+ x )?double [^\n]* to (<\d+ x )?half\b", "llvm.fma.half": r"call [^\n]*@llvm\.(fma|fmuladd)\.(v\d+)?f16\("}

# ---- what a rule may name ------------------------------------------------------
# Lowering functions of lib/SWARogLower.cpp, Value *f(Ctx &X, <args in this order>).
# An argument maps the word in the rule file to the C++ expression. The C++ compiler
# checks the functions and constants themselves.
SHIFT = {"shl": "ShKind::Shl", "lshr": "ShKind::LShr", "ashr": "ShKind::AShr"}
UNSIGNED = {"signed": "false", "unsigned": "true"}
PLAIN = """lowerPmaddUbSw lowerPmaddWd lowerPsign lowerPshufb128 lowerPshufb256 lowerPavg lowerPermVar
  lowerMovmsk lowerPsad lowerPmulhrsw lowerMpsadbw lowerPblendvb lowerMaskLoad lowerMaskStore lowerGather
  lowerRound lowerRoundScalar lowerRoundGeneric lowerFpExtHalf lowerFpTruncHalf lowerCvtPs2Dq256 lowerCvtPs2Ph lowerFmaGeneric lowerFmaAddSub lowerFmaRound
  lowerBlendvFp lowerDpps lowerDppd lowerInsertps lowerPhminposuw lowerBextr lowerBextri lowerBzhi
  lowerPternlog lowerAesImc lowerAesKeygen lowerPclmul lowerSha1Rnds4 lowerSha1Nexte lowerSha1Msg1 lowerSha1Msg2
  lowerSha256Rnds2 lowerSha256Msg1 lowerSha256Msg2 lowerRdtscp lowerRdpid lowerRandom lowerClflush lowerZero lowerNop
  lowerF512FmaHalf lowerF512Femms
  lowerF512Arith lowerF512Cmp lowerF512Cvt lowerF512Special lowerF512Approx""".split()
FUNCTIONS = {f: {} for f in PLAIN}
FUNCTIONS.update({
    "lowerPack": {"saturation": UNSIGNED},
    "lowerPsxxv": {"shift": SHIFT},
    "lowerPsxx": {"shift": SHIFT, "count": {"xmm": "true", "int": "false"}},
    "lowerHoriz": {"op": {"add": "HK::Add", "sub": "HK::Sub", "add_sat": "HK::AddSat", "sub_sat": "HK::SubSat"}},
    "lowerPmulh": {"sign": UNSIGNED},
    "lowerFMax": {"op": {"max": "true", "min": "false"}},
    "lowerCmpFp": {"form": {"packed": "false", "scalar": "true"}},
    "lowerPtest": {"flag": {"z": "0", "c": "1", "nzc": "2"}},
    "lowerCrc32": {"bytes": {1: "1", 2: "2", 4: "4", 8: "8"}, "accumulator": {"r32": "false", "r64": "true"}},
    "lowerPcmpstr": {"length": {"implicit": "false", "explicit": "true"},
                     "result": {"index": "'i'", "mask": "'m'", "af": "'a'", "cf": "'c'", "of": "'o'",
                                "sf": "'s'", "zf": "'z'"}},
    "lowerPdepPext": {"op": {"pdep": "true", "pext": "false"}},
    "lowerAesRound": {"round": {"enc": "0", "enclast": "1", "dec": "2", "declast": "3"}},
    # lib/lower/sse3avx.inc
    "lowerAddSub": {}, "lowerLddqu": {}, "lowerDp256": {}, "lowerMovmskFp": {}, "lowerPermilVar": {},
    "lowerAvxMaskLoad": {}, "lowerAvxMaskStore": {}, "lowerAvxBlendv": {},
    "lowerHorizFp": {"op": {"add": "false", "sub": "true"}},
    "lowerRcpHalves": {"op": {"rcp": "false", "rsqrt": "true"}},
    "lowerCvt256": {"op": {"pd2ps": "Cvt256::PdPs", "pd2dq": "Cvt256::PdDq", "tpd2dq": "Cvt256::TPdDq",
                           "tps2dq": "Cvt256::TPsDq"}},
    "lowerTest": {"flag": {"z": "0", "c": "1", "nzc": "2"}, "bits": {"sign": "true", "all": "false"}},
    "lowerMmx": {"op": {"abs": "Mmx::Abs", "add": "Mmx::Add", "sub": "Mmx::Sub", "add_sat": "Mmx::AddSat",
                        "sub_sat": "Mmx::SubSat", "maddubs": "Mmx::MaddUbSw", "mulhrs": "Mmx::MulHrSw",
                        "sign": "Mmx::Sign", "shuf": "Mmx::Shuf", "alignr": "Mmx::Alignr"}},
    # lib/lower/intext.inc
    "lowerVpdp": {"elements": {"byte": "false", "word": "true"}, "left": {"signed": "true", "unsigned": "false"},
                  "right": {"signed": "true", "unsigned": "false"}, "result": {"wrapping": "false", "saturating": "true"}},
    "lowerIfma": {"half": {"low": "false", "high": "true"}},
    "lowerGfni": {"op": {"mul": "GfOp::Mul", "affine": "GfOp::Affine", "affine_inverse": "GfOp::AffineInv"}},
    "lowerSm4": {"kind": {"key": "true", "rounds": "false"}},
})
FUNCTIONS.update({f: {} for f in """lowerPermb lowerPermb2 lowerMultishift lowerShufBitQMB lowerVp2Intersect
                  lowerSha512Msg1 lowerSha512Msg2 lowerSha512Rnds2 lowerSm3Msg1 lowerSm3Msg2 lowerSm3Rnds2""".split()})
# stage R6, AMX tiles in software (lib/lower/amx.inc)
FUNCTIONS.update({
    "lowerAmxState": {"op": {"ldtilecfg": "AmxOp::LdConfig", "sttilecfg": "AmxOp::StConfig", "tilerelease": "AmxOp::Release",
                             "tilezero": "AmxOp::Zero", "tileloadd": "AmxOp::Load", "tilestored": "AmxOp::Store"}},
    "lowerAmxDp": {"left": {"signed": "true", "unsigned": "false"}, "right": {"signed": "true", "unsigned": "false"}},
    "lowerAmxValue": {},
    "lowerAmxDpFloat": {"type": {"bf16": "0", "fp16": "1", "cmmrl": "2", "cmmim": "3"}},
    "lowerAmxDpFp8": {"type": {"tdpbf8ps": "0", "tdpbhf8ps": "1", "tdphbf8ps": "2", "tdphf8ps": "3"}},
    "lowerAmxRow": {"op": {"move": "AmxRow::Move", "d2ps": "AmxRow::D2Ps", "bf16h": "AmxRow::Bf16High",
                           "bf16l": "AmxRow::Bf16Low", "phh": "AmxRow::PhHigh", "phl": "AmxRow::PhLow"}},
})
# stage 5B, package wide512 (lib/lower/wide512.inc)
FUNCTIONS.update({f: {} for f in """lowerW5Sad lowerW5Pshufb lowerW5Dbpsad lowerW5Permvar lowerW5Permi2 lowerW5Permil
  lowerW5Compress lowerW5Expand lowerW5Kadd lowerW5Conflict""".split()})
_W5SAT = {"trunc": "W5Sat::Trunc", "signed": "W5Sat::Signed", "unsigned": "W5Sat::Unsigned"}
FUNCTIONS.update({
    "lowerW5Pack": {"saturation": UNSIGNED},
    "lowerW5Madd": {"op": {"ubsw": "W5Madd::UbSw", "wd": "W5Madd::Wd"}},
    "lowerW5Mulh": {"op": {"hrs": "W5Mulh::Hrs", "h": "W5Mulh::H", "hu": "W5Mulh::Hu"}},
    "lowerW5Vshift": {"shift": SHIFT},
    "lowerW5Xshift": {"shift": SHIFT},
    "lowerW5Pmov": {"saturation": _W5SAT},
    "lowerW5PmovMem": {"saturation": _W5SAT},
    "lowerW5Ktest": {"flag": {"z": "false", "c": "true"}},
})
# stage 5B, package mem512 (lib/lower/mem512.inc)
FUNCTIONS.update({f: {} for f in "lowerMem512Gather lowerMem512Scatter lowerMem512Ps2Ph lowerMem512Ph2Ps".split()})
# stage 5B, package bf16 (lib/lower/bf16.inc)
FUNCTIONS.update({"lowerBf16Dp": {}, "lowerBf16Cvt": {},
                  "lowerNeCvt": {"element": {"bf16": "false", "half": "true"},
                                 "pick": {"even": "0", "odd": "1", "broadcast": "2"}}})
# stage 5C, package fp16a (lib/lower/fp16a.inc)
FUNCTIONS.update({"lowerFp16aArith": {}, "lowerFp16aFma": {}, "lowerFp16aApprox": {}})
# stage 5C, package fp16b (lib/lower/fp16b.inc)
FUNCTIONS.update({f: {} for f in "lowerF16bCvtInt lowerF16bCvtFp lowerF16bTruncDouble lowerF16bCmp lowerF16bComplex".split()})
# Optional argument of every function: where the target has SSSE3, apply this 128-bit
# intrinsic to both halves of a 256-bit operation instead of calling the function.
SPLIT = "split128"
SPLIT_RE = re.compile(r"llvm\.(x86\.[a-z0-9.]+)")
# 'requires_operand': const char *f(const CallInst *)
OPERAND_FUNCTIONS = ("sseCmpPredicate", "f512IntSource")


class RuleError(Exception):
    pass


# ---- JSON Schema: the keywords the schema file uses, nothing more ------------------
TYPES = {"object": dict, "array": list, "string": str, "integer": int}
ANNOTATIONS = {"$schema", "$defs", "title", "description"}


def validate(v, s, root, path):
    """Raises RuleError at the first violation of schema s by value v."""
    def bad(msg):
        raise RuleError(path + ": " + msg if path else msg)
    if s is False:
        bad("not allowed here (see 'action')")
    for k, a in s.items():
        if k in ANNOTATIONS:
            continue
        if k == "$ref":
            t = root
            for part in a[2:].split("/"):
                t = t[part]
            validate(v, t, root, path)
        elif k == "type":
            if not isinstance(v, TYPES[a]) or (a == "integer" and isinstance(v, bool)):
                bad("expected %s" % a)
        elif k == "const":
            if v != a or type(v) is not type(a):
                bad("expected %s, found %s" % (json.dumps(a), json.dumps(v)))
        elif k == "enum":
            if not isinstance(v, str) or v not in a:
                bad("%s is not one of %s" % (json.dumps(v), ", ".join(a)))
        elif k == "pattern":
            if not re.search(a[:-1] + r"\Z" if a.endswith("$") else a, v):
                bad("%s does not match %s" % (json.dumps(v), a))
        elif k == "minimum":
            if v < a:
                bad("less than %s" % a)
        elif k == "minItems":
            if len(v) < a:
                bad("is empty")
        elif k == "uniqueItems":
            for i, x in enumerate(v):
                if x in v[:i]:
                    bad("%s is listed twice" % json.dumps(x))
        elif k == "minProperties":
            if len(v) < a:
                bad("is empty")
        elif k == "maxProperties":
            if len(v) > a:
                bad("only one of %s is allowed" % ", ".join(sorted(v)))
        elif k == "required":
            for f in a:
                if f not in v:
                    bad("missing field '%s'" % f)
        elif k == "properties":
            for f, t in a.items():
                if f in v:
                    validate(v[f], t, root, path + "." + f if path else f)
        elif k == "additionalProperties":
            for f in v:
                if f not in s["properties"]:
                    bad("unknown field '%s'" % f)
        elif k == "items":
            for i, x in enumerate(v):
                validate(x, a, root, "%s[%d]" % (path, i))
        elif k == "allOf":
            for t in a:
                validate(v, t, root, path)
        elif k == "if":
            try:
                validate(v, a, root, path)
                t = s.get("then")
            except RuleError:
                t = s.get("else")
            if t is not None:
                validate(v, t, root, path)
        elif k not in ("then", "else"):
            raise AssertionError("schema keyword %s is not supported by automagicon.py" % k)


def no_duplicate_keys(pairs):
    d = {}
    for k, v in pairs:
        if k in d:
            raise RuleError("field '%s' appears twice in one object" % k)
        d[k] = v
    return d


# ---- loading and checking ------------------------------------------------------------
def load_file(path, schema):
    try:
        with open(path, encoding="utf-8") as f:
            doc = json.load(f, object_pairs_hook=no_duplicate_keys)
    except (ValueError, RuleError) as e:
        raise RuleError("%s: %s" % (path, e))
    rules = doc.get("rules") if isinstance(doc, dict) else None
    rules = rules if isinstance(rules, list) else []
    layers = schema["$defs"]["layer"]["enum"]
    i = None
    try:
        validate(doc, dict(schema, properties=dict(schema["properties"], rules={"type": "array", "minItems": 1})),
                 schema, "")
        for i, r in enumerate(rules):
            # a planned layer gets its own message: its rules are refused, never skipped
            if isinstance(r, dict) and r.get("layer") in layers and r["layer"] not in LAYERS_DONE:
                raise RuleError("layer '%s' is not implemented (implemented: %s)" % (r["layer"], ", ".join(LAYERS_DONE)))
            validate(r, schema["properties"]["rules"]["items"], schema, "")
            if r["layer"] == "link":
                check_link_rule(r, os.path.dirname(os.path.abspath(path)))
            elif r["layer"] == "ir":
                check_rule(r)
            r["where"] = rule_name(path, i, r)
    except RuleError as e:
        raise RuleError("%s: %s" % (path if i is None else rule_name(path, i, rules[i]), e))
    return rules


def rule_name(path, i, r):
    rid = r.get("id") if isinstance(r, dict) else None
    return "%s: rule %s" % (path, "'%s'" % rid if isinstance(rid, str) else "#%d" % (i + 1))


def check_rule(r):
    lo, hi = llvm_range(r)
    if lo > hi:
        raise RuleError("llvm: min %d is above max %d" % (lo, hi))
    op = r.get("requires_operand")
    if op is not None and op not in OPERAND_FUNCTIONS:
        raise RuleError("requires_operand: unknown function '%s'" % op)
    if r.get("constant_time") and "ct" not in r["oracle"]:
        raise RuleError("constant_time needs the oracle 'ct'")
    if r["action"] in REWRITES:
        emit_call(r["replace"])


LINK_METHODS_DONE = ("wrap",)


def check_link_rule(r, base):
    """Checks of a link rule beyond the schema; reads its files (kept in r["files"])."""
    syms = r["match"]["symbols"]
    r["files"] = {}

    def read(rel, what):
        p = os.path.join(base, rel)
        try:
            with open(p, encoding="utf-8") as f:
                text = f.read()
        except OSError:
            raise RuleError("%s: file %s not found next to the rule file" % (what, rel))
        r["files"][rel] = text
        return text
    if r["action"] != "replace":
        return
    rep = r["replace"]
    if rep["method"] not in LINK_METHODS_DONE:
        raise RuleError("replace.method: '%s' is not implemented (implemented: %s)" % (rep["method"], ", ".join(LINK_METHODS_DONE)))
    src = read(rep["source"], "replace.source")
    for s in syms:
        if not re.search(r"\b__wrap_%s\s*\(" % re.escape(s), src):
            raise RuleError("replace.source: %s does not define __wrap_%s" % (rep["source"], s))
    for f in rep.get("cflags", []):
        if f[len("-fno-builtin-"):] not in syms:
            raise RuleError("replace.cflags: %s names no symbol of the rule" % f)
    o = r["oracle"]
    read(o["source"], "oracle.source")
    checked = [c["symbol"] for c in o["checks"]]
    for s in checked:
        if checked.count(s) > 1:
            raise RuleError("oracle.checks: %s is checked twice" % s)
    if sorted(checked) != sorted(syms):
        raise RuleError("oracle.checks: must check exactly the symbols %s" % ", ".join(syms))


def compile_link(rules):
    """The link rules as the server applies them (core/server/src/extlink.rs does the same)."""
    out = []
    for r in rules:
        if r["layer"] != "link":
            continue
        c = {"id": r["id"], "action": r["action"], "symbols": r["match"]["symbols"], "when": r["when"]}
        if r["action"] == "replace":
            rep, o = r["replace"], r["oracle"]
            c["cflags"] = rep.get("cflags", [])
            c["ldflags"] = ["-Wl,--wrap=" + s for s in r["match"]["symbols"]]
            c["source"] = {"path": rep["source"], "sha256": sha256(r["files"][rep["source"]])}
            c["oracle"] = {"driver": o["driver"], "checks": o["checks"],
                           "source": {"path": o["source"], "sha256": sha256(r["files"][o["source"]])}}
        else:
            c["reason"] = r["reason"]
        out.append(c)
    return {"format": "automagicon-link", "version": 0, "rules": out}


def sha256(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def llvm_range(r):
    a = r.get("llvm", {})
    return a.get("min", 0), a.get("max", sys.maxsize)


def patterns(r):
    (kind, names), = r["match"].items()
    return [(kind, n) for n in names]


def load(paths):
    """All rules of the files, checked one by one and against each other."""
    with open(SCHEMA, encoding="utf-8") as f:
        schema = json.load(f)
    if not paths:
        raise RuleError("no rule files")
    rules = []
    for p in sorted(paths):
        rules += load_file(p, schema)
    ids, taken, wrapped = {}, {}, {}
    for r in rules:
        if r["id"] in ids:
            raise RuleError("%s: the id is already used in %s" % (r["where"], ids[r["id"]]))
        ids[r["id"]] = r["where"]
        if r["layer"] == "link":
            # two replacements of one symbol could never be enabled together
            for s in r["match"]["symbols"] if r["action"] == "replace" else []:
                if s in wrapped:
                    raise RuleError("%s: symbol '%s' is already replaced by %s" % (r["where"], s, wrapped[s]))
                wrapped[s] = r["where"]
            continue
        # The winner of a name is decided by the match strings alone (exact, then longest
        # prefix), so no string may appear twice for the same LLVM, in either kind.
        for _, n in patterns(r):
            for o in taken.setdefault(n, []):
                (a, b), (c, d) = llvm_range(r), llvm_range(o)
                if a <= d and c <= b:
                    raise RuleError("%s: match '%s' is ambiguous: also in %s" % (r["where"], n, o["where"]))
            taken[n].append(r)
    return rules


def for_llvm(rules, major):
    """The ir rules that exist for this LLVM major."""
    return [r for r in rules if r["layer"] == "ir" and llvm_range(r)[0] <= major <= llvm_range(r)[1]]


def classify(rules, name):
    """The rule that decides a name: exact match, else the longest prefix, else None."""
    best = None
    for r in rules:
        for kind, n in patterns(r):
            if kind == "exact" and n == name:
                return r
            if kind == "prefix" and name.startswith(n) and (best is None or len(n) > best[0]):
                best = (len(n), r)
    return best[1] if best else None


# ---- C++ tables ------------------------------------------------------------------------
def emit_call(rep):
    """C++ lambda for a 'replace' object. The pass itself checks 'helpers': the function may
    link only those, and each must be in the bitcode."""
    fn = rep["function"]
    if fn not in FUNCTIONS:
        raise RuleError("replace: unknown function '%s'" % fn)
    args = dict(rep.get("args", {}))
    split = args.pop(SPLIT, None)
    cxx = []
    for name, values in FUNCTIONS[fn].items():
        if name not in args:
            raise RuleError("replace: %s needs the argument '%s'" % (fn, name))
        v = args.pop(name)
        if isinstance(v, (bool, dict, list)) or v not in values:
            raise RuleError("replace: %s: %s is not one of %s" % (name, json.dumps(v), ", ".join(map(str, values))))
        cxx.append(values[v])
    if args:
        raise RuleError("replace: %s has no argument '%s'" % (fn, sorted(args)[0]))
    body = "return %s(%s);" % (fn, ", ".join(["X"] + cxx))
    if split is not None:
        m = SPLIT_RE.fullmatch(split) if isinstance(split, str) else None
        if not m:
            raise RuleError("replace: %s must be an llvm.x86.* name" % SPLIT)
        body = "if (Value *R = trySplit(X, Intrinsic::%s)) return R; %s" % (m.group(1).replace(".", "_"), body)
    return "[](Ctx &X) -> Value * { %s }" % body


def cstr(s):
    return '"%s"' % s.replace("\\", "\\\\").replace('"', '\\"')


ACTIONS = {"native": "Native", "error": "Error", "opt-in": "OptIn", "lower": "Lower"}


def generate(rules, major):
    rows = {"exact": [], "prefix": []}
    for r in for_llvm(rules, major):
        opt = r.get("opt_in", {})
        tail = ", ".join([
            "Action::" + ACTIONS[r["action"]], cstr(r["requires"]),
            cstr(r["requires_narrow"]) if "requires_narrow" in r else "nullptr",
            r.get("requires_operand", "nullptr"),
            cstr(opt.get("key", "")), cstr(opt.get("reason", r.get("reason", "")))])
        fn = emit_call(r["replace"]) if r["action"] in REWRITES else "nullptr"
        for kind, n in patterns(r):
            rows[kind].append((n, "    {%s, %s, %s,\n     %s, %s}," % (
                cstr(n), cstr(r["id"]), tail, fn, cstr(",".join(r.get("replace", {}).get("helpers", []))))))
    rows["exact"].sort()                                    # binary search
    rows["prefix"].sort(key=lambda x: (-len(x[0]), x[0]))   # the first match is the longest
    keys = sorted({r["opt_in"]["key"] for r in rules if r["layer"] == "ir" and "opt_in" in r})
    out = ["// Generated by tools/automagicon/automagicon.py from rules/*.automagicon for LLVM %d. Do not edit." % major]
    for kind, name in (("exact", "ExactRules"), ("prefix", "PrefixRules")):
        out += ["const Rule %s[] = {" % name] + [t for _, t in rows[kind]] + ["};"]
    out.append("const char *const OptInKeys = %s;" % cstr(", ".join(keys)))
    return "\n".join(out) + "\n"


def generate_asm(rules):
    """The table of swarog-as (asm/swarog-as.cpp)."""
    rows = sorted((n, "    {%s, %s, %s, %s, %s}," % tuple(map(cstr, (
        r["id"], n, r["requires"], r["replace"]["function"], ",".join(r["oracle"])))))
        for r in rules if r["layer"] == "asm" for n in r["match"]["mnemonics"])
    return "// Generated by tools/automagicon/automagicon.py from rules/*.automagicon. Do not edit.\n" + \
        "".join(t + "\n" for _, t in rows)


CPUID_FEATURES = dict(p.split("=") if "=" in p else (p, p) for p in """
    sse sse2 sse3 ssse3 sse4=sse4.1 sse42=sse4.2 sse4a popcnt aes pclmulqdq=pclmul sha sha512 sm3 sm4 avx avx2 fma f16c gfni
    vaes vpclmulqdq avx512f avx512vl avx512dq avx512bw avx512cd avx512ifma avx512vbmi avx512_vbmi2=avx512vbmi2
    avx512_bitalg=avx512bitalg avx512_vnni=avx512vnni avx512_vpopcntdq=avx512vpopcntdq avx512_vp2intersect=avx512vp2intersect
    avx512_fp16=avx512fp16 bf16=avx512bf16 avx_vnni=avxvnni avx_ifma=avxifma avx_ne_convert=avxneconvert
    avx_vnni_int8=avxvnniint8 avx_vnni_int16=avxvnniint16 bmi1=bmi bmi2 lzcnt movebe=movbe adoxadcx=adx rdrand=rdrnd rdseed
    amx_tile=amx-tile amx_int8=amx-int8 amx_bf16=amx-bf16 amx_fp16=amx-fp16""".split())
SETS_WITHOUT_CPUID = {"FMA4": "fma4", "XOP": "xop", "TBM": "tbm"}
YMM_SETS = {"AVX2", "AVX2GATHER", "VAES", "VPCLMULQDQ"}


def generate_needs(inventory):
    """What each instruction needs, for the instructions in assembly that no rule replaces."""
    with open(inventory, encoding="utf-8") as f:
        sets = json.load(f)["isa_sets"]
    rows, plain = {}, set()
    for name, s in sets.items():
        if name.startswith("APX") or "avx10" in s["cpuid"] or "avx512er" in s["cpuid"] or "avx512pf" in s["cpuid"]:
            continue
        need = [CPUID_FEATURES.get(c.split(".")[0]) for c in s["cpuid"].split() if c != "n/a"]
        if name in SETS_WITHOUT_CPUID:
            need = [SETS_WITHOUT_CPUID[name]]
        names = {c.split("_")[0].lower() for c in s["iclasses"]}
        if not need or None in need:
            if name.startswith(("I", "PENTIUM", "FAT", "X87", "LONGMODE", "CMOV", "MMX")):
                plain |= names
            continue
        evex = name.startswith("AVX512")
        w = re.search(r"_(128|256|512)N?$", name)
        for m in names:
            kind = 2 if evex else 1 if m.startswith("v") else 0
            rows.setdefault((m, kind), []).append((int(w.group(1)) if evex and w else 0, "+".join(need), name in YMM_SETS))
    out = []
    for (m, kind), l in rows.items():
        both = kind == 1 and len({y for _, _, y in l}) == 2     # xmm by an older set, ymm by a newer one
        out += [(m, kind, (256 if y else 128) if both else w, n) for w, n, y in l]
        if kind == 0 and m in plain:
            out.append((m, 0, 0, ""))
    return "// Generated by tools/automagicon/automagicon.py from matrix/x86/inventory.json. Do not edit.\n" + \
        "".join("    {%s, %d, %d, %s},\n" % (cstr(m), k, w, cstr(n)) for m, k, w, n in sorted(set(out)))


# ---- oracles -----------------------------------------------------------------------------
def test_names(script):
    """Test groups of run-tests.sh ('bmi') and groups/*.sh, and their equivalence tests ('bmi/tbm32')."""
    names, group = set(), None
    directory = os.path.join(os.path.dirname(os.path.abspath(script)), "groups")
    own = sorted(glob.glob(os.path.join(directory, "*.sh")))
    for path in [script] + [p for p in own if not p.endswith("-mutation.sh")]:
        with open(path, encoding="utf-8") as f:
            lines = f.readlines()
        for line in lines:
            m = re.match(r"run_(\w+)\(\) \{", line)
            if m:
                group = m.group(1)
                names.add(group)
            elif line.startswith("}"):
                group = None
            m = re.match(r"\s*(?:\w+=(?:\"[^\"]*\"|\S*) +)*(?:group_equiv|asm_test) (\w+) ", line)
            if m and group:
                names.add(group + "/" + m.group(1))
    return names


def check_helpers(rules, directory):
    """Every helper a rule names is defined in helpers/src, and every one defined is named."""
    defined = set()
    for name in sorted(os.listdir(directory)):
        with open(os.path.join(directory, name), encoding="utf-8") as f:
            defined |= set(re.findall(r"^(?:pub extern \"C\" fn |\w+!\()swarog_(\w+)", f.read(), re.M))
    named = set()
    for r in rules:
        for h in r.get("replace", {}).get("helpers", []) if r["layer"] == "ir" else []:
            if h not in defined:
                raise RuleError("%s: helper '%s' is not defined in helpers/src" % (r["where"], h))
            named.add(h)
    if defined - named:
        raise RuleError("helpers/src: no rule names " + ", ".join(sorted(defined - named)))


def check_oracles(rules, script):
    known = test_names(script)
    for r in rules:
        for o in r.get("oracle", []) if r["layer"] in ("ir", "asm") else []:
            if o not in known:
                raise RuleError("%s: oracle '%s' is not a test of %s" % (r["where"], o, os.path.basename(script)))


def cover(rules, major, oracle, ir):
    with open(ir, encoding="utf-8", errors="replace") as f:
        called = set(re.findall(r"call [^\n]*?@(llvm\.[A-Za-z0-9._]+)\(", f.read()))
        f.seek(0)
        text = f.read()
    # rules for instructions (docs/rules.md)
    called |= {n for n, rx in INSTRUCTIONS.items() if re.search(rx, text)}
    # generic intrinsics carry a type suffix in the IR (llvm.fma.v4f32)
    missing = [n for r in for_llvm(rules, major) if oracle in r.get("oracle", [])
               for _, n in patterns(r)
               # one tile cast per front end's vector type (clang <256 x i32>, Rust <1024 x i8>): either counts
               if n not in called and not any(c.startswith(re.sub(r"(cast\..*?)\.v\d+i\d+$", r"\1", n) + ".") for c in called
                                                 if not n.startswith("llvm.x86.") or n.endswith("itofp.round") or n.startswith("llvm.x86.cast."))]
    if missing:
        raise RuleError("oracle '%s' never calls: %s" % (oracle, " ".join(sorted(missing))))


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    g = sub.add_parser("generate")
    g.add_argument("--llvm", type=int, required=True)
    g.add_argument("-o", "--output")
    c = sub.add_parser("check")
    c.add_argument("--tests", required=True)
    v = sub.add_parser("cover")
    v.add_argument("--llvm", type=int, required=True)
    v.add_argument("--oracle", required=True)
    v.add_argument("--ir", required=True)
    s = sub.add_parser("asm")
    s.add_argument("-o", "--output")
    n = sub.add_parser("needs")
    n.add_argument("-o", "--output")
    k = sub.add_parser("link")
    k.add_argument("-o", "--output")
    for p in (g, c, v, k, s, n):
        p.add_argument("files", nargs="+")
    a = ap.parse_args(argv)
    try:
        rules = load(a.files) if a.cmd != "needs" else None
        if a.cmd in ("generate", "asm", "needs"):
            text = generate(rules, a.llvm) if a.cmd == "generate" else \
                generate_asm(rules) if a.cmd == "asm" else generate_needs(a.files[0])
            if a.output:
                with open(a.output, "w", encoding="utf-8") as f:
                    f.write(text)
            else:
                sys.stdout.write(text)
        elif a.cmd == "link":
            text = json.dumps(compile_link(rules), indent=1, sort_keys=True) + "\n"
            if a.output:
                with open(a.output, "w", encoding="utf-8") as f:
                    f.write(text)
            else:
                sys.stdout.write(text)
        elif a.cmd == "check":
            check_oracles(rules, a.tests)
            check_helpers(rules, os.path.join(HERE, "..", "..", "helpers", "src"))
            print("automagicon: %d rules in %d files ok" % (len(rules), len(a.files)))
        else:
            cover(rules, a.llvm, a.oracle, a.ir)
    except RuleError as e:
        sys.exit("automagicon: %s" % e)


if __name__ == "__main__":
    main(sys.argv[1:])
