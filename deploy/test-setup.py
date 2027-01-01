#!/usr/bin/env python3
"""Test of setup.sh against made-up systems: every command that could touch a machine is a fake one in PATH
(an unexpected use of sudo or docker fails), and the system files it looks at live under a fake root.
  deploy/test-setup.py            (no root, no network, no Docker)"""
import atexit, base64, http.server, json, os, re, shutil, sqlite3, subprocess, sys, tempfile, threading, time

# All that the tests make lies in here and goes with them. A short name: sockets lie below it.
ALL = tempfile.mkdtemp(prefix="kst-")
atexit.register(shutil.rmtree, ALL, ignore_errors=True)

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
failed = 0
REAL = ("bash sh sed awk grep cat date id dirname basename mkdir chmod cp mv rm install head ls sleep env "
        "mktemp tr cut sort touch tail timeout od sha256sum cmp stat tee").split()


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
    "computer list --help") exit 0 ;;
    "--json computer list") if grep -qs "^computer add" "$FAKE/user.log"; then echo '{"count": 1}'; else echo '{"count": 0}'; fi ;;
    "computer add") echo "computer add" >> "$FAKE/user.log" ;;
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
    */setup-lib/root.sh) [ "$2" != roles-admin ] || PATH="$FAKE/rootbin:$PATH"; exec "$@" ;;
    */install-panel.sh) mkdir -p "$R/etc/koval" "$R/etc/systemd/system" "$R/run"; PATH="$FAKE/rootbin:$PATH" exec "$@" ;;
    */koval-server) exec "$@" ;;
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
# admin release LIST --from FOLDER: takes what the list names; admin plugin list: core/server/src/emergency/mod.rs
used=$FAKE/in_use
if [ "$1 $2" = "admin release" ]; then
    [ ! -e "$FAKE/no_release" ] || { echo "the file publisher.json is not the one of the list, its keys are others: nothing was done" >&2; exit 1; }
    for id in $(sed -n 's/^ *"id": "\([a-z]*\)".*/\1/p' "$3" | grep -v '^koval$'); do
        if grep -qsx "$id" "$FAKE/switched_off"; then echo "LEFT AS IT IS: $id: it was switched off, blocked or removed here"
        elif grep -qsx "$id" "$used"; then echo "Plugin $id 0.1.0: in use already."
        else echo "$id" >> "$used"; echo "Plugin $id 0.1.0: authorized, by the list of the release 0.1.0."; fi
    done; exit 0
fi
if [ "$1 $2 $3" = "admin plugin list" ]; then
    [ ! -s "$used" ] || while read -r id; do echo "$id 0.1.0  in use  sha384:00"; done < "$used"
    [ ! -s "$FAKE/switched_off" ] || while read -r id; do echo "$id 0.1.0  switched off  sha384:00"; done < "$FAKE/switched_off"
    exit 0
fi
if [ "$1 $2 $3" = "admin roles check" ]; then [ ! -e "$FAKE/bad_roles" ]; exit; fi
if [ "$1 $2 $3" = "admin panel key" ]; then echo "$*" >> "$FAKE/panel_key.log"; [ -s "$4" ] && [ "$5" = --digest ] || exit 1; exit 0; fi
if [ "$1 $2" = "admin factor" ]; then echo "$*" >> "$FAKE/user.log"; echo "    ABCD-EFGH"; exit 0; fi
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

# a fake koval-panel (clients/panel/src/settings.rs) and two of OxiTerm: one with the rules of its pages, one without
PANEL = r'''#!/bin/bash
# The settings of the panel are good.
case $1 in
    --check-config) env | grep -E '^(KOVAL|OXITERM)_' | sort > "$FAKE/panel.env"; [ ! -e "$FAKE/bad_panel" ] || { echo "KOVAL_URL is not an address" >&2; exit 1; } ;;
    pages) echo "<page>" > "$2/panel.thtml" ;;
    new-key) echo "koval-panel-key-v1 the-key-of-the-panel" > "$2"; echo "koval-panel-key-v1.pub cHVi" > "$2.pub"; echo "key koval:ml-dsa-87:sha384:aabb" ;;
esac
'''
OXITERM = "#!/bin/bash\n# Cross-Origin-Opener-Policy frame-ancestors 'none'\n"
OLD_OXITERM = "#!/bin/bash\n# frame-ancestors 'self'\n"

FAKES = {
    "uname": '[ "$1" = -m ] && echo x86_64 || echo Linux',
    "df": '''free=$(cat "$FAKE/free")
if [ "$1" = -Pk ]; then printf "Filesystem 1K-blocks Used Available Capacity Mounted\\nx 500 1 %s 1%% /\\n" $((free * 1048576)); exit; fi
printf "Filesystem 1G-blocks Used Available Capacity Mounted\\nx 500G 1G %sG 1%% /\\n" "$free"''',
    "ss": 'while read -r p; do echo "LISTEN 0 128 127.0.0.1:$p 0.0.0.0:*"; done < "$FAKE/ports"',
    "curl": r'''url=${@: -1}
case $* in *" -D - "*) [ ! -e "$FAKE/panel_silent" ] || exit 7   # the page of the panel, as OxiTerm answers
    printf 'HTTP/1.1 200 OK\r\nx-frame-options: DENY\r\ncross-origin-opener-policy: same-origin\r\ncache-control: no-store\r\n'
    [ -e "$FAKE/panel_framed" ] || printf "content-security-policy: default-src 'self'; frame-ancestors 'none'\r\n"; exit 0 ;; esac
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
cp "$FAKE/server" "$CARGO_TARGET_DIR/release/server"; cp "$FAKE/koval" "$CARGO_TARGET_DIR/release/koval"; cp "$FAKE/panel" "$CARGO_TARGET_DIR/release/koval-panel"''',
    "rustup": r'''case "$1 $2" in
    "toolchain list") [ -e "$FAKE/toolchain" ] && echo "1.101.0-x86_64-unknown-linux-gnu"; true ;;
    "toolchain install") echo "rustup $*" >> "$FAKE/user.log"; : > "$FAKE/toolchain" ;;
    "run 1.101.0") echo "$FAKE/sysroot" ;;
esac''',
    "python3": r'''[ "$1 $2" != "-I -" ] || [[ $3 == roles || $3 == */roles.json ]] || { cat > /dev/null; exit 0; }   # the script inside rotate-keys.sh
for a in "$@"; do
    case $a in kc-state) cat "$FAKE/kc_state"; exit ;; kc-backup|kc-theme) exit 0 ;;
        person) [ -s "$FAKE/person" ] || exit 1; cat "$FAKE/person"; exit ;;
        kc-panel-secret) echo "the-secret-from-keycloak"; exit 0 ;;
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
FAKES["systemd-creds"] = r'''[ ! -e "$FAKE/no_creds" ] || { echo "systemd-creds: no" >&2; exit 1; }
case $1 in
    encrypt) { echo "encrypted for $2"; tr 'a-z' 'n-za-m' < "$3"; } > "$4" ;;
    decrypt) [ "$(head -n 1 "$3")" = "encrypted for $2" ] || exit 1
        if [ "$4" = - ]; then sed 1d "$3" | tr 'a-z' 'n-za-m'; else sed 1d "$3" | tr 'a-z' 'n-za-m' > "$4"; fi ;;
esac'''
FAKES["apparmor_parser"] = 'echo "apparmor_parser $*" >> "$FAKE/user.log"; rm -f "$FAKE/userns_denied"'
USERNS = '[ ! -e "$FAKE/userns_denied" ] || { echo "bwrap: setting up uid map: Permission denied" >&2; exit 1; }'
for name in ("git", "bwrap", "unsquashfs", "mkfs.ext4", "cc", "visudo"):
    FAKES[name] = "exit 0"
FAKES["git"] = 'echo "git version 2.43.0"'
FAKES["bwrap"] = USERNS


# only while install-service.sh runs: it believes it is root, and nothing it does reaches the real machine
ROOTBIN = {
    "id": "echo 0",
    "chown": "exit 0",
    "install": 'a=(); while [ $# -gt 0 ]; do case $1 in -o|-g) shift 2 ;; *) a+=("$1"); shift ;; esac; done; exec REAL_INSTALL "${a[@]}"',
    "systemctl": '''f=${0%/rootbin/*}; echo "systemctl $*" >> "$f/systemctl.log"
[ "$1" != is-enabled ] || { grep -qsx "$2" "$f/disabled" && echo disabled || echo enabled; }
[ "$1" != is-active ] || [ ! -e "$f/is_stopped" ]''',
    "sleep": "exit 0",
    # as systemd does it: the file of settings, then the settings of the unit; a credential that is missing ends it
    "systemd-run": r'''while [ $# -gt 0 ]; do case $1 in
    -p) case $2 in
        EnvironmentFile=*) while IFS= read -r l; do case $l in ''|'#'*) ;; *) export "$l" ;; esac; done < "$KOVAL_SETUP_TEST_ROOT${2#*=}" ;;
        Environment=*) export "${2#*=}" ;;
        LoadCredential*=*) [ -s "$KOVAL_SETUP_TEST_ROOT${2#*:}" ] || { echo "no credential $2" >&2; exit 1; } ;; esac; shift 2 ;;
    --*) shift ;; *) break ;; esac; done
c=$1; shift; exec "$KOVAL_SETUP_TEST_ROOT$c" "$@"''',
    "runuser": 'echo "$2" >> "$FAKE/runuser.log"; shift 3; exec "$@"',
}


class System:
    """A made-up machine. By default: everything a new installation needs, nothing installed."""

    def __init__(self):
        self.dir = tempfile.mkdtemp(dir=ALL)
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
        write(self.fake + "/panel", PANEL)
        write(self.fake + "/oxiterm-cli", OXITERM)
        write(self.fake + "/oxiterm-old", OLD_OXITERM)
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
               "KOVAL_SETUP_TEST_ROOT": self.root, "KOVAL_SETUP_WAIT": "3", "KOVAL_PANEL_TRIES": "2", "TMPDIR": self.dir, "CARGO_TARGET_DIR": self.dir + "/target",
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
    lines = [re.sub(r"^\S+ \S+ \| (?=sudo )", "", l.strip()) for l in plan.splitlines()]   # what comes through a pipe counts too
    return [l[5:].replace("\\", "").split(" < ")[0] for l in lines if l.startswith("sudo ")]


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
rc, out = s.run(stdin="\n\n\nnone\nno\ny\nn\n")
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
    "KOVAL_OIDC_ISSUER=https://id.example.org/realms/x", "KOVAL_ROLE_MAP=/etc/koval/roles.json"))
      and not any("keycloak" in l or "docker" in l for l in s.sudo()), out + env)
roles = json.loads(s.get("etc/koval/roles.json", True) or "{}")
check("... and the role file has them, with both protected places", roles.get("providers", [{}])[0].get("audience") == "koval"
      and roles["providers"][0]["issuer"] == "https://id.example.org/realms/x" and roles["providers"][0]["clients"] == {
          "koval-cli": {"id": "kv", "ceiling": ["koval-admin"], "protected_place": True},
          "koval-panel": {"ceiling": ["koval-admin"], "protected_place": True}}, roles)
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
    path = os.path.join(tempfile.mkdtemp(dir=ALL), "s.json")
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
      set(s.get("runuser.log").split()) == {"koval"} and "KOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval\n" in seen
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

# ---- the panel ----------------------------------------------------------------------------------------------------
def with_panel(**answers):
    s = System()
    s.answers.update({"panel": "yes", "oxiterm_binary": s.fake + "/oxiterm-cli"})
    s.answers.update(answers)
    return s


def everything(s, but=()):
    """Every byte under the made-up root and home, to find a secret."""
    found = b""
    for d, _, files in os.walk(s.dir):
        for f in files:
            path = os.path.join(d, f)
            if not os.path.islink(path) and not path.startswith(s.fake) and not any(path.endswith(b) for b in but):
                with open(path, "rb") as h:
                    found += h.read()
    return found


UNIT, WEB_UNIT = "etc/systemd/system/koval-panel.service", "etc/systemd/system/koval-panel-web.service"
s = with_panel()
rc, out = s.run("--yes")
unit, web, panel_env = s.get(UNIT, True), s.get(WEB_UNIT, True), s.get("etc/koval/panel.env", True)
check("the panel: installed as two services, each with a user of its own", rc == 0 and "User=koval-panel\n" in unit
      and "User=koval-panel-web\n" in web and "The panel answers" in out, out)
check("... what ran as root is what the plan showed", planned(out) == [l for l in s.sudo()][:-1], "\n".join(planned(out) + ["---"] + s.sudo()))
check("... the secrets come as credentials, encrypted, and only koval-panel gets that of the provider",
      "LoadCredentialEncrypted=client-secret:/etc/koval/panel/client-secret.cred" in unit
      and "LoadCredentialEncrypted=app-token:/etc/koval/panel/app-token.cred" in unit
      and "LoadCredentialEncrypted=app-token:" in web and "client-secret" not in web and "@" not in unit.replace("@system", "")
      and "@" not in web.replace("@system", ""), unit + web)
check("... the secret stands nowhere in clear, neither on the screen", b"the-secret-from-keycloak" not in everything(s)
      and "the-secret-from-keycloak" not in out + s.get("sudo.log"), out)
check("... settings: the server's provider, the panel's addresses", "KOVAL_OIDC_ISSUER=http://127.0.0.1:1/realms/koval\n" in panel_env
      and "KOVAL_URL=http://127.0.0.1:8090\n" in panel_env and "OXITERM_ALLOWED_HOSTS=127.0.0.1:8081,localhost:8081\n" in panel_env
      and "KOVAL_PANEL_URL=http://127.0.0.1:8081" in s.get("etc/koval/server.env", True), panel_env)
check("... no key of its own while the programs do not know one", not s.get("panel_key.log") and "panel-key" not in unit, unit)
check("... the next steps name the panel and the computer", "Open the panel: http://127.0.0.1:8081" in out
      and "admin factor code --person" in out and "koval computer add" in out, out)
before = {f: s.get(f, True) for f in (UNIT, WEB_UNIT, "etc/koval/panel.env")}
s.set("sudo.log", "")
rc, out = s.run("--yes")
check("... a second run: nothing is done", rc == 0 and not s.sudo() and before == {f: s.get(f, True) for f in before}, out)


def panel_by_hand(s, *env, oxiterm="oxiterm-cli"):
    e = {"PATH": "%s/rootbin:%s/bin" % (s.fake, s.fake), "LANG": "C.UTF-8", "KOVAL_SETUP_TEST_ROOT": s.root, "TMPDIR": s.dir,
         "FAKE": s.fake, "KOVAL_PANEL_TRIES": "2", **dict(env)}
    p = subprocess.run([shutil.which("bash"), REPO + "/deploy/systemd/install-panel.sh", s.fake + "/panel", s.fake + "/" + oxiterm],
                       env=e, capture_output=True, text=True, timeout=60)
    return p.returncode, p.stdout + p.stderr


calls = open(s.fake + "/systemctl.log").read().count("restart koval-panel")
rc, out = panel_by_hand(s)
check("install-panel.sh again: nothing changed, nobody is signed out", rc == 0 and "nothing was changed" in out
      and open(s.fake + "/systemctl.log").read().count("restart koval-panel") == calls, out)
s.put("etc/koval/panel.env", panel_env.replace("SSH_PORT=2222", "SSH_PORT=2200").replace("KOVAL_LANG=en\n", ""))
rc, out = panel_by_hand(s, ("KOVAL_PANEL_URL", "https://panel.example.org"))
panel_env = s.get("etc/koval/panel.env", True)
check("... a line of the person stays, a missing one comes, the new address is let in", rc == 0 and "SSH_PORT=2200" in panel_env
      and "KOVAL_LANG=en" in panel_env and "localhost:8081,panel.example.org\n" in panel_env, panel_env + out)
rc, out = panel_by_hand(s, oxiterm="oxiterm-old")
check("... an OxiTerm without the rules is refused in plain words, and the old one stays", rc != 0 and "too old for the panel" in out
      and "sign-in of its own" in out and s.get("usr/local/lib/koval/oxiterm-cli", True) == OXITERM, out)
s.set("bad_panel", "1")
write(s.fake + "/panel", PANEL + "# newer\n")
rc, out = panel_by_hand(s)
check("... a panel that refuses the settings is not put in place", rc != 0 and "nothing was changed" in out
      and "# newer" not in s.get("usr/local/lib/koval/koval-panel", True), out)
os.remove(s.fake + "/bad_panel")
for bad, why in (("panel_framed", "frame-ancestors"), ("panel_silent", "nothing answers")):
    s.set(bad, "1")
    write(s.fake + "/panel", PANEL + "# %s\n" % bad)
    rc, out = panel_by_hand(s)
    check("... pages that do not answer as they must are switched off (%s)" % bad, rc != 0 and why in out
          and "disable --now koval-panel-web.service" in open(s.fake + "/systemctl.log").read(), out)
    os.remove(s.fake + "/" + bad)
# both programs know a key of the panel: made, entered at the server, and only then given to the panel
write(s.root + "/usr/local/lib/koval/koval-server", SERVER + "# koval-panel-key-v1\n")
write(s.fake + "/panel", PANEL)
s.set("no_creds", "1")
rc, out = panel_by_hand(s)
unit = s.get(UNIT, True)
check("the panel's own key: entered at the server by its id, then a credential", rc == 0
      and "--digest koval:ml-dsa-87:sha384:aabb" in s.get("panel_key.log")
      and "LoadCredential=panel-key:/etc/koval/panel/panel-key\n" in unit and "KOVAL_PANEL_KEY_FILE=" in unit
      and "panel-key" not in s.get(WEB_UNIT, True), out + unit)
check("... a systemd that cannot encrypt: a file for root alone, and that is said", "NOT encrypted" in out
      and os.stat(s.root + "/etc/koval/panel/panel-key").st_mode & 0o777 == 0o600
      and os.stat(s.root + "/etc/koval/panel").st_mode & 0o777 == 0o700, out)
rc, out = panel_by_hand(s)
check("... made once only", rc == 0 and s.get("panel_key.log").count("\n") == 1 and "nothing was changed" in out, out)

for name, answers, why in (
        ("no OxiTerm", {"oxiterm_binary": "/nowhere"}, "needs the program oxiterm-cli"),
        ("an old OxiTerm", {"oxiterm_binary": "OLD"}, "THEIR session"),
        ("a public address with Keycloak on this computer", {"panel_url": "https://panel.example.org"}, "cannot sign in there"),
        ("an odd address", {"panel_url": "http://panel.example.org"}, "https://name in lower case"),
        ("neither yes nor no", {"panel": "perhaps"}, "yes or no")):
    s = with_panel(**answers)
    if s.answers["oxiterm_binary"] == "OLD":
        s.answers["oxiterm_binary"] = s.fake + "/oxiterm-old"
    rc, out = s.run("--yes")
    check("panel, %s: stops and nothing is changed" % name, rc != 0 and why in out and not s.sudo(), out)
s = with_panel()
s.set("ports", "8092")
rc, out = s.run("--yes")
check("panel, its port is taken: stops and names the port", rc != 0 and "port 8092" in out and not s.sudo(), out)

s = with_panel(**OWN, panel_url="https://panel.example.org", panel_client_id="kp", panel_client_secret_file="secret.txt")
write(s.dir + "/secret.txt", "the-secret-of-a-file\n", 0o600)
rc, out = s.run("--yes")
panel_env = s.get("etc/koval/panel.env", True)
clients = json.loads(s.get("etc/koval/roles.json", True) or '{"providers":[{"clients":{}}]}')["providers"][0]["clients"]
check("panel at another provider: its client in both files, https, no web server here is said", rc == 0
      and "KOVAL_PANEL_CLIENT_ID=kp\n" in panel_env and clients.get("koval-panel", {}).get("id") == "kp"
      and "localhost:8081,panel.example.org" in panel_env and "there is no web server on this computer" in out
      and "Put your web server in front of the panel" in out, out + panel_env)
check("... the secret of the file is stored encrypted and not shown", b"the-secret-of-a-file" not in everything(s, ("secret.txt",))
      and "the-secret-of-a-file" not in out, out)

s = old_installation("oidc")
s.answers = {"download": "yes", "panel": "yes", "oxiterm_binary": s.fake + "/oxiterm-cli"}
before = s.get("etc/koval/server.env", True)
rc, out = s.run("--yes")
env = s.get("etc/koval/server.env", True)
check("the panel on an existing server: saved first, installed, the server learns its address and nothing else", rc == 0
      and "root.sh panel-client" in s.sudo()[0] and "root.sh backup" in s.sudo()[1] and env == before + "KOVAL_PANEL_URL=http://127.0.0.1:8081\n"
      and s.get("usr/local/lib/koval/koval-server", True) == "the old server" and s.get(UNIT, True), out + env)
s = old_installation("oidc")
rc, out = s.run("--yes")
check("an existing server that nobody asks about gets no panel and no plugin", rc == 0 and not s.sudo()
      and not s.get(UNIT, True), out)

s = with_panel()
s.set("panel_silent", "1")
rc, out = s.run("--yes")
os.remove(s.fake + "/panel_silent")
rc_check, seen = s.run("--check")
rc2, out2 = s.run("--yes")
check("a panel that gave no answer: the next run finishes it", rc != 0 and "did not end" in seen and rc2 == 0
      and "The panel answers" in out2 and "panel=installed" in s.get("etc/koval/setup.state", True), out + seen + out2)
UNITS = ("koval-panel.service", "koval-panel-web.service", "koval-advisories.timer")
s.set("disabled", "\n".join(UNITS))
write(s.fake + "/panel", PANEL + "# newer\n")
write(s.fake + "/server", SERVER + "# newer\n")
before = len(open(s.fake + "/systemctl.log").read())
rc, out = s.run("--upgrade", "--yes")
calls = open(s.fake + "/systemctl.log").read()[before:]
check("what somebody switched off stays off at an upgrade: panel and timer; their files are new", rc == 0
      and not re.search(r"(start|enable)\b.*(panel|advisories)", re.sub(r"is-enabled.*", "", calls)) and "stays off" in out
      and "# newer" in s.get("usr/local/lib/koval/koval-panel", True), out + calls)

for name, client, more, ok, why in (
        ("no role file, another name", "kp", "", False, "only a client named koval-panel"),
        ("no role file, the usual name", "koval-panel", "", True, ""),
        ("the usual name is not on the list", "koval-panel", "KOVAL_OIDC_CLIENTS=koval-cli\n", False, "KOVAL_OIDC_CLIENTS"),
        ("a role file without the panel", "kp", {"koval-cli": {}}, False, '"koval-panel": {"id": "kp", "ceiling": ["koval-admin"], "protected_place": true}'),
        ("a role file with it", "kp", {"koval-panel": {"id": "kp", "ceiling": ["koval-admin"], "protected_place": True}}, True, ""),
        ("a role file that protects it not", "kp", {"koval-panel": {"id": "kp"}}, True, "no place for an administrator")):
    s = old_installation("oidc")
    s.set("issuer", "https://idp.example/realms/koval")
    if isinstance(more, dict):
        s.put("etc/koval/roles.json", json.dumps({"providers": [{"clients": more}]}))
        more = "KOVAL_ROLE_MAP=/etc/koval/roles.json\n"
    with open(s.root + "/etc/koval/server.env", "a") as f:
        f.write(more)
    s.answers = {"download": "yes", "panel": "yes", "oxiterm_binary": s.fake + "/oxiterm-cli", "panel_client_id": client}
    rc, out = s.run("--yes")
    check("panel's client, %s: %s" % (name, "goes on" if ok else "stops before any change"), (rc == 0) == ok and why in out
          and bool(s.get(UNIT, True)) == ok and (ok or len(s.sudo()) == 1), out)

# ---- the plugins of a release -------------------------------------------------------------------------------------
KINDS = {"c": "language", "rust": "language", "doctor": "scanner", "swarog": "compiler-pass"}


def package(folder, id, kind, version="0.1.0"):
    """A file with the header of a .kovalplugin and a manifest; signatures are the server's affair."""
    import hashlib, struct
    m = json.dumps({"id": id, "version": version, "kind": kind, "name": "The " + id, "publisher": "koval",
                    "signers": [{"alg": "ML-DSA-87", "keyid": "k1"}, {"alg": "SLH-DSA-SHA2-256s", "keyid": "k2"}],
                    "permissions": []}, separators=(",", ":")).encode()
    sig = b'{"signatures":[{"alg":"ML-DSA-87","keyid":"k1","sig":"YQ=="},{"alg":"SLH-DSA-SHA2-256s","keyid":"k2","sig":"YQ=="}]}'
    os.makedirs(folder, exist_ok=True)
    with open(folder + "/%s-%s.kovalplugin" % (id, version), "wb") as f:
        f.write(b"\x89KVP\r\n\x1a\n" + struct.pack("<HHIIIQ", 1, 0, len(m), len(sig), 0, 3) + m + sig + b"zip")
    return "sha384:" + hashlib.sha384(m).hexdigest()


def release(s, ids=("c", "rust", "doctor", "swarog"), **answers):
    folder = s.dir + "/release"
    plugins = [{"id": i, "version": "0.1.0", "file": i + "-0.1.0.kovalplugin", "digest": package(folder, i, KINDS[i]), "grants": {}} for i in ids]
    write(folder + "/publisher.json", json.dumps({"id": "koval", "keys": [{"keyid": "k1"}, {"keyid": "k2"}]}), 0o644)
    write(folder + "/release.json", json.dumps({"schema": 1, "release": "0.1.0", "plugins": plugins,
          "publishers": [{"id": "koval", "file": "publisher.json", "keys": ["k1", "k2"]}]}), 0o644)
    s.answers.update({"plugins_dir": folder, "release_list": folder + "/release.json"})
    s.answers.update(answers)
    return folder


def in_use(s):
    return s.get("in_use").split()


s = System()
release(s)
rc, out = s.run("--yes")
check("a release: publisher and plugins are let in, once", rc == 0 and in_use(s) == ["c", "rust", "doctor", "swarog"]
      and "The c (language)" in out and planned(out) == s.sudo()[:-1], out)
state = s.get("etc/koval/setup.state", True)
check("... noted for the next run", "enabled=c rust doctor swarog\n" in state and "languages=c rust\n" in state
      and "status=complete" in state, state)
s.set("sudo.log", "")
rc, out = s.run("--yes")
check("... the next run does nothing", rc == 0 and not s.sudo(), out)

s = System()
release(s, plugins="c")
os.remove(s.images + "/koval-c-swarog-abc-trixie.squashfs")
os.remove(s.images + "/koval-rust-1.101.0-swarog-abc-trixie.squashfs")
rc, out = s.run("--yes")
check("only the kernel and the language C as a plugin: that is a server that can build", rc == 0 and in_use(s) == ["c"]
      and "builds in the sandbox" in out and "images=yes" in s.get("etc/koval/setup.state", True)
      and list(json.loads(s.get("etc/koval/release.json", True))["plugins"][0].values())[0] == "c", out)
for name, chosen, why in (("no language", "doctor", "NO LANGUAGE"), ("none at all", "none", "NO LANGUAGE"), ("an unknown name", "c,cobol", "cobol")):
    s = System()
    release(s, plugins=chosen)
    del s.answers["images_dir"]
    rc, out = s.run("--yes")
    check("plugins, %s and no images: a clear error, nothing is changed" % name, rc != 0 and why in out and not s.sudo(), out)
s = System()
release(s, plugins="c")
del s.answers["images_dir"]
s.set("no_release", "1")
rc, out = s.run("--yes")
check("the server takes none of them: an error at the end that says so", rc == 1 and "NO LANGUAGE is switched on" in out
      and "not in use: c" in out and "release=" not in s.get("etc/koval/setup.state", True), out)
os.remove(s.fake + "/no_release")
rc, out = s.run("--yes")
check("... and the next run tries again", rc == 0 and in_use(s) == ["c"], out)

s = System()
folder = release(s, ("c", "rust"))
with open(folder + "/rust-0.1.0.kovalplugin", "r+b") as f:
    f.seek(60)
    f.write(b"x")
rc, out = s.run("--yes")
check("a file that is not the one of the list is not offered", rc == 0 and "ANOTHER" in out and in_use(s) == ["c"], out)

s = System()
os.remove(release(s) + "/publisher.json")
rc, out = s.run("--yes")
check("a folder without the publisher's file: says where it lies", rc != 0 and "publisher.json" in out and not s.sudo(), out)

s = old_installation("oidc")
release(s, ("c",), plugins="c")
rc, out = s.run("--yes")
check("an older server program: plugins need --upgrade first, nothing is changed", rc != 0 and "--upgrade" in out and not s.sudo(), out)

# ---- the helper that starts the machines ---------------------------------------------------------------------------
s = System()
s.run("--yes")
s.put("usr/local/libexec/koval/koval-jail", "an older one")
rc, out = s.run("--check")
check("an old helper: --check says what to run", rc == 0 and "core/sandbox/setup-host.sh" in out and "KOVAL_DATA_DIR=/srv/koval" in out, out)
release(s, plugins="c,swarog")
rc, out = s.run("--yes")
check("... SWARog as a plugin waits for it, the others do not", rc == 0 and in_use(s) == ["c"] and "I leave swarog out" in out, out)
shutil.copy(REPO + "/core/sandbox/koval-jail", s.root + "/usr/local/libexec/koval/koval-jail")
# Copies of this second and the next ones are there: a run started right after another one.
taken = [time.strftime("%Y%m%d-%H%M%S", time.localtime(time.time() + n)) for n in range(4)]
for name in taken:
    os.makedirs(s.root + "/etc/koval/backup-" + name, exist_ok=True)
rc, out = s.run("--yes")
check("a copy of the same second is there: another name is taken", rc == 0 and "is there already" not in out, out)
check("... and comes in when the helper is new", rc == 0 and in_use(s) == ["c", "swarog"] and "KOVAL_DATA_DIR=/srv/koval core/sandbox/setup-host.sh" not in out, out)

# ---- upgrade, and the way back --------------------------------------------------------------------------------------
def rows(path):
    with sqlite3.connect(path) as db:
        return [r[0] for r in db.execute("select id from jobs order by id")], db.execute("pragma user_version").fetchone()[0]


def upgradable(**answers):
    s = old_installation("oidc")
    s.answers = {"download": "yes", **answers}
    s.put("etc/systemd/system/koval.service", "[Unit]\n# the old unit\n")
    return s


LIVE = "/srv/koval/db/koval.db"
s = upgradable()
old_env = s.get("etc/koval/server.env", True)
rc, out = s.run("--upgrade", "--yes")
stamps = [d[7:] for d in os.listdir(s.root + "/etc/koval") if d.startswith("backup-")]
saved = "%s/etc/koval/backup-%s" % (s.root, stamps[0]) if stamps else ""
calls = open(s.fake + "/systemctl.log").read()
check("--upgrade: the new program is in, the old lines stay", rc == 0 and s.get("usr/local/lib/koval/koval-server", True) == SERVER
      and s.get("etc/koval/server.env", True).startswith(old_env), out)
check("... stopped, saved as one set, then replaced; the way back is said", len(stamps) == 1
      and open(saved + "/koval-server").read() == "the old server" and "# the old unit" in open(saved + "/koval.service").read()
      and open(saved + "/server.env").read() == old_env and rows(s.root + "/srv/koval/backup/%s/koval.db" % stamps[0])[0] == [7]
      and calls.index("stop koval.service") < calls.index("restart koval.service") and "root.sh restore " + stamps[0] in out, out + calls)
check("... no panel and no plugin came by themselves", not s.get(UNIT, True) and not in_use(s), out)
calls = open(s.fake + "/systemctl.log").read()
files = [x for x in s.snapshot() if x[0].startswith("root/")]
rc, out = s.run("--upgrade", "--yes")
new_calls = open(s.fake + "/systemctl.log").read()[len(calls):]
check("... again: the server is not stopped, nothing is saved or changed", rc == 0 and "nothing was changed" in out
      and " stop " not in new_calls and "restart" not in new_calls and files == [x for x in s.snapshot() if x[0].startswith("root/")], out + new_calls)


def root_script(s, *args, before=""):
    e = {"PATH": "%s/rootbin:%s/bin" % (s.fake, s.fake), "LANG": "C.UTF-8", "KOVAL_SETUP_TEST_ROOT": s.root, "TMPDIR": s.dir, "FAKE": s.fake}
    p = subprocess.run([shutil.which("bash"), "-c", before + 'exec "$0" "$@"', REPO + "/deploy/setup-lib/root.sh", *args], env=e, capture_output=True,
                       text=True, timeout=60)
    return p.returncode, p.stdout + p.stderr


# the new server has worked meanwhile: another format, another job, and a journal beside its database
with sqlite3.connect(s.root + LIVE) as db:
    db.execute("insert into jobs values (8)")
    db.execute("pragma user_version = 2")
s.put(LIVE[1:] + "-wal", "")
rc, out = root_script(s, "restore", "20000101-000000")
check("restore of a copy that is not there: says which there are", rc == 2 and stamps[0] in out, out)
rc, out = root_script(s, "restore", stamps[0])
check("the way back: program, unit, settings and database of before", rc == 0 and s.get("usr/local/lib/koval/koval-server", True) == "the old server"
      and "# the old unit" in s.get("etc/systemd/system/koval.service", True) and s.get("etc/koval/server.env", True) == old_env
      and rows(s.root + LIVE) == ([7], 0) and not os.path.exists(s.root + LIVE + "-wal"), out)
after = re.search(r"restore (\S+-after)", out)
kept = s.root + "/srv/koval/backup/%s/" % (after.group(1) if after else "?")
check("... what was there is kept, with its journal", os.path.exists(kept + "koval.db-wal") and rows(kept + "koval.db") == ([7, 8], 2), out)
rc, out = root_script(s, "restore", after.group(1) if after else "?")
check("... and it goes forward again", rc == 0 and rows(s.root + LIVE) == ([7, 8], 2)
      and s.get("usr/local/lib/koval/koval-server", True) == SERVER, out)
rc, out = root_script(s, "restore", stamps[0])
rc, out = s.run("--upgrade", "--yes")
check("... back once more and upgraded again", rc == 0 and s.get("usr/local/lib/koval/koval-server", True) == SERVER, out)


def failed_upgrade(change, before=""):
    s = upgradable()
    change(s)
    e = {"PATH": "%s/rootbin:%s/bin" % (s.fake, s.fake), "LANG": "C.UTF-8", "KOVAL_SETUP_TEST_ROOT": s.root, "TMPDIR": s.dir, "FAKE": s.fake}
    p = subprocess.run([shutil.which("bash"), "-c", before + 'exec "$0" "$@"', REPO + "/deploy/systemd/install-service.sh", s.fake + "/server"],
                       env=e, capture_output=True, text=True, timeout=60)
    calls = open(s.fake + "/systemctl.log").read() if os.path.exists(s.fake + "/systemctl.log") else ""
    left = [f for d, _, fs in os.walk(s.root) for f in fs if f.endswith((".new", ".back"))]
    kept = [d for d in os.listdir(s.root + "/etc/koval") if d.startswith("backup-")]
    same = s.get("usr/local/lib/koval/koval-server", True) == "the old server" and rows(s.root + LIVE)[0] == [7]
    return p.returncode != 0 and same and not left and not kept, calls, p.stdout + p.stderr


def damage(s):
    with open(s.root + LIVE, "r+b") as f:
        f.seek(4096)
        f.write(b"\xff" * 512)


def big(s):
    with sqlite3.connect(s.root + LIVE) as db:
        db.execute("create table filler (x)")
        db.execute("insert into filler values (zeroblob(3000000))")


ok, calls, out = failed_upgrade(lambda s: s.set("free", "0"))
check("a full disk is seen before the server is stopped", ok and "MB are free" in out and "stop" not in calls, out + calls)
ok, calls, out = failed_upgrade(big, "ulimit -f 2000; trap '' XFSZ; ")   # no file over 2 MB: the disk fills up in the middle
check("the copy does not fit: the old server is started again, no half copy stays", ok and "could not be saved" in out
      and "start koval.service" in calls and "restart" not in calls, out + calls)
ok, calls, out = failed_upgrade(lambda s: s.set("bad_config", "1"))
check("refused settings: the server is not stopped", ok and "stop" not in calls, out + calls)
s = upgradable()
s.put(LIVE[1:], "no database at all, but long enough to be one" * 30)
rc, out = s.run("--upgrade", "--yes")
check("a damaged database: the upgrade stops, the old program stays", rc != 0 and s.get("usr/local/lib/koval/koval-server", True) == "the old server"
      and "start koval.service" in open(s.fake + "/systemctl.log").read(), out)

s = System()
rc, out = s.run("--upgrade", "--yes")
check("--upgrade without an installation says what to run", rc != 0 and "deploy/setup.sh" in out and not s.sudo(), out)
s = old_installation("both")
rc, out = s.run("--upgrade", "--yes")
check("--upgrade of a server that still takes tokens: accounts first", rc != 0 and "API tokens" in out and not s.sudo(), out)
s = upgradable()
release(s, plugins="c")
rc, out = s.run("--upgrade", "--yes")
check("--upgrade with plugins: the new server takes them", rc == 0 and in_use(s) == ["c"], out)
s.set("switched_off", "c")
s.set("in_use", "")
release(s, ("c", "rust"), plugins="c,rust")
rc, out = s.run("--upgrade", "--yes")
check("... what somebody switched off stays off, and that is said", rc == 0 and in_use(s) == ["rust"] and "not in use: c" in out, out)

s = with_panel()
s.run("--yes")
write(s.fake + "/panel", PANEL + "# newer\n")
write(s.fake + "/server", SERVER + "# newer\n")
rc, out = s.run("--upgrade", "--yes")
check("--upgrade brings an installed panel along, without a question", rc == 0 and "# newer" in s.get("usr/local/lib/koval/koval-panel", True)
      and "# newer" in s.get("usr/local/lib/koval/koval-server", True) and s.get("usr/local/lib/koval/oxiterm-cli", True) == OXITERM, out)

# ---- what a person does next ----------------------------------------------------------------------------------------
s = System()
rc, out = s.run("--yes", lang="pl_PL.UTF-8")
check("the end says what to do next, in Polish", "Co teraz zrobić" in out and "koval computer add" in out and "ssh -L 8090" not in out.split("Co teraz")[1], out)
s = System()
s.answers["listen"] = "10.77.0.1:8090"
rc, out = s.run("--yes")
check("at an address in a network the computer is added through a tunnel", "ssh -L 8090:10.77.0.1:8090" in out.split("What to do next")[1]
      and "set-server http://127.0.0.1:8090" in out, out)

s = System()
root_script(s, "roles", "https://id.example.org", "a", "koval-cli", "koval-panel")
write(s.root + "/usr/local/lib/koval/koval-server", SERVER)
rc, out = root_script(s, "roles", "https://other.example.org", "a", "koval-cli", "koval-panel")
check("a role file of an interrupted run follows another provider", rc == 0 and "https://other.example.org" in s.get("etc/koval/roles.json", True), out)
rc, out = root_script(s, "roles-admin", "42-abc", "a@example.org")
people = json.loads(s.get("etc/koval/roles.json", True))["providers"][0]["people"]
check("the first administrator is written into the role file", rc == 0
      and people == [{"subject": "42-abc", "koval_roles": ["koval-admin"], "note": "a@example.org"}]
      and "reload koval.service" in open(s.fake + "/systemctl.log").read(), out)
rc, out = root_script(s, "roles", "https://third.example.org", "a", "koval-cli", "koval-panel")
check("... one that a person or root has changed since is never replaced", "https://third" not in s.get("etc/koval/roles.json", True), out)
rc, out = root_script(s, "roles-admin", "42-abc", "a@example.org")
check("... once", rc == 0 and "already" in out, out)
s.set("bad_roles", "1")
rc, out = root_script(s, "roles-admin", "43", "")
check("... never into a file that the server would refuse", rc != 0 and len(json.loads(s.get("etc/koval/roles.json", True))["providers"][0]["people"]) == 1, out)

def at_a_terminal(s, args, typed, lang="C.UTF-8"):
    """The wizard with a person in front of it: one answer for each question."""
    import pty, select
    env = {"PATH": s.fake + "/bin", "HOME": s.home, "LANG": lang, "FAKE": s.fake, "REPO": REPO, "KOVAL_SETUP_TEST_ROOT": s.root,
           "KOVAL_SETUP_WAIT": "3", "TMPDIR": s.dir, "KOVAL_CONFIG": s.home + "/.config/koval/config.json", "KC_URL": "http://127.0.0.1:1"}
    master, slave = pty.openpty()
    p = subprocess.Popen([shutil.which("bash"), REPO + "/deploy/setup.sh", *args], env=env, cwd=s.dir, stdin=slave, stdout=slave, stderr=slave,
                         close_fds=True, start_new_session=True)
    os.close(slave)
    out, seen, until = "", 0, time.time() + 60
    while time.time() < until:
        if select.select([master], [], [], 0.2)[0]:
            try:
                out += os.read(master, 65536).decode("utf-8", "replace")
            except OSError:
                break
        if typed and re.search(r"(\[y/N\]|\[t/N\]|\]:) $", out[seen:]):
            seen = len(out)
            os.write(master, (typed.pop(0) + "\n").encode())
    p.kill() if p.poll() is None and time.time() >= until else None
    os.close(master)
    return p.wait(), out


def signed_in(role, listen="127.0.0.1:8090"):
    s = System()
    s.existing("oidc", keycloak=True)
    s.put("etc/koval/roles.json", '{"providers": [{"people": []}]}')
    s.put("etc/koval/setup.state", "status=complete\nlisten=%s\n" % listen)
    write(s.root + "/usr/local/lib/koval/koval-server", SERVER)
    s.set("issuer", "https://idp.example/realms/x")   # another provider: no account is made here
    write(s.home + "/.local/bin/koval", KOVAL.replace("$REAL_PYTHON", sys.executable))
    write(s.home + "/.config/koval/oidc-session.json", "{}")
    s.set("person", "number=42-abc\nrole=%s\nname=me@example.org" % role)
    return s


s = signed_in("no")
rc, out = at_a_terminal(s, ["--account"], ["y", "y"])
check("a person without a role: shown with name and number, written into the role file after a yes", rc == 0 and "me@example.org  (number 42-abc)" in out
      and any("roles-admin 42-abc me@example.org" in l for l in s.sudo()), out)
check("... then root's code and their computer", "admin factor code --person 42-abc" in s.get("user.log") and "computer add" in s.get("user.log")
      and "second factor (needed" not in out, out + s.get("user.log"))
s = signed_in("yes")
rc, out = at_a_terminal(s, ["--account"], ["n"], "pl_PL.UTF-8")
check("no to the computer: nothing is made, the steps are shown", rc == 0 and "computer add" not in s.get("user.log") and not s.sudo()
      and "Dodaj swój komputer jako drugi składnik" in out, out)
s = signed_in("yes", "10.77.0.1:8090")
rc, out = at_a_terminal(s, ["--account"], [])
check("at an address in a network the wizard does not offer what cannot work", rc == 0 and "Add this computer now" not in out
      and "ssh -L 8090:10.77.0.1:8090" in out, out)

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
