#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""SWARog Rust intrinsic matrix driver (one LLVM major at a time).

For every unit (family x oracle chip x chunk) and every target:
  rustc --emit=llvm-bc  ->  opt -passes=swarog-lower  ->  llc  ->  link C driver  ->  SDE
and compares the per-intrinsic hash with the native oracle build run under SDE.
Writes <out>/results-<llvm>.csv (one row per intrinsic x target).

All paths come from the environment, see README.md.
"""
import csv, os, re, subprocess, sys, time, shutil, threading
from concurrent.futures import ThreadPoolExecutor

E = os.environ
HERE = os.path.dirname(os.path.abspath(__file__))
SWAROG = os.path.dirname(HERE)
LLVM_MAJOR = E.get("LLVM_MAJOR", "18")
LLVM_BIN = E.get("LLVM_BIN", f"/usr/lib/llvm-{LLVM_MAJOR}/bin")
PLUGIN = E["SWAROG_PLUGIN"]
SDE = E["SDE"]
SDE32 = E.get("SDE32", SDE[:-2] if SDE.endswith("64") else SDE)
WORK = E["WORK"]
RUSTC = E["RUSTC"]                      # rustc whose LLVM major == LLVM_MAJOR
TARGETS = E.get("TARGETS", "core2,x86-64,ivybridge,haswell,pentium-m").split(",")
JOBS = int(E.get("JOBS", "2"))
GATE = E.get("GATE_CMD", "")           # e.g. a script that exits non-zero while heavy work is not allowed
UNIT_RE = re.compile(E.get("UNITS", ".*"))
OUT = E.get("OUT", os.path.join(HERE, "out"))
LIB32 = E.get("LIB32", "/usr/lib32")
CHECKISA = os.path.join(SWAROG, "tools", "check-isa.sh")
SCAN = os.path.join(SWAROG, "tools", "scan-asm.sh")

CHIP_FLAG = {"p4": "-p4", "mrm": "-mrm", "nhm": "-nhm", "wsm": "-wsm", "ivb": "-ivb", "hsw": "-hsw",
             "bdw": "-bdw", "skx": "-skx", "cpx": "-cpx", "icx": "-icx", "tgl": "-tgl", "spr": "-spr",
             "adl": "-adl", "srf": "-srf", "glm": "-glm", "skl": "-skl"}
CHIP_CPU = {"p4": "x86-64", "mrm": "core2", "nhm": "nehalem", "wsm": "westmere", "ivb": "ivybridge",
            "hsw": "haswell", "bdw": "broadwell", "skx": "skylake-avx512", "cpx": "cooperlake",
            "icx": "icelake-server", "tgl": "tigerlake", "spr": "sapphirerapids", "adl": "alderlake",
            "srf": "sierraforest", "glm": "goldmont", "skl": "skylake"}
BASE = {"sse", "sse2", "fxsr"}
T_FEATS = {
    "x86-64": BASE,
    "pentium-m": BASE,
    "core2": BASE | {"sse3", "ssse3", "cmpxchg16b"},
}
T_FEATS["ivybridge"] = T_FEATS["core2"] | {"sse4.1", "sse4.2", "popcnt", "avx", "pclmulqdq", "aes", "f16c",
                                          "xsave", "rdrand"}
T_FEATS["haswell"] = T_FEATS["ivybridge"] | {"avx2", "fma", "bmi1", "bmi2", "lzcnt", "movbe", "rtm"}
TGT = {  # cpu -> (arch, sde chip flag, check-isa level)
    "core2": ("x86_64", "-mrm", "core2"), "x86-64": ("x86_64", "-p4p", "x86-64"),
    "ivybridge": ("x86_64", "-ivb", "ivb"), "haswell": ("x86_64", "-hsw", ""),
    "pentium-m": ("i686", "-p4", "pentium-m"),
}

glock = threading.Lock()

def log(*a):
    with glock:
        print(time.strftime("%H:%M:%S"), *a, flush=True)

def gate():
    if not GATE: return
    while subprocess.run(GATE, shell=True).returncode != 0:
        log("gate closed, sleeping")
        time.sleep(int(E.get("GATE_SLEEP", "60")))

def run(cmd, env=None, timeout=3600, cwd=None, inp=None):
    e = dict(E); e.update(env or {})
    e["TMPDIR"] = E.get("TMPDIR", WORK)
    try:
        p = subprocess.run(cmd, env=e, cwd=cwd, capture_output=True, text=True, timeout=timeout)
        return p.returncode, p.stdout, p.stderr
    except subprocess.TimeoutExpired as x:
        return 124, x.stdout.decode() if x.stdout else "", "TIMEOUT"

def tool(n): return os.path.join(LLVM_BIN, n)

def read_manifest(d):
    rows = []
    with open(os.path.join(d, "manifest.tsv")) as f:
        next(f)
        for l in f:
            p = l.rstrip("\n").split("\t")
            rows.append(dict(zip(["family", "unit", "intrinsic", "features", "chip", "gen", "reason"], p)))
    return rows

def out_sde(arch, chip, binpath, args, timeout=900):
    sde = SDE32 if arch == "i686" else SDE
    return run(["prlimit", "--core=0", "timeout", str(timeout), sde, chip, "--", binpath] + args,
               timeout=timeout + 30)

def run_bin(arch, chip, binpath, names_idx):
    """run all tests, restarting after crashes. returns {name: hash|status}"""
    res = {}
    start = 0
    restarts = 0
    total = len(names_idx)
    while start < total and restarts < 80:
        if chip == "native":
            rc, so, se = run(["prlimit", "--core=0", "timeout", "600", binpath, str(start)], timeout=630)
        else:
            rc, so, se = out_sde(arch, chip, binpath, [str(start)])
        for l in so.splitlines():
            p = l.split()
            if len(p) == 2: res[p[0]] = p[1]
        if rc == 0: return res
        # crashed: last started test is the culprit
        last = None
        for l in se.splitlines():
            m = re.match(r"^(\d+) (\S+)$", l)
            if m: last = (int(m.group(1)), m.group(2))
        why = "CRASH"
        if re.search(r"not valid for specified chip|illegal instruction|SIGILL|Illegal", se, re.I) or rc in (132, -4):
            why = "SIGILL"
        if last is None:
            res["__rc"] = f"{why}:rc={rc}"; return res
        if last[1] in res:     # crash after printing: mark next one
            nxt = last[0] + 1
            start = nxt; restarts += 1; continue
        res[last[1]] = f"{why}:rc={rc}"
        start = last[0] + 1; restarts += 1
    return res

def link(arch, o, drv, binpath, cwd):
    if arch == "i686":
        dobj = binpath + ".drv.o"
        r = run([tool("clang"), "-m32", "-O1", "-ffreestanding", "-fno-builtin", "-c", drv, "-o", dobj])
        if r[0]: return r[2][:400]
        sobj = os.path.join(cwd, "start32.o")
        if not os.path.exists(sobj):
            r = run([tool("clang"), "-m32", "-c", os.path.join(SWAROG, "test", "start32.s"), "-o", sobj])
            if r[0]: return r[2][:400]
        r = run(["ld", "-m", "elf_i386", "-dynamic-linker", "/lib32/ld-linux.so.2", dobj, o, sobj,
                 f"{LIB32}/libc.so.6", f"{LIB32}/libm.so.6", f"{LIB32}/libgcc_s.so.1", "-o", binpath])
        return r[2][:600] if r[0] else None
    r = run([tool("clang"), "-O1", "-fno-builtin", drv, o, "-lm", "-o", binpath])
    return r[2][:600] if r[0] else None

def llc(bc, cpu, o):
    r = run([tool("llc"), "-O2", f"-mcpu={cpu}", "-filetype=obj", "-relocation-model=pic", bc, "-o", o])
    return r[0], r[2]

def has_swarog_helpers(bc):
    # not cached: the same path is rewritten for every target
    r = run([tool("llvm-nm") if os.path.exists(tool("llvm-nm")) else "nm", "--defined-only", bc])
    return bool(re.search(r" [TtWw] swarog\.", r[1]))

def extract(bc, out, names, delete):
    # keeping a subset: also keep the pass's internal helpers (swarog.fma.f32, swarog.aes.*, ...),
    # or llvm-extract turns them into declarations and the link fails
    # (llvm-extract fails if a --rfunc pattern matches nothing, so pass it only when helpers exist)
    keep = [] if delete or not has_swarog_helpers(bc) else ["--rfunc=^swarog\\."]
    args = [tool("llvm-extract")] + (["--delete"] if delete else []) + [f"--func={n}" for n in names] + keep + [bc, "-o", out]
    r = run(args)
    return r[0] == 0

FAILRE = re.compile(r"swarog: cannot lower (llvm\.x86\.\S+) in function (\S+?)(?: \(via [^)]*\))?: (.*) \(target (\S+)\)")

def present_tests(bc):
    r = run([tool("llvm-nm") if os.path.exists(tool("llvm-nm")) else "nm", "-g", "--defined-only", bc])
    return set(re.findall(r" T (t_\S+)", r[1]))

def llc_isolate(bc, cpu, names, wd, tag):
    """llc the module; on failure bisect which t_ functions break it. returns (ok_names, {name: msg})"""
    bad = {}
    def ok(sub):
        if len(sub) == len(names):
            b = bc
        else:
            b = os.path.join(wd, f"{tag}.sub.bc")
            if not extract(bc, b, sub, False): return False
        rc, err = llc(b, cpu, os.path.join(wd, f"{tag}.sub.o"))
        if rc: ok.last = err.strip().splitlines()[-1][:200] if err.strip() else "llc failed"
        return rc == 0
    ok.last = ""
    def rec(sub):
        if not sub: return []
        if ok(sub): return list(sub)
        if len(sub) == 1:
            bad[sub[0]] = ok.last; return []
        h = len(sub) // 2
        return rec(sub[:h]) + rec(sub[h:])
    good = rec(list(names))
    return good, bad

def classify(msg):
    if "never lowered" in msg or "opt-in" in msg: return "HARDERR"
    return "UNSUPPORTED"

def process(unit, tcpu, arch, adir, rows_u):
    """returns list of result dicts for this unit x target"""
    gate()
    wd = os.path.join(WORK, f"L{LLVM_MAJOR}", arch, unit)
    os.makedirs(wd, exist_ok=True)
    res = []
    def add(r, status, detail=""):
        res.append(dict(llvm_major=LLVM_MAJOR, family=r["family"], unit=unit, intrinsic=r["intrinsic"],
                        features=r["features"], target=tcpu, arch=arch, status=status, detail=detail))
    def addall(status, detail):
        for r in rows_u: add(r, status, detail)
    bc = os.path.join(wd, "unit.bc")
    if not os.path.exists(bc):
        addall("RUSTC-ERROR", "rustc failed: " + open(os.path.join(wd, "rustc.err")).read()[:300] if os.path.exists(os.path.join(wd, "rustc.err")) else "no bc")
        return res
    tests = {r["intrinsic"]: r for r in rows_u}
    gone = {}                      # intrinsic -> (status, detail)
    present = present_tests(bc)
    for n, r in tests.items():
        if "t_" + n not in present: gone[n] = ("RUSTC-REJECT", "removed: rustc rejected the generated call")
    cur = bc
    tdir = os.path.join(wd, tcpu); os.makedirs(tdir, exist_ok=True)
    penv = {"SWAROG_TARGET_CPU": tcpu}
    for it in range(5):
        out = os.path.join(tdir, f"lowered{it}.bc")
        rc, _, err = run([tool("opt"), f"-load-pass-plugin={PLUGIN}", "-passes=swarog-lower", cur, "-o", out], env=penv)
        if rc == 0: cur = out; break
        found = {}
        for m in FAILRE.finditer(err):
            fn = m.group(2)
            fn = fn.split()[0]
            found.setdefault(fn, (m.group(1), m.group(3)))
        if not found:
            fm = re.search(r"LLVM ERROR: (swarog: [^\n]*)", err)
            if not fm:
                addall("PLUGIN-CRASH", (err.strip().splitlines() or ["?"])[-1][:200]); return res
            # report_fatal_error inside the pass (no per-function diagnostics): bisect to the culprits
            def opt_ok(fns):
                b = os.path.join(tdir, "bis.bc")
                if not extract(cur, b, fns, False): return True, ""
                r2 = run([tool("opt"), f"-load-pass-plugin={PLUGIN}", "-passes=swarog-lower", b, "-o", os.devnull], env=penv)
                mm = re.search(r"LLVM ERROR: (swarog: [^\n]*)", r2[2])
                return r2[0] == 0, (mm.group(1) if mm else r2[2][-150:])
            def bis(fns):
                if not fns: return
                okk, msg = opt_ok(fns)
                if okk: return
                if len(fns) == 1:
                    found[fns[0]] = ("fatal", msg + " [report_fatal_error: aborts the whole module]"); return
                h = len(fns) // 2
                bis(fns[:h]); bis(fns[h:])
            bis(sorted(present_tests(cur)))
            if not found:
                addall("PLUGIN-CRASH", fm.group(1)[:200]); return res
        names = []
        for fn, (intr, msg) in found.items():
            nm = fn[2:] if fn.startswith("t_") else fn
            if nm in tests:
                gone[nm] = (classify(msg), f"{intr}: {msg}"[:220]); names.append(fn)
            else:   # error in a helper: attribute by substring
                hit = [k for k in tests if k in fn]
                for k in hit: gone[k] = (classify(msg), f"{intr}: {msg}"[:220])
                names.append(fn)
        nxt = os.path.join(tdir, f"del{it}.bc")
        if not extract(cur, nxt, names, True):
            addall("PLUGIN-CRASH", "llvm-extract failed removing " + names[0]); return res
        cur = nxt
    else:
        addall("PLUGIN-CRASH", "too many pass iterations"); return res
    live = sorted(n for n in tests if n not in gone)
    cpu = tcpu
    drv = os.path.join(adir, unit + ".drv.c")
    bad_llc = {}
    binp = os.path.join(tdir, "bin")
    results = {}
    isa_msg = ""
    if live:
        pres = present_tests(cur)
        livefn = [("t_" + n) for n in live if ("t_" + n) in pres]
        good, bad = llc_isolate(cur, cpu, livefn, tdir, "llc")
        for fn, msg in bad.items(): bad_llc[fn[2:]] = msg
        if bad:
            b2 = os.path.join(tdir, "final.bc")
            if good and extract(cur, b2, good, False): cur = b2
            else: good = []
        if good:
            o = os.path.join(tdir, "unit.o")
            rc, e2 = llc(cur, cpu, o)
            le = link(arch, o, drv, binp, wd)
            if le:
                for n in live: bad_llc.setdefault(n, "link: " + le.replace("\n", " ")[:200])
            else:
                results = run_bin(arch, TGT[tcpu][1], binp, good)
                # ISA conformance
                lvl = TGT[tcpu][2]
                scan = run([SCAN, "bin", binp, "--cpu", tcpu], env={"SDE_DIR": os.path.dirname(SDE)})
                open(os.path.join(tdir, "scan.txt"), "w").write(scan[1] + scan[2])
                isa_bad = scan[0] != 0
                if lvl:
                    c = run([CHECKISA, binp, lvl])
                    open(os.path.join(tdir, "isa.txt"), "w").write(c[1] + c[2])
                    isa_bad = isa_bad or c[0] != 0
                if isa_bad:
                    isa_msg = "out-of-target instructions (see %s/scan.txt)" % tdir
                    syms = set(re.findall(r"\b(t_\w+)", scan[1] + scan[2]))
                    results["__isa_syms"] = {s[2:] for s in syms}
    # oracle
    ores = {}
    ofile = os.path.join(wd, "oracle.txt")
    if os.path.exists(ofile):
        for l in open(ofile):
            p = l.split()
            if len(p) == 2: ores[p[0]] = p[1]
    chip = rows_u[0]["chip"]
    isa_syms = results.pop("__isa_syms", set()) if results else set()
    rcflag = results.pop("__rc", None) if results else None
    for n, r in tests.items():
        feats = set(f for f in r["features"].split(",") if f)
        if n in gone: add(r, *gone[n]); continue
        if n in bad_llc: add(r, "LLC-ERROR", bad_llc[n]); continue
        h = results.get(n)
        if h is None:
            add(r, "CRASH", rcflag or "no output"); continue
        if h.startswith(("CRASH", "SIGILL")):
            add(r, h.split(":")[0], h); continue
        native = feats <= T_FEATS[tcpu]
        if n in isa_syms:
            add(r, "ISA-BAD", "out-of-target instruction in t_" + n); continue
        if chip == "special":
            add(r, "RAN-NATIVE" if native else "RAN", f"hash {h} (not compared: machine/state dependent)"); continue
        if chip == "none":
            add(r, "COMPILED", f"no SDE chip for {r['features']}; ran=hash {h}" if False else "no oracle (AMD-only feature); ran"); continue
        oh = ores.get(n)
        if oh is None: add(r, "NOORACLE", "oracle run produced no hash"); continue
        if oh != h: add(r, "MISMATCH", f"got {h} want {oh}"); continue
        add(r, "NATIVE" if native else "OK", "")
    if isa_msg:
        log(f"  ISA findings in {unit}/{tcpu}: {isa_msg}")
    return res

def build_unit(unit, arch, adir):
    """rustc -> bc, oracle. idempotent."""
    wd = os.path.join(WORK, f"L{LLVM_MAJOR}", arch, unit)
    os.makedirs(wd, exist_ok=True)
    bc = os.path.join(wd, "unit.bc")
    src = os.path.join(adir, unit + ".rs")
    if not os.path.exists(bc):
        gate()
        for attempt in range(14):
            cmd = [RUSTC, "--edition", "2021", "--crate-type", "lib", "--emit=llvm-bc", "-C", "opt-level=2",
                   "-C", "codegen-units=1", "-Z", "merge-functions=disabled", "-C", "panic=abort", "-A", "warnings", "--crate-name", "u",
                   "-o", bc, src] + (["--target", "i686-unknown-linux-gnu"] if arch == "i686" else [])
            rc, so, se = run(cmd, env={"RUSTC_BOOTSTRAP": "1"})
            if rc == 0: break
            open(os.path.join(wd, "rustc.err"), "w").write(se)
            unk = set(re.findall(r"unknown feature `([^`]+)`", se))
            if unk:   # features that do not exist in this (older) rustc: drop them from #![feature(...)]
                s0 = open(src).read()
                def fix(mm):
                    return "#![feature(" + ",".join(x for x in mm.group(1).split(",") if x not in unk) + ")]"
                open(src, "w").write(re.sub(r"#!\[feature\(([^)]*)\)\]", fix, s0, count=1))
                continue
            # drop the offending test functions and retry
            bad = set(re.findall(r"(_[A-Za-z0-9_]+)::<", se)) | set(re.findall(r"`(_[a-z]\w+)`", se))
            lines = {int(m) for m in re.findall(r"u?[^\s:]*\.rs:(\d+):\d+", se)}
            s = open(src).read()
            parts = re.split(r"(?m)^(?=#\[target_feature|#\[inline\(never\)\])(?<!\]\n)", s)
            hdr, fns = parts[0], parts[1:]
            keep, dropped = [], []
            off = len(hdr.splitlines())
            cur = off
            for f in fns:
                n = len(f.splitlines())
                mm = re.search(r"fn t_(\w+)\(", f)
                if not mm: keep.append(("", f)); cur += n; continue
                nm = mm.group(1)
                hit = nm in bad or any(cur < ln <= cur + n for ln in lines)
                (dropped if hit else keep).append((nm, f)); cur += n
            if not dropped:
                return None, "rustc failed: " + se[:300]
            open(src, "w").write(hdr + "".join(f for _, f in keep))
            with open(os.path.join(adir, "rejected.txt"), "a") as rj:
                for nm, _ in dropped: rj.write(nm + "\n")
        else:
            return None, "rustc failed after retries"
        if not os.path.exists(bc): return None, "rustc produced no bitcode"
    return bc, None

def build_oracle(unit, arch, adir, chip):
    wd = os.path.join(WORK, f"L{LLVM_MAJOR}", arch, unit)
    ofile = os.path.join(wd, "oracle.txt")
    if os.path.exists(ofile): return
    if chip in ("special", "none"):
        open(ofile, "w").write(""); return
    gate()
    bc = os.path.join(wd, "unit.bc")
    present = sorted(present_tests(bc))
    o = os.path.join(wd, "oracle.o")
    good, bad = llc_isolate(bc, CHIP_CPU[chip], present, wd, "orc")
    b2 = bc
    if bad:
        b2 = os.path.join(wd, "orc.final.bc"); extract(bc, b2, good, False)
    rc, e = llc(b2, CHIP_CPU[chip], o)
    binp = os.path.join(wd, "oracle.bin")
    le = link(arch, o, os.path.join(adir, unit + ".drv.c"), binp, wd)
    if le:
        open(ofile, "w").write(""); log("oracle link failed", unit, le[:100]); return
    r = run_bin(arch, "-p4p" if (chip == "p4" and arch == "x86_64") else CHIP_FLAG[chip], binp, good)
    with open(ofile, "w") as f:
        for k, v in r.items():
            if not k.startswith("__") and re.fullmatch(r"[0-9a-f]{16}", v): f.write(f"{k} {v}\n")

def main():
    os.makedirs(OUT, exist_ok=True)
    adirs = {"x86_64": E["GEN_X64"], "i686": E.get("GEN_I686", "")}
    manifests = {}
    for arch, d in adirs.items():
        if d and os.path.isdir(d): manifests[arch] = read_manifest(d)
    csvp = os.path.join(OUT, f"results-llvm{LLVM_MAJOR}.csv")
    cols = ["llvm_major", "family", "unit", "intrinsic", "features", "target", "arch", "status", "detail"]
    done = set()
    allrows = []
    if os.path.exists(csvp) and not E.get("FRESH"):
        for r in csv.DictReader(open(csvp)):
            allrows.append(r); done.add((r["arch"], r["unit"], r["target"]))
    lock = threading.Lock()
    def save():
        with lock, open(csvp, "w", newline="") as f:
            w = csv.DictWriter(f, cols); w.writeheader(); w.writerows(allrows)
    tasks = []
    for tcpu in TARGETS:
        arch = TGT[tcpu][0]
        if arch not in manifests: continue
        units = {}
        for r in manifests[arch]:
            if r["gen"] == "gen" and UNIT_RE.search(r["unit"]): units.setdefault(r["unit"], []).append(r)
        for u, rows_u in units.items():
            if (arch, u, tcpu) not in done: tasks.append((u, tcpu, arch, rows_u))
    # skipped intrinsics get SKIP rows once per target
    for tcpu in TARGETS:
        arch = TGT[tcpu][0]
        if arch not in manifests or ("skip", "", tcpu) in done: continue
        for r in manifests[arch]:
            if r["gen"] == "skip":
                allrows.append(dict(llvm_major=LLVM_MAJOR, family=r["family"], unit="-", intrinsic=r["intrinsic"],
                                    features=r["features"], target=tcpu, arch=arch, status="SKIP", detail=r["reason"]))
        done.add(("skip", "", tcpu))
    log(f"{len(tasks)} unit x target tasks, jobs={JOBS}")
    prepared = {}
    plock = threading.Lock()
    def work(t):
        u, tcpu, arch, rows_u = t
        key = (arch, u)
        with plock:
            if key not in prepared:
                bc, err = build_unit(u, arch, adirs[arch])
                if bc is None: prepared[key] = err
                else:
                    build_oracle(u, arch, adirs[arch], rows_u[0]["chip"]); prepared[key] = ""
        if prepared[key]:
            res = [dict(llvm_major=LLVM_MAJOR, family=r["family"], unit=u, intrinsic=r["intrinsic"], features=r["features"],
                        target=tcpu, arch=arch, status="RUSTC-ERROR", detail=prepared[key][:200]) for r in rows_u]
        else:
            # intrinsics rustc rejected are no longer in the manifest rows: handled in process()
            res = process(u, tcpu, arch, adirs[arch], rows_u)
        with lock:
            allrows.extend(res)
        save()
        c = {}
        for r in res: c[r["status"]] = c.get(r["status"], 0) + 1
        log(f"{u} / {tcpu}: {c}")
    with ThreadPoolExecutor(max_workers=JOBS) as ex:
        list(ex.map(work, tasks))
    save()

if __name__ == "__main__":
    main()
