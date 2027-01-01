#!/usr/bin/env python3
"""build.sh without a network: small packages made here, a small image, and a signed archive of them in a folder.

    python3 -I deploy/blocks/test-build.py

Needs dpkg-deb, apt-get, apt-ftparchive, gpg, mksquashfs and unsquashfs; without one of them it says NOT RUN and fails."""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
TOOLS = ["dpkg-deb", "apt-get", "apt-ftparchive", "gpg", "mksquashfs", "unsquashfs"]
ENV = {"PATH": "/usr/sbin:/usr/bin:/sbin:/bin", "HOME": "/nonexistent", "TMPDIR": tempfile.gettempdir()}
SUITES = ["trixie", "trixie-updates", "trixie-security"]


def run(*command, env=None, **more):
    return subprocess.run([str(c) for c in command], env={**ENV, **(env or {})}, capture_output=True, text=True, **more)


def made(*command, **more):
    done = run(*command, **more)
    assert done.returncode == 0, f"{command}: {done.stdout}{done.stderr}"
    return done.stdout


def deb(folder, package, version, files, depends="", architecture="all", more=""):
    """One package. `files`: path to text, or to a link (`-> target`), or to (text, mode)."""
    tree = Path(tempfile.mkdtemp(dir=folder))
    (tree / "DEBIAN").mkdir(mode=0o755)
    (tree / "DEBIAN/control").write_text(f"Package: {package}\nVersion: {version}\nArchitecture: {architecture}\nMaintainer: T <t@example.invalid>\n" + (f"Depends: {depends}\n" if depends else "") + more + f"Description: {package}\n")
    # No script of a package may run.
    (tree / "DEBIAN/postinst").write_text("#!/bin/sh\ntouch /tmp/koval-block-script-ran\nexit 1\n")
    (tree / "DEBIAN/postinst").chmod(0o755)
    for path, content in files.items():
        text, mode = content if isinstance(content, tuple) else (content, 0o644)
        at = tree / path
        at.parent.mkdir(parents=True, exist_ok=True)
        if text.startswith("-> "):
            at.symlink_to(text[3:])
        else:
            at.write_text(text)
            at.chmod(mode)
    os.chmod(tree, 0o755)
    to = folder / f"{package}_{version}_{architecture}.deb"
    made("dpkg-deb", "--root-owner-group", "-b", tree, to)
    shutil.rmtree(tree)
    return to


GOOD = {
    "meson": ("1.7.0-1", {"usr/bin/meson": ("#!/bin/sh\necho 1.7.0\n", 0o755), "usr/lib/python3/dist-packages/mesonbuild/a.py": "a\n", "usr/share/doc/meson/copyright": "c\n", "usr/share/doc/meson/changelog": "x\n", "usr/share/man/man1/meson.1": "m\n"}, "ninja-build (>= 1.6), python3:any, setuptools-virtual | nothing"),
    "ninja-build": ("1.12.1-1", {"usr/bin/ninja": ("#!/bin/sh\n", 0o755)}, "libc6 (>= 2.38)"),
    "nasm": ("2.16.03-1", {"usr/bin/nasm": ("#!/bin/sh\n", 0o755), "usr/bin/ndisasm": "-> nasm"}, "libc6 (>= 2.38)"),
    "python3-setuptools": ("78.1.1-0.1", {"usr/lib/python3/dist-packages/setuptools/b.py": "b\n"}, "python3"),
}


class Build(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.dir)
        self.debs, self.out = self.dir / "debs", self.dir / "out"
        self.debs.mkdir()
        self.out.mkdir()
        self.image = self.base()

    def base(self, python="3.13.5-1", more=""):
        tree = Path(tempfile.mkdtemp(dir=self.dir))
        for path, text in {
            "usr/bin/env": "x", "usr/bin/python3": "x", "usr/lib/os-release": 'ID=debian\nVERSION_ID="13"\n', "usr/lib/python3/dist-packages/yaml.py": "y", "usr/share/doc/libc6/copyright": "c",
            "var/lib/dpkg/status": f"Package: python3\nStatus: install ok installed\nVersion: {python}\nArchitecture: amd64\nMulti-Arch: allowed\nDescription: p\n more: than one line\n\nPackage: libc6\nStatus: install ok installed\nArchitecture: amd64\nVersion: 2.41-12+deb13u6\nDescription: c\n\nPackage: gone\nStatus: deinstall ok config-files\nArchitecture: amd64\nVersion: 1\nDescription: g\n{more}",
            "etc/koval/packages.txt": f"libc6:amd64\t2.41-12+deb13u6\npython3\t{python}\n",
        }.items():
            (tree / path).parent.mkdir(parents=True, exist_ok=True)
            (tree / path).write_text(text)
        os.symlink("usr/bin", tree / "bin")
        os.symlink("python3", tree / "usr/share/link")
        to = self.dir / f"{tree.name}.squashfs"
        made("mksquashfs", tree, to, "-all-root", "-quiet", "-no-progress")
        return to

    def packages(self, **change):
        for p, (version, files, depends) in GOOD.items():
            more = "Provides: setuptools-virtual (= 1)\n" if p == "python3-setuptools" else ""
            at = {"version": version, "files": dict(files), "depends": depends, **change.get(p.replace("-", "_"), {})}
            deb(self.debs, p, at["version"], at["files"], at["depends"], "all" if p.startswith(("meson", "python")) else "amd64", more)

    def build(self, *more, env=None):
        sha = hashlib.sha256(self.image.read_bytes()).hexdigest()
        return run("bash", HERE / "build.sh", "meson", "--base", self.image, "--base-sha256", sha, "--output", self.out, *(more or ("--debs", self.debs)), env=env)

    def refused(self, words, *more, env=None):
        done = self.build(*more, env=env)
        self.assertNotEqual(done.returncode, 0, done.stdout)
        self.assertIn(words, done.stderr)
        self.assertEqual(os.listdir(self.out), [], "nothing is left")

    def block(self):
        return next(self.out.glob("*.squashfs"))

    def test_what_a_block_holds(self):
        self.packages()
        done = self.build()
        self.assertEqual(done.returncode, 0, done.stderr)
        block = self.block()
        self.assertRegex(block.name, r"^koval-block-meson-1\.7\.0-1-[0-9a-f]{8}-trixie\.squashfs$")
        said = json.loads(made("unsquashfs", "-cat", block, "block.json"))
        self.assertEqual((said["format"], said["name"], said["version"]), (1, "meson", "1.7.0-1"))
        self.assertEqual(said["needs"], {"libc6": "2.41-12+deb13u6", "python3": "3.13.5-1"})
        self.assertEqual(said["packages"], {p: v[0] for p, v in GOOD.items()})
        files = {l.removeprefix("squashfs-root/") for l in made("unsquashfs", "-l", block).splitlines()}
        for there in ("usr/bin/meson", "usr/bin/ndisasm", "usr/lib/python3/dist-packages/setuptools/b.py", "usr/share/doc/meson/copyright", "etc/os-release"):
            self.assertIn(there, files)
        for gone in ("usr/share/doc/meson/changelog", "usr/share/man", "DEBIAN"):
            self.assertNotIn(gone, files)
        self.assertIn("Package: nasm\nStatus: install ok installed\nArchitecture: amd64\nVersion: 2.16.03-1\n", made("unsquashfs", "-cat", block, "var/lib/dpkg/status"))
        self.assertEqual(block.stat().st_size % 512, 0, "a disk of whole sectors")
        listed = (self.out / block.name.replace(".squashfs", ".packages")).read_text()
        self.assertIn(hashlib.sha256((self.debs / "meson_1.7.0-1_all.deb").read_bytes()).hexdigest(), listed)
        self.assertFalse(Path("/tmp/koval-block-script-ran").exists())
        # Never over another one; and the same again gives the same bytes.
        self.assertIn("never overwritten", self.build().stderr)
        first = block.read_bytes()
        shutil.rmtree(self.out)
        self.out.mkdir()
        self.assertEqual(self.build().returncode, 0)
        self.assertEqual(self.block().read_bytes(), first)
        self.assertEqual([p for p in os.listdir(self.out) if p.startswith(".")], [])

    def test_what_does_not_fit_is_refused(self):
        bin_ = {"usr/bin/meson": ("x", 0o755)}
        cases = [
            ({"meson": {"files": {**bin_, "usr/bin/python3": "x"}}}, "/usr/bin/python3, which the image has too"),
            ({"meson": {"files": {**bin_, "usr/share/link": "x"}}}, "/usr/share/link, which the image has too"),
            ({"meson": {"files": {**bin_, "usr/share/link/x": "x"}}}, "the folder /usr/share/link, which is a file or a link in the image"),
            ({"meson": {"files": {**bin_, "usr/lib/python3": "-> /tmp"}}}, "/usr/lib/python3, which the image has too"),
            ({"meson": {"files": {**bin_, "usr/bin/ninja": "x"}}}, "/usr/bin/ninja, which"),
            ({"meson": {"files": {**bin_, "etc/x": "x"}}}, "the folder /etc: a block holds only /usr"),
            ({"meson": {"files": {**bin_, "usr/bin/su": ("x", 0o4755)}}}, "none of them set-user-id"),
            ({"meson": {"depends": "ninja-build, python3-jaraco"}}, "meson needs python3-jaraco, which is neither"),
            ({"meson": {"depends": "gone"}}, "meson needs gone, which is neither"),
        ]
        for change, words in cases:
            with self.subTest(words):
                shutil.rmtree(self.debs)
                self.debs.mkdir()
                self.packages(**change)
                self.refused(words)
        shutil.rmtree(self.debs)
        self.debs.mkdir()
        self.packages()
        deb(self.debs, "libc6", "2.41-13", {"usr/lib/libc.so.6": "x"}, architecture="amd64")
        self.refused("libc6 2.41-13 is to be added, and the image has 2.41-12+deb13u6")
        (self.debs / "libc6_2.41-13_amd64.deb").unlink()
        (self.debs / "nasm_2.16.03-1_amd64.deb").unlink()
        self.refused("missing: nasm")

    def archive(self, packages):
        """A signed archive in a folder, as Debian's: three suites, the packages in the first."""
        keys, root = self.dir / "gnupg", self.dir / "archive"
        keys.mkdir(mode=0o700)
        env = {"GNUPGHOME": str(keys)}
        made("gpg", "--batch", "--quiet", "--passphrase", "", "--quick-gen-key", "T <t@example.invalid>", "rsa4096", "sign", "never", env=env)
        fpr = next(l.split(":")[9] for l in made("gpg", "--batch", "--with-colons", "--fingerprint", env=env).splitlines() if l.startswith("fpr"))
        (self.dir / "ring.gpg").write_bytes(subprocess.run(["gpg", "--batch", "--export"], env={**ENV, **env}, capture_output=True, check=True).stdout)
        (root / "pool").mkdir(parents=True)
        for p in packages:
            shutil.copy(p, root / "pool")
        for n, suite in enumerate(SUITES):
            at = root / f"dists/{suite}/main/binary-amd64"
            at.mkdir(parents=True)
            (at / "Packages").write_text(made("apt-ftparchive", "packages", "pool", cwd=root) if n == 0 else "")
            release = made("apt-ftparchive", "-o", f"APT::FTPArchive::Release::Suite={suite}", "-o", f"APT::FTPArchive::Release::Codename={suite}", "-o", "APT::FTPArchive::Release::Components=main", "-o", "APT::FTPArchive::Release::Architectures=amd64", "release", f"dists/{suite}", cwd=root)
            (root / f"dists/{suite}/Release").write_text(release)
            made("gpg", "--batch", "--yes", "--clearsign", "-o", root / f"dists/{suite}/InRelease", root / f"dists/{suite}/Release", env=env)
        return {"MIRROR": f"copy:{root}", "SECURITY_MIRROR": f"copy:{root}", "ARCHIVE_KEYS": fpr}, root

    def test_apt_takes_exactly_what_the_image_lacks(self):
        self.packages()
        deb(self.debs, "unrelated", "1", {"usr/bin/u": "x"})
        env, root = self.archive(self.debs.glob("*.deb"))
        ring = ("--keyring", self.dir / "ring.gpg")
        done = self.build(*ring, env=env)
        self.assertEqual(done.returncode, 0, done.stderr)
        said = json.loads(made("unsquashfs", "-cat", self.block(), "block.json"))
        self.assertEqual(said["packages"], {p: v[0] for p, v in GOOD.items()})
        for f in self.out.iterdir():
            f.unlink()
        # A key that is not in the keyring, and a package that the archive did not sign for.
        self.refused("is missing from the keyring", *ring, env={**env, "ARCHIVE_KEYS": "0" * 40})
        # (a longer one: apt compares size and digest)
        with open(root / "pool/nasm_2.16.03-1_amd64.deb", "ab") as f:
            f.write(b"x")
        self.refused("", *ring, env=env)
        # A list that was changed after it was signed.
        packages = root / "dists/trixie/main/binary-amd64/Packages"
        packages.write_text(packages.read_text().replace("nasm", "nasn"))
        self.refused("", *ring, env=env)


if __name__ == "__main__":
    missing = [t for t in TOOLS if not shutil.which(t, path=ENV["PATH"])]
    if missing:
        sys.exit(f"NOT RUN: without {', '.join(missing)}")
    unittest.main()
