#!/usr/bin/env python3
"""Does scripts/release-list.py refuse what it must? Made-up keys and packages, and a stand-in for koval."""
import base64, hashlib, json, os, struct, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
failed = 0
ALGS = ("ML-DSA-87", "SLH-DSA-SHA2-256s")


def check(name, ok, detail=""):
    global failed
    failed += not ok
    print("%-70s %s" % (name, "PASS" if ok else "FAIL\n%s" % (detail,)))


def key(alg, seed):
    public = hashlib.shake_256(seed.encode()).digest(64)
    return {"keyid": "koval:%s:sha384:%s" % (alg.lower(), hashlib.sha384(public).hexdigest()), "alg": alg,
            "publicKey": base64.b64encode(public).decode(), "status": "active"}


with tempfile.TemporaryDirectory(prefix="koval-list-") as d:
    keys = [key(a, "one" + a) for a in ALGS]

    def put(name, data):
        with open(os.path.join(d, name), "wb") as f:
            f.write(data if isinstance(data, bytes) else json.dumps(data).encode())
        return os.path.join(d, name)

    def package(id, version="0.1.0", signed=keys, name=None, publisher="koval", api=None):
        m = json.dumps({"id": id, "version": version, "kind": "language", "name": id, "publisher": publisher, **({"api": {"actions": api}} if api else {})}).encode()
        s = json.dumps({"signatures": [{"alg": k["alg"], "keyid": k["keyid"], "sig": "YQ=="} for k in signed]}).encode()
        return put(name or "%s-%s.kovalplugin" % (id, version), b"\x89KVP\r\n\x1a\n" + struct.pack("<HHIIIQ", 1, 0, len(m), len(s), 0, 1) + m + s + b"z"), m

    def koval(status):
        path = put("koval%d" % status, b"#!/bin/sh\n[ \"$1 $2 $4\" = 'plugin check --publisher' ] || exit 9\nexit %d\n" % status)
        os.chmod(path, 0o755)
        return path

    def run(*packages, publisher=None, program=0, release="0.1.0", out="out", grant=(), **more):
        p = subprocess.run([sys.executable, "-I", HERE + "/release-list.py", "--release", release, "--publisher", publisher or good, "--koval",
                            koval(program), "--output", os.path.join(d, out), *(x for g in grant for x in ("--grant", g)), *packages], capture_output=True, text=True, timeout=60, **more)
        made = os.path.join(d, out, "release.json")
        return p.returncode, p.stdout + p.stderr, json.load(open(made)) if os.path.exists(made) else None

    good = put("publisher.json", {"id": "koval", "name": "KOVAL", "counter": 1, "keys": keys})
    c, manifest = package("c")
    swarog, _ = package("swarog")
    rc, out, made = run(swarog, c, program=5)
    check("a good release: digests of the manifests, all key ids, languages first", rc == 0 and [p["id"] for p in made["plugins"]] == ["c", "swarog"]
          and made["plugins"][0]["digest"] == "sha384:" + hashlib.sha384(manifest).hexdigest() and made["plugins"][0]["grants"] == {}
          and made["publishers"] == [{"id": "koval", "file": "publisher.json", "keys": sorted(k["keyid"] for k in keys)}], out)
    # `server admin release` refuses a list that others can write (core/server/src/emergency/release.rs).
    for umask in (0o002, 0o077):
        folder = os.path.join(d, "umask%o" % umask)
        modes = lambda: [oct(os.stat(os.path.join(folder, n)).st_mode & 0o777) for n in ("release.json", "publisher.json")]
        rc, out, _ = run(c, out=folder, umask=umask)
        check("umask %03o: everybody may read the two files, only their owner may write" % umask, rc == 0 and modes() == ["0o644"] * 2, (out, rc == 0 and modes()))
        os.chmod(os.path.join(folder, "release.json"), 0o666)
        rc, out, _ = run(c, out=folder, umask=umask)
        check("umask %03o: also when the files were there before" % umask, rc == 0 and modes() == ["0o644"] * 2, (out, rc == 0 and modes()))
    scanner, _ = package("scanner", api=[{"name": "scanner.report.read", "scope": "own"}, {"name": "scanner.all.read", "scope": "all"}])
    rc, out, made = run(c, scanner, grant=["scanner.report.read=koval-read"], out="grants")
    check("a right of a role stands at the plugin that has the action, and is said", rc == 0 and {p["id"]: p["grants"] for p in made["plugins"]}
          == {"c": {}, "scanner": {"scanner.report.read": ["koval-read"]}} and "koval-read may scanner.report.read" in out, out)
    foreign, _ = package("rust", signed=[key(a, "two" + a) for a in ALGS])
    named, _ = package("rust", "0.2.0", publisher="somebody")
    one, _ = package("doctor", signed=keys[:1])
    renamed, _ = package("c", name="d-0.1.0.kovalplugin")
    unsigned = put("x-0.1.0.kovalplugin", b"no package")
    bent = put("bent.json", {"id": "koval", "keys": [dict(keys[0], keyid=keys[1]["keyid"]), keys[1]]})
    half = put("half.json", {"id": "koval", "keys": keys[:1]})
    for name, args, more in (("another publisher's package", [foreign], {}), ("another name of the publisher in it", [named], {}), ("one signature only", [one], {}), ("a file with a wrong name", [renamed], {}),
                             ("no package at all", [unsigned], {}), ("the same plugin twice", [c, c], {}), ("koval finds an error", [c], {"program": 20}),
                             ("koval could not judge all", [c], {"program": 21}), ("a key id that is not its key's", [c], {"publisher": bent}),
                             ("a publisher with one key", [c], {"publisher": half}), ("an odd number of a release", [c], {"release": "../x"}),
                             ("a right for an action that no package has", [c, scanner], {"grant": ["scanner.other=koval-read"]}),
                             ("a right about things of everybody", [scanner], {"grant": ["scanner.all.read=koval-read"]}),
                             ("a right for a role that is not built in", [scanner], {"grant": ["scanner.report.read=boss"]}),
                             ("the same right twice", [scanner], {"grant": ["scanner.report.read=koval-read"] * 2})):
        rc, out, made = run(*args, out="bad", **more)
        check("refused, and no list is written: " + name, rc != 0 and made is None, out)
print("failed: %d" % failed)
sys.exit(1 if failed else 0)
