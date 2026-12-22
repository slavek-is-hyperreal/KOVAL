#!/usr/bin/env python3
# Strict extractor for the tar stream the guest writes to the raw output disk.
# Run as: python3 -I extract-output.py <disk-image> <output-dir> <meta-dir>
# Accepts ONLY: regular files and directories; names under "koval-out/" (-> output-dir)
# or the two meta files "exit_code" and "log" (-> meta-dir). Everything else is a rejection.
# Pass 1 validates every header without writing; pass 2 writes with O_EXCL|O_NOFOLLOW.
import os, sys, tarfile, stat

MAX_TOTAL = 512 * 1024 * 1024      # total regular-file bytes under koval-out/
MAX_META = 4 * 1024 * 1024         # exit_code
# A longer log is cut, not rejected: its beginning and its end are kept. Two
# logs of this size and their headers fit the job log (8 MiB).
MAX_LOG = MAX_META - 4096
LOG_HEAD = 1024 * 1024
LOG_TAIL = MAX_LOG - LOG_HEAD - 256   # room for the line that says what was cut
MAX_LOG_MEMBER = 1 << 30           # the size of the output disk
MAX_MEMBERS = 100000
MAX_PATH = 4096
MAX_NAME = 255
META = {"exit_code", "log"}

class Reject(Exception):
    pass

def check_name(name):
    if not name or len(name) > MAX_PATH:
        raise Reject("bad name length: %r" % name[:80])
    if name.startswith("/"):
        raise Reject("absolute path: %r" % name)
    if any(ord(c) < 32 or ord(c) == 127 for c in name):
        raise Reject("control character in name: %r" % name)
    parts = name.rstrip("/").split("/")
    for p in parts:
        if p in ("", ".", ".."):
            raise Reject("bad path component in %r" % name)
        if len(p) > MAX_NAME:
            raise Reject("component too long")
    return parts

def validate(tf):
    plan, seen, total, n = [], set(), 0, 0
    for m in tf:
        n += 1
        if n > MAX_MEMBERS:
            raise Reject("too many members")
        parts = check_name(m.name)
        if m.issym():  raise Reject("symlink rejected: %r -> %r" % (m.name, m.linkname))
        if m.islnk():  raise Reject("hardlink rejected: %r" % m.name)
        if m.isdev() or m.isfifo(): raise Reject("device/fifo rejected: %r" % m.name)
        if not (m.isreg() or m.isdir()):
            raise Reject("unsupported member type %r: %r" % (m.type, m.name))
        key = "/".join(parts)
        if key in seen:
            raise Reject("duplicate member: %r" % m.name)
        seen.add(key)
        if parts[0] == "koval-out":
            kind = "out"
            if m.isreg():
                total += m.size
                if total > MAX_TOTAL:
                    raise Reject("total size cap exceeded (%d bytes)" % MAX_TOTAL)
        elif len(parts) == 1 and parts[0] in META and m.isreg():
            kind = "meta"
            if m.size > (MAX_LOG_MEMBER if parts[0] == "log" else MAX_META):
                raise Reject("meta file too large: %s" % parts[0])
        else:
            raise Reject("member outside allowed set: %r" % m.name)
        plan.append((m, parts, kind))
    return plan

def safe_dir(base_fd, parts):
    fd = os.dup(base_fd)
    try:
        for p in parts:
            try:
                os.mkdir(p, 0o755, dir_fd=fd)
            except FileExistsError:
                pass
            nfd = os.open(p, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=fd)
            os.close(fd); fd = nfd
        return fd
    except BaseException:
        os.close(fd); raise

def write_all(tf, m, dfd, name):
    fd = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644, dir_fd=dfd)
    try:
        src = tf.extractfile(m)
        left = m.size
        while left:
            b = src.read(min(left, 1 << 20))
            if not b: raise Reject("truncated member %r" % m.name)
            left -= len(b)
            while b:
                b = b[os.write(fd, b):]
        os.fchmod(fd, 0o755 if m.mode & 0o111 else 0o644)
    finally:
        os.close(fd)

def write_log(tf, m, dfd, name):
    if m.size <= MAX_LOG:
        return write_all(tf, m, dfd, name)
    src = tf.extractfile(m)
    head = src.read(LOG_HEAD)
    src.seek(m.size - LOG_TAIL)
    tail = src.read(LOG_TAIL)
    if len(head) != LOG_HEAD or len(tail) != LOG_TAIL:
        raise Reject("truncated member %r" % m.name)
    note = "\n[koval: %d bytes cut from the middle of this log; it was %d bytes long]\n" % (
        m.size - LOG_HEAD - LOG_TAIL, m.size)
    fd = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644, dir_fd=dfd)
    try:
        for part in (head, note.encode(), tail):
            while part:
                part = part[os.write(fd, part):]
    finally:
        os.close(fd)

def main():
    disk, outdir, metadir = sys.argv[1:4]
    os.makedirs(outdir, exist_ok=True); os.makedirs(metadir, exist_ok=True)
    ofd = os.open(outdir, os.O_RDONLY | os.O_DIRECTORY)
    mfd = os.open(metadir, os.O_RDONLY | os.O_DIRECTORY)
    with open(disk, "rb") as f:
        try:
            with tarfile.open(fileobj=f, mode="r:", ignore_zeros=False) as tf:
                plan = validate(tf)
        except tarfile.TarError as e:
            raise Reject("malformed tar: %s" % e)
        f.seek(0)
        with tarfile.open(fileobj=f, mode="r:") as tf:
            files = 0
            for m, parts, kind in plan:
                if kind == "meta":
                    (write_log if parts[0] == "log" else write_all)(tf, m, mfd, parts[0]); continue
                rel = parts[1:]
                if not rel:      # the koval-out directory itself
                    continue
                if m.isdir():
                    os.close(safe_dir(ofd, rel))
                else:
                    d = safe_dir(ofd, rel[:-1])
                    try: write_all(tf, m, d, rel[-1])
                    finally: os.close(d)
                    files += 1
    print("extracted %d files" % files)

if __name__ == "__main__":
    try:
        main()
    except Reject as e:
        print("REJECTED: %s" % e, file=sys.stderr); sys.exit(3)
    except (OSError, ValueError, IndexError) as e:
        print("EXTRACT ERROR: %s" % e, file=sys.stderr); sys.exit(4)
