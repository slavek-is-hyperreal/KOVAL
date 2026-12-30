#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""scan-asm: find hand-written assembly the SWARog IR pass cannot see.

  scan-asm.sh src <path>...            source scan (inline asm, .S/.s/.asm files, perlasm)
  scan-asm.sh bin <elf-or-object> --cpu <llvm-cpu> | --chip <XED-CHIP>
                                       binary scan: instructions outside the target

The binary scan is the final safety net: it disassembles with Intel XED (from
the SDE kit), and reports every instruction whose ISA set is not valid on the
target chip, with symbol, address and extension. Exit status: 0 = clean,
1 = findings, 2 = not checked (usage or tool error, a file that cannot be read,
an unknown chip, or nothing to look at: no instruction, no source file).
"""
import argparse, os, re, subprocess, sys

# XED comes from an Intel SDE kit: set XED to the xed64 binary, or SDE_DIR to the kit.
SDE = os.environ.get("SDE_DIR", "")
XED = os.environ.get("XED") or (os.path.join(SDE, "xed64") if SDE else "xed64")

# LLVM -mcpu name -> XED chip name (xed64 -chip-check-list).
CPU2CHIP = {
    "i386": "I386", "i486": "I486", "i586": "PENTIUM", "pentium": "PENTIUM",
    "pentium-mmx": "PENTIUMMMX", "pentiumpro": "PENTIUMPRO", "i686": "PENTIUMPRO",
    "pentium2": "PENTIUM2", "pentium3": "PENTIUM3", "pentium4": "PENTIUM4",
    "pentium-m": "PENTIUM4",  # no XED chip: P4 is the closest (SSE2, no SSE3)
    "x86-64": "PENTIUM4", "prescott": "P4PRESCOTT", "nocona": "P4PRESCOTT",
    "core2": "MEROM", "merom": "MEROM", "penryn": "PENRYN",
    "nehalem": "NEHALEM", "corei7": "NEHALEM", "westmere": "WESTMERE",
    "sandybridge": "SANDYBRIDGE", "corei7-avx": "SANDYBRIDGE",
    "ivybridge": "IVYBRIDGE", "core-avx-i": "IVYBRIDGE",
    "haswell": "HASWELL", "core-avx2": "HASWELL", "broadwell": "BROADWELL",
    "skylake": "SKYLAKE", "skylake-avx512": "SKYLAKE_SERVER", "icelake-server": "ICE_LAKE_SERVER",
    "alderlake": "ALDER_LAKE",
    "cascadelake": "CASCADE_LAKE", "cooperlake": "COOPER_LAKE",
    "bonnell": "BONNELL", "atom": "BONNELL", "silvermont": "SILVERMONT",
    "slm": "SILVERMONT", "goldmont": "GOLDMONT", "goldmont-plus": "GOLDMONT_PLUS",
    "tremont": "TREMONT", "sierraforest": "SIERRA_FOREST", "knl": "KNL", "k8": "PENTIUM4", "btver2": "AMD_K10",
    "bdver1": "AMD_BULLDOZER", "bdver2": "AMD_PILEDRIVER", "znver1": "AMD_ZEN",
    "znver2": "AMD_ZEN2",
}

# XED chips that predate RDTSCP (Intel Nehalem, AMD Family 10h). XED's own chip
# check rejects 0F 01 F9 on MEROM/PENTIUM4 too; this explicit list does not
# depend on XED's tables (and covers chips where they differ).
NO_RDTSCP = {"I86", "I86FP", "I186", "I186FP", "I286REAL", "I286", "I2186FP",
             "I386REAL", "I386", "I386FP", "I486REAL", "I486", "PENTIUMREAL",
             "PENTIUM", "QUARK", "PENTIUMMMXREAL", "PENTIUMMMX", "ALLREAL",
             "PENTIUMPRO", "PENTIUM2", "PENTIUM3", "PENTIUM4", "P4PRESCOTT",
             "P4PRESCOTT_NOLAHF", "P4PRESCOTT_VTX", "MEROM", "PENRYN", "PENRYN_E",
             "BONNELL", "SALTWELL"}

# ---------------------------------------------------------------- source scan
ASM_RE = re.compile(r'(?<![A-Za-z0-9_])(?:__asm__|__asm|asm)\s*(?:volatile|__volatile__|goto|inline|__inline__)?\s*(?:volatile|goto|inline)?\s*\(')
RUST_RE = re.compile(r'(?<![A-Za-z0-9_])(?:global_asm|asm|naked_asm)!\s*[\(\{\[]')
ASM_FILE_EXT = {".s", ".asm", ".nasm", ".masm", ".yasm"}
C_EXT = {".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hh", ".inc", ".cu", ".m", ".mm", ".rs"}
SKIP_DIRS = {".git", "node_modules", "target", "build", "__pycache__"}

def fail(msg):
    print(f"scan-asm: {msg}", file=sys.stderr)
    sys.exit(2)

def strip_comments(line):
    i = line.find("//")
    return line if i < 0 else line[:i]

def scan_sources(paths):
    findings = []  # (path, kind, count)
    errors = []
    looked = 0  # files read
    def unread(e):
        errors.append(f"{e.filename}: cannot read: {e.strerror}")
    def one(path):
        nonlocal looked
        ext = os.path.splitext(path)[1]
        low = ext.lower()
        if low in ASM_FILE_EXT or ext == ".S":
            try:
                n = sum(1 for l in open(path, errors="replace") if l.strip() and not l.lstrip().startswith(("#", ";", "//", "@")))
            except OSError as e:
                return unread(e)
            looked += 1
            findings.append((path, "asm-file", n))
        elif ext == ".pl" and re.search(r'(^|/)(crypto|perlasm)(/|$)', path):
            try:
                txt = open(path, errors="replace").read()
            except OSError as e:
                return unread(e)
            looked += 1
            n = len(re.findall(r'^\s*(?:&|\$code|\.text|\.globl|\.type)', txt, re.M))
            if n or "x86" in os.path.basename(path) or "asm" in txt[:4000]:
                findings.append((path, "perlasm", n))
        elif ext in C_EXT:
            try:
                lines = open(path, errors="replace").read().split("\n")
            except OSError as e:
                return unread(e)
            looked += 1
            n = 0
            first = None
            for i, l in enumerate(lines, 1):
                s = strip_comments(l)
                if ASM_RE.search(s) or (ext == ".rs" and RUST_RE.search(s)):
                    n += 1
                    first = first or i
            if n:
                findings.append((f"{path}:{first}", "inline-asm", n))
    for p in paths:
        before = looked, len(errors)
        if os.path.isdir(p):
            for root, dirs, files in os.walk(p, onerror=unread):
                dirs[:] = [d for d in dirs if d not in SKIP_DIRS]
                for f in sorted(files):
                    one(os.path.join(root, f))
        elif os.path.exists(p):
            one(p)
        else:
            errors.append(f"{p}: no such file or directory")
        if (looked, len(errors)) == before:
            errors.append(f"{p}: no source file to scan")
    return findings, errors

# ---------------------------------------------------------------- binary scan
XDIS = re.compile(r'^XDIS ([0-9a-fA-F]+):\s+(\S+)\s+(\S+)\s+(\S+)\s+([0-9A-Fa-f]+)\s+(.*)$')

def is_elf32(path):
    try:
        with open(path, "rb") as f:
            h = f.read(5)
    except OSError as e:
        fail(f"{path}: cannot read: {e.strerror}")
    if h[:4] != b"\x7fELF":
        fail(f"{path}: not an ELF file")
    return h[4] == 1

def xed(args):
    try:
        return subprocess.run([XED] + args, capture_output=True, text=True, errors="replace")
    except OSError as e:
        fail(f"cannot run {XED}: {e.strerror}")

def run(args):
    return xed(args).stdout

def chip_valid(cache, chip, bits, key, hexbytes):
    if key not in cache:
        out = run([f"-{bits}", "-chip-check", chip, "-d", hexbytes])
        cache[key] = "ERROR" not in out
    return cache[key]

def scan_binary(path, chip, allow, strict):
    bits = 32 if is_elf32(path) else 64
    if bits == 64:
        # A 64-bit ELF is long mode by construction; old XED chips (PENTIUM4)
        # predate it and would flag MOVSXD & co. The ISA extensions themselves
        # are still checked against the chip.
        allow = set(allow) | {"LONGMODE"}
    # XED rejects an unknown chip with an error that the checks below would read as "valid".
    if xed([f"-{bits}", "-chip-check", chip, "-d", "90"]).returncode != 0:
        fail(f"{path}: not checked: {XED} fails on chip {chip} (see xed64 -chip-check-list)")
    res = xed(["-i", path, "-isa-set"])
    if res.returncode != 0:
        fail(f"{path}: not checked: {XED} exit status {res.returncode}")
    dis = res.stdout.split("\n")
    sec, sym = "?", "?"
    has_bmi1 = "ERROR" not in run([f"-{bits}", "-chip-check", chip, "-d", "c4e260f2c1"])
    # LZCNT is F3 0F BD; XED's chip tables decode those bytes as BSR on a chip
    # without LZCNT (which is what the CPU does), so the chip check below would
    # pass them silently. Probe the chip: does F3 0F BD decode as LZCNT?
    has_lzcnt = "ICLASS:     LZCNT" in run([f"-{bits}", "-chip-check", chip, "-d", "f30fbdc0"])
    cache, findings, total, notes = {}, [], 0, 0
    for l in dis:
        if l.startswith("# SECTION"):
            m = re.match(r'# SECTION \d+\s+(\S+)\s+addr', l)
            sec = m.group(1) if m else "?"
        elif l.startswith("SYM "):
            sym = l[4:].rstrip(":")
        else:
            m = XDIS.match(l)
            if not m:
                continue
            addr, cat, ext, isa, hexb, text = m.groups()
            total += 1
            mnem = text.split()[0] if text.split() else ""
            if mnem in ("rep", "repe", "repz", "lock") and len(text.split()) > 1:
                mnem = text.split()[1]
            if isa in allow or ext in allow:
                continue
            # Unlike tzcnt, LLVM never emits F3 0F BD for ctlz on a target without LZCNT (it
            # emits bsr plus a zero fixup: tested), so these bytes are hand-written code
            # that silently computes BSR there: always a finding, no NOTE, no --strict needed.
            if mnem == "lzcnt" and not has_lzcnt:
                findings.append((sym, sec, addr, "LZCNT", "LZCNT (executes as BSR)", text))
                continue
            if mnem == "rdtscp" and chip in NO_RDTSCP:
                findings.append((sym, sec, addr, "RDTSCP", "RDTSCP", text))
                continue
            # TZCNT is F3 0F BC; XED's chip tables accept it everywhere (it is
            # `rep bsf` before BMI1), so BMI1 absence is probed with ANDN.
            if mnem == "tzcnt" and not has_bmi1:
                notes += 1
                if not strict:
                    continue
                findings.append((sym, sec, addr, ext, isa, text))
                continue
            if chip_valid(cache, chip, bits, (isa, mnem), hexb):
                continue
            # TZCNT is F3 0F BC; on a CPU without BMI1 it executes as BSF, and
            # LLVM deliberately emits it ("rep bsf") for cttz. The bytes cannot
            # tell the compiler idiom from a hand-written tzcnt that relies on
            # tzcnt(0) == width (which a pre-BMI CPU does not provide), so:
            # default = counted and reported (never silent), --strict = finding.
            if mnem == "tzcnt":
                notes += 1
                if not strict:
                    continue
            findings.append((sym, sec, addr, ext, isa, text))
    if not total:
        fail(f"{path}: not checked: no instruction read")
    return total, findings, notes

def main():
    ap = argparse.ArgumentParser(prog="scan-asm")
    sub = ap.add_subparsers(dest="mode", required=True)
    s = sub.add_parser("src"); s.add_argument("paths", nargs="+")
    b = sub.add_parser("bin"); b.add_argument("file")
    b.add_argument("--cpu"); b.add_argument("--chip")
    b.add_argument("--allow", default="", help="comma list of ISA sets/extensions to accept")
    b.add_argument("--strict", action="store_true", help="fail on every TZCNT-encoded instruction (F3 0F BC) when the chip lacks BMI1: use for anything that may contain hand-written asm")
    b.add_argument("--max", type=int, default=15)
    a = ap.parse_args()
    if a.mode == "src":
        f, errors = scan_sources(a.paths)
        for p, k, n in f:
            print(f"{p}: {k} x{n}")
        if errors:
            for e in errors:
                print(f"scan-asm: {e}", file=sys.stderr)
            return 2
        print(f"scan-asm src: {len(f)} finding(s)")
        return 1 if f else 0
    chip = a.chip or CPU2CHIP.get(a.cpu or "")
    if not chip:
        fail("need --chip <XED chip> or --cpu <known llvm cpu>")
    if not os.path.exists(XED):
        fail(f"xed not found at {XED} (set SDE_DIR or XED)")
    total, f, notes = scan_binary(a.file, chip, set(x for x in a.allow.split(",") if x), a.strict)
    hist = {}
    for sym, sec, addr, ext, isa, text in f:
        hist[(ext, isa)] = hist.get((ext, isa), 0) + 1
    for sym, sec, addr, ext, isa, text in f[:a.max]:
        print(f"  {sym} [{sec}+0x{addr}] ext={ext} isa={isa}: {text}")
    if len(f) > a.max:
        print(f"  ... {len(f) - a.max} more")
    for (ext, isa), n in sorted(hist.items(), key=lambda kv: -kv[1]):
        print(f"  {n:6d} x ext={ext} isa={isa}")
    extra = ""
    if notes:
        extra = (f" ({notes} TZCNT-encoded: counted as findings, --strict)" if a.strict else
                 f" (NOTE: {notes} TZCNT-encoded (F3 0F BC) 'rep bsf' accepted as the LLVM idiom; use --strict for hand-written asm)")
    print(f"scan-asm bin: {os.path.basename(a.file)}: {total} instructions, {len(f)} outside chip {chip}{extra}")
    return 1 if f else 0

if __name__ == "__main__":
    sys.exit(main())
