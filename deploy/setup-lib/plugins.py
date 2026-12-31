"""What stands in the plugin packages of a release, and in its list (docs/plugins.md, "The list of a release").
Python standard library only; reads, changes nothing.

  plugins.py list <list> <folder>          one line for each plugin of the list, with tabs between:
                                           id, version, kind, name, and here | missing | another
  plugins.py choose <list> <id> ...        the list with only these plugins

A signature is NOT checked here: the server does that when it takes the package. A package is only called "here" when
its digest is the one of the list, so what is shown about it is what the list means.
"""
import hashlib
import json
import os
import re
import struct
import sys

MAGIC = b"\x89KVP\r\n\x1a\n"


class Bad(Exception):
    pass


def package(path):
    """The digest and the manifest of a .kovalplugin file (its header: docs/plugins.md)."""
    with open(path, "rb") as f:
        head = f.read(32)
        if len(head) != 32 or head[:8] != MAGIC:
            raise Bad("not a .kovalplugin file")
        version, _, length, signed, _, _ = struct.unpack("<HHIIIQ", head[8:])
        if version != 1 or not 1 <= length <= 1 << 20 or not 1 <= signed <= 1 << 17:
            raise Bad("a .kovalplugin file of another version, or a damaged one")
        manifest = f.read(length)
        signatures = f.read(signed)
    if len(manifest) != length or len(signatures) != signed:
        raise Bad("the file is cut short")
    try:
        return "sha384:" + hashlib.sha384(manifest).hexdigest(), json.loads(manifest), json.loads(signatures)
    except ValueError:
        raise Bad("the manifest cannot be read")


def read_list(path):
    with open(path, encoding="utf-8") as f:
        data = json.load(f)
    if data.get("schema") != 1 or not isinstance(data.get("plugins"), list):
        raise Bad("%s is no list of a release" % path)
    for p in data["plugins"]:
        if not re.fullmatch(r"[a-z][a-z0-9-]*", p["id"]) or "/" in p["file"] or p["file"].startswith("."):
            raise Bad("%s: an odd name of a plugin" % path)
    return data


def plain(text):
    return "".join(c if c.isprintable() else "?" for c in str(text))[:80]


def show(path, folder):
    for p in read_list(path)["plugins"]:
        kind = name = ""
        state = "missing"
        file = os.path.join(folder, p["file"])
        if os.path.isfile(file):
            state = "another"
            try:
                digest, manifest, _ = package(file)
                if digest == p["digest"]:
                    kind, name, state = manifest.get("kind", ""), manifest.get("name", ""), "here"
            except Bad:
                pass
        print("\t".join((p["id"], plain(p["version"]), plain(kind) or "-", plain(name) or "-", state)))


def choose(path, wanted):
    data = read_list(path)
    unknown = set(wanted) - {p["id"] for p in data["plugins"]}
    if unknown:
        raise Bad("not in the list: %s" % " ".join(sorted(unknown)))
    data["plugins"] = [p for p in data["plugins"] if p["id"] in wanted]
    json.dump(data, sys.stdout, indent=1)
    print()


if __name__ == "__main__":
    try:
        if len(sys.argv) == 4 and sys.argv[1] == "list":
            show(*sys.argv[2:])
        elif len(sys.argv) >= 3 and sys.argv[1] == "choose":
            choose(sys.argv[2], sys.argv[3:])
        else:
            sys.exit(__doc__)
    except (Bad, OSError, ValueError, KeyError, TypeError) as e:
        sys.exit("koval: %s" % e)
