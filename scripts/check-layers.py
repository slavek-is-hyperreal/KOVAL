#!/usr/bin/env python3
"""Does every part of the repository use only what it may use?

    python3 -I scripts/check-layers.py [--list] [REPOSITORY]

formats/ uses formats/. core/ uses core/ and formats/. clients/ uses clients/ and formats/. A plugin uses its
own folder and formats/. So nobody uses a plugin, and no plugin uses another. deploy/, action/ and cacheparams/
stand around the layers: they may use everything but a plugin. scripts/, docs/, site/, .github/, ideas/,
archive/ and the files of the root are tools and texts of the repository: they are not checked (they may read
everything), and the four layers may not use them.

Read: path dependencies of Cargo.toml; include_str!, include_bytes!, include!, #[path], CARGO_MANIFEST_DIR
joins, build.rs and paths written as whole strings in Rust; paths in shell, Python, Dockerfile, CMake, Makefile
and YAML files; #include "../..." in C; symbolic links. Comments and paths inside a sentence are not uses.
Workspace `members` is not a use.

NOT seen: paths put together at run time, `cargo -p <crate>` by name, workflows (.github is not checked).

The exceptions are listed below. One that is no longer used is an error, so the list only gets shorter.
`--list` prints every reference that goes from one part to another.
"""
import ast, os, pathlib, posixpath, re, subprocess, sys, tomllib

LAYERS = ("formats", "core", "clients", "plugins")
AROUND = ("deploy", "action", "cacheparams")
FREE = ("scripts", "docs", "site", "ideas", "archive")          # and every folder whose name starts with a dot
TOPS = LAYERS + AROUND + FREE
# Where the folders were before they moved: a path of a script that still names one of them is stale.
GONE = ("server", "cli", "panel", "probe", "schema", "lang", "provenance", "swarog", "doctor")
BUILD_OUTPUT = {"build", "target"}

# A variable that stands for the repository, by its name.
REPO_NAME = r"(?i)\w*(repo|root|top)\w*"

# (file, target, why it is so today, the task that ends it). Exact names only: no patterns, no folders for files.
EXCEPTIONS = []
_S = "core/server/src/"
_F = "core/server/tests/fixtures/"


def _except(task, why, source, *targets):
    EXCEPTIONS.extend((source, target, why, task) for target in targets)


_except("11", "the server's own scan, used without a scanner plugin, is the doctor's", "core/server/Cargo.toml", "plugins/doctor")
_except("11", "the doctor compiles SWARog's rules in; its test counts the folder", "plugins/doctor/src/rules.rs",
        "plugins/swarog/rules",
        *(f"plugins/swarog/rules/{n}.automagicon" for n in (
            "amx asm avx avx512 bf16 bmi crypto float512 fma fp16a fp16b intext mem512 sse sse3avx system wide512").split()))
_except("12", "the server compiles SWARog's link rules in and tests them with its tools", _S + "extlink.rs",
        *("plugins/swarog/rules/link" + p for p in ("", "/libc.automagicon", "/src/ct_memcmp.c", "/oracle/cmp3.c")),
        "plugins/swarog/tools/automagicon/automagicon.py")
_except("12", "tests of the server scan their builds with SWARog's tool", _S + "worker.rs", "plugins/swarog/tools/check-isa.sh")
_except("12", "tests compare the server's lists with SWARog's rules", _S + "swarog.rs", "plugins/swarog/rules")
_except("12", "tests compare the server's lists with SWARog's rules", _S + "swarog_hint.rs", "plugins/swarog/rules")
_except("8", "the server compiles the C guest script in", _S + "sandbox/mod.rs", "plugins/c/guest-build-c.sh")
_except("10", "the server compiles the Rust guest script in", _S + "sandbox/mod.rs", "plugins/rust/guest-build-rust.sh")
_except("9", "a test builds with the example plugin", _S + "plugins/any_language_tests.rs",
        "plugins/example", "plugins/example/plugin", "plugins/example/manifest.json")
_except("8", "a test lists the plugin's files: which are in the cache key", _S + "buildid.rs", "plugins/c")
_except("10", "a test lists the plugin's files: which are in the cache key", _S + "buildid.rs", "plugins/rust")
_except("12", "the C image holds SWARog, proven on the server's test projects", "plugins/c/build-c-image.sh",
        "plugins/swarog", _F + "c/cmake-avx2", _F + "c/i686-make")
_except("12", "the Rust image holds SWARog, proven on the server's test project", "plugins/rust/build-rust-image.sh",
        "plugins/swarog", _F + "rust/avx2-demo")
_except("10", "setup reads the Rust version from the image script", "deploy/setup.sh", "plugins/rust/build-rust-image.sh")
_except("10", "the two-machine test reads the Rust version from the image script", "deploy/test-two-machines.sh",
        "plugins/rust/build-rust-image.sh")
_except("0b", "a test of the client reads the server's source", "clients/cli/src/words.rs", _S + "worker.rs")
_except("0b", "tests of the server read the guide and the example file of the root", _S + "options.rs",
        "docs/koval-toml.md", "koval.toml")
_except("0b", "a test of the server reads the guide", _S + "swarog.rs", "docs/koval-toml.md")
_except("0b", "a test of the server reads the guide", _S + "recipe.rs", "docs/koval-toml.md")
_except("0b", "a test of the server reads the guide", _S + "notices_tests.rs", "docs/notices.md")


def zone(path):
    """The part of the repository a path belongs to."""
    parts = path.split("/")
    if parts[0] == "plugins":
        return "/".join(parts[:2])
    if parts[0] in LAYERS:
        return parts[0]
    if parts[0] in AROUND:
        return "around"
    if parts[0] in FREE or parts[0].startswith("."):
        return "free"
    return "root" if len(parts) == 1 else "unknown"


def allowed(source, target):
    s, t = zone(source), zone(target)
    if s == "around":
        return not (t == "plugins" or t.startswith("plugins/"))
    if s.startswith("plugins"):
        return t in (s, "formats")
    return t in {"formats": ("formats",), "core": ("core", "formats"), "clients": ("clients", "formats")}[s]


class Tree:
    def __init__(self, root):
        self.root = pathlib.Path(root)
        if (self.root / ".git").exists():
            out = subprocess.run(["git", "-C", str(self.root), "ls-files", "-z", "-co", "--exclude-standard"],
                                 check=True, capture_output=True).stdout.decode("utf-8", "surrogateescape")
            names = [n for n in out.split("\0") if n and os.path.lexists(self.root / n)]
        else:
            names = []
            for here, dirs, files in os.walk(self.root):
                dirs[:] = [d for d in dirs if d not in (".git", "target", "build", "__pycache__", "node_modules")]
                links = [d for d in dirs if os.path.islink(os.path.join(here, d))]
                names += [pathlib.Path(here, n).relative_to(self.root).as_posix() for n in files + links]
        self.files = set(names)
        self.dirs = {""}
        for n in names:
            while "/" in n:
                n = n.rsplit("/", 1)[0]
                self.dirs.add(n)

    def has(self, path):
        return path in self.files or path in self.dirs

    def text(self, name):
        return (self.root / name).read_text("utf-8", "replace")


def join(base, rel):
    """rel seen from the folder base, both relative to the root. None: it leaves the repository."""
    p = posixpath.normpath(posixpath.join(base or ".", rel))
    if p == ".." or p.startswith("../") or p.startswith("/"):
        return None
    return "" if p == "." else p


class Check:
    def __init__(self, tree):
        self.tree = tree
        self.refs = {}                    # (file, target) -> (line, kind)
        self.errors = []
        self.count = {"cargo": 0, "rust": 0, "script": 0, "other": 0}
        self.ws = {}                      # [workspace.dependencies] with a path, of the root Cargo.toml

    def ref(self, source, line, kind, target, must_exist=True):
        """A use found. target None: it leaves the repository."""
        if target is None:
            self.errors.append(f"{source}:{line}: {kind}: the path leaves the repository")
            return
        if target in ("", source):
            return
        if must_exist and not self.tree.has(target):
            self.errors.append(f"{source}:{line}: {kind}: {target} is not there (stale path?)")
        self.refs.setdefault((source, target), (line, kind))

    # ---- Cargo.toml ----

    def cargo(self, name):
        try:
            data = tomllib.loads(self.tree.text(name))
        except tomllib.TOMLDecodeError as e:
            self.errors.append(f"{name}: cannot read: {e}")
            return
        here = posixpath.dirname(name)
        lines = self.tree.text(name).split("\n")

        def at(value):
            return next((i for i, l in enumerate(lines, 1) if value in l), 1)

        def path(value, kind):
            if isinstance(value, str):
                self.ref(name, at(value), kind, join(here, value))

        def deps(table):
            for dep, spec in table.items():
                if isinstance(spec, dict) and "path" in spec:
                    path(spec["path"], "cargo dependency")
                elif isinstance(spec, dict) and spec.get("workspace") is True and dep in self.ws:
                    self.ref(name, at(dep), "cargo dependency (workspace)", self.ws[dep])

        for table in [data] + list(data.get("target", {}).values()):
            for key in ("dependencies", "dev-dependencies", "build-dependencies", "dev_dependencies", "build_dependencies"):
                deps(table.get(key, {}))
        deps(data.get("workspace", {}).get("dependencies", {}))
        for table in data.get("patch", {}).values():
            deps(table)
        deps(data.get("replace", {}))
        for key in ("lib", "bin", "test", "example", "bench"):
            entry = data.get(key, [])
            for one in entry if isinstance(entry, list) else [entry]:
                path(one.get("path"), "cargo target path")
        for key in ("build", "readme", "license-file", "workspace"):
            path(data.get("package", {}).get(key), f"cargo package.{key}")

    def root_cargo(self):
        if "Cargo.toml" not in self.tree.files:
            return
        data = tomllib.loads(self.tree.text("Cargo.toml"))
        for dep, spec in data.get("workspace", {}).get("dependencies", {}).items():
            if isinstance(spec, dict) and "path" in spec:
                self.ws[dep] = join("", spec["path"])
        # A [patch] of the workspace changes what every crate gets: it must not bring a plugin in.
        for table in list(data.get("patch", {}).values()) + [data.get("replace", {})]:
            for dep, spec in table.items():
                if isinstance(spec, dict) and "path" in spec and str(join("", spec["path"])).startswith("plugins"):
                    self.errors.append(f"Cargo.toml: [patch] or [replace] of {dep} brings in a plugin: {spec['path']}")

    # ---- Rust ----

    def crate_dir(self, name):
        d = posixpath.dirname(name)
        while d and posixpath.join(d, "Cargo.toml") not in self.tree.files:
            d = posixpath.dirname(d)
        return d

    def rust(self, name):
        toks = rust_tokens(self.tree.text(name))
        here, crate = posixpath.dirname(name), self.crate_dir(name)
        n = len(toks)
        used = set()                      # indexes of strings already understood
        anchored = {}                     # variable -> folder it stands for, until the next fn
        returns = {}                      # fn -> folder it gives
        fn_name = None

        def is_(i, *values):
            return all(i + k < n and toks[i + k][0] != "str" and toks[i + k][1] == v for k, v in enumerate(values))

        def s(i):
            return toks[i][1] if i < n and toks[i][0] == "str" else None

        def manifest_env(i):
            """Index after env!("CARGO_MANIFEST_DIR") starting at i, or None."""
            if i < n and toks[i][1] in ("env", "option_env") and is_(i + 1, "!", "(") and s(i + 3) == "CARGO_MANIFEST_DIR" and is_(i + 4, ")"):
                used.add(i + 3)
                return i + 5
            return None

        def chain(i, base):
            """Follow .join(".."), .parent() and .ancestors().nth(k) from token i. Returns (folder, moved). Another
            method leaves the folder unknown (False): it is then not remembered under a name."""
            moved = False
            while i < n and base is not None:
                if is_(i, ")") or is_(i, "?"):
                    i += 1
                elif is_(i, ".", "join", "(") and s(i + 3) is not None:
                    used.add(i + 3)
                    base, moved, i = join(base, s(i + 3)), True, i + 4
                elif is_(i, ".", "parent", "(", ")"):
                    base, moved, i = posixpath.dirname(base), True, i + 4
                elif is_(i, ".", "ancestors", "(", ")", ".", "nth", "(") and i + 8 < n and toks[i + 8][1].isdigit():
                    for _ in range(int(toks[i + 8][1])):
                        base = posixpath.dirname(base)
                    moved, i = True, i + 10
                elif any(is_(i, ".", m, "(", ")") for m in ("unwrap", "to_path_buf", "canonicalize")):
                    i += 4
                elif is_(i, ".") and not moved and i + 1 < n and toks[i + 1][1] not in ("join", "display", "to_string_lossy"):
                    return False, False
                else:
                    break
            return base, moved

        def statement_name(i):
            """The NAME of `let NAME = <a path that starts at token i>`."""
            k = i - 1
            while k >= 0 and (toks[k][1] in (":", "(", "&", "Path", "PathBuf", "std", "path", "new", "from") and toks[k][0] != "str"):
                k -= 1
            if k < 0 or toks[k][1] != "=":
                return None
            while k >= 0 and not (toks[k][0] == "punct" and toks[k][1] in ";{}"):
                if toks[k][1] == "let" and k + 1 < n:
                    return toks[k + 2][1] if toks[k + 1][1] == "mut" else toks[k + 1][1]
                k -= 1
            return None

        i = 0
        while i < n:
            kind, value, line = toks[i]
            if kind == "ident" and value == "fn" and i + 1 < n:
                fn_name = toks[i + 1][1]
                anchored.clear()
            if kind == "ident" and value == "let" and i + 1 < n:
                anchored.pop(toks[i + 2][1] if toks[i + 1][1] == "mut" and i + 2 < n else toks[i + 1][1], None)
            if kind == "ident" and value in ("include_str", "include_bytes", "include") and is_(i + 1, "!") and i + 2 < n and toks[i + 2][1] in "([{":
                j, what = i + 3, f"{value}!"
                if s(j) is not None:
                    used.add(j)
                    self.ref(name, line, what, join(here, s(j)))
                elif is_(j, "concat", "!", "("):
                    depth, k, parts, env = 1, j + 3, [], None
                    while k < n and depth:
                        if manifest_env(k) is not None:
                            env, k = crate, manifest_env(k)
                            continue
                        if toks[k][1] == "OUT_DIR":
                            env = "out"
                        if toks[k][0] == "str":
                            used.add(k)
                            if env is not None:
                                parts.append(toks[k][1])
                        elif toks[k][1] == "$":
                            break                   # a macro's variable: the folder before it is what is used
                        depth += {"(": 1, ")": -1}.get(toks[k][1], 0) if toks[k][0] == "punct" else 0
                        k += 1
                    if env == "out":
                        pass
                    elif env is None or not parts:
                        self.errors.append(f"{name}:{line}: {what}: cannot tell which file this reads")
                    else:
                        self.ref(name, line, what, join(crate, "".join(parts).strip("/")))
                else:
                    self.errors.append(f"{name}:{line}: {what}: cannot tell which file this reads")
                i = j
                continue
            if kind == "punct" and value == "#" and (is_(i + 1, "[") or is_(i + 1, "!", "[")):
                depth, k = 0, i + 1
                while k < n:
                    if toks[k][1] == "path" and is_(k + 1, "=") and s(k + 2) is not None:
                        used.add(k + 2)
                        self.ref(name, toks[k][2], "#[path]", join(here, s(k + 2)))
                    depth += {"[": 1, "]": -1}.get(toks[k][1], 0) if toks[k][0] == "punct" else 0
                    k += 1
                    if depth == 0 and toks[k - 1][1] == "]":
                        break
            after = manifest_env(i)
            base, start = None, None
            if after is not None:
                base, start = crate, after
                if i >= 2 and s(i - 2) is not None and s(i - 2).startswith("{}/") and toks[i - 1][1] == ",":
                    used.add(i - 2)
                    self.ref(name, line, "CARGO_MANIFEST_DIR", join(crate, s(i - 2)[3:]))
            elif kind == "ident" and not (i and toks[i - 1][1] in (".", "fn", "let", "mut", ":")) and not is_(i + 1, ":"):
                if is_(i + 1, "(", ")") and value in returns:
                    base, start = returns[value], i + 3
                elif value in anchored and not is_(i + 1, "("):
                    base, start = anchored[value], i + 1
            if base is not None:
                folder, moved = chain(start, base)
                if folder is False:
                    folder, moved, bound = None, False, None
                else:
                    bound = statement_name(i)
                if moved:
                    self.ref(name, line, "CARGO_MANIFEST_DIR join", folder)
                if folder is None:
                    pass
                elif after is not None:
                    if bound:
                        anchored[bound] = folder
                    elif fn_name and toks[i - 1][1] != "=":
                        returns.setdefault(fn_name, folder)
                elif bound:
                    anchored[bound] = folder
            i += 1

        build = posixpath.basename(name) == "build.rs"
        for k, (kind, value, line) in enumerate(toks):
            if kind != "str" or k in used:
                continue
            if build:
                value = re.sub(r"^cargo::?rerun-if-changed=", "", value)
            if "/" not in value.rstrip("/") or any(c.isspace() for c in value) or value.startswith("/"):
                continue
            prefix = re.match(r"\{([^{}]*)\}/", value)
            if prefix:
                # format!("{repo}/plugins/x"). A variable not named like the repository may be a web address:
                # then only a path of two parts that is there counts.
                rest = value[prefix.end():]
                named = re.fullmatch(REPO_NAME, prefix.group(1).split(":")[0])
                cut = rest.split("{")[0]
                target = (cut.rsplit("/", 1)[0] if cut != rest and "/" in cut else cut).rstrip("/")
                if target.split("/")[0] in TOPS and (named or "/" in target) and self.tree.has(target):
                    self.ref(name, line, "path in a string", target)
                continue
            rest = re.sub(r"^(\.\./|\./)+", "", value).rstrip("/")
            if rest == value.rstrip("/"):
                target = join("", rest) if rest.split("/")[0] in TOPS else None
                if target is not None and self.tree.has(target):
                    self.ref(name, line, "path in a string", target)
                continue
            for base in (here, crate):
                target = join(base, value)
                if target and self.tree.has(target) and (build or target.split("/")[0] in TOPS):
                    self.ref(name, line, "build.rs" if build else "path in a string", target)
                    break
            else:
                if build and join(crate, value) is None:
                    self.ref(name, line, "build.rs", None)

    # ---- shell, Dockerfile, CMake, Makefile, YAML ----

    def shell(self, name, whole_file):
        text = self.tree.text(name)
        for words, line in shell_commands(text, whole_file):
            archive = "git" in words and "archive" in words
            copy = posixpath.basename(name).startswith("Dockerfile") and words[:1] in (["COPY"], ["ADD"])
            for word in words:
                if word.startswith("--prefix="):
                    continue
                self.word(name, line, word, archive, anchored=copy)

    def word(self, name, line, word, archive=False, anchored=False):
        """A word of a script that may name a file of the repository. anchored: where it stands already says
        that it is a path, so one folder name is enough (`"$REPO/plugins"`)."""
        for piece in re.split(r"[=:,](?![^{}]*\})", word):
            var = re.match(r"^((\$\{[^}]*\}|\$\([^)]*\)|\$\w+|\$)/)+", piece)
            names_var = re.sub(r"[${}()/]", " ", var.group(0)).split() if var else []
            rest = piece[var.end():] if var else piece
            repo_var = any(re.fullmatch(REPO_NAME, v) for v in names_var) and not any("TEST" in v for v in names_var)
            cut = re.search(r"[$*?{\[<]", rest)
            every = False                               # plugins/* or plugins/$id: a whole folder
            if cut:
                every = "/" in rest[:cut.start()]
                rest = rest[:cut.start()].rsplit("/", 1)[0] if every else ""
            rest = rest.rstrip("/.") if not rest.endswith("..") else rest
            whole = rest in LAYERS + AROUND and (anchored or every or repo_var or archive)
            if ("/" not in rest and not whole) or rest.startswith(("/", "-", "~")) or "//" in rest:
                continue
            here = posixpath.dirname(name)
            if rest.startswith(("./", "../")):
                target = join(here, rest)
                if target is None and not var:
                    self.ref(name, line, "script", None)
                elif target and self.tree.has(target):
                    self.ref(name, line, "script", target)
                continue
            top = rest.split("/")[0]
            own = [join(here, rest)]
            if zone(name).startswith("plugins/"):
                own.append(join(zone(name), rest))
            found = next((t for t in own if t and self.tree.has(t)), None)
            if found and not repo_var:
                self.ref(name, line, "script", found)
            elif top in TOPS or (top in GONE and (repo_var or archive)):
                target = join("", rest)
                leaf = posixpath.basename(rest)
                must = (repo_var or archive or ("." in leaf and not var)) and not BUILD_OUTPUT & set(rest.split("/"))
                if target is not None and (self.tree.has(target) or zone(target) != "free" or must):
                    self.ref(name, line, "script", target, must_exist=must)

    # ---- Python ----

    def python(self, name):
        try:
            module = ast.parse(self.tree.text(name))
        except SyntaxError as e:
            self.errors.append(f"{name}: cannot read: {e}")
            return
        used = {id(node.value) for node in ast.walk(module) if isinstance(node, ast.Expr)}
        behind = {}                       # string -> the variable it follows: REPO + "/x", f"{ROOT}/x"
        for node in ast.walk(module):
            if isinstance(node, ast.BinOp) and isinstance(node.op, ast.Add):
                behind[id(node.right)] = getattr(node.left, "id", "")
            elif isinstance(node, ast.JoinedStr):
                behind.update((id(b), getattr(a.value, "id", "")) for a, b in zip(node.values, node.values[1:])
                              if isinstance(a, ast.FormattedValue))

        def text(node):
            return node.value if isinstance(node, ast.Constant) and isinstance(node.value, str) else None

        for node in ast.walk(module):
            run = []
            if isinstance(node, ast.Call) and getattr(node.func, "attr", getattr(node.func, "id", "")) in ("join", "joinpath", "Path"):
                run = node.args
            elif isinstance(node, ast.BinOp) and isinstance(node.op, ast.Div) and id(node) not in used:
                left = node
                while isinstance(left, ast.BinOp) and isinstance(left.op, ast.Div):
                    used.add(id(left))
                    run.insert(0, left.right)
                    left = left.left
                run.insert(0, left)
            tail = []
            for part in reversed(run):
                if text(part) is None:
                    break
                tail.insert(0, part)
            if len(tail) > 1 or (tail and (isinstance(node, ast.BinOp) or (run[1:] and text(tail[0]) in LAYERS))):
                used.update(id(p) for p in tail)
                joined = "/".join(text(p) for p in tail)
                if joined.startswith(".."):
                    # join(dirname(__file__), "..", x): the first ".." is seen from the file's folder.
                    target = join(posixpath.dirname(name), joined)
                    if target and self.tree.has(target):
                        self.ref(name, node.lineno, "python join", target)
                elif not any(c.isspace() for c in joined):
                    self.word(name, node.lineno, joined, anchored=True)
        for node in ast.walk(module):
            value = text(node)
            if value is None or id(node) in used or not value or any(c.isspace() for c in value):
                continue
            if id(node) in behind and value.startswith("/"):
                rest = value.strip("/")
                # A variable not named like the repository may be a web address: then two parts are wanted.
                named = re.fullmatch(REPO_NAME, behind[id(node)])
                if rest.split("/")[0] in TOPS and (named or "/" in rest) and self.tree.has(rest):
                    self.ref(name, node.lineno, "script", rest)
                continue
            self.word(name, node.lineno, value)

    # ---- the whole tree ----

    def run(self):
        self.root_cargo()
        for top in LAYERS:
            if top not in self.tree.dirs:
                self.errors.append(f"{top}/ is not there: this check does not know this layout")
        unknown = sorted({f.split("/")[0] for f in self.tree.files if zone(f) == "unknown"})
        for top in unknown:
            self.errors.append(f"{top}/ is a folder that belongs to no part: name it in this script or move its files")
        for name in sorted(self.tree.files):
            z = zone(name)
            if z in ("free", "root", "unknown"):
                continue
            path = self.tree.root / name
            if path.is_symlink():
                self.ref(name, 1, "symbolic link", join(posixpath.dirname(name), os.readlink(path)))
                continue
            base = posixpath.basename(name)
            suffix = posixpath.splitext(base)[1]
            first = ""
            if not suffix:
                with open(path, "rb") as f:
                    first = f.readline(120).decode("latin-1")
            if base == "Cargo.toml":
                self.count["cargo"] += 1
                self.cargo(name)
            elif suffix == ".rs":
                self.count["rust"] += 1
                self.rust(name)
            elif suffix == ".py" or (first.startswith("#!") and "python" in first):
                self.count["script"] += 1
                self.python(name)
            elif suffix == ".sh" or (first.startswith("#!") and re.search(r"\b(ba|da)?sh\b", first)):
                self.count["script"] += 1
                self.shell(name, True)
            elif base.startswith("Dockerfile") or base in ("CMakeLists.txt", "Makefile") or suffix in (".cmake", ".yml", ".yaml", ".service"):
                self.count["other"] += 1
                self.shell(name, False)
            elif suffix in (".c", ".h", ".cpp", ".hpp", ".cc"):
                self.count["other"] += 1
                for i, line in enumerate(self.tree.text(name).split("\n"), 1):
                    m = re.match(r'\s*#\s*include\s*"(\.\./[^"]*)"', line)
                    if m:
                        self.ref(name, i, "#include", join(posixpath.dirname(name), m.group(1)), must_exist=False)


def rust_tokens(text):
    """(kind, value, line): kind is "ident", "str" or "punct". Comments are dropped."""
    out, i, n, line = [], 0, len(text), 1
    pattern = re.compile(r"""
        (?P<space>\s+) | (?P<line>//[^\n]*) | (?P<block>/\*)
      | [bc]?r(?P<hash>\#*)"(?P<raw>.*?)"(?P=hash)
      | [bc]?"(?P<str>(?:\\.|[^"\\])*)"
      | b?'(?:\\(?:u\{[0-9a-fA-F_]*\}|x..|.)|[^'\\\n])'
      | (?P<life>'\w+)
      | (?P<ident>\w+) | (?P<punct>.)""", re.S | re.X)
    while i < n:
        m = pattern.match(text, i)
        end = m.end()
        if m.group("block"):
            depth = 1
            for c in re.compile(r"/\*|\*/").finditer(text, end):
                depth += 1 if c.group() == "/*" else -1
                end = c.end()
                if not depth:
                    break
            else:
                end = n
        elif m.group("raw") is not None:
            out.append(("str", m.group("raw"), line))
        elif m.group("str") is not None:
            out.append(("str", re.sub(r"\\\n\s*", "", m.group("str")), line))
        elif m.group("ident"):
            out.append(("ident", m.group("ident"), line))
        elif m.group("punct"):
            out.append(("punct", m.group("punct"), line))
        line += text.count("\n", i, end)
        i = end
    return out


def shell_commands(text, whole_file):
    """(words, line) of every command. Comments are dropped. A quoted sentence is one word with blanks and is not
    looked into, unless it is a script: more than one line, or what follows `-c` or `eval`. whole_file False:
    a quote ends with its line (YAML, Dockerfile, CMake)."""
    if not whole_file:
        for number, one in enumerate(text.split("\n"), 1):
            for words, _ in shell_commands_in(one):
                yield words, number
        return
    yield from shell_commands_in(text)


def shell_commands_in(text, first=1):
    words, word, start = [], None, first
    i, n, line = 0, len(text), first
    heredocs = []

    def end_word():
        nonlocal word
        if word is not None:
            words.append(word)
        word = None

    nested = []

    def take(w, at):
        """A finished word: a sentence, a script to look into, or a plain word."""
        if not any(c.isspace() for c in w):
            return w
        if "\n" in w or (words and re.fullmatch(r"-[a-z]*c|eval", words[-1])):
            nested.extend(shell_commands_in(w, at))
        return ""

    def matching(j):
        """Index of the ")" that closes "$(" whose inside starts at j."""
        depth, quote = 1, None
        while j < n:
            c = text[j]
            if c == "\\":
                j += 1
            elif quote:
                if c == quote:
                    quote = None
                elif quote == '"' and text.startswith("$(", j):
                    j = matching(j + 2)
            elif c in "\"'":
                quote = c
            elif c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
                if not depth:
                    return j
            j += 1
        return n

    while i < n:
        c = text[i]
        if c == "\\":
            if text[i + 1:i + 2] == "\n":
                line += 1
            else:
                word = (word or "") + text[i + 1:i + 2]
            i += 2
        elif c == "#" and word is None:
            while i < n and text[i] != "\n":
                i += 1
        elif c == "'":
            j = text.find("'", i + 1)
            j = n if j < 0 else j
            word = (word or "") + text[i + 1:j]
            line += text.count("\n", i, j)
            i = j + 1
        elif c == '"':
            at, buf = line, ""
            i += 1
            while i < n and text[i] != '"':
                if text[i] == "\\" and i + 1 < n:
                    buf, i = buf + text[i + 1], i + 2
                elif text.startswith("$(", i):
                    j = matching(i + 2)
                    nested.extend(shell_commands_in(text[i + 2:j], line))
                    line += text.count("\n", i, j)
                    buf, i = buf + "$SUB", j + 1
                else:
                    line += text[i] == "\n"
                    buf, i = buf + text[i], i + 1
            word = (word or "") + buf
            i += 1
        elif text.startswith("$(", i):
            j = matching(i + 2)
            nested.extend(shell_commands_in(text[i + 2:j], line))
            line += text.count("\n", i, j)
            word = (word or "") + "$SUB"
            i = j + 1
        elif text.startswith("<<", i) and not text.startswith("<<<", i) and (m := re.compile(r"<<-?[ \t]*(['\"]?)(\w+)\1").match(text, i)):
            end_word()
            heredocs.append(m.group(2))
            i = m.end()
        elif c in " \t\r\n;|&()<>`":
            if word is not None:
                word = take(word, line)
                end_word()
            if c in "\n;|&":
                if words:
                    yield [w for w in words if w], start
                    words = []
                start = line + (c == "\n")
            if c == "\n":
                line += 1
                i += 1
                for delimiter in heredocs:
                    while i < n:
                        j = text.find("\n", i)
                        j = n if j < 0 else j
                        body, i = text[i:j], j + 1
                        if body.strip() == delimiter:
                            line += 1
                            break
                        for inner, _ in shell_commands_in(body):
                            nested.append((inner, line))
                        line += 1
                heredocs = []
                start = line
                continue
            i += 1
        else:
            word = (word or "") + c
            i += 1
    if word is not None:
        word = take(word, line)
        end_word()
    if words:
        yield [w for w in words if w], start
    yield from nested


def check(root, exceptions):
    """Returns (findings, Check)."""
    c = Check(Tree(root))
    c.run()
    findings = list(c.errors)
    used = set()
    for (source, target), (line, kind) in sorted(c.refs.items()):
        if allowed(source, target):
            continue
        hit = [k for k, e in enumerate(exceptions) if e[0] == source and e[1] == target]
        if hit:
            used.update(hit)
        else:
            findings.append(f"{source}:{line}: {zone(source)} may not use {target} ({kind})")
    for k, (source, target, _, task) in enumerate(exceptions):
        if k not in used:
            findings.append(f"exception no longer used, remove it: {source} -> {target} (task {task})")
    for kind in ("cargo", "rust", "script"):
        if not c.count[kind]:
            findings.append(f"read no {kind} file at all: this check looked at nothing")
    if not c.refs:
        findings.append("found no reference at all: this check looked at nothing")
    return findings, c


def main(argv, exceptions=None):
    exceptions = EXCEPTIONS if exceptions is None else exceptions
    listing = "--list" in argv
    rest = [a for a in argv if a != "--list"]
    if len(rest) > 1 or any(a.startswith("-") for a in rest):
        print(__doc__, file=sys.stderr)
        return 2
    root = pathlib.Path(rest[0] if rest else pathlib.Path(__file__).resolve().parents[1])
    findings, c = check(root, exceptions)
    between = sorted((s, t, line, kind) for (s, t), (line, kind) in c.refs.items() if zone(s) != zone(t))
    if listing:
        for source, target, line, kind in between:
            print(f"{'ok ' if allowed(source, target) else 'NO '} {source}:{line} -> {target} ({kind})")
    for f in findings:
        print(f"FINDING {f}")
    files = ", ".join(f"{v} {k}" for k, v in c.count.items())
    print(f"check-layers: read {sum(c.count.values())} files ({files}), {len(c.refs)} references, "
          f"{len(between)} between parts, {sum(not allowed(s, t) for s, t in c.refs)} against the rules, "
          f"{len(exceptions)} exceptions, {len(findings)} findings")
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
