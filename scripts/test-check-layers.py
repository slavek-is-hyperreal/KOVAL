#!/usr/bin/env python3
"""Deliberate errors for scripts/check-layers.py: each forbidden direction, in each kind of reference, must be
found; what only looks like a path must not; a check that read nothing is never "fine".

    python3 -I scripts/test-check-layers.py
"""
import contextlib, importlib.util, io, os, pathlib, posixpath, subprocess, tempfile, unittest

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_layers", HERE / "check-layers.py")
L = importlib.util.module_from_spec(spec)
spec.loader.exec_module(L)

CRATE = '[package]\nname = "x"\n'
# A small tree that is fine: every part, one file of each counted kind, one allowed reference.
BASE = {
    "Cargo.toml": '[workspace]\nmembers = ["formats/f", "core/c", "clients/k", "plugins/alpha/a"]\n',
    "formats/f/Cargo.toml": CRATE,
    "formats/f/src/lib.rs": "",
    "formats/f/data.txt": "",
    "core/c/Cargo.toml": CRATE + '[dependencies]\nf = { path = "../../formats/f" }\n',
    "core/c/src/lib.rs": "",
    "core/c/data.txt": "",
    "clients/k/Cargo.toml": CRATE,
    "clients/k/src/lib.rs": "",
    "clients/k/data.txt": "",
    "plugins/alpha/a/Cargo.toml": CRATE,
    "plugins/alpha/a/src/lib.rs": "",
    "plugins/alpha/build.sh": "#!/bin/sh\ntrue\n",
    "plugins/alpha/data.txt": "",
    "plugins/beta/data.txt": "",
    "deploy/data.txt": "",
    "docs/data.txt": "",
    "scripts/tool.sh": "true\n",
}

# Where a user of each part lives, and the folder a use of each part points at.
SOURCE = {"formats": "formats/f", "core": "core/c", "clients": "clients/k", "plugin": "plugins/alpha/a", "around": "deploy"}
TARGET = {"formats": "formats/f/data.txt", "core": "core/c/data.txt", "clients": "clients/k/data.txt",
          "plugin": "plugins/alpha/data.txt", "other plugin": "plugins/beta/data.txt", "docs": "docs/data.txt",
          "around": "deploy/data.txt"}
FORBIDDEN = {"formats": ["core", "clients", "plugin", "docs", "around"],
             "core": ["clients", "plugin", "docs", "around"],
             "clients": ["core", "plugin", "docs", "around"],
             "plugin": ["core", "clients", "other plugin", "docs", "around"],
             "around": ["plugin", "other plugin"]}
ALLOWED = {"formats": ["formats"], "core": ["core", "formats"], "clients": ["clients", "formats"],
           "plugin": ["plugin", "formats"], "around": ["formats", "core", "clients", "docs"]}


def rel(folder, target):
    return posixpath.relpath(target, folder or ".")


def cargo_folder(folder, target):
    """A crate in `folder` that depends on the crate holding `target`."""
    dep = posixpath.dirname(target)
    return {f"{folder}/Cargo.toml": CRATE + f'[dependencies]\nd = {{ path = "{rel(folder, dep)}" }}\n'}, dep


# kind -> (folder of the user, target) -> files to add. All of them must be seen.
KINDS = {
    "include_str": lambda d, t: {f"{d}/src/u.rs": f'const A: &str = include_str!("{rel(d + "/src", t)}");\n'},
    "include_bytes": lambda d, t: {f"{d}/src/u.rs": f'static A: &[u8] = include_bytes!(\n    "{rel(d + "/src", t)}"\n);\n'},
    "include concat": lambda d, t: {f"{d}/src/u.rs": f'const A: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/{rel(d, t)}"));\n'},
    "manifest join": lambda d, t: {f"{d}/src/u.rs": f'fn a() {{ let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("{rel(d, t)}"); }}\n'},
    "manifest join in steps": lambda d, t: {f"{d}/src/u.rs":
        'fn root() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR"))' + ".parent().unwrap()" * d.count("/") + ".parent().unwrap().to_path_buf() }\n"
        + "fn a() { let r = root(); let p = r" + "".join(f'.join("{x}")' for x in t.split("/")) + "; }\n"},
    "manifest ancestors": lambda d, t: {f"{d}/src/u.rs":
        f'fn a() {{ let r = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth({d.count("/") + 1}).unwrap(); r.join("{t}"); }}\n'},
    "manifest format": lambda d, t: {f"{d}/src/u.rs": f'fn a() {{ let p = format!("{{}}/{rel(d, t)}", env!("CARGO_MANIFEST_DIR")); }}\n'},
    "#[path]": lambda d, t: {f"{d}/src/u.rs": f'#[path = "{rel(d + "/src", t)}"]\nmod m;\n'},
    "build.rs": lambda d, t: {f"{d}/build.rs": f'fn main() {{ println!("cargo:rerun-if-changed={rel(d, t)}"); }}\n'},
    "path in a string": lambda d, t: {f"{d}/src/u.rs": f'const T: [&str; 1] = ["{t}"];\n'},
    "shell from the root": lambda d, t: {f"{d}/u.sh": f'cat "$REPO/{t}"\n'},
    "shell, bare word": lambda d, t: {f"{d}/u.sh": f"sed -n 1p {t}\n"},
    "shell relative": lambda d, t: {f"{d}/u.sh": f"cat {rel(d, t) if rel(d, t).startswith('..') else t}\n"},
    "shell in $( )": lambda d, t: {f"{d}/u.sh": f'V="$(sed -n 1p "$REPO/{t}")"\n'},
    "shell script in quotes": lambda d, t: {f"{d}/u.sh": f"ssh host '\n  cat \"$REPO/{t}\"\n'\n"},
    "shell -c": lambda d, t: {f"{d}/u.sh": f'bash -c "cat {t}"\n'},
    "shell heredoc": lambda d, t: {f"{d}/u.sh": f"bash <<'EOF'\nit's here\ncat {t}\nEOF\n"},
    "shell without suffix": lambda d, t: {f"{d}/u": f"#!/usr/bin/env bash\ncat $REPO/{t}\n"},
    "git archive": lambda d, t: {f"{d}/u.sh": f'git archive --prefix=x/ "$COMMIT:{t}" > x.tar\n'},
    "python string": lambda d, t: {f"{d}/u.py": f'open(ROOT / "{t}")\n'},
    "python /": lambda d, t: {f"{d}/u.py": "p = ROOT " + "".join(f'/ "{x}"' for x in t.split("/")) + "\n"},
    "python join": lambda d, t: {f"{d}/u.py": "import os\np = os.path.join(HERE, " + ", ".join(f'"{x}"' for x in rel(d, t).split("/") if x) + ")\n"} if rel(d, t).startswith("..") else {f"{d}/u.py": "import os\np = os.path.join(ROOT, " + ", ".join(f'"{x}"' for x in t.split("/")) + ")\n"},
    "Dockerfile": lambda d, t: {f"{d}/Dockerfile": f"FROM scratch\nCOPY {t} /x\n"},
    "CMake own dir": lambda d, t: {f"{d}/CMakeLists.txt": f'set(A "${{CMAKE_CURRENT_SOURCE_DIR}}/{rel(d, t)}")\n'},
    "CMake root": lambda d, t: {f"{d}/CMakeLists.txt": f"set(B ${{CMAKE_SOURCE_DIR}}/{t})\n"},
    "yaml relative": lambda d, t: {f"{d}/compose.yaml": f"# it's a list\nvolumes:\n  - ./{rel(d, t)}:/x\n"},
    "yaml from the root": lambda d, t: {f"{d}/compose.yaml": f"volumes:\n  - {t}:/y\n"},
    "shell -ec": lambda d, t: {f"{d}/u.sh": f'bash -ec "cat {t}"\n'},
    "python +": lambda d, t: {f"{d}/u.py": f'open(REPO + "/{t}")\n'},
    "python f-string": lambda d, t: {f"{d}/u.py": f'open(f"{{ROOT}}/{t}")\n'},
    "rust format with a name": lambda d, t: {f"{d}/src/u.rs": f'fn a() {{ let p = format!("{{root}}/{t}"); }}\n'},
    "rust format without a name": lambda d, t: {f"{d}/src/u.rs": f'fn a() {{ let p = format!("{{}}/{t}", root); }}\n'},
    "C include": lambda d, t: {f"{d}/u.c": f'#include "{rel(d, t)}"\n'} if rel(d, t).startswith("..") else {f"{d}/u.c": f'#include "../{posixpath.basename(d)}/{rel(d, t)}"\n'},
}


def run(files, exceptions=(), links=()):
    with tempfile.TemporaryDirectory() as tmp:
        for name, text in files.items():
            p = pathlib.Path(tmp, name)
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        for name, to in links:
            pathlib.Path(tmp, name).parent.mkdir(parents=True, exist_ok=True)
            os.symlink(to, pathlib.Path(tmp, name))
        return L.check(tmp, list(exceptions))[0]


class Directions(unittest.TestCase):
    def test_the_base_tree_is_fine(self):
        self.assertEqual(run(BASE), [])

    def test_every_forbidden_direction_of_every_kind(self):
        seen = 0
        for user, targets in FORBIDDEN.items():
            for to in targets:
                for kind, make in KINDS.items():
                    d, t = SOURCE[user], TARGET[to]
                    if user == "around" and kind.startswith(("include", "manifest", "#[", "build", "path in", "rust")):
                        continue                # deploy/ holds no crate
                    if to == user == "plugin":
                        continue
                    with self.subTest(user=user, to=to, kind=kind):
                        found = run({**BASE, **make(d, t)})
                        self.assertTrue(any("may not use " + t in f for f in found), found)
                        self.assertFalse([f for f in found if "may not use" not in f], found)
                        seen += 1
        self.assertGreater(seen, 400)

    def test_allowed_directions(self):
        for user, targets in ALLOWED.items():
            for to in targets:
                for kind, make in KINDS.items():
                    if user == "around" and kind.startswith(("include", "manifest", "#[", "build", "path in", "rust")):
                        continue
                    with self.subTest(user=user, to=to, kind=kind):
                        self.assertEqual(run({**BASE, **make(SOURCE[user], TARGET[to])}), [])

    def test_a_whole_folder_of_plugins(self):
        for name, text in {
            "u.sh": 'cat "$REPO"/plugins/*/manifest.json\n',
            "v.sh": 'cat "$REPO/plugins/$id/build.sh"\n',
            "w.sh": "ls plugins/*\n",
            "x.sh": 'ls "$REPO/plugins"\n',
            "y.sh": 'git archive "$COMMIT:plugins" > x.tar\n',
            "u.py": 'd = ROOT / "plugins"\n',
            "v.py": 'import os\nd = os.path.join(ROOT, "plugins")\n',
            "w.py": 'd = REPO + "/plugins"\n',
            "Dockerfile": "FROM scratch\nCOPY plugins /x\n",
            "src/u.rs": 'fn a() { let p = format!("{repo}/plugins/{id}/x"); }\n',
        }.items():
            with self.subTest(name):
                found = run({**BASE, "core/c/" + name: text})
                self.assertTrue(any("core may not use plugins (" in f for f in found), found)

    def test_cargo_dependencies(self):
        for user, targets in FORBIDDEN.items():
            for to in targets:
                if to in ("docs", "around"):
                    continue
                with self.subTest(user=user, to=to):
                    folder = SOURCE[user]
                    target = {"formats": "formats/o", "core": "core/o", "clients": "clients/o",
                              "plugin": "plugins/alpha/o", "other plugin": "plugins/beta/o"}[to]
                    files, dep = cargo_folder(folder, target + "/Cargo.toml")
                    found = run({**BASE, **files, target + "/Cargo.toml": CRATE})
                    self.assertTrue(any(f"may not use {dep} " in f for f in found), found)

    def test_cargo_other_forms(self):
        member = "core/c/Cargo.toml"
        root = BASE["Cargo.toml"] + '[workspace.dependencies]\nbad = { path = "plugins/alpha/a" }\n'
        for name, text in {
            "dev": '[dev-dependencies]\nd = { path = "../../plugins/alpha/a" }\n',
            "build": '[build-dependencies]\nd = { path = "../../plugins/alpha/a" }\n',
            "target": '[target.\'cfg(unix)\'.dependencies]\nd = { path = "../../plugins/alpha/a" }\n',
            "workspace": "[dependencies]\nbad = { workspace = true }\n",
            "lib path": '[lib]\npath = "../../plugins/alpha/a/src/lib.rs"\n',
            "bin path": '[[bin]]\nname = "b"\npath = "../../plugins/alpha/a/src/lib.rs"\n',
            "package.build": 'build = "../../plugins/alpha/a/src/lib.rs"\n',
        }.items():
            with self.subTest(name):
                found = run({**BASE, "Cargo.toml": root, member: CRATE + text})
                self.assertTrue(any("core may not use plugins/alpha/a" in f for f in found), found)

    def test_a_patch_of_the_workspace_may_not_bring_a_plugin_in(self):
        found = run({**BASE, "Cargo.toml": BASE["Cargo.toml"] + '[patch.crates-io]\nserde = { path = "plugins/alpha/a" }\n'})
        self.assertTrue(any("brings in a plugin" in f for f in found), found)

    def test_workspace_members_are_not_a_use(self):
        self.assertEqual(run(BASE), [])

    def test_symbolic_link(self):
        found = run(BASE, links=[("core/c/rules", "../../plugins/beta")])
        self.assertTrue(any("core may not use plugins/beta" in f for f in found), found)


class OnlyLooksLikeAPath(unittest.TestCase):
    T = "plugins/beta/data.txt"

    def fine(self, name, text):
        with self.subTest(name=name, text=text):
            self.assertEqual(run({**BASE, name: text}), [])

    def test_rust(self):
        u, t = "core/c/src/u.rs", self.T
        r = "../../../" + t
        self.fine(u, f'// include_str!("{r}")\n/* a /* nested */ "{t}" include_str!("{r}") */\n')
        self.fine(u, f'/// see "{t}"\nfn a() {{}}\n')
        self.fine(u, f'const E: &str = "rebuild it with {t}";\n')
        self.fine(u, f'const E: &str = "include_str!(\\"{r}\\")";\n')
        self.fine(u, f'const E: &str = r#"\n[[bin]]\npath = "{t}"\n"#;\n')
        self.fine(u, 'const E: &str = "../../etc/passwd";\nconst F: &str = "plugins/none/such";\n')
        self.fine(u, "fn a<'x>(q: char) { let c = '\"'; let d = '\\''; } // \"" + t + "\"\n")
        self.fine(u, 'fn a(dir: &Path) { dir.join("plugins").join("beta"); }\n')
        self.fine(u, 'fn a() { let out = run(root.join("x")); out.join("y"); }\n')

    def test_a_name_lives_until_the_next_fn(self):
        self.assertEqual(run({**BASE, "core/c/src/u.rs":
            'fn a() { let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("data.txt"); }\n'
            'fn b() { use other::fixtures; let r = fixtures::dir("x"); r.join("gone"); fixtures.join("gone"); }\n'}), [])

    def test_after_a_comment_and_a_char_the_code_is_still_read(self):
        found = run({**BASE, "core/c/src/u.rs": "/* \" */ fn a<'x>() { let c = '\"'; }\nconst A: &str = include_str!(\"../../../%s\");\n" % self.T})
        self.assertTrue(any("u.rs:2: core may not use " + self.T in f for f in found), found)

    def test_scripts(self):
        t = self.T
        self.fine("core/c/u.sh", f"# cat {t}\ntrue # {t}\n")
        self.fine("core/c/u.sh", f'echo "rebuild it with {t}"\necho \'see $REPO/{t} for more\'\n')
        self.fine("core/c/u.sh", f"cat <<EOF\n# {t}\nEOF\n")
        self.fine("core/c/u.sh", "echo ${#x} a#b\n")
        self.fine("core/c/u.py", f'"""Reads {t}."""\n# open("{t}")\nprint("see {t} for more")\n')
        self.fine("core/c/u.py", f'def a():\n    "{t}"\n')
        self.fine("core/c/Dockerfile", f"# COPY {t} /x\n")
        self.fine("core/c/u.c", f'// #include "../../../{t}"\n')

    def test_words_and_web_addresses(self):
        self.fine("core/c/u.sh", "echo plugins\nx plugins\n")
        self.fine("core/c/src/u.rs", 'fn a() { let u = format!("{url}/plugins/{id}"); let v = format!("{}/plugins/{}", a, b); }\n')
        self.fine("core/c/u.py", 'u = URL + "/plugins/none"\nv = f"{url}/plugins/{x}"\n')

    def test_markdown_is_not_read(self):
        self.fine("core/c/README.md", f"[x](../../{self.T})\n")

    def test_free_folders_are_not_checked(self):
        self.fine("scripts/u.sh", f"cat {self.T}\n")


class Refusals(unittest.TestCase):
    def test_a_path_that_leaves_the_repository(self):
        for name, text in {
            "core/c/src/u.rs": 'const A: &str = include_str!("../../../../../x");\n',
            "core/c/src/v.rs": 'fn a() { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../x"); }\n',
            "core/c/Cargo.toml": CRATE + '[dependencies]\nd = { path = "../../../x" }\n',
            "core/c/u.sh": "cat ../../../x/y\n",
        }.items():
            with self.subTest(name):
                found = run({**BASE, name: text})
                self.assertTrue(any("leaves the repository" in f for f in found), found)
        found = run(BASE, links=[("core/c/l", "../../../x")])
        self.assertTrue(any("leaves the repository" in f for f in found), found)

    def test_stale_paths(self):
        for name, text in {
            "core/c/src/u.rs": 'const A: &str = include_str!("gone.txt");\n',
            "core/c/u.sh": 'cat "$REPO/deploy/gone.sh"\n',
            "deploy/u.sh": 'cat "$REPO/server/gone.sh"\n',
            "deploy/v.sh": 'git archive "$COMMIT" server/tests/fixtures > x.tar\n',
        }.items():
            with self.subTest(name):
                found = run({**BASE, name: text})
                self.assertTrue(any("stale path" in f for f in found), found)

    def test_an_include_that_cannot_be_read(self):
        found = run({**BASE, "core/c/src/u.rs": "const A: &str = include_str!(SOMEWHERE);\n"})
        self.assertTrue(any("cannot tell" in f for f in found), found)

    def test_exceptions(self):
        files = {**BASE, "core/c/u.sh": "cat plugins/beta/data.txt\n"}
        one = ("core/c/u.sh", "plugins/beta/data.txt", "why", "1")
        self.assertEqual(run(files, [one]), [])
        found = run(BASE, [one])
        self.assertTrue(any("no longer used" in f for f in found), found)
        # Exact names: a folder or another target does not cover a file, and one unused of two is found.
        found = run(files, [("core/c/u.sh", "plugins/beta", "why", "1")])
        self.assertEqual(len(found), 2, found)
        found = run(files, [one, ("core/c/u.sh", "plugins/alpha/data.txt", "why", "1")])
        self.assertEqual(len(found), 1, found)
        # An exception does not excuse a reference that the rules allow: it is unused.
        found = run(BASE, [("core/c/Cargo.toml", "formats/f", "why", "1")])
        self.assertTrue(any("no longer used" in f for f in found), found)

    def test_an_empty_tree_is_not_fine(self):
        found = run({})
        for words in ("formats/ is not there", "read no cargo", "read no rust", "read no script", "no reference at all"):
            self.assertTrue(any(words in f for f in found), (words, found))

    def test_a_tree_without_references_is_not_fine(self):
        found = run({**BASE, "core/c/Cargo.toml": CRATE})
        self.assertEqual(found, ["found no reference at all: this check looked at nothing"])

    def test_an_unknown_folder(self):
        found = run({**BASE, "server/src/lib.rs": ""})
        self.assertTrue(any(f.startswith("server/ is a folder that belongs to no part") for f in found), found)

    def test_command_line(self):
        with tempfile.TemporaryDirectory() as tmp:
            r = subprocess.run(["python3", "-I", str(HERE / "check-layers.py"), tmp], capture_output=True, text=True)
            self.assertEqual(r.returncode, 1, r.stdout)
            self.assertIn("read 0 files", r.stdout)
            for name, text in BASE.items():
                p = pathlib.Path(tmp, name)
                p.parent.mkdir(parents=True, exist_ok=True)
                p.write_text(text)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                self.assertEqual(L.main(["--list", tmp], []), 0)
            self.assertIn("core/c/Cargo.toml:4 -> formats/f", out.getvalue())
            self.assertIn("1 references", out.getvalue())


if __name__ == "__main__":
    unittest.main()
