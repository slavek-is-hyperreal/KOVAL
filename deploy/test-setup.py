#!/usr/bin/env python3
"""Test of setup.sh against made-up systems: every command that could touch a machine is a fake one in PATH
(an unexpected use of sudo or docker fails), and the system files it looks at live under a fake root.
  deploy/test-setup.py            (no root, no network, no Docker)"""
import base64, http.server, json, os, re, shutil, sqlite3, subprocess, sys, tempfile, threading, time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
failed = 0
REAL = ("bash sh sed awk grep cat date id dirname basename mkdir chmod cp mv rm install head ls sleep env "
        "mktemp tr cut sort touch tail timeout").split()


def check(name, ok, detail=""):
    global failed
    failed += not ok
    print("%-72s %s" % (name, "PASS" if ok else "FAIL\n" + str(detail)[-3000:]))


def write(path, text, mode=0o755):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, mode)


KOVAL = r'''#!/bin/bash
# a fake koval
case "$*" in
    "login --help") exit 0 ;;
    login) echo "login $KOVAL_OIDC_ISSUER" >> "$FAKE/user.log"; echo "admins=1 second_factor=yes enrolled=1" > "$FAKE/kc_state" ;;
    "build --help") [ -e "$FAKE/has_build" ] ;;
    "config set-server "*) "$REAL_PYTHON" "$REPO/deploy/setup-lib/helper.py" config-set "$KOVAL_CONFIG" server_url <<< "$3" ;;
    "--json job list") exit 0 ;;
    *) echo "fake koval: $*" >&2; exit 2 ;;
esac
'''
OLD_KOVAL = '#!/bin/bash\necho "error: unrecognized subcommand" >&2; exit 2\n'

SUDO = r'''#!/bin/bash
# a fake sudo: records the call, and does to the fake system what the real command would do to a real one
[ "$1" != -n ] || shift
[ "$1" != true ] || exit 0
R=$KOVAL_SETUP_TEST_ROOT
line="$*"; line=${line//"$REPO/"/}
echo "$line" >> "$FAKE/sudo.log"
if [ -s "$FAKE/fail" ] && grep -qF -- "$(cat "$FAKE/fail")" <<< "$line"; then echo "fake: it broke" >&2; exit 1; fi
if [ "$1" = env ]; then shift; while [[ $1 == *=* ]]; do export "${1?}"; shift; done; fi
unit() { mkdir -p "$(dirname "$R/etc/systemd/system/$1")"; : > "$R/etc/systemd/system/$1"; }
answer_server() {
    local mode; mode=$(sed -n 's/^KOVAL_AUTH_MODE=//p' "$R/etc/koval/server.env" | tail -n 1)
    if [ -e "$FAKE/old_server" ]; then echo "${mode:-legacy}" > "$FAKE/server_mode"
    elif [ "${mode:-oidc}" = oidc ] && grep -q '^KOVAL_OIDC_ISSUER=.' "$R/etc/koval/server.env"; then echo oidc > "$FAKE/server_mode"
    else : > "$FAKE/server_mode"; fi
}
case $1 in
    */setup-lib/root.sh) exec "$@" ;;
    systemd-run) [ ! -e "$FAKE/userns_denied" ] || { echo "bwrap: setting up uid map: Permission denied" >&2; exit 1; } ;;
    apt-get) shift 3; for p in "$@"; do case $p in
        bubblewrap) cp "$FAKE/ok" "$FAKE/bin/bwrap" ;; squashfs-tools) cp "$FAKE/ok" "$FAKE/bin/unsquashfs" ;; esac; done ;;
    */setup-host.sh)
        [ -f "$2/firecracker-v1.19.0-x86_64" ] || { echo "fake: no firecracker in $2" >&2; exit 1; }
        mkdir -p "$R/etc/koval" "$R/usr/local/lib/koval/firecracker" "$R$KOVAL_DATA_DIR/jobs" "$R$KOVAL_DATA_DIR/jail"
        : > "$R/usr/local/lib/koval/firecracker/firecracker"; chmod +x "$R/usr/local/lib/koval/firecracker/firecracker"
        printf 'SERVICE_USER=koval\nJOBS_BASE=%s/jobs\n' "$KOVAL_DATA_DIR" > "$R/etc/koval/jail.conf"
        unit koval-cgroup.service ;;
    */install-service.sh)   # the real installer, on the fake system: as "root", with a systemctl that does nothing
        mkdir -p "$R/etc/koval" "$R/etc/systemd/system"
        PATH="$FAKE/rootbin:$PATH" "$@" || exit
        rm -f "$FAKE/old_server"
        answer_server ;;
    docker) [ "$2" = pull ] || { echo "fake: unexpected docker $*" >&2; exit 1; } ;;
    */keycloak/install.sh)
        unit koval-keycloak.service; : > "$FAKE/kc_up"; unit koval.service.d/keycloak.conf
        mkdir -p "$R$KOVAL_DATA_DIR/keycloak"; printf 'KC_BOOTSTRAP_ADMIN_USERNAME=a\nKC_BOOTSTRAP_ADMIN_PASSWORD=b\n' > "$R$KOVAL_DATA_DIR/keycloak/keycloak.env" ;;
    systemctl) case "$2 $3" in
        "start koval-keycloak.service") : > "$FAKE/kc_up" ;;
        "start koval.service"|"restart koval.service") answer_server ;;
        *) echo "fake: unexpected systemctl $*" >&2; exit 1 ;; esac ;;
    */selftest.sh) [ -f "$2" ] && [ -f "$3" ] ;;
    cat) cat "$R$2" ;;
    *) echo "fake: unexpected sudo $*" >&2; exit 1 ;;
esac
'''

# a fake koval-server: only the command for the provenance keys, as core/server/src/provenance.rs behaves
SERVER = r'''#!/bin/bash
# --check-config says "The settings are good." and 0, or a reason and 1 (core/server/src/admin.rs)
if [ "$1" = --check-config ]; then
    env | grep '^KOVAL_' | sort > "$FAKE/checked.env"
    [ ! -e "$FAKE/bad_config" ] || { printf 'koval-server: KOVAL_TRUSTED_PROXY is not an IP address.\nkoval-server: KOVAL_TRUSTED_PROXY nie jest adresem IP.\n' >&2; exit 1; }
    echo "The settings are good."; exit 0
fi
[ "$1 $2" = "admin provenance-keys" ] || exit 0
d=${KOVAL_PROVENANCE_KEYS_DIR:-$(dirname "$KOVAL_DB")/provenance-keys}
case $3 in
    list) [ ! -f "$d/keys.json" ] || grep -o '"alg":"[^"]*","status":"[^"]*","keyid":"[^"]*"' "$d/keys.json" |
        sed 's/"alg":"\([^"]*\)","status":"\([^"]*\)","keyid":"\([^"]*\)"/\2 \1 \3/' ;;
    generate) ! grep -qs '"status":"active"' "$d/keys.json" || { echo "active provenance keys already exist" >&2; exit 1; }
        mkdir -p "$d"; chmod 700 "$d"; (umask 077; echo secret > "$d/ml-dsa-87-aa.key"; echo secret > "$d/slh-dsa-bb.key")
        echo '{"keys":[{"alg":"ML-DSA-87","status":"active","keyid":"koval:ml-dsa-87:sha384:aa11"},{"alg":"SLH-DSA-SHA2-256s","status":"active","keyid":"koval:slh-dsa-sha2-256s:sha384:bb22"}]}' > "$d/keys.json"
        echo "Provenance keys generated in $d (directory 0700, secret files 0600):"
        echo "  ML-DSA-87  koval:ml-dsa-87:sha384:aa11"; echo "  SLH-DSA-SHA2-256s  koval:slh-dsa-sha2-256s:sha384:bb22" ;;
    *) exit 2 ;;
esac
'''

FAKES = {
    "uname": '[ "$1" = -m ] && echo x86_64 || echo Linux',
    "df": 'printf "Filesystem 1G-blocks Used Available Capacity Mounted\\nx 500G 1G %sG 1%% /\\n" "$(cat "$FAKE/free")"',
    "ss": 'while read -r p; do echo "LISTEN 0 128 127.0.0.1:$p 0.0.0.0:*"; done < "$FAKE/ports"',
    "curl": r'''url=${@: -1}
case $* in *" -o "*) out=; while [ $# -gt 0 ]; do [ "$1" != -o ] || out=$2; shift; done; echo "download $url" >> "$FAKE/user.log"; : > "$out"; exit 0 ;; esac
[ ! -s "$FAKE/server_at" ] || case $url in */auth/config) [[ $url == "$(cat "$FAKE/server_at")"/* ]] || exit 7 ;; esac
case $url in
    */protocol/openid-connect/token) cat > /dev/null; echo '{"access_token":"t"}' ;;
    */auth/config) [ -s "$FAKE/server_mode" ] || exit 7
        issuer=null; [ ! -s "$FAKE/issuer" ] || issuer="\"$(cat "$FAKE/issuer")\""
        echo "{\"schema\":1,\"mode\":\"$(cat "$FAKE/server_mode")\",\"issuer\":$issuer,\"cli_client_id\":\"koval-cli\"}" ;;
    */keys) [ -s "$FAKE/server_mode" ] && [ ! -e "$FAKE/no_keys_route" ] || exit 22
        cat "$KOVAL_SETUP_TEST_ROOT/srv/koval/db/provenance-keys/keys.json" 2>/dev/null || echo '{"keys":[]}' ;;
    */.well-known/openid-configuration) [ -e "$FAKE/kc_up" ] || exit 7; echo '{"issuer":"x"}' ;;
    *) echo "fake: unexpected curl $*" >&2; exit 7 ;;
esac''',
    "docker": '[ "$1 $2" = "compose version" ] || { echo "fake: unexpected docker $*" >&2; echo "$*" >> "$FAKE/bad"; exit 1; }',
    "systemctl": 'echo "fake: unexpected systemctl $*" >&2; echo "$*" >> "$FAKE/bad"; exit 1',
    "cargo": r'''echo "cargo $*" >> "$FAKE/user.log"; mkdir -p "$CARGO_TARGET_DIR/release"
cp "$FAKE/server" "$CARGO_TARGET_DIR/release/server"; cp "$FAKE/koval" "$CARGO_TARGET_DIR/release/koval"''',
    "rustup": r'''case "$1 $2" in
    "toolchain list") [ -e "$FAKE/toolchain" ] && echo "1.101.0-x86_64-unknown-linux-gnu"; true ;;
    "toolchain install") echo "rustup $*" >> "$FAKE/user.log"; : > "$FAKE/toolchain" ;;
    "run 1.101.0") echo "$FAKE/sysroot" ;;
esac''',
    "python3": r'''[ "$1 $2" != "-I -" ] || { cat > /dev/null; exit 0; }   # the script inside rotate-keys.sh
for a in "$@"; do
    case $a in kc-state) cat "$FAKE/kc_state"; exit ;; kc-backup|kc-theme) exit 0 ;;
        provider-check) [ ! -e "$FAKE/bad_provider" ] || { echo "koval: no P-384 signing key" >&2; exit 1; }; exit 0 ;;
        token-admin) [ -e "$FAKE/token_admin" ]; exit ;; esac
done
exec REAL_PYTHON "$@"''',
    "apt-get": r'''[ "$1 $2" = "download apparmor-profiles" ] || exit 1
echo "apt-get $*" >> "$FAKE/user.log"; : > apparmor-profiles_1_all.deb''',
    "dpkg-deb": r'''mkdir -p "$3/usr/share/apparmor/extra-profiles"
echo "profile bwrap /usr/bin/bwrap {}" > "$3/usr/share/apparmor/extra-profiles/bwrap-userns-restrict"''',
}
# only the Firecracker release is unpacked by the wizard itself
FAKES["tar"] = r'''while [ $# -gt 0 ]; do [ "$1" != -C ] || to=$2; shift; done
mkdir -p "$to/release-v1.19.0-x86_64"; : > "$to/release-v1.19.0-x86_64/firecracker-v1.19.0-x86_64"'''
FAKES["apparmor_parser"] = 'echo "apparmor_parser $*" >> "$FAKE/user.log"; rm -f "$FAKE/userns_denied"'
USERNS = '[ ! -e "$FAKE/userns_denied" ] || { echo "bwrap: setting up uid map: Permission denied" >&2; exit 1; }'
for name in ("git", "bwrap", "unsquashfs", "mkfs.ext4", "cc", "visudo"):
    FAKES[name] = "exit 0"
FAKES["git"] = 'echo "git version 2.43.0"'
FAKES["bwrap"] = USERNS


# only while install-service.sh runs: it believes it is root, and nothing it does reaches the real machine
ROOTBIN = {
    "id": "echo 0",
    "install": 'a=(); while [ $# -gt 0 ]; do case $1 in -o|-g) shift 2 ;; *) a+=("$1"); shift ;; esac; done; exec REAL_INSTALL "${a[@]}"',
    "systemctl": 'echo "systemctl $*" >> "${0%/rootbin/*}/systemctl.log"',
    "sleep": "exit 0",
    "runuser": 'echo "$2" >> "$FAKE/runuser.log"; shift 3; exec "$@"',
}


class System:
    """A made-up machine. By default: everything a new installation needs, nothing installed."""

    def __init__(self):
        self.dir = tempfile.mkdtemp(prefix="koval-setup-test-")
        self.fake, self.root, self.home = (os.path.join(self.dir, n) for n in ("fake", "root", "home"))
        bin_ = os.path.join(self.fake, "bin")
        os.makedirs(bin_)
        os.makedirs(self.home)
        for name in REAL:
            os.symlink(shutil.which(name), os.path.join(bin_, name))
        for name, body in FAKES.items():
            write(os.path.join(bin_, name), "#!/bin/bash\n" + body.replace("REAL_PYTHON", sys.executable) + "\n")
        write(os.path.join(bin_, "sudo"), SUDO)
        for name, body in ROOTBIN.items():
            write(os.path.join(self.fake, "rootbin", name),
                  "#!/bin/bash\n" + body.replace("REAL_INSTALL", shutil.which("install")) + "\n")
        write(self.fake + "/ok", "#!/bin/bash\nexit 0\n")
        write(self.fake + "/server", SERVER)
        write(self.fake + "/koval", KOVAL.replace("$REAL_PYTHON", sys.executable))
        write(self.fake + "/sysroot/bin/cargo", "#!/bin/bash\n")
        for name, text in (("free", "200"), ("ports", ""), ("server_mode", ""), ("kc_state", "admins=0 second_factor=no"),
                           ("toolchain", ""), ("server_at", ""), ("issuer", ""), ("sudo.log", ""), ("user.log", ""), ("fail", ""), ("bad", "")):
            write(os.path.join(self.fake, name), text + "\n" if text else "", 0o644)
        self.put("dev/kvm", "")
        self.put("sys/fs/cgroup/cgroup.controllers", "cpu memory pids\n")
        self.put("proc/meminfo", "MemTotal:       16000000 kB\n")
        self.images = os.path.join(self.dir, "images")
        for f in ("vmlinux-6.18.71-koval", "koval-rust-1.101.0-swarog-abc-trixie.squashfs", "koval-c-swarog-abc-trixie.squashfs"):
            write(os.path.join(self.images, f), "x", 0o644)
        fc = self.dir + "/release-v1.19.0-x86_64"
        write(fc + "/firecracker-v1.19.0-x86_64", "")
        self.answers = {"data_dir": "/srv/koval", "download": "yes", "images_dir": self.images,
                        "firecracker_dir": fc}

    def put(self, path, text):
        write(os.path.join(self.root, path), text, 0o644)

    def set(self, name, text):
        write(os.path.join(self.fake, name), text + "\n" if text else "", 0o644)

    def get(self, name, under_root=False):
        try:
            with open(os.path.join(self.root if under_root else self.fake, name)) as f:
                return f.read()
        except OSError:
            return ""

    def run(self, *args, lang="C.UTF-8", stdin=""):
        env = {"PATH": self.fake + "/bin", "HOME": self.home, "LANG": lang, "FAKE": self.fake, "REPO": REPO,
               "KOVAL_SETUP_TEST_ROOT": self.root, "KOVAL_SETUP_WAIT": "3", "TMPDIR": self.dir, "CARGO_TARGET_DIR": self.dir + "/target",
               "KOVAL_CONFIG": self.home + "/.config/koval/config.json", "KC_URL": "http://127.0.0.1:1"}  # nothing listens there: never a real Keycloak
        if "--yes" in args:
            path = self.dir + "/answers"
            write(path, "".join("%s=%s\n" % kv for kv in self.answers.items()), 0o600)
            args = args + ("--answers", "answers")   # as people type it: from the directory they are in
        p = subprocess.run([shutil.which("bash"), REPO + "/deploy/setup.sh", *args], env=env, input=stdin, cwd=self.dir,
                           capture_output=True, text=True, timeout=120)
        return p.returncode, p.stdout + p.stderr

    def sudo(self):
        return self.get("sudo.log").splitlines()

    def snapshot(self):
        return sorted((os.path.relpath(os.path.join(d, f), self.dir), os.path.getsize(os.path.join(d, f)))
                      for d, _, files in os.walk(self.dir) for f in files if not os.path.islink(os.path.join(d, f)))

    def existing(self, mode="legacy", keycloak=False):
        self.put("etc/koval/server.env", "KOVAL_PORT=8090\nKOVAL_DB=/srv/koval/db/koval.db\n# mine\nMY=1\n")
        self.put("etc/koval/jail.conf", "JOBS_BASE=/srv/koval/jobs\n")
        self.put("etc/systemd/system/koval.service", "[Unit]\n")
        self.put("usr/local/lib/koval/koval-server", "the old server")
        os.makedirs(self.root + "/srv/koval/db")
        with sqlite3.connect(self.root + "/srv/koval/db/koval.db") as db:
            db.execute("create table jobs (id)")
            db.execute("insert into jobs values (7)")
        self.set("server_mode", mode)
        write(os.path.join(self.fake, "old_server"), "", 0o644)
        self.set("ports", "8090")
        if keycloak:
            self.put("etc/systemd/system/koval-keycloak.service", "")
            self.put("srv/koval/keycloak/keycloak.env", "x=y\n")
            self.set("kc_up", "1")


def planned(screen):
    """The commands with sudo of the printed plan, as the fake sudo records them."""
    plan = screen.split("== The plan ==")[1].split("== Doing it ==")[0]
    return [l.strip()[5:].replace("\\", "") for l in plan.splitlines() if l.strip().startswith("sudo ")]


# ---- looking ------------------------------------------------------------------------------------------------
s = System()
for f in ("cargo", "rustup", "docker", "bwrap", "unsquashfs"):
    os.remove(s.fake + "/bin/" + f)
before = s.snapshot()
rc, out = s.run("--check")
check("nothing there: the table says what is missing and what stops", rc == 1 and re.search(r"STOPS +Rust \(cargo\)", out)
      and re.search(r"missing +Docker", out) and re.search(r"missing +guest kernel", out) and "bubblewrap squashfs-tools" in out, out)
check("--check changes nothing and never calls sudo", s.snapshot() == before and not s.sudo(), s.sudo())

s = System()
rc, out = s.run("--check")
check("a ready machine: nothing stands in the way", rc == 0 and "Nothing stands in the way" in out and "STOPS" not in out, out)
rc, out = s.run("--check", lang="pl_PL.UTF-8")
check("Polish by the locale", "Co tu jest" in out and "Niczego nie zmieniłem" in out, out)
columns = {len(re.match(r"  .{8} .{30} ", l).group(0)) for l in out.splitlines() if re.match(r"  (OK|uwaga|brak|STOP) ", l)}
check("the Polish table is aligned", columns == {42} and "adres serwera 127.0.0.1:8090" not in out, out)

s = System()
write(s.fake + "/bin/git", "#!/bin/sh\necho 'git version 2.34.1'\n")
rc, out = s.run("--check")
check("a git older than 2.37 stops a new installation", rc == 1 and re.search(r"STOPS +git 2\.37", out), out)

s = System()
os.remove(s.root + "/dev/kvm")
rc, out = s.run("--yes")
check("no KVM: says so and stops before changing anything", rc != 0 and re.search(r"STOPS +KVM", out) and not s.sudo(), out)

s = System()
s.set("ports", "8090")
rc, out = s.run("--yes")
check("port taken by another program", rc != 0 and re.search(r"STOPS +port 8090 +taken", out) and not s.sudo(), out)

s = System()
s.set("ports", "8180")
rc, out = s.run("--yes")
check("Keycloak's port taken: stops and says why", rc != 0 and "8180" in out and not s.sudo(), out)

s = System()
s.set("free", "4")
rc, out = s.run("--yes")
check("little disk", rc != 0 and re.search(r"STOPS +disk +4 GB", out) and not s.sudo(), out)

# ---- answers ------------------------------------------------------------------------------------------------
s = System()
s.answers["admin_password"] = "x"
rc, out = s.run("--yes")
check("a password in the answers file is refused", rc != 0 and "never put a password" in out and not s.sudo(), out)

s = System()
s.answers["data_dir"] = "/home/developer/koval"
rc, out = s.run("--yes")
check("a data directory the service cannot see is refused", rc != 0 and "home" in out and not s.sudo(), out)

s = System()
s.put("srv/koval/photos.jpg", "x")
rc, out = s.run("--yes")
check("a directory with other files is not taken over", rc != 0 and "other files" in out and not s.sudo(), out)

s = System()
del s.answers["download"]
rc, out = s.run("--yes")
check("unattended: no download without download=yes", rc != 0 and "download=yes" in out and not s.sudo(), out)

# ---- a new installation -------------------------------------------------------------------------------------
s = System()
rc, out = s.run(stdin="\n\n\nnone\ny\nn\n")
check("answering no at the plan changes nothing", rc == 0 and "Nothing was changed" in out and not s.sudo(), out)

s = System()
rc, out = s.run("--yes")
check("a new installation goes through", rc == 0 and "== Done ==" in out, out)
done = [l for l in s.sudo() if not l.startswith("cat ")]
check("what ran as root is exactly what the plan showed (and the closing mark)",
      planned(out) == done[:-1] and "state complete" in done[-1], "\n".join(planned(out) + ["---"] + done))
env = s.get("etc/koval/server.env", True)
check("accounts are on, in oidc mode, with the images found", all(x in env for x in (
    "KOVAL_AUTH_MODE=oidc", "KOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval",
    "koval-rust-1.101.0-swarog-abc-trixie.squashfs", "KOVAL_FETCH_SYSROOT=/usr/local/lib/koval/rust-1.101.0")), env)
check("a password-less run leaves the account to --account, and says so",
      "Try first:     deploy/setup.sh --account" in out and "status=complete" in s.get("etc/koval/setup.state", True), out)
rc, out = s.run("--check")
check("run again: it is an existing installation", rc == 0 and "I will not overwrite it" in out, out)
s.set("sudo.log", "")
s.set("kc_state", "admins=1 second_factor=yes enrolled=1")
rc, out = s.run("--yes")
check("run again: nothing is installed twice, the account is seen",
      rc == 0 and not s.sudo() and "Everything is installed" in out and "Try first:     koval login" in out, out)

# ---- stopped halfway and run again --------------------------------------------------------------------------
for broken in ("setup-host.sh", "copy-toolchain", "copy-images", "env-set", "install-service.sh", "docker pull",
               "keycloak/install.sh", "selftest.sh"):
    s = System()
    s.set("fail", broken)
    rc, out = s.run("--yes")
    ok = rc == 1 and "FAILED in step:" in out and "run deploy/setup.sh again" in out
    s.set("fail", "")
    s.set("sudo.log", "")
    rc2, out2 = s.run("--yes")
    ok2 = rc2 == 0 and "status=complete" in s.get("etc/koval/setup.state", True)
    if broken not in ("setup-host.sh",):
        ok2 = ok2 and not any("setup-host.sh" in l for l in s.sudo())
    check("broken at %s: says where; the next run finishes" % broken, ok and ok2, out + "\n-----\n" + out2)

# ---- Firecracker is downloaded when there is none ------------------------------------------------------------
s = System()
del s.answers["firecracker_dir"]
rc, out = s.run("--yes")
check("no Firecracker release here: it is downloaded, then installed", rc == 0 and "download https://github.com" in s.get("user.log")
      and any("setup-host.sh" in l for l in s.sudo()), out)

# ---- only an identity provider lets people in ---------------------------------------------------------------
s = System()
os.remove(s.fake + "/bin/docker")
rc, out = s.run("--yes")
check("no Docker and Keycloak wanted: stops before changing anything", rc != 0 and "Docker" in out and not s.sudo(), out)

s = System()
s.answers["keycloak"] = "yes"
rc, out = s.run("--yes")
check("keycloak=yes is accepted", rc == 0 and "KOVAL_AUTH_MODE=oidc" in s.get("etc/koval/server.env", True), out)

OWN = {"keycloak": "no", "issuer": "https://id.example.org/realms/x", "audience": "koval", "cli_client_id": "kv"}
s = System()
os.remove(s.fake + "/bin/docker")
s.answers.update(OWN)
rc, out = s.run("--yes")
env = s.get("etc/koval/server.env", True)
check("a provider of one's own: no Keycloak, no Docker, its settings", rc == 0 and all(x in env for x in (
    "KOVAL_OIDC_ISSUER=https://id.example.org/realms/x", "KOVAL_OIDC_AUDIENCE=koval", "KOVAL_OIDC_CLI_CLIENT=kv"))
      and not any("keycloak" in l or "docker" in l for l in s.sudo()), out + env)
check("... and the limit on roles is said plainly", "nobody gets a role" in out, out)
s = System()
s.answers.update(OWN)
s.set("bad_provider", "1")
rc, out = s.run("--yes")
check("a provider KOVAL cannot use: nothing is changed", rc != 0 and "nothing was changed" in out and not s.sudo(), out)
s = System()
s.answers.update({"keycloak": "no"})
rc, out = s.run("--yes")
check("keycloak=no without an issuer: stops", rc != 0 and "issuer" in out and not s.sudo(), out)


def old_installation(mode, state="admins=1 second_factor=yes enrolled=1", server_up=True):
    s = System()
    s.existing(mode, keycloak=True)
    with open(s.root + "/etc/koval/server.env", "a") as f:
        f.write("KOVAL_AUTH_MODE=%s\nKOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval\n" % mode)
    write(s.home + "/.local/bin/koval", KOVAL.replace("$REAL_PYTHON", sys.executable))
    s.set("kc_state", state)
    if not server_up:   # the new server program is in already and refuses its old settings
        os.remove(s.fake + "/old_server")
        s.set("server_mode", "")
        s.set("ports", "")
    s.answers = {"download": "yes"}
    return s


for mode in ("legacy", "both"):
    s = old_installation(mode)
    rc, out = s.run("--yes")
    env = s.get("etc/koval/server.env", True)
    check("%s with an enrolled administrator: switched to accounts" % mode, rc == 0 and "KOVAL_AUTH_MODE=oidc" in env
          and "=%s\n" % mode not in env and s.get("server_mode").strip() == "oidc" and "root.sh backup" in s.sudo()[0]
          and "MY=1" in env, out + env)
    for state in ("admins=0 second_factor=no enrolled=0", "admins=1 second_factor=yes enrolled=0",
                  "admins=1 second_factor=no enrolled=1"):
        s = old_installation(mode, state)
        rc, out = s.run("--yes")
        check("%s, %s: left as it is, and said so" % (mode, state), rc == 0 and "NOT switched" in out
              and "KOVAL_AUTH_MODE=%s\n" % mode in s.get("etc/koval/server.env", True)
              and not any("env-set" in l or "restart" in l for l in s.sudo()), out)

s = old_installation("both", server_up=False)
rc, out = s.run("--yes")
check("a new server that refuses the old settings is repaired", rc == 0 and s.get("server_mode").strip() == "oidc"
      and "KOVAL_AUTH_MODE=oidc" in s.get("etc/koval/server.env", True), out)

for proven in (False, True):
    s = old_installation("legacy")
    s.answers.update(OWN)
    if proven:
        s.set("token_admin", "1")
    rc, out = s.run("--yes")
    env = s.get("etc/koval/server.env", True)
    check("own provider, administrator %s: %s" % (("proven", "switched") if proven else ("not proven", "left alone")),
          rc == 0 and ("KOVAL_OIDC_ISSUER=https://id.example.org/realms/x" in env) == proven
          and ("NOT switched" in out) != proven, out + env)

s = old_installation("oidc")
s.set("issuer", "https://idp.example/realms/koval")
s.answers.update(OWN)
rc, out = s.run("--yes")
check("accounts only, from another provider: not touched", rc == 0 and "not mine to change" in out and "NOT set" in out
      and not any("env-set" in l or "keycloak/install" in l for l in s.sudo()), out)
for proven in (False, True):
    s = old_installation("both")
    s.set("issuer", "https://idp.example/realms/koval")
    if proven:
        s.set("token_admin", "1")
    rc, out = s.run("--yes")
    env = s.get("etc/koval/server.env", True)
    check("both with another provider, administrator %s" % ("proven: switched, issuer kept" if proven else "not proven: left"),
          rc == 0 and ("KOVAL_AUTH_MODE=oidc" in env) == proven and not any("keycloak/install" in l for l in s.sudo())
          and (not proven or "KOVAL_OIDC_ISSUER=https://idp.example/realms/koval" in env), out + env)

s = System()
s.existing("oidc", keycloak=True)
with open(s.root + "/etc/koval/server.env", "a") as f:
    f.write("KOVAL_AUTH_MODE=oidc\nKOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval\n")
os.remove(s.fake + "/old_server")
s.set("server_mode", "")
s.set("ports", "")
s.answers = {"download": "yes"}
rc, out = s.run("--yes")
check("a stopped server is started and its settings stay", rc == 0 and not any("env-set" in l for l in s.sudo()), out)

# a server that says nothing: its settings are read, and a provider of its own is kept
for mode in ("both", "oidc"):
    s = old_installation(mode, server_up=False)
    env = s.get("etc/koval/server.env", True).replace("http://127.0.0.1:1/realms/koval", "https://idp.example/realms/k")
    s.put("etc/koval/server.env", env)
    s.set("token_admin", "1")
    rc, out = s.run("--yes")
    env = s.get("etc/koval/server.env", True)
    check("silent server, %s, a provider of its own: kept, no Keycloak installed" % mode,
          "KOVAL_OIDC_ISSUER=https://idp.example/realms/k" in env and "KOVAL_OIDC_ISSUER=http://127" not in env
          and not any("keycloak/install" in l or "docker" in l for l in s.sudo())
          and (mode == "oidc" or (rc == 0 and "KOVAL_AUTH_MODE=oidc" in env)), out + env)

# chosen on an installation the earlier wizard made: its saved state names no audience
s = old_installation("legacy")
s.put("etc/koval/setup.state", "status=complete\ndata_dir=/srv/koval\nkeycloak=no\nlisten=127.0.0.1:8090\n")
s.answers.update({"keycloak": "no", "issuer": OWN["issuer"]})
s.set("token_admin", "1")
rc, out = s.run("--yes")
env = s.get("etc/koval/server.env", True)
check("own provider over an old saved state: the usual audience and client", rc == 0
      and "KOVAL_OIDC_AUDIENCE=koval-api" in env and "KOVAL_OIDC_CLI_CLIENT=koval-cli" in env, out + env)

# install-service.sh never puts a new program over settings it would refuse
def install_service(env_text):
    s = System()
    s.existing("legacy")
    s.put("etc/koval/server.env", env_text)
    path = {"PATH": s.fake + "/rootbin:" + s.fake + "/bin", "HOME": s.home, "FAKE": s.fake, "LANG": "C.UTF-8",
            "KOVAL_SETUP_TEST_ROOT": s.root, "TMPDIR": s.dir}
    p = subprocess.run([shutil.which("bash"), REPO + "/deploy/systemd/install-service.sh", s.fake + "/ok"], env=path,
                       capture_output=True, text=True, timeout=60)
    return p.returncode, p.stdout + p.stderr, s.get("usr/local/lib/koval/koval-server", True)


for name, env_text in (("legacy", "KOVAL_AUTH_MODE=legacy\n"), ("no account settings", "KOVAL_PORT=8090\n"),
                       ("both", "KOVAL_AUTH_MODE=both\nKOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval\n")):
    rc, out, program = install_service(env_text)
    check("install-service.sh, %s: the old program stays" % name,
          rc != 0 and program == "the old server" and "deploy/setup.sh" in out, out)

def account_system(saved, server_at):
    s = System()
    s.existing("oidc", keycloak=True)
    write(s.home + "/.local/bin/koval", KOVAL.replace("$REAL_PYTHON", sys.executable))
    write(s.home + "/.config/koval/config.json", '{\n  "server_url": "%s"\n}\n' % saved, 0o600)
    s.set("server_at", server_at)
    if not server_at:
        s.set("server_mode", "")
    s.answers = {}
    rc, out = s.run("--account", "--yes")
    with open(s.home + "/.config/koval/config.json") as f:
        return rc, out, f.read()


rc, out, config = account_system("http://127.0.0.1:9999", "http://127.0.0.1:8090")
check("--account: a dead saved address gives way to the one that answers", rc == 0 and
      "http://127.0.0.1:8090" in config and "http://127.0.0.1:9999" in out, out + config)
rc, out, config = account_system("http://127.0.0.1:9999", "")
check("--account: nothing answers: says so, keeps the settings, claims nothing", rc == 0 and
      "THE SERVER DOES NOT ANSWER" in out and "9999" in config and "Works:         KOVAL server" not in out, out + config)

# ---- the images arrive later --------------------------------------------------------------------------------
s = System()
del s.answers["images_dir"]
rc, out = s.run("--yes")
check("without images: installs, and says that builds do not work", rc == 0 and "BUILDS DO NOT WORK YET" in out
      and "images=no" in s.get("etc/koval/setup.state", True), out)
s.set("sudo.log", "")
s.answers["images_dir"] = s.images
rc, out = s.run("--yes")
done = s.sudo()
check("images added later: saved, copied, named to the server, tested", rc == 0 and "root.sh backup" in done[0] and
      any("copy-images" in l for l in done) and any("selftest" in l for l in done) and
      not any("install-service" in l or "setup-host" in l for l in done) and
      "koval-rust-1.101.0-swarog-abc" in s.get("etc/koval/server.env", True) and
      "images=yes" in s.get("etc/koval/setup.state", True), out)

# ---- a Keycloak installation stopped between its unit and its drop-in --------------------------------------
s = System()
s.set("fail", "keycloak/install.sh")
s.run("--yes")
s.put("etc/systemd/system/koval-keycloak.service", "")
s.set("kc_up", "1")
s.set("fail", "")
s.set("sudo.log", "")
rc, out = s.run("--yes")
check("a half-made Keycloak installation is finished", rc == 0 and any("keycloak/install.sh" in l for l in s.sudo()), out)

# ---- an old installation ------------------------------------------------------------------------------------
s = System()
s.existing()
write(s.home + "/.local/bin/koval", OLD_KOVAL)
s.answers = {"download": "yes"}
s.set("kc_state", "admins=1 second_factor=yes enrolled=1")
rc, out = s.run("--yes")
done = s.sudo()
check("old installation: goes through, no installer of the server runs", rc == 0 and done and not any(
    x in l for l in done for x in ("setup-host", "install-service", "copy-", "selftest", "KOVAL_PORT", "KOVAL_FC")), out)
check("settings and database are saved before any other root command", done and "root.sh backup" in done[0], done)
backups = [d for d in os.listdir(s.root + "/etc/koval") if d.startswith("backup-")]
saved = s.get("etc/koval/%s/server.env" % backups[0], True) if backups else ""
copies = [os.path.join(d, f) for d, _, fs in os.walk(s.root + "/srv/koval/backup") for f in fs]
check("the saved copies hold what was there", "MY=1" in saved and "OIDC" not in saved and copies and
      sqlite3.connect(copies[0]).execute("select id from jobs").fetchone() == (7,), (saved, copies))
env = s.get("etc/koval/server.env", True)
check("old settings stay, accounts are the only way in", "MY=1" in env and "KOVAL_PORT=8090" in env and
      "KOVAL_AUTH_MODE=oidc" in env and "=both" not in env and "KOVAL_ROOTFS" not in env, env)
kept = [f for f in os.listdir(s.home + "/.local/bin") if f.startswith("koval.old-")]
check("an old koval without login is replaced, and kept", kept and s.run("--check")[1].count("is old") == 0, out)
check("the server program is not touched", s.get("usr/local/lib/koval/koval-server", True) == "the old server")

s = System()
s.existing("oidc", keycloak=True)
write(s.home + "/.local/bin/koval", KOVAL.replace("$REAL_PYTHON", sys.executable))
s.answers = {}
before = s.snapshot()
rc, out = s.run("--account", "--yes")
check("--account on an installation: no root, nothing installed", rc == 0 and not s.sudo() and not s.get("user.log"), out)
check("--account leaves the server's files as they were",
      [x for x in s.snapshot() if x[0].startswith("root/")] == [x for x in before if x[0].startswith("root/")], out)

s = System()
rc, out = s.run("--account")
check("--account without an installation says what to run", rc != 0 and "deploy/setup.sh" in out, out)

s = System()
s.answers["listen"] = "10.77.0.1:8090"
rc, out = s.run("--yes")
check("an address in a network: install scripts name it with http, and it is said that tokens are readable",
      "KOVAL_PUBLIC_URL=http://10.77.0.1:8090" in s.get("etc/koval/server.env", True) and "tokens can be read" in out, out)
s = System()
rc, out = s.run("--yes")
check("this computer only: no public address", "KOVAL_PUBLIC_URL" not in s.get("etc/koval/server.env", True), out)

s = System()   # what a first visitor typed on 2026-12-23: "t", a word, Enter
rc, out = s.run(lang="pl_PL.UTF-8", stdin="bud\n\nmoze\nt\ntak\nn\n")
check("a wrong answer is not offered back; Enter then takes the good value",
      out.count("wybierz duży dysk") == 2 and "np. /srv/koval" in out and "zainstaluję Keycloaka" in out, out)
check("Keycloak: neither yes nor no is asked again", "odpowiedz tak albo nie" in out, out)
check("yes to the address accepts the offered one", "przyjmuję 127.0.0.1:8090" in out, out)

# ---- the names of the image files: none may name a file that is not there --------------------------------------
IMAGE_KEYS = ("KOVAL_FC_KERNEL", "KOVAL_FC_ROOTFS", "KOVAL_FC_ROOTFS_C")
PLACEHOLDER = "/usr/local/lib/koval/images/koval-c-trixie.squashfs"


def settings(s):
    return dict(l.split("=", 1) for l in s.get("etc/koval/server.env", True).splitlines() if "=" in l and l[0] != "#")


def no_missing_file(s):
    v = settings(s)
    return all(k in v and (not v[k] or os.path.isfile(s.root + v[k])) for k in IMAGE_KEYS)


def without_c_image(s):
    os.remove(s.images + "/koval-c-swarog-abc-trixie.squashfs")


s = System()
without_c_image(s)
rc, out = s.run("--yes")
v = settings(s)
check("no C/C++ image: the key is written empty, Rust builds have their files", rc == 0 and v.get("KOVAL_FC_ROOTFS_C") == ""
      and v.get("KOVAL_FC_ROOTFS") and v.get("KOVAL_FC_KERNEL") and no_missing_file(s), (v, out))

s = System()
rc, out = s.run("--yes")
v = settings(s)
check("both images: all three named, no warning", rc == 0 and all(v.get(k) for k in IMAGE_KEYS) and no_missing_file(s)
      and "WARNING" not in out and "is empty" not in out, (v, out))


def images_later(c_line):
    """Installed without images; then Rust images arrive, with c_line already in server.env."""
    s = System()
    images = s.answers.pop("images_dir")
    s.run("--yes")
    if c_line is not None:
        env = re.sub(r"(?m)^KOVAL_FC_ROOTFS_C=.*$", "KOVAL_FC_ROOTFS_C=" + c_line, s.get("etc/koval/server.env", True))
        s.put("etc/koval/server.env", env)
    s.answers["images_dir"] = images
    without_c_image(s)
    rc, out = s.run("--yes")
    return s, rc, out


s, rc, out = images_later(None)
check("Rust images added later: no name of a missing file", rc == 0 and settings(s).get("KOVAL_FC_ROOTFS_C") == ""
      and no_missing_file(s), (settings(s), out))
s, rc, out = images_later(PLACEHOLDER)
check("... and the line an earlier installer left there is emptied", rc == 0 and
      settings(s).get("KOVAL_FC_ROOTFS_C") == "" and no_missing_file(s), (settings(s), out))
s, rc, out = images_later("/mnt/away/mine.squashfs")
check("... but a name the person wrote stays, and the missing file is said", rc == 0 and
      settings(s).get("KOVAL_FC_ROOTFS_C") == "/mnt/away/mine.squashfs" and
      re.search("WARNING.*KOVAL_FC_ROOTFS_C.*/mnt/away/mine.squashfs", out), (settings(s), out))


def by_hand(s, lang="C.UTF-8"):
    """sudo deploy/systemd/install-service.sh <server>, as docs/install.md says"""
    env = {"PATH": "%s/rootbin:%s/bin" % (s.fake, s.fake), "LANG": lang, "KOVAL_SETUP_TEST_ROOT": s.root, "TMPDIR": s.dir,
           "KOVAL_FETCH_SYSROOT": "/opt/rust"}
    for d in ("etc/koval", "etc/systemd/system"):
        os.makedirs(os.path.join(s.root, d), exist_ok=True)
    p = subprocess.run([shutil.which("bash"), REPO + "/deploy/systemd/install-service.sh", s.fake + "/ok"], env=env,
                       cwd=s.dir, capture_output=True, text=True, timeout=60)
    return p.returncode, p.stdout + p.stderr


s = System()
rc, out = by_hand(s)
v = settings(s)
check("by hand, no images: nothing names a missing file, and it is said", rc == 0 and all(v.get(k) == "" for k in IMAGE_KEYS)
      and all(k + " is empty" in out for k in IMAGE_KEYS), (v, out))

unit = s.get("etc/systemd/system/koval-advisories.service", True) or ""
calls = open(s.fake + "/systemctl.log").read()
check("by hand: the advisories have a timer, a user of their own and a first run",
      "User=koval-advisories" in unit and "advisories-update /srv/koval/advisories" in unit and "EnvironmentFile" not in unit
      and "@DATA@" not in unit and v.get("KOVAL_ADVISORIES_DIR") == "/srv/koval/advisories/current"
      and "enable --now koval-advisories.timer" in calls and "start --no-block koval-advisories.service" in calls
      and os.path.isdir(s.root + "/srv/koval/advisories"), (unit, calls, v))

s = System()
NAMES = ("vmlinux-6.18.71-koval", "koval-rust-1.101.0-swarog-0123456789ab-trixie.squashfs",
         "koval-c-swarog-0123456789ab-trixie.squashfs")
LIB_IMAGES = "/usr/local/lib/koval/images/"
for f in NAMES:
    s.put(LIB_IMAGES[1:] + f, "x")
    s.put(LIB_IMAGES[1:] + f + ".sha256", "x")
rc, out = by_hand(s)
v = settings(s)
check("by hand, the builders' names: all named, no warning", rc == 0 and [v.get(k) for k in IMAGE_KEYS]
      == [LIB_IMAGES + f for f in NAMES] and "WARNING" not in out and "is empty" not in out, (v, out))

s = System()
for f, age in (("koval-rust-1.101.0-swarog-ffffffffffff-trixie.squashfs", 2000),
               ("koval-rust-1.101.0-swarog-000000000000-trixie.squashfs", 1000)):
    s.put(LIB_IMAGES[1:] + f, "x")
    os.utime(s.root + LIB_IMAGES + f, (time.time() - age,) * 2)
rc, out = by_hand(s)
v = settings(s)
check("by hand, two Rust images: the newer one; no pattern is written", rc == 0
      and v.get("KOVAL_FC_ROOTFS", "").endswith("-000000000000-trixie.squashfs") and v.get("KOVAL_FC_KERNEL") == ""
      and v.get("KOVAL_FC_ROOTFS_C") == "" and not any("*" in x for x in v.values()), (v, out))


s = System()
for side in ("vmlinux-6.18.71-koval.sha256", "vmlinux-6.18.71-koval.asc", "vmlinux-6.18.71-koval.config"):
    write(os.path.join(s.images, side), "x", 0o644)
    os.utime(os.path.join(s.images, side), (time.time() + 1000,) * 2)
rc, out = s.run("--yes")
v = settings(s)
check("newer checksum and signature files beside the kernel are not the kernel", rc == 0
      and v.get("KOVAL_FC_KERNEL", "").endswith("/vmlinux-6.18.71-koval"), (v, out))


def upgrade(c_line):
    s = System()
    s.put("usr/local/lib/koval/images/my-kernel", "x")
    s.put("usr/local/lib/koval/images/my-rust", "x")
    old = ("# mine\nMY=1\nKOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval\nKOVAL_FC_KERNEL=/usr/local/lib/koval/images/my-kernel\n"
           'KOVAL_FC_ROOTFS="/usr/local/lib/koval/images/my-rust"\n' + c_line)
    s.put("etc/koval/server.env", old)
    rc, out = by_hand(s)
    return s, old, rc, out


s, old, rc, out = upgrade("")
new = s.get("etc/koval/server.env", True)
check("upgrade by hand: the old lines stay, the missing key is added empty", rc == 0 and new.startswith(old)
      and "\nKOVAL_FC_ROOTFS_C=\n" in new and "WARNING" not in out, (new, out))
s, old, rc, out = upgrade("KOVAL_FC_ROOTFS_C=" + PLACEHOLDER + "\n")
new = s.get("etc/koval/server.env", True)
check("upgrade by hand: a name of a missing file is left, with a warning", rc == 0 and new.startswith(old)
      and re.search("WARNING.*KOVAL_FC_ROOTFS_C.*" + PLACEHOLDER, out), (new, out))
rc, out = by_hand(s, "pl_PL.UTF-8")
check("... in Polish by the locale", "UWAGA" in out and "WARNING" not in out, out)

def helper(*args, env=None):
    p = subprocess.run([sys.executable, "-I", REPO + "/deploy/setup-lib/helper.py", *args], capture_output=True, text=True, timeout=60)
    return p.returncode, p.stdout + p.stderr


def stand_in(keys, device=True):
    class H(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            base = "http://127.0.0.1:%d" % self.server.server_port
            doc = {"issuer": base, "jwks_uri": base + "/jwks"}
            if device:
                doc["device_authorization_endpoint"] = base + "/device"
            body = json.dumps({"keys": keys} if self.path == "/jwks" else doc).encode()
            self.send_response(200)
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *a):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return "http://127.0.0.1:%d" % server.server_port


P384 = {"kty": "EC", "crv": "P-384", "use": "sig"}
check("provider check: discovery, device flow and a P-384 key", helper("provider-check", stand_in([P384]))[0] == 0)
check("provider check: an RSA-only provider is refused", "ES384" in helper("provider-check", stand_in([{"kty": "RSA"}]))[1])
check("provider check: no device flow is refused", "device" in helper("provider-check", stand_in([P384], False))[1])


def session(claims):
    enc = lambda o: base64.urlsafe_b64encode(json.dumps(o).encode()).decode().rstrip("=")
    path = os.path.join(tempfile.mkdtemp(prefix="koval-setup-test-"), "s.json")
    write(path, json.dumps({"access_token": enc({"alg": "ES384"}) + "." + enc(claims) + ".sig"}), 0o600)
    return path


claims = {"iss": "https://i", "aud": ["koval-api"], "azp": "koval-cli", "exp": time.time() + 300,
          "resource_access": {"koval-api": {"roles": ["koval-admin"]}}}
args = ("https://i", "koval-api", "koval-cli")
check("token check: an administrator's login", helper("token-admin", session(claims), *args)[0] == 0)
for name, change in (("no role", {"resource_access": {}}), ("roles elsewhere", {"resource_access": {}, "roles": ["koval-admin"]}),
                     ("another audience", {"aud": "x"}), ("another client", {"azp": "x"})):
    check("token check: %s is no administrator" % name, helper("token-admin", session({**claims, **change}), *args)[0] != 0)

# ---- the keys that sign build results --------------------------------------------------------------------------
KEYS = "srv/koval/db/provenance-keys/keys.json"


def keys_of(s):
    return s.get(KEYS, True)


s = System()
rc, out = s.run("--yes")
check("a new installation makes the signing keys and shows their fingerprints", rc == 0 and keys_of(s)
      and "koval:ml-dsa-87:sha384:aa11" in out and "koval:slh-dsa-sha2-256s:sha384:bb22" in out, out)
check("... says where the public ones are and that the secret ones belong into a backup",
      "http://127.0.0.1:8090/keys" in out and "backup" in out and "/srv/koval/db/provenance-keys" in out, out)
made = keys_of(s)
s.set("sudo.log", "")
rc, out = s.run("--yes")
check("run again: the keys are left alone", rc == 0 and keys_of(s) == made and not s.sudo(), out + str(s.sudo()))
rc, out = s.run("--check")
check("--check: a server with keys is fine", rc == 0 and re.search(r"OK +signing keys", out), out)


def keyless(**answers):
    s = old_installation("oidc")
    s.put("usr/local/lib/koval/koval-server", SERVER)
    os.chmod(s.root + "/usr/local/lib/koval/koval-server", 0o755)
    os.remove(s.fake + "/old_server")
    s.answers.update(answers)
    return s


s = keyless()
s.set("no_keys_route", "1")
rc, out = s.run("--yes")
check("a server that shows no key list: the closing screen says it cannot tell", "Cannot tell whether" in out, out)
s = keyless()
before = s.snapshot()
rc, out = s.run("--check")
check("--check names a server without keys, without root", rc == 0 and re.search(r"note +signing keys +NONE", out)
      and not s.sudo() and s.snapshot() == before, out)
rc, out = s.run("--check", lang="pl_PL.UTF-8")
check("... in Polish", "klucze podpisu" in out and "BRAK" in out, out)
s.set("no_keys_route", "1")
rc, out = s.run("--check")
check("--check: a server that shows no key list is not called fine", re.search(r"note +signing keys +cannot tell", out), out)

s = keyless()
rc, out = s.run("--yes")
check("upgrade, unattended, not asked for: no keys, and it is said", rc == 0 and not keys_of(s) and "NOT signed" in out
      and "signing_keys=yes" in out, out)
s = keyless(signing_keys="yes")
rc, out = s.run("--yes")
check("upgrade with signing_keys=yes: the keys are made", rc == 0 and keys_of(s) and "koval:ml-dsa-87" in out
      and any("root.sh keys" in l for l in s.sudo()), out)
s = keyless()
s.put(KEYS, '{"keys":[{"alg":"ML-DSA-87","status":"revoked","keyid":"koval:x"}]}\n')
s.answers["signing_keys"] = "yes"
made = keys_of(s)
rc, out = s.run("--yes")
check("revoked keys only: nothing is made, rotate is named", rc == 0 and keys_of(s) == made and "rotate" in out, out)


def root_sh(s, *args):
    env = {"PATH": s.fake + "/bin", "KOVAL_SETUP_TEST_ROOT": s.root, "LANG": "C.UTF-8", "FAKE": s.fake}
    p = subprocess.run([shutil.which("bash"), REPO + "/deploy/setup-lib/root.sh", *args], env=env, capture_output=True,
                       text=True, timeout=60)
    return p.returncode, p.stdout + p.stderr


s = keyless()
os.makedirs(s.root + "/srv/koval", exist_ok=True)
rc, out = root_sh(s, "keys", "/srv/koval")
check("root.sh keys makes them for an installation that has none", rc == 0 and keys_of(s), out)
os.makedirs(os.path.dirname(s.root + "/" + KEYS), exist_ok=True)
with open(os.path.join(os.path.dirname(s.root + "/" + KEYS), "ml-dsa-87-aa.key"), "w") as f:
    f.write("first")
rc2, out2 = root_sh(s, "keys", "/srv/koval")
check("existing keys are never overwritten", rc == 0 and rc2 == 0 and "left as they are" in out2
      and s.get(os.path.dirname(KEYS) + "/ml-dsa-87-aa.key", True) == "first", out + out2)
s = keyless()
with open(s.root + "/etc/koval/server.env", "a") as f:
    f.write("KOVAL_PROVENANCE_KEYS_DIR=/srv/koval/mykeys\n")
rc, out = root_sh(s, "keys", "/srv/koval")
check("the server's own key directory is used", rc == 0 and s.get("srv/koval/mykeys/keys.json", True), out)

s = System()
rc, out = by_hand(s)
check("installed by hand: said that nothing is signed yet", rc == 0 and "signs nothing" in out, out)

# ---- Ubuntu's limit on user namespaces (AppArmor) and bwrap ------------------------------------------------------
EXTRA = "usr/share/apparmor/extra-profiles/bwrap-userns-restrict"
PROFILE = "etc/apparmor.d/bwrap-userns-restrict"


def restricted(extra=True, denied=True, **answers):
    s = System()
    s.put("proc/sys/kernel/apparmor_restrict_unprivileged_userns", "1\n")
    s.put("proc/self/attr/current", "unconfined\n")
    os.makedirs(s.root + "/etc/apparmor.d")
    if extra:
        s.put(EXTRA, "profile bwrap /usr/bin/bwrap {}\n")
    if denied:
        s.set("userns_denied", "1")
    s.answers.update(answers)
    return s


s = restricted()
before = s.snapshot()
rc, out = s.run("--check")
check("--check: AppArmor refuses bwrap: said, and nothing is changed", re.search(r"missing +bwrap sandbox +AppArmor", out)
      and not s.sudo() and s.snapshot() == before, out)
rc, out = s.run("--check", lang="pl_PL.UTF-8")
check("... in Polish", re.search(r"brak +piaskownica bwrap", out), out)

s = restricted()
rc, out = s.run("--yes")
check("no consent: no system file of AppArmor is touched, and it is said", rc == 0 and not s.get(PROFILE, True)
      and not any("apparmor" in l or "systemd-run" in l for l in s.sudo()) and "apparmor=yes" in out
      and "Rust projects will NOT build" in out, out)

s = restricted(apparmor="yes")
rc, out = s.run("--yes")
done = [l for l in s.sudo() if not l.startswith("cat ")]
check("consent: the distribution's profile for bwrap is installed and loaded", rc == 0
      and s.get(PROFILE, True) == s.get(EXTRA, True) and "apparmor_parser -r" in s.get("user.log"), out)
check("... then tried as the service user", any(l.startswith("systemd-run") and "--uid=koval" in l for l in done), done)
check("... all of it in the plan beforehand", planned(out) == done[:-1], "\n".join(planned(out) + ["---"] + done))
check("... and the switch for the whole machine is never used", not any("sysctl" in l for l in done), done)

s = restricted(extra=False, apparmor="yes")
rc, out = s.run("--yes")
check("no profile here: that one file is named as a download and taken", rc == 0 and "apparmor-profiles" in
      out.split("== The plan ==")[0] and "apt-get download apparmor-profiles" in s.get("user.log")
      and s.get(PROFILE, True), out)
check("... and the package itself is not installed", not any("apt-get install" in l for l in s.sudo()), s.sudo())

s = restricted(apparmor="yes")
s.put(PROFILE, "# mine\nprofile bwrap /usr/bin/bwrap {}\n")
rc, out = s.run("--yes")
check("a profile that is there is loaded, never overwritten", rc == 0 and s.get(PROFILE, True).startswith("# mine"), out)

s = restricted(apparmor="yes")
s.put("etc/apparmor.d/disable/bwrap-userns-restrict", "")
rc, out = s.run("--yes")
check("a profile somebody switched off stays off", rc == 0 and not s.get(PROFILE, True) and "switched off" in out, out)

s = restricted(denied=False)
rc, out = s.run("--yes")
check("restriction on but bwrap works: no profile, only the service's try", rc == 0 and not s.get(PROFILE, True)
      and any(l.startswith("systemd-run") for l in s.sudo()), out)

s = System()
s.set("userns_denied", "1")
rc, out = s.run("--check")
check("bwrap fails without that restriction: reported, AppArmor not blamed", rc == 1
      and re.search(r"STOPS +bwrap sandbox", out) and "Permission denied" in out and "AppArmor" not in out, out)

s = restricted(denied=False, extra=False)
s.put(PROFILE, "profile bwrap /usr/bin/bwrap {}\n")
s.put("proc/self/attr/current", "code (unconfined)\n")
rc, out = s.run("--check")
check("a terminal with its own AppArmor profile proves nothing: said", "cannot tell from this terminal" in out, out)

s = restricted()
rc, out = s.run(stdin="\n\n\nnone\n\ny\nn\n")
check("asked on a terminal, and Enter means no", "== AppArmor and bwrap ==" in out and "Not allowed" in out
      and "apparmor-bwrap" not in out and not s.sudo(), out)

# ---- the new program is asked about the settings before anything is replaced -------------------------------------
GOOD_ENV = ("KOVAL_PORT=8090\nKOVAL_DB=/srv/koval/db/koval.db\nKOVAL_AUTH_MODE=oidc\n"
            'KOVAL_OIDC_ISSUER="http://127.0.0.1:1/realms/koval"\n# mine\nMY=1\n')
check("the words the scripts look for are still in the server", "The settings are good." in
      open(REPO + "/core/server/src/admin.rs").read())


def upgrade_with(program, bad=False, lang="C.UTF-8"):
    s = System()
    s.existing("oidc")
    s.put("etc/koval/server.env", GOOD_ENV)
    write(s.fake + "/new", program)
    if bad:
        s.set("bad_config", "1")
    env = {"PATH": s.fake + "/rootbin:" + s.fake + "/bin", "HOME": s.home, "FAKE": s.fake, "LANG": lang,
           "KOVAL_SETUP_TEST_ROOT": s.root, "TMPDIR": s.dir, "KOVAL_TRUSTED_PROXY": "from-the-shell"}
    p = subprocess.run([shutil.which("bash"), REPO + "/deploy/systemd/install-service.sh", s.fake + "/new"], env=env,
                       cwd=s.dir, capture_output=True, text=True, timeout=60)
    return s, p.returncode, p.stdout + p.stderr


def untouched(s):
    return (s.get("usr/local/lib/koval/koval-server", True) == "the old server"
            and s.get("etc/koval/server.env", True) == GOOD_ENV
            and s.get("etc/systemd/system/koval.service", True) == "[Unit]\n"
            and os.listdir(s.root + "/usr/local/lib/koval") == ["koval-server"])


s, rc, out = upgrade_with(SERVER, bad=True)
check("refused settings: the reason in both languages, nothing changed", rc != 0 and "not an IP address" in out
      and "nie jest adresem IP" in out and "nothing was changed" in out and untouched(s), out)
s, rc, out = upgrade_with(SERVER, bad=True, lang="pl_PL.UTF-8")
check("... in Polish", "nic nie zmieniłem" in out and untouched(s), out)
s, rc, out = upgrade_with(SERVER)
seen = s.get("checked.env")
check("good settings: the new program is installed", rc == 0 and s.get("usr/local/lib/koval/koval-server", True) == SERVER, out)
check("... checked as user koval, with the file's values and the lines added from the template",
      s.get("runuser.log").strip() == "koval" and "KOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval\n" in seen
      and "KOVAL_BIND=127.0.0.1" in seen and "from-the-shell" not in seen, (seen, out))
check("... and nothing of the check is left behind", os.listdir(s.root + "/usr/local/lib/koval") == ["koval-server"])
s, rc, out = upgrade_with('#!/bin/bash\n: > "$FAKE/started"\n')
check("a program without --check-config is never started with it, and that is said", rc == 0
      and not os.path.exists(s.fake + "/started") and "cannot check" in out, out)

s = System()
s.set("bad_config", "1")
rc, out = s.run("--yes")
check("the wizard: refused settings stop it before server.env is written", rc == 1 and "not an IP address" in out
      and not s.get("etc/koval/server.env", True) and not any("env-set" in l or "install-service" in l for l in s.sudo()), out)
s = System()
rc, out = s.run("--yes")
seen = s.get("checked.env")
check("the wizard checks what it is about to write", rc == 0 and any("root.sh check-config" in l for l in s.sudo())
      and "KOVAL_PORT=8090" in seen and "KOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval" in seen
      and "KOVAL_ARTIFACTS_DIR=/srv/koval/artifacts" in seen, (seen, out))

# ---- what an administrator must know ----------------------------------------------------------------------------
NOTES = ("KOVAL_TRUSTED_PROXY", "KOVAL_PUBLIC_URL", "https", "redirect", "KOVAL_OIDC_ISSUER", "8 GiB", "MAX_RUNS",
         "MAX_TOTAL_MEM_MIB")
rc, out = s.run("--check")
check("--check says what an administrator must know", all(n in out for n in NOTES), out)
rc, out = s.run("--check", lang="pl_PL.UTF-8")
check("... in Polish", "Warto wiedzieć" in out and all(n in out for n in NOTES), out)
rc, out = s.run("--yes")
check("... and so does a run over an existing installation", rc == 0 and all(n in out for n in NOTES), out)

# ---- a disabled administrator is none ---------------------------------------------------------------------------
KC_STATE = r'''
import importlib.util, sys
spec = importlib.util.spec_from_file_location("h", sys.argv[1]); h = importlib.util.module_from_spec(spec); spec.loader.exec_module(h)
class FA: API_CLIENT = "koval-api"; ROLE = "koval-admin"; FLOW = "f"; ADMIN_STEP = "s"
class KC:
    def admin(self, method, path):
        if path.startswith("/clients?"): return [{"id": "c"}]
        if path.endswith("/roles/koval-admin/users"): return [{"id": "on", "enabled": True}, {"id": "off", "enabled": False}]
        if path == "": return {"browserFlow": "f"}
        if path.endswith("/executions"): return [{"displayName": "s", "requirement": "CONDITIONAL"}]
        return [{"type": "otp"}] if "/users/off/" in path else []
h.keycloak = lambda: (FA, KC()); h.state()
'''
p = subprocess.run([sys.executable, "-I", "-c", KC_STATE, REPO + "/deploy/setup-lib/helper.py"], capture_output=True,
                   text=True, timeout=60)
check("kc-state counts only enabled administrators", p.stdout.strip() == "admins=1 second_factor=yes enrolled=0",
      p.stdout + p.stderr)

check("nothing ever ran docker or systemctl outside sudo", not s.get("bad"), s.get("bad"))
print("failed: %d" % failed)
sys.exit(1 if failed else 0)
