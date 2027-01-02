#!/usr/bin/env python3
"""Makes the list of a release out of finished, signed plugin packages (docs/branches-and-releases.md, "Plugins of a
release"; its form: docs/plugins.md, "The list of a release"). The list goes into the repository; the packages do not.

  scripts/release-list.py --release 0.1.0 --publisher publisher.json --koval PATH --output deploy/release \
      --grant doctor.report.read=koval-read FILE.kovalplugin...

Every package is checked by `koval plugin check` against the publisher's file first: a package that this publisher did not
sign, with errors, or that could not be read, makes no list. --grant ACTION=ROLE gives a built-in role an action of one of
the packages on every server that takes the list; only actions about one's own things or the server. No secret key is needed, asked for or read. The same files
give the same list. It prints the key ids and the digests: compare them with those on the computer that signed.
"""
import argparse, base64, hashlib, json, os, re, runpy, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
package = runpy.run_path(os.path.join(HERE, "../deploy/setup-lib/plugins.py"))["package"]


def publisher(path):
    """The id and the key ids of a publisher's file; each id is computed from its key."""
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    keys = []
    for key in data["keys"]:
        public = base64.b64decode(key["publicKey"], validate=True)
        made = "koval:%s:sha384:%s" % (key["alg"].lower(), hashlib.sha384(public).hexdigest())
        if made != key["keyid"]:
            sys.exit("%s: the key id %s does not belong to its key" % (path, key["keyid"]))
        keys.append((made, key["alg"], key.get("status", "active")))
    if {a for _, a, s in keys if s == "active"} != {"ML-DSA-87", "SLH-DSA-SHA2-256s"}:
        sys.exit("%s: an active key of both kinds is needed" % path)
    return data["id"], keys


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--release", required=True)
    p.add_argument("--publisher", required=True)
    p.add_argument("--koval", required=True, help="the koval program that checks the packages")
    p.add_argument("--output", required=True, help="folder for release.json and publisher.json")
    p.add_argument("--grant", action="append", default=[], metavar="ACTION=ROLE")
    p.add_argument("packages", nargs="+")
    a = p.parse_args()
    if not re.fullmatch(r"[0-9A-Za-z.+-]{1,64}", a.release):
        sys.exit("--release: letters, digits, . + - only")
    grants = {}
    for one in a.grant:
        action, _, role = one.partition("=")
        if role not in ("koval-read", "koval-build", "koval-admin") or role in grants.get(action, []):
            sys.exit("--grant %s: ACTION=ROLE with koval-read, koval-build or koval-admin, each once" % one)
        grants.setdefault(action, []).append(role)
    who, keys = publisher(a.publisher)
    mine = {k for k, _, status in keys if status == "active"}
    plugins = {}
    for path in a.packages:
        name = os.path.basename(path)
        try:
            digest, m, signatures = package(path)
        except Exception as e:
            sys.exit("%s: %s" % (path, e))
        if name != "%s-%s.kovalplugin" % (m["id"], m["version"]):
            sys.exit("%s: the file must be called %s-%s.kovalplugin" % (path, m["id"], m["version"]))
        if m["publisher"] != who:
            sys.exit("%s: its publisher is %s, not %s" % (path, m["publisher"], who))
        if {s["keyid"] for s in signatures["signatures"]} != mine:
            sys.exit("%s: not signed by the two keys of %s" % (path, a.publisher))
        if m["id"] in plugins:
            sys.exit("%s: %s is there twice" % (path, m["id"]))
        # 0: nothing found, 5: warnings. Everything else is an error or was not read to its end.
        r = subprocess.run([a.koval, "plugin", "check", path, "--publisher", a.publisher], capture_output=True, text=True)
        if r.returncode not in (0, 5):
            sys.exit("%s: koval plugin check ended with %d:\n%s%s" % (path, r.returncode, r.stdout, r.stderr))
        plugins[m["id"]] = {"id": m["id"], "version": m["version"], "file": name, "digest": digest, "grants": {}}
        for action in m.get("api", {}).get("actions", []):
            if action["name"] in grants:
                if action["scope"] not in ("own", "global"):
                    sys.exit("--grant %s: it is about things of everybody; an administrator gives that on their server" % action["name"])
                plugins[m["id"]]["grants"][action["name"]] = sorted(grants.pop(action["name"]))
        print("%-10s %-10s %-14s %s%s" % (m["id"], m["version"], m["kind"], digest, "   (with warnings)" if r.returncode else ""))
    if grants:
        sys.exit("--grant %s: no package has this action" % ", ".join(sorted(grants)))
    for x in plugins.values():
        for action, roles in sorted(x["grants"].items()):
            print("%-10s %s may %s" % (x["id"], ", ".join(roles), action))
    # languages first: a server is of use as soon as one is in
    order = sorted(plugins.values(), key=lambda x: ({"c": 0, "rust": 1}.get(x["id"], 2), x["id"]))
    text = json.dumps({"schema": 1, "release": a.release,
                       "publishers": [{"id": who, "file": "publisher.json", "keys": sorted(k for k, _, _ in keys)}], "plugins": order}, indent=1) + "\n"
    os.makedirs(a.output, exist_ok=True)
    with open(a.publisher, "rb") as f:
        public = f.read()
    for name, data in (("publisher.json", public), ("release.json", text.encode())):
        with open(os.path.join(a.output, name), "wb") as f:
            # Whatever the umask is: `server admin release` refuses a list that others can write.
            os.fchmod(f.fileno(), 0o644)
            f.write(data)
    print("\npublisher %s:" % who)
    for k, alg, status in keys:
        print("  %-18s %-8s %s" % (alg, status, k))
    print("\nwritten: %s/release.json and publisher.json" % a.output)


if __name__ == "__main__":
    main()
