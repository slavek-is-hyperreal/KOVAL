#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""doccheck: cross-check SWARog's classification table against the Intel
Intrinsics Guide data file.

Run as:  python3 -I plugins/swarog/tools/doccheck/doccheck.py [options]

Nothing from Intel or AMD is stored in the repository. The data file is
downloaded at run time into $SWAROG_DOC_CACHE (required; a directory outside
the repo) and its sha256 and version are printed in the report header.

Inputs (all by environment variable or option, no built-in machine paths):
  SWAROG_DOC_CACHE   cache directory for downloaded documents
  SWAROG_PLUGIN      built SWARogLower.so (for -swarog-list-table)
  OPT                opt binary (default: opt-18)
  CLANG              clang binary used to find its resource dir (default: clang-18)
  LLVM_INCLUDE       llvm include dir holding llvm/IR/IntrinsicsX86.td
                     (default: from $LLVM_CONFIG --includedir, else llvm-config-18)
  SWAROG_XED_DIR     optional: XED checkout (datafiles/) for the ISA-set column

Method (no compilation needed):
  * Intel guide XML  -> intrinsic name, CPUID flags, instruction mnemonics.
  * clang headers    -> _mm* name -> __builtin_ia32_* (transitively through
                        wrapper intrinsics and macros).
  * IntrinsicsX86.td -> __builtin_ia32_* -> llvm.x86.* name.
  * rule files       -> rules/*.automagicon (name -> rule, LLVM feature).
  * plugin           -> the semantics table (-swarog-list-table).
"""
import argparse
import fnmatch, collections, glob, hashlib, json, os, re, subprocess, sys, urllib.request
import xml.etree.ElementTree as ET

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "automagicon"))
sys.dont_write_bytecode = True
import automagicon  # noqa: E402

GUIDE_URL = ("https://www.intel.com/content/dam/develop/public/us/en/include/"
             "intrinsics-guide/data-latest.xml")
SDM_URL = "https://cdrdv2.intel.com/v1/dl/getContent/671200"
# AMD publishes the APM through docs.amd.com (Fluid Topics); the id is the
# publication id of "AMD64 Architecture Programmer's Manual, Volumes 1-5" (40332).
APM_URL = "https://docs.amd.com/api/khub/documents/SLs_hsYJwsu9rrIjE0rGxA/content"

# Intel CPUID flag (as the guide spells it) -> LLVM subtarget feature.
CPUID2LLVM = {
    "MMX": "mmx", "SSE": "sse", "SSE2": "sse2", "SSE3": "sse3", "SSSE3": "ssse3",
    "SSE4.1": "sse4.1", "SSE4.2": "sse4.2", "AVX": "avx", "AVX2": "avx2",
    "FMA": "fma", "F16C": "f16c", "BMI1": "bmi", "BMI2": "bmi2", "LZCNT": "lzcnt",
    "POPCNT": "popcnt", "CRC32": "crc32", "AES": "aes", "VAES": "vaes",
    "PCLMULQDQ": "pclmul", "VPCLMULQDQ": "vpclmulqdq", "SHA": "sha", "GFNI": "gfni",
    "ADX": "adx", "RTM": "rtm", "RDRAND": "rdrnd", "RDSEED": "rdseed",
    "FSGSBASE": "fsgsbase", "XSAVE": "xsave", "XSAVEOPT": "xsaveopt",
    "XSAVEC": "xsavec", "XSS": "xsaves", "FXSR": "fxsr", "MOVBE": "movbe",
    "CLFLUSHOPT": "clflushopt", "CLWB": "clwb", "CLDEMOTE": "cldemote",
    "RDTSCP": "rdtscp", "SERIALIZE": "serialize", "WAITPKG": "waitpkg",
    "ENQCMD": "enqcmd", "MOVDIRI": "movdiri", "MOVDIR64B": "movdir64b",
    "CET_SS": "shstk", "PKU": "pku", "SGX": "sgx", "WBNOINVD": "wbnoinvd",
    "TSXLDTRK": "tsxldtrk", "UINTR": "uintr", "KEYLOCKER": "kl",
    "KEYLOCKER_WIDE": "widekl", "AMX-TILE": "amx-tile", "AMX-INT8": "amx-int8",
    "AMX-BF16": "amx-bf16", "AMX-FP16": "amx-fp16", "AMX-COMPLEX": "amx-complex",
    "AVX512F": "avx512f", "AVX512VL": "avx512vl", "AVX512BW": "avx512bw",
    "AVX512DQ": "avx512dq", "AVX512CD": "avx512cd", "AVX512_VBMI": "avx512vbmi",
    "AVX512_VBMI2": "avx512vbmi2", "AVX512_VNNI": "avx512vnni",
    "AVX512_BITALG": "avx512bitalg", "AVX512VPOPCNTDQ": "avx512vpopcntdq",
    "AVX512IFMA52": "avx512ifma", "AVX512_BF16": "avx512bf16",
    "AVX512_FP16": "avx512fp16", "AVX512_VP2INTERSECT": "avx512vp2intersect",
    "AVX_VNNI": "avxvnni", "AVX_VNNI_INT8": "avxvnniint8",
    "AVX_VNNI_INT16": "avxvnniint16", "AVX_IFMA": "avxifma",
    "AVX_NE_CONVERT": "avxneconvert", "SHA512": "sha512", "SM3": "sm3", "SM4": "sm4",
    "RAO_INT": "raoint", "CMPCCXADD": "cmpccxadd", "PREFETCHI": "prefetchi",
    "PRFCHW": "prfchw", "USER_MSR": "usermsr", "RDPID": "rdpid", "MONITOR": "sse3",
    "INVPCID": "invpcid", "AVX512ER": "avx512er", "AVX512PF": "avx512pf",
}
# LLVM X86.td feature implications (direct edges; closure is computed).
IMPLIES = {
    "sse2": ["sse"], "sse3": ["sse2"], "ssse3": ["sse3"], "sse4.1": ["ssse3"],
    "sse4.2": ["sse4.1"], "avx": ["sse4.2"], "avx2": ["avx"], "fma": ["avx"],
    "f16c": ["avx"], "avx512f": ["avx2", "fma", "f16c"],
    "avx512bw": ["avx512f"], "avx512vl": ["avx512f"], "avx512dq": ["avx512f"],
    "avx512cd": ["avx512f"], "avx512vbmi": ["avx512bw"], "avx512vbmi2": ["avx512bw"],
    "avx512vnni": ["avx512f"], "avx512bitalg": ["avx512bw"],
    "avx512vpopcntdq": ["avx512f"], "avx512ifma": ["avx512f"],
    "avx512bf16": ["avx512bw"], "avx512fp16": ["avx512bw", "avx512dq", "avx512vl"],
    "avx512vp2intersect": ["avx512f"], "vaes": ["aes", "avx"],
    "vpclmulqdq": ["pclmul", "avx"], "gfni": ["sse2"], "aes": ["sse2"],
    "pclmul": ["sse2"], "sha": ["sse2"], "avxvnni": ["avx2"],
    "avxvnniint8": ["avx2"], "avxvnniint16": ["avx2"], "avxifma": ["avx2"],
    "avxneconvert": ["avx2"], "sha512": ["avx2"], "sm3": ["avx"], "sm4": ["avx2"],
    "widekl": ["kl"], "kl": ["sse2"], "xsaveopt": ["xsave"], "xsavec": ["xsave"],
    "xsaves": ["xsave"], "amx-int8": ["amx-tile"], "amx-bf16": ["amx-tile"],
    "amx-fp16": ["amx-tile"], "amx-complex": ["amx-tile"],
    "avx512er": ["avx512f"], "avx512pf": ["avx512f"],
}

# Non-EXACT names that are accepted, with the reason (checked by --check). A pattern is
# an fnmatch glob on the llvm.x86 name (without the "llvm.x86." prefix). Keep the
# reasons short and cite the document section; do not copy document text.
JUSTIFIED = [
    ("aesni.aes*.256", "the guide lists the EVEX form (VAES+AVX512VL); the VEX.256 form needs only "
     "VAES+AVX (SDM Vol. 2A AESENC/AESDEC opcode tables), which is what LLVM selects without AVX512VL"),
    ("pclmulqdq.256", "as above: VEX.256 VPCLMULQDQ needs VPCLMULQDQ+AVX (SDM Vol. 2B PCLMULQDQ)"),
    ("pclmulqdq.512", "the guide omits AVX512F; the EVEX.512 form needs it (SDM Vol. 2B PCLMULQDQ)"),
    ("vgf2p8*.128", "one LLVM intrinsic serves the legacy GFNI form and the masked EVEX form (the mask "
     "is a separate select); the guide entry of the masked form lists AVX512VL"),
    ("vgf2p8*.256", "as above: VEX.256 form needs GFNI+AVX (SDM Vol. 2A GF2P8AFFINEQB)"),
    ("vgf2p8*.512", "as above: EVEX.512 form; rule GFNI+AVX512F, the guide spelling differs only by the "
     "masked entry"),
    ("mmx.*", "MMX-register instructions added by SSE/SSE2/SSSE3: the rule also requires MMX "
     "(every such CPU has it; the guide lists only the newer flag)"),
    ("sse.cvtpd2pi", "MMX-register forms added by SSE2: rule SSE2+MMX"),
    ("sse.cvtpi2pd", "MMX-register forms added by SSE2: rule SSE2+MMX"),
    ("sse.cvttpd2pi", "MMX-register forms added by SSE2: rule SSE2+MMX"),
    ("sse.cmp.ss", "the guide maps _mm_cmp_ss (AVX) here; the same intrinsic backs _mm_cmpeq_ss etc. "
     "(SSE). Predicates >= 8 need AVX: enforced per call from the immediate (immFeature)"),
    ("sse2.cmp.sd", "as sse.cmp.ss (SSE2 / AVX by immediate)"),
    ("ptwrite*", "the guide gives no CPUID flag for PTWRITE"),
    ("sse42.crc32.*", "CPUID SSE4.2; LLVM 18 splits CRC32 into its own subtarget feature 'crc32' "
     "(selected only with it; every SSE4.2 CPU in LLVM has it), so the rule names that feature"),
    ("avx512.permvar.hi*", "AVX512BW or AVX512_FP16 (FP16 implies BW in LLVM): rule AVX512BW"),
    ("avx512.vpermi2var.hi*", "AVX512BW or AVX512_FP16 (FP16 implies BW in LLVM): rule AVX512BW"),
]


def justified(name):
    for pat, why in JUSTIFIED:
        if fnmatch.fnmatchcase(name, pat):
            return why
    return None
# AMD-only (or legacy) feature names: no Intel entry is expected.
AMD_ONLY = {"sse4a", "xop", "fma4", "tbm", "lwp", "3dnow", "3dnowa", "clzero",
            "mwaitx", "rdpru"}


def closure(feats):
    out, todo = set(), list(feats)
    while todo:
        f = todo.pop()
        if f and f not in out:
            out.add(f)
            todo.extend(IMPLIES.get(f, []))
    return out


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def fetch(url, dest):
    req = urllib.request.Request(url, headers={"User-Agent": "swarog-doccheck/1"})
    with urllib.request.urlopen(req, timeout=600) as r, open(dest + ".part", "wb") as o:
        while True:
            b = r.read(1 << 20)
            if not b:
                break
            o.write(b)
    os.replace(dest + ".part", dest)


def cache_dir():
    d = os.environ.get("SWAROG_DOC_CACHE")
    if not d:
        sys.exit("doccheck: set SWAROG_DOC_CACHE to a directory outside the repository")
    os.makedirs(d, exist_ok=True)
    return d


# --------------------------------------------------------------------------
def load_guide(path):
    root = ET.parse(path).getroot()
    recs = {}
    for e in root.iter("intrinsic"):
        name = e.attrib["name"]
        recs[name] = {
            "name": name,
            "tech": e.attrib.get("tech", ""),
            "cpuid": [c.text.strip() for c in e.findall("CPUID") if c.text],
            "insn": sorted({i.attrib.get("name", "") for i in e.findall("instruction")} - {""}),
            "xed": sorted({i.attrib.get("xed", "") for i in e.findall("instruction")} - {""}),
            "header": (e.findtext("header") or "").strip(),
            "operation": (e.findtext("operation") or ""),
        }
    return root.attrib, recs


def strip_comments(t):
    t = re.sub(r"/\*.*?\*/", " ", t, flags=re.S)
    return re.sub(r"//[^\n]*", " ", t)


def parse_headers(incdir):
    """name -> set of identifiers referenced in its definition."""
    defs = collections.defaultdict(set)
    ident = re.compile(r"[A-Za-z_][A-Za-z_0-9]*")
    for fn in sorted(os.listdir(incdir)):
        if not fn.endswith(".h") or ("intrin" not in fn and fn not in ("mm3dnow.h", "cpuid.h")):
            continue
        t = strip_comments(open(os.path.join(incdir, fn), errors="replace").read())
        # macros (with continuation lines)
        t2 = t.replace("\\\n", " ")
        for m in re.finditer(r"^[ \t]*#[ \t]*define[ \t]+(_\w+)(\([^)]*\))?[ \t]*([^\n]*)$", t2, re.M):
            defs[m.group(1)].update(ident.findall(m.group(3)))
        # function definitions
        for m in re.finditer(r"\b(_\w+)\s*\(([^;{}()]*(?:\([^()]*\)[^;{}()]*)*)\)\s*\{", t):
            name = m.group(1)
            if name.startswith("__builtin"):
                continue
            i, depth = m.end(), 1
            while i < len(t) and depth:
                depth += (t[i] == "{") - (t[i] == "}")
                i += 1
            defs[name].update(ident.findall(t[m.end():i]))
    return defs


def resolve_builtins(defs):
    memo = {}

    def go(n, stack):
        if n in memo:
            return memo[n]
        if n in stack:
            return set()
        out = set()
        for r in defs.get(n, ()):
            if r.startswith("__builtin_ia32_") or r.startswith("__builtin_"):
                out.add(r)
            elif r in defs and r != n:
                out |= go(r, stack | {n})
        memo[n] = out
        return out
    return {n: go(n, frozenset()) for n in defs}


def parse_td(path):
    t = open(path).read()
    b2l = collections.defaultdict(set)
    for m in re.finditer(r'def\s+int_x86_(\w+)\s*:\s*ClangBuiltin<"(\w+)">', t):
        b2l[m.group(2)].add(m.group(1).replace("_", "."))
    allnames = {m.group(1).replace("_", ".") for m in re.finditer(r"def\s+int_x86_(\w+)\s*:", t)}
    return b2l, allnames


def load_rules(directory):
    return automagicon.load(glob.glob(os.path.join(directory, "*.automagicon")))


def classify(name, rules):
    """The rule of an llvm.x86.* name (given without that prefix)."""
    r = automagicon.classify(rules, "llvm.x86." + name)
    return r and {"id": r["id"], "action": r["action"], "feature": r["requires"]}


def get_table(args):
    if args.table_file:
        return [l.strip() for l in open(args.table_file) if l.strip()]
    plugin = args.plugin or os.environ.get("SWAROG_PLUGIN")
    if not plugin:
        sys.exit("doccheck: set SWAROG_PLUGIN (or --plugin / --table-file)")
    opt = os.environ.get("OPT", "opt-18")
    r = subprocess.run([opt, "-load-pass-plugin=" + plugin, "-passes=swarog-lower",
                        "-swarog-list-table", "-disable-output", "-"],
                       input=b"define void @f(){ret void}\n", capture_output=True, check=True)
    out = (r.stdout + r.stderr).decode()
    return [l.split("swarog-table:")[1].strip() for l in out.splitlines() if "swarog-table:" in l]


def get_features(args):
    """llvm.x86 name -> feature spec, as the plugin decides it (-swarog-list-features).
    None if the plugin is unavailable (then "requires" of the rule files is used, without
    the refinement for narrow forms)."""
    if args.table_file:
        return None
    plugin = args.plugin or os.environ.get("SWAROG_PLUGIN")
    if not plugin:
        return None
    opt = os.environ.get("OPT", "opt-18")
    r = subprocess.run([opt, "-load-pass-plugin=" + plugin, "-passes=swarog-lower",
                        "-swarog-list-features", "-disable-output", "-"],
                       input=b"define void @f(){ret void}\n", capture_output=True)
    out = (r.stdout + r.stderr).decode()
    feats = {}
    for l in out.splitlines():
        if l.startswith("swarog-feature: "):
            _, n, _cls, spec = l.split(" ", 3)
            feats[n] = "" if spec == "-" else spec
    return feats or None


def xed_sets(xdir):
    d = os.path.join(xdir, "datafiles")
    res = collections.defaultdict(set)
    for root, _, files in os.walk(d):
        if "apx" in root or "avx10" in root:
            continue
        for f in files:
            if not f.endswith(".txt"):
                continue
            ic = ext = iset = None
            for line in open(os.path.join(root, f), errors="replace"):
                m = re.match(r"\s*(ICLASS|EXTENSION|ISA_SET)\s*:\s*(\S+)", line)
                if not m:
                    continue
                k, v = m.groups()
                if k == "ICLASS":
                    ic, ext, iset = v, None, None
                elif ic:
                    if k == "EXTENSION":
                        ext = v
                    else:
                        iset = v
                    res[ic].add(iset or ext or "")
    return res


def relation(rule_feat, cpuid):
    """Compare the rule's feature spec ("a", "a+b", alternatives "a+b|c") to Intel's
    CPUID set.  Returns ('EXACT'|'RULE-WEAKER'|'RULE-STRONGER'|'DIFFERENT'|'UNMAPPED', detail);
    with alternatives, EXACT if any alternative is exact, else the first one's relation."""
    alts = (rule_feat or "").split("|")
    if len(alts) > 1:
        rels = [relation1(a, cpuid) for a in alts]
        for r in rels:
            if r[0] == "EXACT":
                return r
        return rels[0]
    return relation1(rule_feat, cpuid)


def relation1(rule_feat, cpuid):
    need = []
    for c in cpuid:
        f = CPUID2LLVM.get(c)
        if f is None:
            return "UNMAPPED", c
        need.append(f)
    nc, rc = closure(need), closure(rule_feat.split("+")) if rule_feat else set()
    if nc == rc:
        return "EXACT", ""
    if nc <= rc:
        return "RULE-STRONGER", ",".join(sorted(rc - nc))
    if rc <= nc:
        return "RULE-WEAKER", ",".join(sorted(nc - rc))
    return "DIFFERENT", "rule-only=%s doc-only=%s" % (",".join(sorted(rc - nc)), ",".join(sorted(nc - rc)))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--fetch", action="store_true", help="download data-latest.xml into the cache if missing")
    ap.add_argument("--fetch-pdfs", action="store_true", help="also download the SDM and APM PDFs into the cache and print sha256")
    ap.add_argument("--refresh", action="store_true", help="re-download even if cached")
    ap.add_argument("--plugin")
    ap.add_argument("--table-file", help="file with one table key per line (instead of running opt)")
    ap.add_argument("--rules", default=os.path.join(HERE, "..", "..", "rules"), help="directory of the .automagicon files")
    ap.add_argument("--details", nargs="?", const="most", help="list every non-EXACT llvm name ('all' includes the avx512 prefix)")
    ap.add_argument("--json", help="write the full result as JSON (put it in the cache dir, not the repo)")
    ap.add_argument("--check", action="store_true",
                    help="exit 1 unless the table has no FEATURE-MISMATCH and every non-EXACT "
                         "reachable name is in the JUSTIFIED list (prints the offenders)")
    ap.add_argument("--show", metavar="INTRINSIC", help="print the guide's operation text for one intrinsic to stdout and exit (never stored)")
    a = ap.parse_args()

    cache = cache_dir()
    xml = os.path.join(cache, "data-latest.xml")
    if a.fetch or a.refresh or not os.path.exists(xml):
        if os.path.exists(xml) and not a.refresh:
            pass
        else:
            fetch(GUIDE_URL, xml)
    if a.fetch_pdfs:
        for url, fn in ((SDM_URL, "sdm.pdf"), (APM_URL, "apm.pdf")):
            p = os.path.join(cache, fn)
            if a.refresh or not os.path.exists(p):
                fetch(url, p)
            print("%s sha256 %s  <- %s" % (fn, sha256(p), url))
    gattr, guide = load_guide(xml)
    if a.show:
        r = guide.get(a.show)
        if not r:
            sys.exit("no such intrinsic")
        print(r["name"], r["cpuid"], r["insn"])
        print(r["operation"])
        return
    gsha = sha256(xml)

    clang = os.environ.get("CLANG", "clang-18")
    res = subprocess.run([clang, "-print-resource-dir"], capture_output=True, text=True, check=True).stdout.strip()
    incdir = os.path.join(res, "include")
    llvm_inc = os.environ.get("LLVM_INCLUDE") or subprocess.run(
        [os.environ.get("LLVM_CONFIG", "llvm-config-18"), "--includedir"], capture_output=True, text=True, check=True).stdout.strip()
    b2l, td_all = parse_td(os.path.join(llvm_inc, "llvm", "IR", "IntrinsicsX86.td"))
    defs = parse_headers(incdir)
    d2b = resolve_builtins(defs)
    rules = load_rules(a.rules)
    table = get_table(a)
    pfeat = get_features(a)

    def feat_of(name, rule):
        if pfeat is not None and name in pfeat:
            return pfeat[name]
        return rule["feature"] if rule else ""
    xed = xed_sets(os.environ["SWAROG_XED_DIR"]) if os.environ.get("SWAROG_XED_DIR") else {}

    # intrinsic -> llvm names
    i2l = {}
    for n in guide:
        ls = set()
        for b in d2b.get(n, ()):
            got = b2l.get(b, set())
            if not got:
                # a few intrinsics (rdtscp, xbegin...) have no ClangBuiltin<> in the
                # .td; clang's CodeGen picks them by the builtin's own name.
                cand = b[len("__builtin_ia32_"):].replace("_", ".") if b.startswith("__builtin_ia32_") else ""
                got = {cand} if cand in td_all else set()
            ls |= got
        if ls:
            i2l[n] = ls
    l2i = collections.defaultdict(list)
    for n, ls in i2l.items():
        for l in ls:
            l2i[l].append(n)

    out = {"guide": {"version": gattr.get("version"), "date": gattr.get("date"),
                     "sha256": gsha, "url": GUIDE_URL, "intrinsics": len(guide)},
           "table": [], "no_doc": [], "unlisted": [], "rules_all": []}

    def tuples(names):
        c = collections.Counter(tuple(guide[n]["cpuid"]) for n in names)
        return c

    mism = 0
    for k in table:
        rule = classify(k, rules)
        names = sorted(l2i.get(k, []))
        e = {"key": k, "rule_id": rule["id"] if rule else None,
             "rule_action": rule["action"] if rule else None,
             "rule_feature": feat_of(k, rule) if rule else None,
             "intel": names}
        if not names:
            e["verdict"] = "NO-DOC"
            e["amd_only_candidate"] = bool(rule and rule["feature"] in AMD_ONLY)
            out["no_doc"].append(e)
        else:
            tp = tuples(names)
            rels = [(relation(feat_of(k, rule), list(t)), t, n) for t, n in tp.items()]
            e["cpuid"] = ["+".join(t) for t in tp]
            e["insn"] = sorted({i for n in names for i in guide[n]["insn"]})
            e["xed"] = sorted({s for i in e["insn"] for s in xed.get(i, ())})
            if any(r[0][0] == "EXACT" for r in rels):
                e["verdict"] = "OK"
            elif justified(k):
                e["verdict"] = "OK-JUSTIFIED"
                e["relation"] = [r[0][0] + (":" + r[0][1] if r[0][1] else "") for r in rels]
            else:
                e["verdict"] = "FEATURE-MISMATCH"
                e["relation"] = [r[0][0] + (":" + r[0][1] if r[0][1] else "") for r in rels]
                mism += 1
        out["table"].append(e)

    # every llvm.x86 name reachable from the guide: rule vs CPUID (not only the table)
    tset = set(table)
    byrule = collections.defaultdict(lambda: {"rel": collections.Counter(), "names": 0, "cpuid": collections.Counter()})
    for l, names in sorted(l2i.items()):
        rule = classify(l, rules)
        tp = tuples(names)
        rels = [relation(feat_of(l, rule), list(t))[0] for t in tp]
        v = "EXACT" if "EXACT" in rels else rels[0]
        pk = rule["id"] if rule else "(no rule)"
        b = byrule[pk]
        b["names"] += 1
        b["rel"][v] += 1
        b["feature"] = rule["feature"] if rule else None
        b["action"] = rule["action"] if rule else None
        if v != "EXACT":
            for t, n in tp.items():
                b["cpuid"]["+".join(t)] += n
        out["rules_all"].append({"key": l, "in_table": l in tset, "rule": pk, "relation": v,
                                 "rule_feature": feat_of(l, rule),
                                 "doc_cpuid": ["+".join(t) for t in tp], "intel": sorted(names)[:6]})
    out["by_rule"] = {k: {"names": v["names"], "rel": dict(v["rel"]), "feature": v["feature"],
                          "action": v["action"], "doc_cpuid_when_not_exact": dict(v["cpuid"])}
                      for k, v in sorted(byrule.items())}

    # unlisted: intrinsic has llvm.x86 names, none in the table
    un = collections.defaultdict(lambda: collections.Counter())
    for n, ls in sorted(i2l.items()):
        if ls & tset:
            continue
        rule = classify(sorted(ls)[0], rules)
        cl = rule["action"] if rule else "(no rule)"
        un["+".join(guide[n]["cpuid"]) or "(none)"][cl] += 1
    out["unlisted_by_cpuid"] = {k: dict(v) for k, v in sorted(un.items(), key=lambda kv: -sum(kv[1].values()))}
    out["intel_without_llvm_name"] = len([n for n in guide if n not in i2l])

    cnt = collections.Counter(e["verdict"] for e in out["table"])
    out["counts"] = {"table_entries": len(table), **cnt,
                     "unlisted_intrinsics": sum(sum(v.values()) for v in un.values())}

    # ---- text report ------------------------------------------------------
    P = print
    P("doccheck: Intel Intrinsics Guide version %s (%s), sha256 %s" % (gattr.get("version"), gattr.get("date"), gsha))
    P("source: %s" % GUIDE_URL)
    P("intrinsics in guide: %d; mapped to an llvm.x86 name: %d" % (len(guide), len(i2l)))
    P("table entries: %d  %s" % (len(table), dict(cnt)))
    P("\n== table entries ==")
    for e in out["table"]:
        if e["verdict"] == "NO-DOC":
            P("NO-DOC            %-28s rule=%s/%s%s" % (e["key"], e["rule_id"], e["rule_feature"],
                                                        "  (AMD-only candidate: see APM)" if e["amd_only_candidate"] else ""))
        else:
            P("%-17s %-28s rule=%s/%s  doc=%s  insn=%s%s" % (
                e["verdict"], e["key"], e["rule_id"], e["rule_feature"], ";".join(e["cpuid"]),
                ",".join(e["insn"]), ("  rel=" + ";".join(e["relation"])) if "relation" in e else ""))
    P("\n== all reachable llvm.x86 names, rule feature vs Intel CPUID (by rule id) ==")
    for k, v in out["by_rule"].items():
        P("%-18s feat=%-12s %-6s names=%-4d %s" % (k, v["feature"], v["action"], v["names"], v["rel"]))
    P("\n== UNLISTED-IN-SWAROG (intrinsics with an llvm.x86 name, no table entry), by CPUID ==")
    for k, v in out["unlisted_by_cpuid"].items():
        P("%-40s %5d  %s" % (k, sum(v.values()), v))
    if a.details:
        P("\n== non-EXACT names (rule feature vs Intel CPUID) ==")
        for r in out["rules_all"]:
            if r["relation"] != "EXACT" and (a.details == "all" or r["rule"] != "avx512"):
                P("%-13s %-30s rule=%s/%s doc=%s e.g. %s%s" % (r["relation"], r["key"], r["rule"], r["rule_feature"],
                                                           ";".join(r["doc_cpuid"]), ",".join(r["intel"][:2]),
                                                           "  [justified]" if justified(r["key"]) else ""))
    if a.json:
        json.dump(out, open(a.json, "w"), indent=1)
    if a.check:
        bad = [r for r in out["rules_all"] if r["relation"] != "EXACT" and not justified(r["key"])]
        P("\n== --check: feature source %s ==" % ("plugin -swarog-list-features" if pfeat else "rule files"))
        P("FEATURE-MISMATCH in the table: %d" % mism)
        P("non-EXACT reachable names: %d (justified %d, unjustified %d)" % (
            sum(1 for r in out["rules_all"] if r["relation"] != "EXACT"),
            sum(1 for r in out["rules_all"] if r["relation"] != "EXACT" and justified(r["key"])), len(bad)))
        for r in bad:
            P("UNJUSTIFIED %-13s %-30s rule=%s doc=%s" % (r["relation"], r["key"], r["rule_feature"],
                                                         ";".join(r["doc_cpuid"])))
        if mism or bad:
            sys.exit(1)


if __name__ == "__main__":
    main()
