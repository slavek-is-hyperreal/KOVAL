#!/usr/bin/env python3
"""Are the served probe binaries built from the probe source in this tree?

    python3 -I scripts/check-probes.py                 exit 1 when not (for CI)
    ... --require-committed                            used by build-probes.sh before building
    ... --record <cargo version> <name>...             used by build-probes.sh after building

The source is identified by the content of its files and of the locked versions of the probe's
dependencies, so neither file times nor unrelated commits matter.
"""
import hashlib, json, pathlib, subprocess, sys, tomllib

REPO = pathlib.Path(__file__).resolve().parent.parent
ASSETS = REPO / "core/server/src/assets"
MANIFEST = ASSETS / "probes.json"
NAMES = ["aarch64", "armv6", "i686", "x86_64"]


def source_files():
    fixed = ["clients/probe/Cargo.toml", "formats/lang/Cargo.toml", "formats/lang/src/lib.rs", "formats/schema/Cargo.toml", "formats/schema/src/hardware.rs", "scripts/build-probes.sh"]
    return sorted(fixed + [str(p.relative_to(REPO)) for p in (REPO / "clients/probe/src").rglob("*.rs")]
                  + [str(p.relative_to(REPO)) for part in ("clients/probe", "formats/lang") for p in (REPO / part / "lang").glob("*.po")])


def locked_dependencies():
    """name and version of everything the probe depends on, from Cargo.lock."""
    packages = tomllib.loads((REPO / "Cargo.lock").read_text())["package"]
    by_name = {}
    for p in packages:
        by_name.setdefault(p["name"], []).append(p)
    seen, todo = set(), ["probe"]
    while todo:
        name, _, version = todo.pop().partition(" ")
        for p in by_name[name]:
            key = f'{p["name"]} {p["version"]}'
            if (not version or version == p["version"]) and key not in seen:
                seen.add(key)
                todo.extend(" ".join(d.split()[:2]) for d in p.get("dependencies", []))
    return sorted(seen)


def source_hash():
    h = hashlib.sha256()
    for name in source_files():
        data = (REPO / name).read_bytes()
        h.update(f"{name}\0{len(data)}\0".encode() + data)
    h.update("\n".join(locked_dependencies()).encode())
    return h.hexdigest()


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def git(*args):
    return subprocess.run(["git", "-C", str(REPO), *args], check=True, capture_output=True, text=True).stdout.strip()


def main(argv):
    if argv[:1] == ["--require-committed"]:
        changed = git("status", "--porcelain", "--", *source_files(), "Cargo.lock")
        if changed:
            print(f"uncommitted changes in the probe source; commit them first:\n{changed}", file=sys.stderr)
            return 1
        return 0
    if argv[:1] == ["--record"]:
        manifest = {
            "source_commit": git("rev-parse", "HEAD"),
            "source_sha256": source_hash(),
            "toolchain": argv[1],
            "binaries": {f"probe_{n}": sha256(ASSETS / f"probe_{n}") for n in sorted(argv[2:])},
        }
        MANIFEST.write_text(json.dumps(manifest, indent=2) + "\n")
        print(MANIFEST.read_text(), end="")
        return 0
    if argv:
        print(__doc__, file=sys.stderr)
        return 2
    problems = []
    try:
        manifest = json.loads(MANIFEST.read_text())
    except (OSError, ValueError) as e:
        print(f"{MANIFEST.relative_to(REPO)}: {e}", file=sys.stderr)
        return 1
    if manifest.get("source_sha256") != source_hash():
        problems.append(f'the probe source changed after the binaries were built (from commit {manifest.get("source_commit")})')
    for n in NAMES:
        path = ASSETS / f"probe_{n}"
        if manifest.get("binaries", {}).get(path.name) != sha256(path):
            problems.append(f"{path.name} is not the recorded binary")
    for p in problems:
        print(p, file=sys.stderr)
    if problems:
        print("run scripts/build-probes.sh and commit core/server/src/assets", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
