#!/bin/bash
# Host-only unit test of extract-output.py with hand-crafted malicious tars (no VM).
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); export TMPDIR="${TMPDIR:-$(mktemp -d)}"
python3 -I - "$HERE/extract-output.py" "$TMPDIR" <<'PY'
import tarfile, io, subprocess, sys, os, tempfile
ex, tmp = sys.argv[1:3]
def mk(members):
    p = tempfile.mktemp(dir=tmp, suffix=".tar")
    with tarfile.open(p, "w", format=tarfile.PAX_FORMAT) as t:
        for name, typ, data, link in members:
            ti = tarfile.TarInfo(name); ti.type = typ; ti.mode = 0o644
            if typ == tarfile.REGTYPE: ti.size = len(data); t.addfile(ti, io.BytesIO(data))
            else: ti.linkname = link or ""; t.addfile(ti)
    return p
R, S, L, D, C, DIR = tarfile.REGTYPE, tarfile.SYMTYPE, tarfile.LNKTYPE, tarfile.CHRTYPE, tarfile.CHRTYPE, tarfile.DIRTYPE
meta = [("exit_code", R, b"0\n", None), ("log", R, b"x", None)]
cases = {
 "good": ([("koval-out/a", R, b"1", None), ("koval-out/d", DIR, b"", None), ("koval-out/d/b", R, b"2", None)] + meta, 0),
 "symlink": ([("koval-out/s", S, b"", "/etc/passwd")] + meta, 3),
 "hardlink": ([("koval-out/a", R, b"1", None), ("koval-out/h", L, b"", "koval-out/a")] + meta, 3),
 "chardev": ([("koval-out/dev", C, b"", None)] + meta, 3),
 "absolute": ([("/etc/evil", R, b"x", None)] + meta, 3),
 "dotdot": ([("koval-out/../../evil", R, b"x", None)] + meta, 3),
 "dotdot2": ([("koval-out/a/../../x", R, b"x", None)] + meta, 3),
 "outside-prefix": ([("other/x", R, b"x", None)] + meta, 3),
 "meta-dir-escape": ([("exit_code/../x", R, b"x", None)], 3),
 "duplicate": ([("koval-out/a", R, b"1", None), ("koval-out/a", R, b"2", None)] + meta, 3),
 "not-a-tar": (None, 3),
}
bad = 0
for name, (members, want) in cases.items():
    p = mk(members) if members is not None else None
    if p is None:
        p = tempfile.mktemp(dir=tmp, suffix=".tar"); open(p, "wb").write(os.urandom(2048))
    o = tempfile.mkdtemp(dir=tmp); m = tempfile.mkdtemp(dir=tmp)
    r = subprocess.run([sys.executable, "-I", ex, p, o, m], capture_output=True, text=True)
    ok = r.returncode == want
    bad += not ok
    print(("PASS" if ok else "FAIL"), name, "rc=%d" % r.returncode, (r.stderr or r.stdout).strip()[:90])
    for root, ds, fs in os.walk(o, topdown=False):
        for f in fs: os.unlink(os.path.join(root, f))
        for d in ds: os.rmdir(os.path.join(root, d))
    for f in os.listdir(m): os.unlink(os.path.join(m, f))
    os.rmdir(o); os.rmdir(m); os.unlink(p)
# size cap: sparse tar claiming 600 MiB file (header only; truncated is fine, cap check comes first)
p = tempfile.mktemp(dir=tmp, suffix=".tar")
with open(p, "wb") as f:
    ti = tarfile.TarInfo("koval-out/big"); ti.size = 600 << 20; f.write(ti.tobuf(tarfile.PAX_FORMAT)); f.truncate(f.tell() + (600 << 20) + 1024)
o = tempfile.mkdtemp(dir=tmp); m = tempfile.mkdtemp(dir=tmp)
r = subprocess.run([sys.executable, "-I", ex, p, o, m], capture_output=True, text=True)
ok = r.returncode == 3; bad += not ok
print(("PASS" if ok else "FAIL"), "size-cap", "rc=%d" % r.returncode, r.stderr.strip()[:90])
os.rmdir(o); os.rmdir(m); os.unlink(p)
# a log over the limit is cut (beginning and end kept), not rejected
body = b"FIRST LINE\n" + b"x" * (6 << 20) + b"\nLAST LINE\n"
p = mk([("exit_code", R, b"0\n", None), ("log", R, body, None)])
o = tempfile.mkdtemp(dir=tmp); m = tempfile.mkdtemp(dir=tmp)
r = subprocess.run([sys.executable, "-I", ex, p, o, m], capture_output=True, text=True)
got = open(os.path.join(m, "log"), "rb").read() if r.returncode == 0 else b""
note = b"bytes cut from the middle of this log; it was %d bytes long]" % len(body)
ok = got.startswith(b"FIRST LINE\n") and got.endswith(b"\nLAST LINE\n") and note in got and len(got) <= 4 * 1024 * 1024 - 4096
cut = int(got.split(b"[koval: ")[1].split()[0]) if ok else 0
ok = ok and len(got) - len(got.split(b"\n[koval: ")[1].split(b"\n")[0]) - 10 + cut == len(body)
bad += not ok
print(("PASS" if ok else "FAIL"), "long-log", "rc=%d" % r.returncode, len(got), r.stderr.strip()[:90])
for f in os.listdir(m): os.unlink(os.path.join(m, f))
os.rmdir(o); os.rmdir(m); os.unlink(p)
# exit_code keeps the strict limit
p = mk([("exit_code", R, b"0" * (5 << 20), None)])
o = tempfile.mkdtemp(dir=tmp); m = tempfile.mkdtemp(dir=tmp)
r = subprocess.run([sys.executable, "-I", ex, p, o, m], capture_output=True, text=True)
ok = r.returncode == 3; bad += not ok
print(("PASS" if ok else "FAIL"), "long-exit-code", "rc=%d" % r.returncode)
os.rmdir(o); os.rmdir(m); os.unlink(p)
sys.exit(1 if bad else 0)
PY
