#!/usr/bin/env python3
# Strict extractor for the tar stream the guest writes to the raw output disk.
# Run as: python3 -I extract-output.py <disk-image> <output-dir> <meta-dir>
# Accepts ONLY: regular files and directories; names under "koval-out/" (-> output-dir)
# or the two meta files "exit_code" and "log" (-> meta-dir). Everything else is a rejection.
# Pass 1 validates every header without writing; pass 2 writes with O_EXCL|O_NOFOLLOW.
# The headers are read one by one, each with a limit, and only the kinds that GNU
# tar needs for files, directories, long names and times are known. tarfile only
# decodes the 512 bytes of a header.
import os, re, resource, sys, tarfile

# The script's own limits, set before it opens the disk: (resource, value).
LIMITS = (
    (resource.RLIMIT_AS, 512 * 1024 * 1024),
    (resource.RLIMIT_CPU, 300),
    (resource.RLIMIT_FSIZE, 512 * 1024 * 1024),
    (resource.RLIMIT_CORE, 0),
)
MAX_TOTAL = 512 * 1024 * 1024      # total regular-file bytes under koval-out/
MAX_META = 4 * 1024 * 1024         # exit_code
# A longer log is cut, not rejected: its beginning and its end are kept. Two
# logs of this size and their headers fit the job log (8 MiB).
MAX_LOG = MAX_META - 4096
LOG_HEAD = 1024 * 1024
LOG_TAIL = MAX_LOG - LOG_HEAD - 256   # room for the line that says what was cut
MAX_LOG_MEMBER = 1 << 30           # the size of the output disk
MAX_MEMBERS = 100000              # files and directories, also those that only names imply
MAX_NAMES = 64 * 1024 * 1024       # bytes of all their names, and of all extended headers
MAX_HEADERS = 3 * MAX_MEMBERS      # with extended headers
MAX_PATH = 4096
MAX_EXTENDED = 16 * 1024           # one extended header: a path, times, owner
MAX_NAME = 255
META = {"exit_code", "log"}

class Reject(Exception):
    pass

def check_name(name):
    if not name or len(os.fsencode(name)) > MAX_PATH:
        raise Reject("bad name length: %r" % name[:80])
    if name.startswith("/"):
        raise Reject("absolute path: %r" % name)
    if any(ord(c) < 32 or ord(c) == 127 for c in name):
        raise Reject("control character in name: %r" % name)
    parts = name.rstrip("/").split("/")
    for p in parts:
        if p in ("", ".", ".."):
            raise Reject("bad path component in %r" % name)
        if len(os.fsencode(p)) > MAX_NAME:
            raise Reject("component too long")
    return parts

PAX_RECORD = re.compile(rb"([1-9][0-9]{0,4}) ([A-Za-z]+)=")
# Links are rejected by their type, whatever they point to.
PAX_IGNORED = {b"mtime", b"atime", b"ctime", b"uid", b"gid", b"uname", b"gname", b"linkpath"}

class Member:
    __slots__ = ("name", "parts", "kind", "isdir", "size", "mode", "offset")

def read_exactly(f, n):
    data = f.read(n)
    if len(data) != n:
        raise Reject("truncated tar")
    return data

def pax_path(data):
    """The path of a pax header (POSIX.1-2017, pax: "<length> <key>=<value>\\n"), or None."""
    path, pos = None, 0
    while pos < len(data):
        head = PAX_RECORD.match(data, pos)
        end = pos + int(head[1]) if head else 0
        if not head or end <= head.end() or data[end - 1:end] != b"\n":
            raise Reject("malformed extended header")
        if head[2] == b"path":
            path = os.fsdecode(data[head.end():end - 1])
            if not path:
                raise Reject("empty path in an extended header")
        elif head[2] not in PAX_IGNORED:
            raise Reject("extended header not allowed: %r" % head[2])
        pos = end
    return path

def members(f):
    """The files and directories of the tar, header by header. Leaves f anywhere."""
    longname, extended = None, 0
    end = f.seek(0, os.SEEK_END)
    f.seek(0)
    for _ in range(MAX_HEADERS):
        block = f.read(tarfile.BLOCKSIZE)
        if not block or block.count(0) == len(block):
            if longname is not None:
                raise Reject("extended header without a file")
            return
        try:
            m = tarfile.TarInfo.frombuf(block, "utf-8", "surrogateescape")
        except tarfile.HeaderError as e:
            raise Reject("malformed tar: %s" % e)
        if m.size < 0:
            raise Reject("negative size: %r" % m.name)
        data = f.tell()
        if data + m.size > end:
            raise Reject("truncated member %r" % m.name)
        after = data + (m.size + tarfile.BLOCKSIZE - 1) // tarfile.BLOCKSIZE * tarfile.BLOCKSIZE
        if m.type in (tarfile.XHDTYPE, tarfile.GNUTYPE_LONGNAME):
            extended += m.size
            if longname is not None or m.size > MAX_EXTENDED or extended > MAX_NAMES:
                raise Reject("extended header too large or repeated")
            body = read_exactly(f, m.size)
            longname = (pax_path(body) if m.type == tarfile.XHDTYPE else os.fsdecode(body.rstrip(b"\0"))) or ""
            f.seek(after)
            continue
        if longname:
            m.name = longname
        longname = None
        if m.issym():  raise Reject("symlink rejected: %r -> %r" % (m.name, m.linkname))
        if m.islnk():  raise Reject("hardlink rejected: %r" % m.name)
        if m.isdev(): raise Reject("device/fifo rejected: %r" % m.name)
        if m.type not in (tarfile.REGTYPE, tarfile.AREGTYPE, tarfile.DIRTYPE):
            raise Reject("unsupported member type %r: %r" % (m.type, m.name))
        r = Member()
        r.name, r.isdir, r.size, r.mode, r.offset = m.name, m.isdir(), m.size, m.mode, data
        yield r
        f.seek(data if r.isdir else after)
    raise Reject("too many headers")

def validate(f):
    # seen: name -> is it a directory; parents: directories that only names imply.
    plan, seen, parents, total, names = [], {}, set(), 0, 0
    def count(key):
        nonlocal names
        names += len(key)
        if len(seen) + len(parents) > MAX_MEMBERS:
            raise Reject("too many members")
        if names > MAX_NAMES:
            raise Reject("names too long in total")
    for m in members(f):
        m.parts = parts = check_name(m.name)
        key = "/".join(parts)
        if key in seen:
            raise Reject("duplicate member: %r" % m.name)
        if not m.isdir and (key in parents or m.name.endswith("/")):
            raise Reject("a directory's name for a file: %r" % m.name)
        seen[key] = m.isdir
        parents.discard(key)
        count(key)
        up = key.rpartition("/")[0]
        while up and up not in seen and up not in parents:
            parents.add(up)
            count(up)
            up = up.rpartition("/")[0]
        if not seen.get(up, True):
            raise Reject("a file where a directory must be: %r" % up)
        if parts[0] == "koval-out":
            m.kind = "out"
            if not m.isdir:
                if len(parts) == 1:
                    raise Reject("koval-out is not a directory")
                total += m.size
                if total > MAX_TOTAL:
                    raise Reject("total size cap exceeded (%d bytes)" % MAX_TOTAL)
        elif len(parts) == 1 and parts[0] in META and not m.isdir:
            m.kind = "meta"
            if m.size > (MAX_LOG_MEMBER if parts[0] == "log" else MAX_META):
                raise Reject("meta file too large: %s" % parts[0])
        else:
            raise Reject("member outside allowed set: %r" % m.name)
        plan.append(m)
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

def write_all(f, m, dfd, name):
    fd = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644, dir_fd=dfd)
    try:
        f.seek(m.offset)
        left = m.size
        while left:
            b = f.read(min(left, 1 << 20))
            if not b: raise Reject("truncated member %r" % m.name)
            left -= len(b)
            while b:
                b = b[os.write(fd, b):]
        os.fchmod(fd, 0o755 if m.mode & 0o111 else 0o644)
    finally:
        os.close(fd)

def write_log(f, m, dfd, name):
    if m.size <= MAX_LOG:
        return write_all(f, m, dfd, name)
    f.seek(m.offset)
    head = read_exactly(f, LOG_HEAD)
    f.seek(m.offset + m.size - LOG_TAIL)
    tail = read_exactly(f, LOG_TAIL)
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
    for what, most in LIMITS:
        soft, hard = resource.getrlimit(what)
        most = most if hard == resource.RLIM_INFINITY else min(most, hard)
        resource.setrlimit(what, (most, most))
    disk, outdir, metadir = sys.argv[1:4]
    os.makedirs(outdir, exist_ok=True); os.makedirs(metadir, exist_ok=True)
    ofd = os.open(outdir, os.O_RDONLY | os.O_DIRECTORY)
    mfd = os.open(metadir, os.O_RDONLY | os.O_DIRECTORY)
    with open(disk, "rb") as f:
        plan = validate(f)
        files = 0
        for m in plan:
            if m.kind == "meta":
                (write_log if m.parts[0] == "log" else write_all)(f, m, mfd, m.parts[0]); continue
            rel = m.parts[1:]
            if not rel:      # the koval-out directory itself
                continue
            if m.isdir:
                os.close(safe_dir(ofd, rel))
            else:
                d = safe_dir(ofd, rel[:-1])
                try: write_all(f, m, d, rel[-1])
                finally: os.close(d)
                files += 1
    print("extracted %d files" % files)

if __name__ == "__main__":
    try:
        main()
    except Reject as e:
        print("REJECTED: %s" % e, file=sys.stderr); sys.exit(3)
    except MemoryError:
        print("REJECTED: the archive needs too much memory", file=sys.stderr); sys.exit(3)
    except (OSError, ValueError, IndexError) as e:
        print("EXTRACT ERROR: %s" % e, file=sys.stderr); sys.exit(4)
