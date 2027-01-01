#!/bin/bash
# A block: tools that a build image does not have, as one squashfs file that KOVAL lays over the image of a build
# (docs/install.md, "Blocks"). Made of Debian packages that fit one finished build image.
#
#   build.sh NAME --base IMAGE --base-sha256 HEX --output DIR (--keyring FILE | --debs DIR)
#
#   NAME       a file NAME.json beside this script: the packages to add, the first one gives the version
#   --base     a finished image of plugins/c/build-c-image.sh or plugins/rust/build-rust-image.sh, or one with the same
#              packages; it is only read
#   --keyring  Debian archive keyring: the packages are downloaded, from the mirrors below; only the pinned RSA-4096
#              keys are taken from it
#   --debs     a folder that holds exactly the .deb files instead: then nothing is downloaded, and nobody checks
#              where they come from
# Environment: SNAPSHOT (a timestamp of snapshot.debian.org, such as 20261217T000000Z: take that of the image), MIRROR,
#   SECURITY_MIRROR, ARCHIVE_KEYS (fingerprints), SOURCE_DATE_EPOCH: as in plugins/c/build-c-image.sh.
#
# apt resolves against the package list of the image, so the block holds exactly what the image lacks. A package that
# the image has in another version is refused: then block and image are not of one state of Debian. No maintainer
# script runs, and a package with a file outside /usr, or one that the image has too, is refused. block.json names the
# packages of the image that those of the block need, with their versions: the server compares them before a build.
# No root. Output: koval-block-NAME-<version>-<8 hex of block.json>-trixie.squashfs, .sha256, .packages (with the
# SHA-256 of every .deb). The same packages and the same image give the same bytes.
set -euo pipefail
umask 022
export LC_ALL=C
ulimit -c 0
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
die() { echo "build.sh: $*" >&2; exit 2; }
NAME=${1:-}; [[ "$NAME" =~ ^[a-z][a-z0-9-]{0,31}$ ]] && [ -f "$HERE/$NAME.json" ] || die "the first argument is a block: $(cd "$HERE" && ls ./*.json | sed 's|^./||; s|\.json$||' | tr '\n' ' ')"
shift
BASE='' SHA='' OUTPUT='' KEYRING='' DEBS=''
while [ $# -gt 0 ]; do
    [ $# -ge 2 ] || die "$1 needs a value"
    case "$1" in
        --base) BASE=$2 ;; --base-sha256) SHA=$2 ;; --output) OUTPUT=$2 ;; --keyring) KEYRING=$2 ;; --debs) DEBS=$2 ;;
        *) die "unknown argument: $1" ;;
    esac
    shift 2
done
[ -f "$BASE" ] && [ -n "$SHA" ] && [ -d "$OUTPUT" ] || die "--base FILE --base-sha256 HEX --output FOLDER are all needed"
[ -n "$KEYRING" ] && [ -f "$KEYRING" ] && [ -z "$DEBS" ] || { [ -z "$KEYRING" ] && [ -d "$DEBS" ]; } || die "give either --keyring FILE or --debs FOLDER"
for t in mksquashfs unsquashfs dpkg-deb python3 sha256sum; do command -v "$t" > /dev/null || die "$t is needed"; done
echo "$SHA  $BASE" | sha256sum -c --quiet - || die "$BASE does not have the digest $SHA"
OUTPUT=$(cd "$OUTPUT" && pwd)
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-1795252544}
WORK=$(mktemp -d "$OUTPUT/.block.XXXXXX")
trap 'chmod -R u+rwX "$WORK"; rm -r -- "$WORK"' EXIT
mapfile -t PACKAGES < <(python3 -I -c 'import json,sys; print(*json.load(open(sys.argv[1]))["packages"], sep="\n")' "$HERE/$NAME.json")

# ---- 1. what the image has ----
unsquashfs -cat "$BASE" var/lib/dpkg/status > "$WORK/status" && [ -s "$WORK/status" ] || die "$BASE has no list of Debian packages"
unsquashfs -cat "$BASE" etc/koval/packages.txt > "$WORK/packages.txt" && [ -s "$WORK/packages.txt" ] || die "$BASE has no /etc/koval/packages.txt"
unsquashfs -cat "$BASE" usr/lib/os-release > "$WORK/os-release" && [ -s "$WORK/os-release" ] || die "$BASE does not say what it is (/usr/lib/os-release)"
unsquashfs -lls -d '' "$BASE" > "$WORK/files"

# ---- 2. the packages ----
if [ -z "$DEBS" ]; then
    for t in apt-get gpg; do command -v "$t" > /dev/null || die "$t is needed"; done
    if [ -n "${SNAPSHOT:-}" ]; then
        [[ "$SNAPSHOT" =~ ^[0-9]{8}T[0-9]{6}Z$ ]] || die "SNAPSHOT must look like 20261217T000000Z"
        MIRROR=${MIRROR:-http://snapshot.debian.org/archive/debian/$SNAPSHOT}
        SECURITY_MIRROR=${SECURITY_MIRROR:-http://snapshot.debian.org/archive/debian-security/$SNAPSHOT}
    fi
    MIRROR=${MIRROR:-http://deb.debian.org/debian}
    SECURITY_MIRROR=${SECURITY_MIRROR:-http://security.debian.org/debian-security}
    # Archive and Security Archive Automatic Signing Keys (13/trixie), the same as in build-c-image.sh.
    SIGNERS=(04B54C3CDCA79751B16BC6B5225629DF75B188BD 5E04A1E3223A19A20706E20F9904613D4CCE68C6)
    [ -z "${ARCHIVE_KEYS:-}" ] || read -r -a SIGNERS <<< "$ARCHIVE_KEYS"
    export GNUPGHOME=$WORK/gnupg; mkdir -m 700 "$GNUPGHOME"
    gpg --batch --quiet --import "$KEYRING" 2> /dev/null || true
    for fpr in "${SIGNERS[@]}"; do
        line=$(gpg --batch --with-colons --fingerprint "$fpr" 2> /dev/null | awk -F: '$1=="pub"{print $3":"$4; exit}') || true
        [ "$line" = "4096:1" ] || die "the archive key $fpr is missing from the keyring or is not RSA-4096 (got '${line:-none}')"
    done
    A=$WORK/apt
    mkdir -p "$A/lists/partial" "$A/archives/partial" "$A/etc/none"
    gpg --batch --export "${SIGNERS[@]}" > "$A/keys.gpg"
    # Nothing of this computer's apt: its settings, its sources and its keys stay out.
    cat > "$A/apt.conf" <<CONF
Dir "$A/";
Dir::Etc "$A/etc/"; Dir::Etc::Main "absent"; Dir::Etc::Parts "none"; Dir::Etc::SourceParts "none"; Dir::Etc::SourceList "$A/sources.list";
Dir::Etc::Trusted "absent"; Dir::Etc::TrustedParts "none"; Dir::Etc::Preferences "absent"; Dir::Etc::PreferencesParts "none";
Dir::State "$A/"; Dir::State::Lists "$A/lists/"; Dir::State::status "$WORK/status"; Dir::State::extended_states "$A/extended";
Dir::Cache "$A/"; Dir::Cache::Archives "$A/archives/"; Dir::Cache::pkgcache ""; Dir::Cache::srcpkgcache "";
Dir::Log "$A/"; APT::Architecture "amd64"; APT::Architectures { "amd64"; }; APT::Sandbox::User "";
APT::Install-Recommends "false"; Acquire::Languages "none"; Debug::NoLocking "true";
CONF
    # The state of a past day says itself that it is no longer the newest.
    [ -z "${SNAPSHOT:-}" ] || echo 'Acquire::Check-Valid-Until "false";' >> "$A/apt.conf"
    for s in "$MIRROR trixie" "$MIRROR trixie-updates" "$SECURITY_MIRROR trixie-security"; do echo "deb [signed-by=$A/keys.gpg] $s main"; done > "$A/sources.list"
    APT_CONFIG=$A/apt.conf apt-get -qq --error-on=any update
    APT_CONFIG=$A/apt.conf apt-get -qq --yes --download-only install "${PACKAGES[@]}"
    DEBS=$A/archives
fi

# ---- 3. one folder out of them, and what it says of itself ----
mkdir "$WORK/tree" "$WORK/unpacked"
python3 -I - "$NAME" "$DEBS" "$WORK" "${PACKAGES[@]}" <<'PY'
import hashlib, json, os, re, shutil, stat, subprocess, sys
name, debs, work, wanted = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4:]
def die(why):
    sys.exit(f"build.sh: {why}")
def paragraphs(text):
    for block in re.split(r"\n\n+", text.strip()):
        yield dict(re.findall(r"^([A-Za-z0-9-]+): *(.*(?:\n .*)*)", block, re.M))
def names(field):
    """The packages of a Depends or Provides line: a list of alternatives for each part of it."""
    return [[re.match(r"[a-z0-9.+-]+", a.strip())[0] for a in part.split("|")] for part in field.split(",") if part.strip()]
image = {p["Package"]: p for p in paragraphs(open(f"{work}/status", encoding="utf-8").read()) if p.get("Status", "").endswith(" installed")}
# The versions as the server will read them.
listed = {l.split("\t")[0].split(":")[0]: l.split("\t")[1] for l in open(f"{work}/packages.txt", encoding="utf-8").read().splitlines() if "\t" in l}
block, digests = {}, {}
for deb in sorted(f for f in os.listdir(debs) if f.endswith(".deb")):
    path = f"{debs}/{deb}"
    control = next(paragraphs(subprocess.run(["dpkg-deb", "-f", path], check=True, capture_output=True, text=True).stdout))
    package = control["Package"]
    if package in image:
        die(f"{package} {control['Version']} is to be added, and the image has {image[package]['Version']}: block and image are not of one state of Debian (SNAPSHOT)")
    if control["Architecture"] not in ("amd64", "all") or package in block:
        die(f"{deb}: another architecture, or the package twice")
    block[package], digests[package] = control, hashlib.sha256(open(path, "rb").read()).hexdigest()
    subprocess.run(["dpkg-deb", "-x", path, f"{work}/unpacked/{package}"], check=True)
if missing := [p for p in wanted if p not in block]:
    die(f"missing: {' '.join(missing)} (or the image has them)")

def provides(packages):
    out = {p: p for p in packages}
    for p, c in packages.items():
        for alternatives in names(c.get("Provides", "")):
            out.setdefault(alternatives[0], p)
    return out
own, of_image, needs = provides(block), provides(image), {}
for package, control in block.items():
    for alternatives in names(control.get("Pre-Depends", "")) + names(control.get("Depends", "")):
        if any(a in own for a in alternatives):
            continue
        found = next((of_image[a] for a in alternatives if a in of_image), None)
        if not found:
            die(f"{package} needs {' or '.join(alternatives)}, which is neither in the image nor in the block")
        needs[found] = listed.get(found) or die(f"/etc/koval/packages.txt of the image lacks {found}")

# Every file of the image by its path; folders apart. `unsquashfs -lls`: mode owner size date time path [-> target]
files, folders = set(), set()
for line in open(f"{work}/files", encoding="utf-8", errors="surrogateescape"):
    m = re.match(r"([a-z-])\S{9} +\S+ +[\d, ]+ \d{4}-\d\d-\d\d \d\d:\d\d (/.*?)(?: -> .*)?$", line.rstrip("\n"))
    if m:
        (folders if m[1] == "d" else files).add(m[2])
if "/usr/bin/env" not in files or "/usr/bin" not in folders:
    die("the files of the image cannot be listed")
DROPPED = re.compile(r"/usr/share/(man|info|locale|lintian|bash-completion|zsh|fish|polkit-1)(/|$)|/usr/share/doc/[^/]+/(?!copyright$)")
seen = {}
for package in sorted(block):
    top = f"{work}/unpacked/{package}"
    for folder, inside, here in os.walk(top):
        for f in sorted(inside + here):
            full = os.path.join(folder, f)
            path, mode = full[len(top):], os.lstat(full).st_mode
            if DROPPED.match(path):
                continue
            if stat.S_ISDIR(mode):
                if path != "/usr" and not path.startswith("/usr/"):
                    die(f"{package} has the folder {path}: a block holds only /usr")
                if path in files:
                    die(f"{package} has the folder {path}, which is a file or a link in the image")
                continue
            if not path.startswith("/usr/") or not (stat.S_ISREG(mode) or stat.S_ISLNK(mode)) or mode & 0o6000 and stat.S_ISREG(mode):
                die(f"{package} has {path}: a block holds only plain files and links in /usr, none of them set-user-id")
            if path in files or path in folders or path in seen:
                die(f"{package} has {path}, which {seen.get(path, 'the image')} has too")
            seen[path] = package
            to = f"{work}/tree{path}"
            os.makedirs(os.path.dirname(to), exist_ok=True)
            shutil.copy2(full, to, follow_symlinks=False)
            if stat.S_ISREG(mode):
                os.chmod(to, 0o755 if mode & 0o111 else 0o644)
tree = f"{work}/tree"
version = block[wanted[0]]["Version"]
said = {"format": 1, "name": name, "version": version, "packages": {p: c["Version"] for p, c in sorted(block.items())}, "needs": dict(sorted(needs.items()))}
text = json.dumps(said, indent=1, sort_keys=True) + "\n"
open(f"{tree}/block.json", "w", encoding="utf-8").write(text)
# For KOVAL Guard, which reads the packages of an image the same way.
os.makedirs(f"{tree}/var/lib/dpkg"); os.makedirs(f"{tree}/etc")
with open(f"{tree}/var/lib/dpkg/status", "w", encoding="utf-8") as f:
    for p, c in sorted(block.items()):
        f.write("".join(f"{k}: {v}\n" for k, v in {"Package": p, "Status": "install ok installed", "Architecture": c["Architecture"], "Version": c["Version"], **({"Source": c["Source"]} if "Source" in c else {})}.items()) + "\n")
shutil.copy(f"{work}/os-release", f"{tree}/etc/os-release")
with open(f"{work}/list", "w", encoding="utf-8") as f:
    f.writelines(f"{p}\t{c['Version']}\t{c['Architecture']}\tsha256:{digests[p]}\n" for p, c in sorted(block.items()))
plain = re.sub(r"[^A-Za-z0-9.+-]", "_", version)
print(f"koval-block-{name}-{plain}-{hashlib.sha256(text.encode()).hexdigest()[:8]}-trixie", file=open(f"{work}/name", "w"))
PY

# ---- 4. the file ----
OUT=$OUTPUT/$(cat "$WORK/name")
[ ! -e "$OUT.squashfs" ] || die "$OUT.squashfs exists; blocks are never overwritten"
find "$WORK/tree" -type d -exec chmod 755 {} +
find "$WORK/tree" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
mksquashfs "$WORK/tree" "$WORK/block.squashfs" -comp zstd -Xcompression-level 15 -processors 2 -all-root -no-xattrs -no-progress -noappend > /dev/null
mv -- "$WORK/list" "$OUT.packages"
mv -- "$WORK/block.squashfs" "$OUT.squashfs"
(cd "$OUTPUT" && sha256sum "$(basename "$OUT").squashfs") | tee "$OUT.sha256"
cat "$OUT.packages"
echo "built $OUT.squashfs"
