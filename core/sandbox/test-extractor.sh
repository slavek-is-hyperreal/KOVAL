#!/bin/bash
# Host-only unit test of extract-output.py with hand-crafted malicious tars (no VM).
#   core/sandbox/test-extractor.sh [extractor]
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); export TMPDIR="${TMPDIR:-$(mktemp -d)}"
python3 -I - "${1:-$HERE/extract-output.py}" "$TMPDIR" <<'PY'
import tarfile, io, subprocess, sys, os, tempfile, resource, shutil, time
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

# --- headers written by hand ---
def head(name, typ, size, fmt=tarfile.USTAR_FORMAT):
    ti = tarfile.TarInfo(name); ti.type = typ; ti.size = size
    return ti.tobuf(fmt)
def pad(b): return b + bytes(-len(b) % 512)
def ext(typ, body): return head("x", typ, len(body)) + pad(body)
def record(key, value):
    n = len(key) + len(value) + 3
    while n != len(b"%d %s=%s\n" % (n, key, value)): n = len(b"%d %s=%s\n" % (n, key, value))
    return b"%d %s=%s\n" % (n, key, value)
X, G, END = tarfile.XHDTYPE, tarfile.XGLTYPE, bytes(1024)
ok_meta = head("exit_code", R, 2) + pad(b"0\n") + head("log", R, 1) + pad(b"x")
def negative():
    h = bytearray(head("koval-out/n", R, 0)); h[124:136] = b"\xff" * 10 + b"\xfe\x00"  # -512
    h[148:156] = b" " * 8; h[148:156] = b"%06o\0 " % sum(h)
    return bytes(h)
def extract(blob, limit=None):
    """Code, first line, peak memory in MiB, the output directory."""
    d = tempfile.mkdtemp(dir=tmp); p = os.path.join(d, "disk")
    with open(p, "wb") as f:
        for part in ([blob] if isinstance(blob, bytes) else blob): f.write(part)
        f.write(END)
    pid = os.fork()
    if pid == 0:
        os.dup2(os.open(os.path.join(d, "err"), os.O_WRONLY | os.O_CREAT), 2)
        os.dup2(2, 1)
        if limit: resource.setrlimit(resource.RLIMIT_AS, (limit, limit))
        os.execv(sys.executable, [sys.executable, "-I", ex, p, d + "/o", d + "/m"])
    _, st, use = os.wait4(pid, 0)
    lines = open(os.path.join(d, "err"), errors="replace").read().strip().split("\n")
    return os.waitstatus_to_exitcode(st), lines[-1][:80], use.ru_maxrss // 1024, d
def case(name, blob, want, most=None, then=lambda d: True):
    global bad
    t = time.time(); code, line, mib, d = extract(blob)
    ok = code == want and (most is None or mib <= most) and then(d)
    bad += not ok
    print("PASS" if ok else "FAIL", name, "rc=%d" % code, "%d MiB" % mib, "%.1f s" % (time.time() - t), line, flush=True)
    shutil.rmtree(d)
empty = head("koval-out/a", R, 0)
def many(n): return named(b"%d" % i for i in range(n))
def named(names):
    """Empty files under koval-out/, each with a pax path. One header fits all paths of one length."""
    made = {}
    for name in names:
        body = times + record(b"path", b"koval-out/" + name)
        if len(body) not in made: made[len(body)] = head("x", X, len(body))
        yield made[len(body)] + pad(body) + empty
def out(d, name): return open(os.path.join(os.fsencode(d), b"o", name), "rb").read()
times = record(b"mtime", b"1.5") + record(b"atime", b"1.5") + record(b"ctime", b"1.5")
long = b"d" * 200 + b"/" + "\u0142\u00f3d\u017a".encode() + b"\xff" * 9

case("pax-path", ext(X, times + record(b"path", b"koval-out/" + long)) + head("koval-out/cut", R, 3) + pad(b"abc") + ok_meta, 0,
     then=lambda d: out(d, long) == b"abc")
case("gnu-long-name", ext(tarfile.GNUTYPE_LONGNAME, b"koval-out/" + long + b"\0") + head("koval-out/cut", R, 3) + pad(b"abc") + ok_meta, 0,
     then=lambda d: out(d, long) == b"abc")
case("pax-global", ext(G, record(b"comment", b"x")) + b"".join(many(2)) + ok_meta, 3)
case("pax-global-large", ext(G, b"".join(record(b"k%d" % i, b"v") for i in range(20000))) + b"".join(many(3000)) + ok_meta, 3, 64)
def large(mib): # written in parts: this process must stay small, its size counts as the child's
    yield head("x", X, mib << 20) + b"%d uname=" % (mib << 20)
    for i in range(mib): yield b"u" * (1 << 20)
case("pax-too-large", large(200), 3, 64)
case("pax-size", ext(X, record(b"size", b"0")) + head("koval-out/a", R, 1) + pad(b"a") + ok_meta, 3)
case("pax-malformed", ext(X, b"99 path=a\n") + empty + ok_meta, 3)
case("pax-chain", ext(X, times) * 5000 + empty + ok_meta, 3, 64)
case("pax-dotdot", ext(X, record(b"path", b"koval-out/../../x")) + empty + ok_meta, 3)
case("sparse-member", head("koval-out/s", tarfile.GNUTYPE_SPARSE, 0, tarfile.GNU_FORMAT) + ok_meta, 3)
case("negative-size", negative() + ok_meta, 3)
case("root-is-a-file", head("koval-out", R, 1) + pad(b"a") + ok_meta, 3)
case("most-members", named(b"some/directory/with/files/%06d" % i for i in range(99990)), 0, 400)
case("too-many-members", many(100001), 3)
case("too-many-implied", named(b"%d" % i + b"/a" * 300 for i in range(400)), 3)
def path(name, typ, body=b""): return ext(X, record(b"path", name)) + head("x", typ, len(body)) + pad(body)
def none(d): return not os.path.isdir(d + "/o") or not os.listdir(d + "/o")
a_file = path(b"koval-out/first", R, b"1")
case("log-with-slash", path(b"log/", R, b"l" * (6 << 20)), 3)
case("file-with-slash", a_file + path(b"koval-out/f/", R, b"x"), 3, then=none)
case("file-then-below-it", a_file + path(b"koval-out/a", R, b"x") + path(b"koval-out/a/b", R, b"x"), 3, then=none)
case("below-it-then-file", a_file + path(b"koval-out/a/b", R, b"x") + path(b"koval-out/a", R, b"x"), 3, then=none)
case("dir-after-its-file", path(b"koval-out/a/b", R, b"x") + path(b"koval-out/a", DIR) + ok_meta, 0)
case("cut-off", a_file + path(b"koval-out/c", R, bytes(10 << 20))[:5 << 20], 3, then=none)
case("long-in-bytes", a_file + path(b"koval-out/" + "\u0142".encode() * 200, R, b"x"), 3, then=none)
case("empty-path", a_file + path(b"", R, b"x"), 3, then=none)
# What the guest's own tar writes.
d = tempfile.mkdtemp(dir=tmp)
os.makedirs(os.path.join(os.fsencode(d), b"koval-out", os.path.dirname(long)))
for n, b in ((long, b"abc"), (b"run", b"#!")): open(os.path.join(os.fsencode(d), b"koval-out", n), "wb").write(b)
os.chmod(d + "/koval-out/run", 0o755)
for n in ("exit_code", "log"): open(d + "/" + n, "w").write("0\n")
blob = subprocess.run(["tar", "--format=posix", "--numeric-owner", "-cf", "-", "-C", d, "koval-out", "exit_code", "log"], check=True, stdout=subprocess.PIPE).stdout
shutil.rmtree(d)
case("the guest's tar", blob, 0, then=lambda d: out(d, long) == b"abc" and os.stat(d + "/o/run").st_mode & 0o777 == 0o755)
sys.exit(1 if bad else 0)
PY
