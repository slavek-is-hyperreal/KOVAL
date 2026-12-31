#!/bin/bash
# The installation wizard of KOVAL: from a fresh checkout to a running server with your own administrator
# account. Run it as yourself, not with sudo; it asks for sudo only for the commands its plan marks so.
#   deploy/setup.sh                       look, ask, show the plan, ask once, do it, check, first account
#   deploy/setup.sh --check               only look; changes nothing
#   deploy/setup.sh --account             only the account step, for an installation that exists
#   deploy/setup.sh --upgrade             an installation that exists gets the programs of this checkout; the version of
#                                         before (program, settings, database) is saved first, and the way back is said
#   deploy/setup.sh --yes --answers FILE  unattended; FILE holds key=value lines, never a password:
#       data_dir, keycloak (yes|no), listen (ADDRESS:PORT), download (yes|no), images_dir,
#       firecracker_dir, rust_toolchain, server_binary, cli_binary, pause_lock
#       signing_keys (yes: an installation without keys that sign build results gets them; a new one always does),
#       apparmor (yes: allow bwrap, and only bwrap, where AppArmor refuses it user namespaces)
#       with keycloak=no, your own identity provider: issuer, audience, cli_client_id
#       the panel: panel (yes|no), oxiterm_binary, panel_binary, panel_url, and with your own identity provider
#       panel_client_id and panel_client_secret_file (the path of a file with the secret, never the secret)
#       plugins of a release: plugins_dir (folder with the files), plugins (names, or none), release_list
# It can be stopped at any point and run again: every step first looks whether it is done.
# An existing installation is never overwritten; settings and database are saved before a change.
# Language: Polish when the locale is Polish, else English.
set -euo pipefail
umask 022

FROM=$PWD   # paths the person gives are meant from here
REPO=$(cd "$(dirname "$0")/.." && pwd)
cd "$REPO"
R=${KOVAL_SETUP_TEST_ROOT:-}   # tests only: prefix of the system files the wizard looks at
KC_URL=${KC_URL:-http://127.0.0.1:8180}
KC_REALM_URL=$KC_URL/realms/koval
WAIT=${KOVAL_SETUP_WAIT:-300}
STAMP=$(date +%Y%m%d-%H%M%S)
while [ -e "$R/etc/koval/backup-$STAMP" ]; do sleep 1; STAMP=$(date +%Y%m%d-%H%M%S); done   # a run right after another one
STATE_DIR=${XDG_STATE_HOME:-$HOME/.local/state}/koval-setup
CONFIG=${KOVAL_CONFIG:-$HOME/.config/koval/config.json}
SESSION=${KOVAL_OIDC_SESSION:-$(dirname "$CONFIG")/oidc-session.json}
LIBK=/usr/local/lib/koval
FC_VERSION=v1.19.0
FC_URL=https://github.com/firecracker-microvm/firecracker/releases/download/$FC_VERSION/firecracker-$FC_VERSION-x86_64.tgz
RUST_VERSION=$(sed -n 's/^RUST_VERSION=\${RUST_VERSION:-\(.*\)}$/\1/p' plugins/rust/build-rust-image.sh)
KC_IMAGE=$(sed -n 's/^ *image: *//p' deploy/keycloak/compose.yaml)

case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in pl*|PL*) PL=1 ;; *) PL=0 ;; esac
say() { if [ "$PL" = 1 ]; then printf '%s' "$2"; else printf '%s' "$1"; fi; }
out() { printf '%s\n' "$(say "$1" "$2")"; }
die() { printf 'koval: %s\n' "$(say "$1" "$2")" >&2; exit 1; }
head1() { printf '\n== %s ==\n' "$(say "$1" "$2")"; }

MODE=full; YES=0; ANSWERS=""
while [ $# -gt 0 ]; do
    case $1 in
        --check) MODE=check ;;
        --account) MODE=account ;;
        --upgrade) MODE=upgrade ;;
        --yes) YES=1 ;;
        --answers) [ $# -ge 2 ] || die "--answers needs a file" "--answers wymaga pliku"; ANSWERS=$2; [[ $ANSWERS = /* ]] || ANSWERS=$FROM/$ANSWERS; shift ;;
        -h|--help) sed -n '2,/^set /s/^# \{0,1\}//p' "$REPO/deploy/setup.sh"; exit 0 ;;
        *) die "unknown option $1 (see --help)" "nieznana opcja $1 (zobacz --help)" ;;
    esac
    shift
done

# ---- answers -----------------------------------------------------------------------------------------------
declare -A A=()
if [ -n "$ANSWERS" ]; then
    [ -r "$ANSWERS" ] || die "cannot read $ANSWERS" "nie mogę odczytać $ANSWERS"
    while IFS= read -r line || [ -n "$line" ]; do
        case $line in ''|'#'*) continue ;; *=*) ;; *) die "answers: not key=value: $line" "odpowiedzi: to nie jest klucz=wartość: $line" ;; esac
        k=${line%%=*}
        case $k in
            data_dir|keycloak|listen|download|images_dir|firecracker_dir|rust_toolchain|server_binary|cli_binary|pause_lock|signing_keys|apparmor|issuer|audience|cli_client_id|\
            panel|oxiterm_binary|panel_binary|panel_url|panel_client_id|panel_client_secret_file|plugins|plugins_dir|release_list) A[$k]=${line#*=} ;;
            *password*|*secret*|*token*|*haslo*) die "answers: never put a password or token in this file ($k)" "odpowiedzi: nigdy nie wpisuj tu hasła ani tokenu ($k)" ;;
            *) die "answers: unknown key $k" "odpowiedzi: nieznany klucz $k" ;;
        esac
    done < "$ANSWERS"
fi

[ "$(id -u)" -ne 0 ] || [ -z "${SUDO_USER:-}" ] ||
    die "run the wizard without sudo; it asks for sudo itself where needed" "uruchom instalator bez sudo; sam poprosi o sudo tam, gdzie trzeba"
OPERATOR=$(id -un)
SUDO=(sudo); [ "$YES" = 0 ] || SUDO=(sudo -n)
[ "$(id -u)" -ne 0 ] || SUDO=()

safe_path() { [[ "$1" =~ ^/[A-Za-z0-9._/+-]*$ ]]; }
have() { PATH="$PATH:$R/usr/sbin:$R/sbin" command -v "$1" >/dev/null 2>&1; }
http_get() { curl -sf --max-time 5 "$1" 2>/dev/null; }
koval_server_at() { http_get "$1/auth/config" | grep -q '"cli_client_id"'; }
keycloak_up() { http_get "$KC_REALM_URL/.well-known/openid-configuration" | grep -q '"issuer"'; }
port_busy() { ss -ltnH 2>/dev/null | awk -v p=":$1" '{ n = length($4) - length(p); if (n >= 0 && substr($4, n + 1) == p) f = 1 } END { exit !f }'; }
server_mode() { http_get "$BASE/auth/config" | sed -n 's/.*"mode":"\([a-z]*\)".*/\1/p' || true; }
server_issuer() { http_get "$BASE/auth/config" | sed -n 's/.*"issuer":"\([^"]*\)".*/\1/p' || true; }
auth_field() { http_get "$BASE/auth/config" | sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p" || true; }
# What an installation is set to: what its server says, or, when it says nothing, what server.env holds
# (read with sudo, in the questions; --check does not).
SAVED_MODE=""; SAVED_ISSUER=""; SAVED_AUDIENCE=""; SAVED_CLI=""
configured_mode() { local v; v=$(server_mode); echo "${v:-$SAVED_MODE}"; }
configured_issuer() { local v; v=$(server_issuer); [ -n "$(server_mode)" ] || v=$SAVED_ISSUER; echo "${v%/}"; }
configured_oidc() { [ "$(configured_mode)" = oidc ]; }
foreign_issuer() { local i; i=$(configured_issuer); [ -n "$i" ] && [ "$i" != "$KC_REALM_URL" ]; }
read_saved() {
    [ "$INSTALL" = existing ] && [ -z "$(server_mode)" ] || return 0
    out "The server does not answer: I read its sign-in settings (sudo)." "Serwer nie odpowiada: czytam jego ustawienia logowania (sudo)."
    local key value
    while IFS='=' read -r key value; do
        case $key in
            KOVAL_AUTH_MODE) SAVED_MODE=$value ;; KOVAL_OIDC_ISSUER) SAVED_ISSUER=$value ;;
            KOVAL_OIDC_AUDIENCE) SAVED_AUDIENCE=$value ;; KOVAL_OIDC_CLI_CLIENT) SAVED_CLI=$value ;;
        esac
    done < <("${SUDO[@]}" "$REPO/deploy/setup-lib/root.sh" env-get \
        KOVAL_AUTH_MODE KOVAL_OIDC_ISSUER KOVAL_OIDC_AUDIENCE KOVAL_OIDC_CLI_CLIENT)
}
# a server that lets in only the accounts of another identity provider: it is not this wizard's to change
kc_external() { [ "$INSTALL" = existing ] && configured_oidc && foreign_issuer; }
# the identity provider: Keycloak installed here (OWN=0), or the one the person has (OWN=1)
OWN=0; ISSUER=$KC_REALM_URL; AUDIENCE=koval-api; CLI_ID=koval-cli
no_keycloak_here() { [ $OWN = 1 ] || kc_external; }
takes_only_accounts() { [ "$(server_mode)" = oidc ]; }
state_get() { [ -r "$R/etc/koval/setup.state" ] && sed -n "s/^$1=//p" "$R/etc/koval/setup.state" | head -1; }

ask() {   # ask <variable> <default> <question en> <question pl> <explanation en> <explanation pl>
    local value=""
    printf '\n%s\n' "$(say "$5" "$6")"
    if [ "$YES" = 1 ]; then
        value=$2; printf '%s: %s\n' "$(say "$3" "$4")" "$value"
    else
        read -r -p "$(say "$3" "$4") [$2]: " value || die "stopped, nothing was changed" "przerwane, nic nie zmieniłem"
        value=${value:-$2}
    fi
    printf -v "$1" '%s' "$value"
}
is_yes_no() { case ${1,,} in y|yes|t|tak|n|no|nie) return 0 ;; *) return 1 ;; esac; }
yes_means() {   # yes_means <variable> <offer>: "yes" to a question for a value accepts the offer
    if is_yes "${!1}"; then printf -v "$1" '%s' "$2"; out "  taking $2" "  przyjmuję $2"; fi
}
is_yes() { case ${1,,} in y|yes|t|tak) return 0 ;; *) return 1 ;; esac; }
confirm() {   # confirm <en> <pl>: default no
    local value
    read -r -p "$(say "$1 [y/N] " "$2 [t/N] ")" value || return 1
    is_yes "$value"
}

# ---- looking (changes nothing) -----------------------------------------------------------------------------
BLOCKERS=0
ROWS=()
row() {   # row <OK|MISSING|NOTE|BLOCK> <item> <what to do>
    ROWS+=("$1"$'\t'"$2"$'\t'"$3")
    [ "$1" != BLOCK ] || BLOCKERS=$((BLOCKERS + 1))
}
pad() { local LC_ALL=C.UTF-8 s=$1; printf '%s%*s' "$s" $(($2 > ${#s} ? $2 - ${#s} : 0)) ''; }
print_table() {
    local r status item todo
    for r in "${ROWS[@]}"; do
        IFS=$'\t' read -r status item todo <<< "$r"
        case $status in
            OK) status=$(say OK OK) ;; MISSING) status=$(say missing brak) ;;
            NOTE) status=$(say note uwaga) ;; BLOCK) status=$(say STOPS STOP) ;;
        esac
        printf '  %s %s %s\n' "$(pad "$status" 8)" "$(pad "$item" 30)" "$todo"
    done
}

DATA_DEFAULT=/srv/koval
JAIL_DATA=""
if [ -r "$R/etc/koval/jail.conf" ]; then
    jobs=$(sed -n 's/^JOBS_BASE=//p' "$R/etc/koval/jail.conf")
    [ -z "$jobs" ] || JAIL_DATA=$(dirname "$jobs")
fi
STATUS=$(state_get status || true)
INSTALL=new
if [ -e "$R/etc/koval/server.env" ] || [ -e "$R/etc/systemd/system/koval.service" ] || [ -e "$R$LIBK/koval-server" ]; then
    INSTALL=existing
fi
[ "$STATUS" != in-progress ] || INSTALL=resume

pick() { if [ -n "${A[$1]:-}" ]; then echo "${A[$1]}"; elif [ -n "$(state_get "$1" || true)" ]; then state_get "$1"; else echo "$2"; fi; }
DATA=${JAIL_DATA:-$(pick data_dir "${KOVAL_DATA_DIR:-$DATA_DEFAULT}")}
saved_url=""
[ ! -r "$CONFIG" ] || saved_url=$(sed -n 's/.*"server_url": *"\([^"]*\)".*/\1/p' "$CONFIG")
listen_default=127.0.0.1:8090
[ "$INSTALL" != existing ] || { case $saved_url in http://*) listen_default=${saved_url#http://}; listen_default=${listen_default%/} ;; esac; }
LISTEN=$(pick listen "$listen_default")
BASE=http://${LISTEN/#0.0.0.0/127.0.0.1}
SERVER_FOUND=1
find_server() {   # an existing installation: what was said, else the first address where KOVAL answers
    local url
    local urls=("${A[listen]:+http://${A[listen]}}")
    if [ -z "${A[listen]:-}" ]; then
        local state; state=$(state_get listen || true)
        urls=("${state:+http://$state}" "$saved_url" http://127.0.0.1:8090)
    fi
    SERVER_FOUND=0
    for url in "${urls[@]}"; do
        url=${url%/}; url=${url/\/\/0.0.0.0:/\/\/127.0.0.1:}
        case $url in http://*) ;; *) continue ;; esac
        if koval_server_at "$url"; then BASE=$url; LISTEN=${url#http://}; SERVER_FOUND=1; return 0; fi
    done
    LISTEN=${A[listen]:-127.0.0.1:8090}; BASE=http://${LISTEN/#0.0.0.0/127.0.0.1}
}
[ "$INSTALL" != existing ] || find_server
IMAGES=$LIBK/images

newest() {   # newest <dir> <pattern>
    local f found=""
    for f in "$1"/$2; do
        [ -f "$f" ] || continue
        case $f in *.sha256 | *.asc | *.sig | *.config | *.partial) continue ;; esac   # beside a kernel, not one
        if [ -z "$found" ] || [ "$f" -nt "$found" ]; then found=$f; fi
    done
    echo "$found"
}
find_images() {
    KERNEL=""; ROOTFS=""; ROOTFS_C=""; IMG_SRC=""
    local d
    for d in "${A[images_dir]:-$(state_get images_dir || true)}" "$R$IMAGES"; do
        [ -n "$d" ] && [ -d "$d" ] || continue
        KERNEL=$(newest "$d" 'vmlinux*'); ROOTFS=$(newest "$d" 'koval-rust-*.squashfs'); ROOTFS_C=$(newest "$d" 'koval-c-*.squashfs')
        if [ -n "$KERNEL$ROOTFS$ROOTFS_C" ]; then IMG_SRC=$d; break; fi
    done
}
images_wanted() { [ "$INSTALL" = existing ] && [ "$STATUS" = complete ] && [ "$(state_get images || true)" = no ]; }
images_ready() { [ -n "$KERNEL" ] && [ -n "$ROOTFS" ]; }
# A build needs the kernel and one language: an image of its own, or a plugin that brings one.
can_build() { [ -n "$KERNEL" ] && { [ -n "$ROOTFS$ROOTFS_C" ] || [ "${PLUGIN_LANGUAGES:-0}" = 1 ] || [ -n "$(state_get languages || true)" ]; }; }
images_to_copy() {
    local f
    for f in "$KERNEL" "$ROOTFS" "$ROOTFS_C"; do
        [ -z "$f" ] || [ -e "$R$IMAGES/$(basename "$f")" ] || return 0
    done
    return 1
}

find_binaries() {
    SERVER_BIN=${A[server_binary]:-}
    CLI_BIN=${A[cli_binary]:-}
    PANEL_BIN=${A[panel_binary]:-}
    NEED_BUILD=0
    local target=${CARGO_TARGET_DIR:-$REPO/target}
    if [ -z "$SERVER_BIN" ]; then SERVER_BIN=$target/release/server; ! have cargo || NEED_BUILD=1; fi
    if [ -z "$CLI_BIN" ]; then CLI_BIN=$target/release/koval; ! have cargo || NEED_BUILD=1; fi
}
# ---- the panel: koval-panel of this checkout, and OxiTerm, which draws its pages ----------------------------
panel_begun() { [ -e "$R/etc/systemd/system/koval-panel.service" ]; }
panel_installed() { panel_begun && [ "$(state_get panel || true)" = installed ]; }   # it has answered once
oxiterm_has_rules() { [ -x "$1" ] && grep -qaF "Cross-Origin-Opener-Policy" "$1" && grep -qaF "frame-ancestors 'none'" "$1"; }
find_oxiterm() {   # OXITERM: the program, OXITERM_STATE: ok | old | none
    local c; OXITERM=""; OXITERM_STATE=none
    for c in "${A[oxiterm_binary]:-}" "$(command -v oxiterm-cli 2>/dev/null || true)" "$HOME/.cargo/bin/oxiterm-cli" "$HOME/.local/bin/oxiterm-cli"; do
        [ -n "$c" ] && [ -x "$c" ] || continue
        if oxiterm_has_rules "$c"; then OXITERM=$c; OXITERM_STATE=ok; return 0; fi
        [ -n "$OXITERM" ] || { OXITERM=$c; OXITERM_STATE=old; }
        [ -z "${A[oxiterm_binary]:-}" ] || return 0   # the one that was named, not another
    done
}
# ---- the plugins of a release -------------------------------------------------------------------------------
RELEASE_LIST=${A[release_list]:-$REPO/deploy/release/release.json}
[[ $RELEASE_LIST = /* ]] || RELEASE_LIST=$FROM/$RELEASE_LIST
plugin_lines() { python3 -I "$REPO/deploy/setup-lib/plugins.py" list "$RELEASE_LIST" "$1"; }   # id, version, kind, name, here|missing|another
# ---- the helper that starts the machines, against the one of this checkout ----------------------------------
HELPER=/usr/local/libexec/koval/koval-jail
upgrading() { [ $MODE = upgrade ]; }
# The installed server program lets plugins in by a list. One that is only now installed comes from this checkout.
server_knows_release() { [ "$INSTALL" != existing ] || upgrading || grep -qsaF "admin release LIST --from" "$R$LIBK/koval-server"; }
helper_old() { [ -e "$R$HELPER" ] && ! cmp -s "$R$HELPER" "$REPO/core/sandbox/koval-jail"; }
helper_command() { echo "sudo KOVAL_DATA_DIR=$DATA core/sandbox/setup-host.sh ${FC_DIR:-/path/to/release-$FC_VERSION-x86_64}"; }
cli_logs_in() { [ -x "$1" ] && "$1" login --help >/dev/null 2>&1; }
cli_builds() { [ -x "$1" ] && "$1" build --help >/dev/null 2>&1; }
find_cli() {   # the koval this person runs: one that can log in, wherever it is
    local c
    CLI=""; CLI_STATE=none
    for c in "$HOME/.local/bin/koval" "$(command -v koval 2>/dev/null || true)"; do
        [ -n "$c" ] && [ -x "$c" ] || continue
        if cli_logs_in "$c"; then CLI=$c; CLI_STATE=ok; break; fi
        CLI=$c; CLI_STATE=old
    done
    # this checkout's koval can build and the installed one cannot: that is old too
    if [ $CLI_STATE = ok ] && cli_builds "${CLI_BIN:-}" && ! cli_builds "$CLI"; then CLI_STATE=old; fi
}
find_toolchain() {
    SYSROOT_SRC=""; NEED_TOOLCHAIN=0
    if [ -n "${A[rust_toolchain]:-}" ]; then SYSROOT_SRC=${A[rust_toolchain]}
    elif have rustup && rustup toolchain list 2>/dev/null | grep -q "^$RUST_VERSION-"; then
        SYSROOT_SRC=$(rustup run "$RUST_VERSION" rustc --print sysroot)
    elif have rustc && rustc --version 2>/dev/null | grep -q "^rustc $RUST_VERSION "; then
        SYSROOT_SRC=$(rustc --print sysroot)
    elif have rustup; then NEED_TOOLCHAIN=1
    fi
}
find_firecracker() {
    FC_INSTALLED=0; FC_DIR=""
    [ -x "$R$LIBK/firecracker/firecracker" ] && [ -e "$R/etc/systemd/system/koval-cgroup.service" ] && [ -n "$JAIL_DATA" ] && FC_INSTALLED=1
    local d
    for d in "${A[firecracker_dir]:-}" "$REPO/release-$FC_VERSION-x86_64" "$HOME/.cache/koval-setup/release-$FC_VERSION-x86_64"; do
        if [ -n "$d" ] && [ -f "$d/firecracker-$FC_VERSION-x86_64" ]; then FC_DIR=$d; break; fi
    done
}
kc_installed() {
    local f=$R/etc/systemd/system/koval.service.d/keycloak.conf
    [ "$INSTALL" != existing ] || f=$R/etc/systemd/system/koval-keycloak.service
    [ -e "$f" ]
}
kc_to_install() {   # a new installation finishes a half-made one even when the container already answers
    ! kc_installed && { ! keycloak_up || { [ "$INSTALL" != existing ] && [ -e "$R/etc/systemd/system/koval-keycloak.service" ]; }; }
}

# ---- the fetch sandbox: bwrap, and Ubuntu's limit on user namespaces (23.10 and later) ---------------------
BWRAP_PROFILE=/etc/apparmor.d/bwrap-userns-restrict
BWRAP_EXTRA=/usr/share/apparmor/extra-profiles/bwrap-userns-restrict
# what the server's fetch of Rust dependencies needs of bwrap (core/server/src/fetch.rs)
BWRAP_TRY=(bwrap --unshare-all --die-with-parent --ro-bind / / --proc /proc --dev /dev true)
userns_restricted() { [ "$(cat "$R/proc/sys/kernel/apparmor_restrict_unprivileged_userns" 2>/dev/null)" = 1 ]; }
# some AppArmor profile already names this program
bwrap_has_profile() {
    [ -e "$R$BWRAP_PROFILE" ] ||
        grep -qsE '^[[:space:]]*(profile[[:space:]]+[^[:space:]]+[[:space:]]+)?/usr/bin/bwrap[[:space:]]' "$R"/etc/apparmor.d/*
}
bwrap_switched_off() { [ -e "$R/etc/apparmor.d/disable/bwrap-userns-restrict" ]; }
# BWRAP: ok | none (not installed) | denied (by that limit) | broken (something else) | unsure (this run proves
# nothing about the service: it is root, or it runs under an AppArmor profile that the service does not have)
find_bwrap() {
    BWRAP=none; BWRAP_ERR=""; BWRAP_LABEL=$(cat "$R/proc/self/attr/current" 2>/dev/null | tr -d '\0' || true)
    have bwrap || return 0
    if BWRAP_ERR=$("${BWRAP_TRY[@]}" 2>&1); then
        BWRAP=ok
        ! userns_restricted || { [ "$(id -u)" -ne 0 ] && [[ ${BWRAP_LABEL:-unconfined} = unconfined ]]; } || BWRAP=unsure
    elif userns_restricted; then BWRAP=denied
    else BWRAP=broken; fi
    BWRAP_ERR=${BWRAP_ERR%%$'\n'*}
}
needs_bwrap_profile() {
    userns_restricted || return 1
    case $BWRAP in denied) return 0 ;; none|unsure) ! bwrap_has_profile ;; *) return 1 ;; esac
}
bwrap_row() {   # bwrap_row <row status for what stops a new installation>
    local item; item=$(say "bwrap sandbox" "piaskownica bwrap")
    if needs_bwrap_profile; then
        if bwrap_switched_off; then
            row NOTE "$item" "$(say "AppArmor's profile for bwrap was switched off (/etc/apparmor.d/disable): Rust projects will not build" "profil AppArmor dla bwrap ktoś wyłączył (/etc/apparmor.d/disable): projekty w Ruscie się nie zbudują")"
        else
            row MISSING "$item" "$(say "AppArmor refuses it user namespaces; I ask before I allow this one program" "AppArmor odmawia mu przestrzeni użytkownika; zapytam, zanim pozwolę temu programowi")"
        fi
        return 0
    fi
    case $BWRAP in
        ok) row OK "$item" "$(say "works" "działa")" ;;
        denied) row NOTE "$item" "$(say "refused although a profile exists: load it: sudo apparmor_parser -r $BWRAP_PROFILE" "odmowa mimo profilu: załaduj go: sudo apparmor_parser -r $BWRAP_PROFILE")" ;;
        broken) row "$1" "$item" "$(say "cannot make its sandbox here (Rust projects need it)" "nie tworzy tu piaskownicy (potrzebują jej projekty w Ruscie)"): $BWRAP_ERR" ;;
        unsure) row NOTE "$item" "$(say "cannot tell from this terminal (AppArmor: $BWRAP_LABEL); as the service: sudo systemd-run --wait --pipe --uid=koval ${BWRAP_TRY[*]}" "z tego terminala nie da się sprawdzić (AppArmor: $BWRAP_LABEL); tak jak usługa: sudo systemd-run --wait --pipe --uid=koval ${BWRAP_TRY[*]}")" ;;
    esac
}
# ---- what an administrator must know: settings the server refuses, or limits that stop a build -------------
admin_notes() {
    head1 "Good to know (settings in /etc/koval)" "Warto wiedzieć (ustawienia w /etc/koval)"
    out "- KOVAL_TRUSTED_PROXY: one plain IP address (no port, no network), else the server does not start.
- KOVAL_PUBLIC_URL: http(s)://host[:port], nothing more; else the installer of your programs answers 400.
- Your own identity provider: https (plain http only on this computer), and it must answer without a redirect.
- A panel with a client secret needs KOVAL_OIDC_ISSUER set for the panel.
- A build in a VM wants about 8 GiB free (7 GiB and three times the source), or it is refused.
- jail.conf: MAX_RUNS (VMs at once, not below KOVAL_MAX_CONCURRENT_BUILDS) and MAX_TOTAL_MEM_MIB (their memory
  together). They come with the jail helper: core/sandbox/setup-host.sh (docs/deployment-firecracker.md)." \
"- KOVAL_TRUSTED_PROXY: jeden adres IP (bez portu i sieci), inaczej serwer nie wystartuje.
- KOVAL_PUBLIC_URL: http(s)://host[:port] i nic więcej; inaczej instalator Twoich programów odpowiada 400.
- Własny dostawca tożsamości: https (zwykłe http tylko na tym komputerze), bez przekierowań (redirect).
- Panel z sekretem klienta wymaga ustawionego KOVAL_OIDC_ISSUER.
- Budowanie w maszynie wirtualnej chce ok. 8 GiB wolnego (7 GiB i trzy razy źródło), inaczej jest odmowa.
- jail.conf: MAX_RUNS (maszyny naraz, nie mniej niż KOVAL_MAX_CONCURRENT_BUILDS) i MAX_TOTAL_MEM_MIB (ich pamięć
  razem). Przychodzą z pomocnikiem więzienia: core/sandbox/setup-host.sh (docs/deployment-firecracker.md)."
}

# ---- the keys that sign build results (docs/provenance.md) -------------------------------------------------
# What the running server says of its public keys: none | ok | off | unknown. No root needed.
find_keys() {
    local body
    KEYS=unknown
    body=$(http_get "$BASE/keys") || return 0
    KEYS=$(printf '%s' "$body" | python3 -I "$REPO/deploy/setup-lib/helper.py" keys-state 2>/dev/null) || KEYS=unknown
}
keys_row() {
    local item; item=$(say "signing keys" "klucze podpisu")
    case $KEYS in
        ok) row OK "$item" "$(say "build results are signed" "wyniki budowania są podpisywane")" ;;
        none) row NOTE "$item" "$(say "NONE: build results are NOT signed; deploy/setup.sh makes the keys" "BRAK: wyniki NIE są podpisywane; klucze zrobi deploy/setup.sh")" ;;
        off) row NOTE "$item" "$(say "no active pair: NOT signed; see docs/provenance.md (provenance-keys rotate)" "brak aktywnej pary: NIE podpisuje; zobacz docs/provenance.md (provenance-keys rotate)")" ;;
        *) row NOTE "$item" "$(say "cannot tell: the server does not show its key list" "nie wiadomo: serwer nie pokazuje listy kluczy")" ;;
    esac
}

MISSING_PKGS=()
look() {
    ROWS=(); BLOCKERS=0; MISSING_PKGS=()
    find_images; find_binaries; find_cli; find_toolchain; find_firecracker; find_oxiterm
    # an existing installation builds only when this person needs a koval and there is none to copy
    if [ "$INSTALL" = existing ] && { [ $CLI_STATE = ok ] || cli_logs_in "$CLI_BIN"; } && ! upgrading; then NEED_BUILD=0; fi
    local new=0; [ "$INSTALL" = existing ] || new=1
    local bad=BLOCK; [ "$new" = 1 ] || bad=NOTE   # what stops a new installation is a remark on an old one

    case $INSTALL in
        new) row OK "$(say "KOVAL installation" "instalacja KOVAL-a")" "$(say "none yet: a new one" "jeszcze nie ma: zrobię nową")" ;;
        resume) row NOTE "$(say "KOVAL installation" "instalacja KOVAL-a")" "$(say "stopped halfway: I will finish it" "przerwana w połowie: dokończę")" ;;
        existing) row OK "$(say "KOVAL installation" "instalacja KOVAL-a")" "$(say "exists: I will not overwrite it" "już jest: nie nadpiszę jej")" ;;
    esac
    if [ "$(uname -s)" = Linux ] && [ "$(uname -m)" = x86_64 ] && have systemctl; then
        row OK "$(say system system)" "Linux x86_64, systemd"
    else
        row BLOCK "$(say system system)" "$(say "KOVAL needs Linux x86_64 with systemd" "KOVAL wymaga Linuksa x86_64 z systemd")"
    fi
    if [ -e "$R/sys/fs/cgroup/cgroup.controllers" ]; then row OK "cgroup v2" ""
    else row $bad "cgroup v2" "$(say "boot with the unified cgroup hierarchy" "uruchom system z jednolitą hierarchią cgroup (v2)")"; fi
    if [ -e "$R/dev/kvm" ]; then row OK "KVM (/dev/kvm)" ""
    else row $bad "KVM (/dev/kvm)" "$(say "enable VT-x/AMD-V in the firmware, or nested virtualisation" "włącz VT-x/AMD-V w BIOS-ie albo wirtualizację zagnieżdżoną")"; fi

    local at=$DATA free mem
    while [ ! -d "$R$at" ] && [ "$at" != / ]; do at=$(dirname "$at"); done
    free=$(df -PBG "$R$at" 2>/dev/null | awk 'NR==2 { sub("G", "", $4); print $4 }')
    free=${free:-0}
    local freetext; freetext="$free GB $(say "free for" "wolne dla") $DATA"
    if [ "$free" -lt 10 ]; then row $bad "$(say disk dysk)" "$freetext: $(say "at least 10 GB is needed, 40 is comfortable" "trzeba co najmniej 10 GB, wygodnie jest przy 40")"
    elif [ "$free" -lt 40 ]; then row NOTE "$(say disk dysk)" "$freetext: $(say "enough to start, builds fill it" "na start wystarczy, budowania go zapełnią")"
    else row OK "$(say disk dysk)" "$freetext"; fi
    mem=$(awk '/^MemTotal:/ { print int(($2 + 524288) / 1048576) }' "$R/proc/meminfo" 2>/dev/null || true); mem=${mem:-0}
    if [ "$mem" -lt 6 ]; then row NOTE "$(say memory pamięć)" "$mem GB: $(say "a build VM takes 4 GB, Keycloak 1 GB" "maszyna budująca bierze 4 GB, Keycloak 1 GB")"
    else row OK "$(say memory pamięć)" "$mem GB"; fi

    local tool pkg
    for tool in git:git bwrap:bubblewrap unsquashfs:squashfs-tools mkfs.ext4:e2fsprogs python3:python3 curl:curl cc:build-essential visudo:sudo; do
        pkg=${tool#*:}; tool=${tool%:*}
        have "$tool" || MISSING_PKGS+=("$pkg")
    done
    if [ ${#MISSING_PKGS[@]} -eq 0 ]; then row OK "$(say "system programs" "programy systemowe")" "git, bwrap, squashfs, mkfs.ext4, python3, curl, cc"
    elif [ "$new" = 0 ]; then row NOTE "$(say "system programs" "programy systemowe")" "$(say "not found (the installation is not touched)" "nie widzę (instalacji nie ruszam)"): ${MISSING_PKGS[*]}"
    elif have apt-get; then row MISSING "$(say "system programs" "programy systemowe")" "$(say "I will install" "zainstaluję"): ${MISSING_PKGS[*]}"
    else row BLOCK "$(say "system programs" "programy systemowe")" "$(say "install these with your package manager" "zainstaluj je swoim menedżerem pakietów"): ${MISSING_PKGS[*]}"; fi
    # Not among the packages to install: the distribution may have nothing newer.
    if have git; then
        local gitv; gitv=$(git --version 2>/dev/null | sed -n 's/^git version \([0-9]\{1,4\}\)\.\([0-9]\{1,4\}\).*/\1 \2/p' || true)
        if [ -z "$gitv" ] || [ "${gitv% *}" -lt 2 ] || { [ "${gitv% *}" -eq 2 ] && [ "${gitv#* }" -lt 37 ]; }; then
            row $bad "git 2.37" "$(say "KOVAL needs git 2.37 or newer to fetch sources; install a newer git, then run me again" "KOVAL potrzebuje git 2.37 lub nowszego do pobierania źródeł; zainstaluj nowszy git i uruchom mnie ponownie")"
        fi
    fi

    if have docker && docker compose version >/dev/null 2>&1; then row OK "Docker + compose" "$(say "for Keycloak (logins)" "dla Keycloaka (logowanie)")"
    else row MISSING "Docker + compose" "$(say "needed only to install Keycloak here (not with your own identity provider)" "potrzebne tylko do instalacji Keycloaka tutaj (nie przy własnym dostawcy tożsamości)")"; fi

    if [ "$new" = 1 ]; then
        if have cargo; then row OK "$(say "Rust (cargo)" "Rust (cargo)")" "$(say "builds KOVAL from this checkout" "zbuduje KOVAL-a z tego katalogu")"
        elif [ -x "$SERVER_BIN" ] && [ -x "$CLI_BIN" ]; then row OK "$(say "KOVAL programs" "programy KOVAL-a")" "$(say "already built" "już zbudowane")"
        else row BLOCK "Rust (cargo)" "$(say "install Rust with rustup (https://rustup.rs), then run me again" "zainstaluj Rusta przez rustup (https://rustup.rs) i uruchom mnie ponownie")"; fi
        if [ -x "$R$LIBK/rust-$RUST_VERSION/bin/cargo" ]; then row OK "$(say "Rust $RUST_VERSION for builds" "Rust $RUST_VERSION do budowania")" "$LIBK/rust-$RUST_VERSION"
        elif [ -n "$SYSROOT_SRC" ]; then row OK "$(say "Rust $RUST_VERSION for builds" "Rust $RUST_VERSION do budowania")" "$(say "I will copy it where the server can read it" "skopiuję tam, gdzie serwer może go czytać")"
        elif [ $NEED_TOOLCHAIN = 1 ]; then row MISSING "$(say "Rust $RUST_VERSION for builds" "Rust $RUST_VERSION do budowania")" "$(say "I will download it with rustup" "pobiorę przez rustup")"
        else row BLOCK "$(say "Rust $RUST_VERSION for builds" "Rust $RUST_VERSION do budowania")" "$(say "install rustup, or give rust_toolchain= in an answers file" "zainstaluj rustup albo podaj rust_toolchain= w pliku odpowiedzi")"; fi
        if [ $FC_INSTALLED = 1 ]; then row OK "Firecracker" "$(say "installed" "zainstalowany")"
        elif [ -n "$FC_DIR" ]; then row OK "Firecracker $FC_VERSION" "$FC_DIR"
        else row MISSING "Firecracker $FC_VERSION" "$(say "I will download it from GitHub" "pobiorę z GitHuba")"; fi
    fi

    if images_ready; then
        row OK "$(say "guest kernel and images" "jądro i obrazy maszyn")" "$IMG_SRC$([ -n "$ROOTFS_C" ] || say " (no C/C++ image)" " (brak obrazu C/C++)")"
    elif [ "$new" = 1 ] || images_wanted; then
        row MISSING "$(say "guest kernel and images" "jądro i obrazy maszyn")" "$(say "nobody publishes them: build them (docs/install.md), or builds will not work" "nikt ich nie publikuje: zbuduj je (docs/install.md), inaczej budowanie nie zadziała")"
    else
        row NOTE "$(say "guest kernel and images" "jądro i obrazy maszyn")" "$(say "set by the installation; not checked" "ustawione w instalacji; nie sprawdzam")"
    fi

    local port=${LISTEN##*:}
    if koval_server_at "$BASE"; then row OK "$(say "server address" "adres serwera") $LISTEN" "$(say "KOVAL answers there" "KOVAL tam odpowiada")"
    elif port_busy "$port"; then
        row $bad "$(say "port" "port") $port" "$(say "taken by another program: stop it or choose another address" "zajęty przez inny program: zatrzymaj go albo wybierz inny adres")"
    elif [ "$new" = 1 ]; then row OK "$(say "port" "port") $port" "$(say free wolny)"
    else row NOTE "$(say "server address" "adres serwera") $LISTEN" "$(say "KOVAL does not answer: I will start it" "KOVAL nie odpowiada: uruchomię go")"; fi
    KC_BUSY=0
    if keycloak_up; then row OK "Keycloak $KC_URL" "$(say "answers" "odpowiada")"
    elif kc_installed; then row NOTE "Keycloak" "$(say "installed but not answering: I will start it" "zainstalowany, ale nie odpowiada: uruchomię go")"
    elif port_busy 8180; then KC_BUSY=1; row NOTE "$(say "port" "port") 8180" "$(say "taken: Keycloak cannot be installed (the port is fixed)" "zajęty: Keycloaka nie da się zainstalować (port jest na stałe)")"
    else row MISSING "Keycloak" "$(say "the identity provider for logins; I can install it, or you name yours" "dostawca tożsamości do logowania; mogę zainstalować albo wskażesz swojego")"; fi

    find_bwrap; bwrap_row $bad
    if helper_old; then
        row NOTE "$(say "the helper koval-jail" "pomocnik koval-jail")" "$(say "another version than this checkout; builds with SWARog as a plugin need this one. When no build runs: $(helper_command)" "inna wersja niż w tym katalogu; budowania ze SWARogiem jako wtyczką potrzebują tej. Gdy nic się nie buduje: $(helper_command)")"
    fi
    local panel; panel=$(say "the panel" "panel")
    if panel_installed; then row OK "$panel" "$(say "installed" "zainstalowany")"
    elif panel_begun; then row NOTE "$panel" "$(say "its installation did not end: deploy/setup.sh finishes it" "jego instalacja się nie skończyła: dokończy ją deploy/setup.sh")"
    else case $OXITERM_STATE in
        ok) row OK "$panel" "$(say "not installed; OxiTerm for it: $OXITERM" "nie zainstalowany; OxiTerm do niego: $OXITERM")" ;;
        old) row NOTE "$panel" "$(say "not installed; $OXITERM is too old for it (docs/install.md, The panel)" "nie zainstalowany; $OXITERM jest na niego za stary (docs/install.md, The panel)")" ;;
        none) row NOTE "$panel" "$(say "not installed; it needs the program oxiterm-cli (docs/install.md). KOVAL works without it" "nie zainstalowany; potrzebuje programu oxiterm-cli (docs/install.md). KOVAL działa i bez niego")" ;;
    esac; fi
    KEYS=unknown
    [ "$new" = 1 ] || { find_keys; keys_row; }

    case $CLI_STATE in
        ok) row OK "$(say "the koval command" "polecenie koval")" "$CLI" ;;
        old) row NOTE "$(say "the koval command" "polecenie koval")" "$(say "$CLI is old (no login): I will replace it and keep a copy" "$CLI jest stare (bez logowania): zastąpię je, zachowując kopię")" ;;
        none) row MISSING "$(say "the koval command" "polecenie koval")" "$(say "I will put it in ~/.local/bin" "wstawię je do ~/.local/bin")" ;;
    esac
}

# ---- questions ---------------------------------------------------------------------------------------------
data_dir_problem() {
    local d=$1
    safe_path "$d" || { say "that is not a directory path: it starts with / and has no spaces, for example $DATA_DEFAULT" "to nie jest ścieżka katalogu: zaczyna się od / i nie ma spacji, np. $DATA_DEFAULT"; return; }
    case $d in /|/home|/home/*|/root|/root/*|/run/user/*|/tmp|/tmp/*)
        say "the service cannot see home directories and /tmp: choose e.g. $DATA_DEFAULT" "usługa nie widzi katalogów domowych ani /tmp: wybierz np. $DATA_DEFAULT"; return ;;
    esac
    # setup-host.sh makes this directory root's: only an empty one, or KOVAL's own
    if [ -d "$R$d" ] && [ -n "$(ls -A "$R$d" 2>/dev/null)" ] && [ ! -e "$R$d/jobs" ] && [ ! -e "$R$d/jail" ] && [ ! -e "$R$d/keycloak" ]; then
        say "this directory holds other files; the installation takes it over, so choose an empty one" "w tym katalogu są inne pliki; instalacja przejmuje go na własność, więc wybierz pusty"
    fi
}
# Keycloak here, or the provider the person has; a foreign one is looked at before anything is changed.
which_provider() {
    local default answer
    # nothing to choose: who already lets people in stays
    if [ "$INSTALL" = existing ] && configured_oidc; then return 0; fi
    if [ "$INSTALL" = existing ] && foreign_issuer; then   # old tokens beside accounts of their own provider
        OWN=1; ISSUER=$(configured_issuer); AUDIENCE=$(auth_field audience); CLI_ID=$(auth_field cli_client_id)
        AUDIENCE=${AUDIENCE:-${SAVED_AUDIENCE:-koval-api}}; CLI_ID=${CLI_ID:-${SAVED_CLI:-koval-cli}}
        check_provider; return 0
    fi
    default=${A[keycloak]:-$([ -n "${A[issuer]:-$(state_get issuer || true)}" ] && echo no || echo yes)}
    while :; do
        ask answer "$default" "Install Keycloak here (yes/no)" "Zainstalować tu Keycloaka (yes/no, czyli tak/nie)" \
            "KOVAL lets people in only through an identity provider. Yes: I install Keycloak on this computer. No: you use the one you have." \
            "KOVAL wpuszcza tylko przez dostawcę tożsamości. Tak: zainstaluję Keycloaka na tym komputerze. Nie: użyjesz swojego."
        ! is_yes_no "$answer" || break
        out "  please answer yes or no" "  odpowiedz tak albo nie"
        [ "$YES" = 0 ] || exit 1
    done
    ! is_yes "$answer" || return 0
    OWN=1
    ask ISSUER "${A[issuer]:-$(state_get issuer || true)}" "Issuer address" "Adres wystawcy (issuer)" \
        "The address of your provider as its tokens name it, for example https://id.example.org/realms/main." \
        "Adres Twojego dostawcy taki, jak w jego tokenach, np. https://id.example.org/realms/main."
    ISSUER=${ISSUER%/}
    [[ $ISSUER =~ ^(https://|http://(127\.0\.0\.1|localhost)(:|/))[A-Za-z0-9._~:/%-]*$ ]] ||
        die "the issuer must be an https address (http only on this computer)" "wystawca musi być adresem https (http tylko na tym komputerze)"
    ask AUDIENCE "$(pick audience koval-api)" "Audience of KOVAL's tokens" "Audience tokenów KOVAL-a" \
        "What your provider puts into 'aud' of a token meant for KOVAL." "To, co dostawca wpisuje w „aud” tokenu dla KOVAL-a."
    ask CLI_ID "$(pick cli_client_id koval-cli)" "Client id of the koval command" "Identyfikator klienta dla polecenia koval" \
        "A public client with the device flow, registered at your provider." "Publiczny klient z device flow, zarejestrowany u dostawcy."
    check_provider
}
check_provider() {
    [[ $ISSUER =~ ^https?://[A-Za-z0-9._~:/%-]+$ && $AUDIENCE =~ ^[A-Za-z0-9._:/-]+$ && $CLI_ID =~ ^[A-Za-z0-9._:-]+$ ]] ||
        die "bad issuer, audience or client id" "zła wartość: wystawca, audience albo identyfikator klienta"
    helper provider-check "$ISSUER" ||
        die "KOVAL cannot use this provider (see above); nothing was changed" "KOVAL nie może użyć tego dostawcy (patrz wyżej); nic nie zmieniłem"
    out "Roles: KOVAL reads them where Keycloak puts them (resource_access.koval-api.roles of the access token). If your
provider does not send that, nobody gets a role at first. Other places in the token, and people by their number:
/etc/koval/roles.json (docs/roles.md)." \
        "Role: KOVAL czyta je tam, gdzie wpisuje je Keycloak (resource_access.koval-api.roles w tokenie dostępu). Jeśli
Twój dostawca tego nie wysyła, na początku nikt nie dostanie żadnej roli. Inne miejsca w tokenie i osoby po numerze:
/etc/koval/roles.json (docs/roles.md)."
}
questions() {
    head1 "A few questions" "Kilka pytań"
    local problem default offer   # the offer stays the same after a wrong answer
    out "Enter accepts the value in brackets." "Enter przyjmuje wartość z nawiasu."
    if [ "$INSTALL" != existing ] && [ -z "$JAIL_DATA" ]; then
        offer=$DATA
        while :; do
            ask DATA "$offer" "Data directory" "Katalog na dane" \
                "Builds, results and the database live there; put it on a large disk, outside /home." \
                "Tu będą budowania, wyniki i baza; wybierz duży dysk, poza /home."
            yes_means DATA "$offer"
            problem=$(data_dir_problem "$DATA")
            [ -n "$problem" ] || break
            printf '  %s\n' "$problem"
            [ "$YES" = 0 ] || exit 1
        done
    else
        [ "$INSTALL" = existing ] || safe_path "$DATA" || die "bad data directory: $DATA" "zły katalog danych: $DATA"
    fi
    read_saved
    if [ "$INSTALL" = existing ] && configured_oidc && [ -n "${A[issuer]:-}" ] && [ "${A[issuer]%/}" != "$(configured_issuer)" ]; then
        out "The server already takes accounts from $(configured_issuer); the issuer in the answers file is NOT set." \
            "Serwer bierze już konta z $(configured_issuer); wystawcy z pliku odpowiedzi NIE ustawiam."
    fi
    if upgrading; then
        configured_oidc || die "this server still takes API tokens, which the new version does not: first run deploy/setup.sh without --upgrade (it moves the server to accounts), then this again; nothing was changed" \
            "ten serwer bierze jeszcze tokeny API, a nowa wersja już nie: najpierw uruchom deploy/setup.sh bez --upgrade (przeniesie serwer na konta), potem to jeszcze raz; nic nie zmieniłem"
        [ $NEED_BUILD = 1 ] || { [ -x "$SERVER_BIN" ] && [ -x "$CLI_BIN" ]; } ||
            die "there is no new server program and no cargo to build it (server_binary=, cli_binary=)" "nie ma nowego programu serwera ani cargo, żeby go zbudować (server_binary=, cli_binary=)"
    fi
    kc_external || which_provider
    if [ $OWN = 0 ] && ! kc_external && ! keycloak_up && ! kc_installed; then
        [ "$KC_BUSY" = 0 ] || die "port 8180 is taken by another program; stop it and run me again, or answer no to Keycloak and name your own identity provider" \
            "port 8180 zajmuje inny program; zatrzymaj go i uruchom mnie ponownie albo odpowiedz „nie” na Keycloaka i podaj własnego dostawcę tożsamości"
        have docker && docker compose version >/dev/null 2>&1 ||
            die "Keycloak needs Docker with the compose plugin: install it, then run me again (or use your own identity provider)" \
                "Keycloak wymaga Dockera z wtyczką compose: zainstaluj i uruchom mnie ponownie (albo użyj własnego dostawcy tożsamości)"
    fi
    offer=$LISTEN
    while :; do
        ask LISTEN "$offer" "Server address (address:port)" "Adres serwera (adres:port)" \
            "127.0.0.1 means this computer only; from another one use:  ssh -L 8090:127.0.0.1:8090 -L 8180:127.0.0.1:8180 <this computer>" \
            "127.0.0.1 to tylko ten komputer; z innego połącz się tak:  ssh -L 8090:127.0.0.1:8090 -L 8180:127.0.0.1:8180 <ten komputer>"
        yes_means LISTEN "$offer"
        BASE=http://${LISTEN/#0.0.0.0/127.0.0.1}
        if ! [[ "$LISTEN" =~ ^([0-9]{1,3}\.){3}[0-9]{1,3}:([0-9]{1,5})$ ]] || [ "${LISTEN##*:}" -gt 65535 ]; then
            out "  write it like 127.0.0.1:8090" "  napisz to tak: 127.0.0.1:8090"
        elif [ "$INSTALL" != existing ] && ! koval_server_at "$BASE" && port_busy "${LISTEN##*:}"; then
            out "  that port is taken by another program" "  ten port zajmuje inny program"
        else
            break
        fi
        [ "$YES" = 0 ] || exit 1
    done
    case $LISTEN in
        127.*) ;;
        *) out "  Note: KOVAL speaks plain HTTP: tokens can be read by others on the network. Outside a private one put a TLS proxy in front; accounts (Keycloak) work only on this computer or through ssh." \
               "  Uwaga: KOVAL mówi zwykłym HTTP: tokeny może odczytać ktoś inny w tej sieci. Poza siecią prywatną postaw przed nim proxy z TLS; konta (Keycloak) działają tylko na tym komputerze albo przez ssh." ;;
    esac
    if { [ "$INSTALL" != existing ] || images_wanted; } && ! images_ready; then
        ask IMGDIR "${IMG_SRC:-none}" "Directory with the kernel and images (or none)" "Katalog z jądrem i obrazami (albo none = brak)" \
            "Files vmlinux*, koval-rust-*.squashfs, koval-c-*.squashfs (about 0.9 GB and 0.4 GB); they are built here, not downloaded." \
            "Pliki vmlinux*, koval-rust-*.squashfs, koval-c-*.squashfs (ok. 0,9 GB i 0,4 GB); buduje się je samemu, nie ma skąd pobrać."
        if [ "$IMGDIR" != none ]; then A[images_dir]=$IMGDIR; find_images
            images_ready || out "  no kernel and Rust image there; I go on without them" "  nie ma tam jądra i obrazu Rusta; idę dalej bez nich"
        fi
    fi
    ask_bwrap
    ask_keys
    ask_panel
    ask_plugins
    plan_downloads
    if [ ${#DOWNLOADS[@]} -gt 0 ]; then
        head1 "What has to be downloaded" "Co trzeba pobrać"
        printf '  - %s\n' "${DOWNLOADS[@]}"
        local ok=${A[download]:-}
        [ -n "$ok" ] || { if [ "$YES" = 1 ]; then ok=no; else ok=no; ! confirm "Download these?" "Pobrać to?" || ok=yes; fi; }
        is_yes "$ok" || die "without these downloads I cannot go on; nothing was changed (unattended: download=yes)" \
            "bez tych pobrań nie pójdę dalej; nic nie zmieniłem (bez obsługi: download=yes)"
    fi
}

# A change to the machine's security policy is asked for on its own; Enter means no.
ask_bwrap() {
    ALLOW_BWRAP=0; BWRAP_LEFT=0
    needs_bwrap_profile || return 0
    BWRAP_LEFT=1
    ! bwrap_switched_off || return 0
    head1 "AppArmor and bwrap" "AppArmor i bwrap"
    out "KOVAL fetches Rust dependencies inside bwrap. This system's AppArmor refuses unprivileged programs the user
namespaces bwrap needs. I can allow exactly this program: the distribution's own profile bwrap-userns-restrict,
in /etc/apparmor.d. It holds for every user of this computer; programs started inside bwrap get no extra rights.
On a desktop it has broken Flatpak before (Ubuntu bug 2072811). The limit for all other programs stays." \
        "KOVAL pobiera zależności Rusta wewnątrz bwrap. AppArmor tego systemu odmawia zwykłym programom przestrzeni
użytkownika, których bwrap potrzebuje. Mogę pozwolić dokładnie temu programowi: profil bwrap-userns-restrict
z dystrybucji, w /etc/apparmor.d. Obowiązuje wszystkich użytkowników komputera; programy uruchomione w bwrap nie
dostają dodatkowych praw. Na komputerze z pulpitem potrafił zepsuć Flatpaka (błąd Ubuntu 2072811). Ograniczenie
dla pozostałych programów zostaje."
    local ok=${A[apparmor]:-}
    [ -n "$ok" ] || { ok=no; [ "$YES" = 1 ] || ! confirm "Allow bwrap?" "Pozwolić bwrap?" || ok=yes; }
    ! is_yes "$ok" || { ALLOW_BWRAP=1; BWRAP_LEFT=0; return 0; }
    out "Not allowed: Rust projects will not build. Later: deploy/setup.sh again (unattended: apparmor=yes)." \
        "Bez zgody: projekty w Ruscie się nie zbudują. Później: deploy/setup.sh jeszcze raz (bez obsługi: apparmor=yes)."
}
# A new installation signs its results. One that has no keys is offered them; unattended only when asked for.
ask_keys() {
    MAKE_KEYS=0
    if [ "$INSTALL" != existing ]; then MAKE_KEYS=1; return 0; fi
    [ "$KEYS" = none ] || return 0
    local answer=${A[signing_keys]:-}
    if [ -z "$answer" ]; then
        if [ "$YES" = 1 ]; then answer=no
        else ask answer yes "Make the signing keys (yes/no)" "Zrobić klucze podpisu (yes/no, czyli tak/nie)" \
            "This server has none: nothing it builds is signed, and koval cannot verify it." \
            "Ten serwer ich nie ma: nic, co zbuduje, nie jest podpisane i koval nie może tego sprawdzić."
        fi
    fi
    ! is_yes "$answer" || MAKE_KEYS=1
}

# The panel is offered where OxiTerm is there; without it KOVAL works with the koval command alone.
PANEL_WANTED=0; PANEL_UPDATE=0; PANEL_URL=""; PANEL_CLIENT=koval-panel; PANEL_SECRET_FILE=""
ask_panel() {
    if panel_installed; then
        upgrading || return 0
        # the OxiTerm it has goes on, unless a newer one is there
        if [ "$OXITERM_STATE" != ok ]; then OXITERM=$R$LIBK/oxiterm-cli; fi
        [ -n "$PANEL_BIN" ] || have cargo || [ -x "$TARGET/release/koval-panel" ] ||
            die "koval-panel is not built and there is no cargo (panel_binary=)" "nie ma zbudowanego koval-panel ani cargo (panel_binary=)"
        PANEL_UPDATE=1; return 0
    fi
    local answer default=no given
    [ "$OXITERM_STATE" != ok ] || [ "$INSTALL" = existing ] || default=yes
    if panel_begun; then
        default=yes; [ "$OXITERM_STATE" = ok ] || { OXITERM=$R$LIBK/oxiterm-cli; ! oxiterm_has_rules "$OXITERM" || OXITERM_STATE=ok; }
    fi
    while :; do
        ask answer "${A[panel]:-$default}" "Install the panel (yes/no)" "Zainstalować panel (yes/no, czyli tak/nie)" \
            "The panel shows your builds in a browser. It needs the program oxiterm-cli of the project OxiTerm. KOVAL works without it." \
            "Panel pokazuje Twoje budowania w przeglądarce. Potrzebuje programu oxiterm-cli z projektu OxiTerm. KOVAL działa i bez niego."
        ! is_yes_no "$answer" || break
        out "  please answer yes or no" "  odpowiedz tak albo nie"; [ "$YES" = 0 ] || exit 1
    done
    is_yes "$answer" || return 0
    if [ "$OXITERM_STATE" != ok ] && [ "$YES" = 0 ]; then
        ask given none "Path of oxiterm-cli (or none)" "Ścieżka do oxiterm-cli (albo none = brak)" \
            "I found none that is new enough." "Nie znalazłem dość nowego."
        [ "$given" != none ] || { out "  going on without the panel; later: deploy/setup.sh again" "  idę dalej bez panelu; później: deploy/setup.sh jeszcze raz"; return 0; }
        [[ $given = /* ]] || given=$FROM/$given
        A[oxiterm_binary]=$given; find_oxiterm
    fi
    case $OXITERM_STATE in
        none) die "the panel needs the program oxiterm-cli (oxiterm_binary= in the answers file); nothing was changed" \
                  "panel potrzebuje programu oxiterm-cli (oxiterm_binary= w pliku odpowiedzi); nic nie zmieniłem" ;;
        old) out "This OxiTerm is too old for the panel: $OXITERM
What is missing: every tab of the browser has to have a sign-in of its own, and an address must not carry a session. In
this version a link that somebody sends you can put you into THEIR session. Take a newer OxiTerm, or answer no." \
                 "Ten OxiTerm jest za stary na panel: $OXITERM
Czego brakuje: każda karta przeglądarki musi mieć własne logowanie, a adres nie może nieść sesji. W tej wersji link
od kogoś obcego może wpuścić Cię do JEGO sesji. Weź nowszego OxiTerma albo odpowiedz „nie”."
             die "nothing was changed" "nic nie zmieniłem" ;;
    esac
    [ -z "$PANEL_BIN" ] || [ -x "$PANEL_BIN" ] || die "no program at panel_binary=$PANEL_BIN" "nie ma programu panel_binary=$PANEL_BIN"
    [ -n "$PANEL_BIN" ] || have cargo || [ -x "$TARGET/release/koval-panel" ] ||
        die "koval-panel is not built and there is no cargo (panel_binary=)" "nie ma zbudowanego koval-panel ani cargo (panel_binary=)"
    while :; do
        ask PANEL_URL "${A[panel_url]:-http://127.0.0.1:8081}" "Address of the panel" "Adres panelu" \
            "On this computer, or from another one through ssh (-L 8081:127.0.0.1:8081). An https address needs your own web server in front: deploy/web/Caddyfile.example." \
            "Na tym komputerze albo z innego przez ssh (-L 8081:127.0.0.1:8081). Adres https wymaga Twojego serwera WWW przed panelem: deploy/web/Caddyfile.example."
        yes_means PANEL_URL http://127.0.0.1:8081
        PANEL_URL=${PANEL_URL%/}
        if ! [[ $PANEL_URL =~ ^(https://[a-z0-9.-]+(:[0-9]+)?|http://(127\.0\.0\.1|localhost)(:[0-9]+)?)$ ]]; then
            out "  https://name in lower case, or http://127.0.0.1:port" "  https://nazwa małymi literami albo http://127.0.0.1:port"
        elif [[ $PANEL_URL = https://* ]] && [[ $(panel_issuer) = http://* ]]; then
            # The page for the login is at the provider: whoever cannot reach that cannot sign in.
            out "  people cannot sign in there: the login page of your identity provider ($(panel_issuer)) opens only on this computer. Take http://127.0.0.1:8081 and ssh, or a provider with an https address." \
                "  nikt się tam nie zaloguje: strona logowania dostawcy tożsamości ($(panel_issuer)) otwiera się tylko na tym komputerze. Weź http://127.0.0.1:8081 i ssh albo dostawcę z adresem https."
        else break; fi
        [ "$YES" = 0 ] || die "nothing was changed" "nic nie zmieniłem"
    done
    if [[ $PANEL_URL = https://* ]] && ! have caddy && ! have nginx && ! have apache2 && ! have httpd; then
        out "  Note: there is no web server on this computer. $PANEL_URL opens only when one stands in front of the panel." \
            "  Uwaga: na tym komputerze nie ma serwera WWW. $PANEL_URL zadziała dopiero, gdy jakiś stanie przed panelem."
    fi
    local port web=8081; [[ ! $PANEL_URL =~ ^http://[^:]+:([0-9]+)$ ]] || web=${BASH_REMATCH[1]}
    for port in "$web" 8092 2222; do
        panel_begun || ! port_busy "$port" || die "the panel needs the port $port, which another program has; nothing was changed (docs/install.md, The panel)" \
            "panel potrzebuje portu $port, a ma go inny program; nic nie zmieniłem (docs/install.md, The panel)"
    done
    if no_keycloak_here; then
        ask PANEL_CLIENT "${A[panel_client_id]:-koval-panel}" "Client id of the panel" "Identyfikator klienta panelu" \
            "Another client than that of the koval command, with the device flow, registered at your provider." "Inny klient niż dla polecenia koval, z device flow, zarejestrowany u dostawcy."
        ask PANEL_SECRET_FILE "${A[panel_client_secret_file]:-none}" "File with the secret of that client (or none)" "Plik z sekretem tego klienta (albo none = brak)" \
            "One line. I store it for root alone and encrypt it where systemd can; delete your file afterwards. None: a public client." \
            "Jeden wiersz. Zapiszę go tylko dla roota i zaszyfruję, jeśli systemd to umie; potem usuń swój plik. None: klient publiczny."
        [[ $PANEL_CLIENT =~ ^[A-Za-z0-9._:-]+$ ]] || die "bad client id" "zły identyfikator klienta"
        if [ "$PANEL_SECRET_FILE" = none ]; then PANEL_SECRET_FILE=""
        else
            [[ $PANEL_SECRET_FILE = /* ]] || PANEL_SECRET_FILE=$FROM/$PANEL_SECRET_FILE
            [ -s "$PANEL_SECRET_FILE" ] && [ -r "$PANEL_SECRET_FILE" ] || die "cannot read $PANEL_SECRET_FILE" "nie mogę odczytać $PANEL_SECRET_FILE"
        fi
    fi
    if [ "$INSTALL" = existing ]; then
        "${SUDO[@]}" "$REPO/deploy/setup-lib/root.sh" panel-client "$PANEL_CLIENT" || die "nothing was changed" "nic nie zmieniłem"
    fi
    PANEL_WANTED=1
}
panel_issuer() { if kc_external; then configured_issuer; else echo "$ISSUER"; fi; }

# Which plugins of a release. The list comes with this checkout; the folder holds the files, which are compared with it.
PLUGINS=(); PLUGIN_LANGUAGES=0; PLUGINS_DIR=""
ask_plugins() {
    local dir=${A[plugins_dir]:-} id version kind name state all=() lines default answer langs="" missing="" p known
    if [ -z "$dir" ] && [ "$YES" = 0 ] && [ -r "$RELEASE_LIST" ]; then
        default=none; ! compgen -G "$(dirname "$RELEASE_LIST")/*.kovalplugin" >/dev/null || default=$(dirname "$RELEASE_LIST")
        ask dir "$default" "Folder with the plugins of this release (or none)" "Katalog z wtyczkami tego wydania (albo none = brak)" \
            "Files *.kovalplugin: languages, the scanner, SWARog. Without them the server uses its own images." \
            "Pliki *.kovalplugin: języki, skaner, SWARog. Bez nich serwer używa własnych obrazów."
        [ "$dir" != none ] || dir=""
    fi
    [ -n "$dir" ] || return 0
    server_knows_release || { out "The installed server is older than this checkout and takes no plugins this way. First: deploy/setup.sh --upgrade" \
        "Zainstalowany serwer jest starszy niż ten katalog i nie przyjmie wtyczek tą drogą. Najpierw: deploy/setup.sh --upgrade"
        [ "$YES" = 0 ] || die "nothing was changed" "nic nie zmieniłem"; return 0; }
    [[ $dir = /* ]] || dir=$FROM/$dir
    [ -r "$RELEASE_LIST" ] || die "there is no list of a release ($RELEASE_LIST): plugins are let in only by such a list, or by hand (docs/install.md)" \
        "nie ma listy wydania ($RELEASE_LIST): wtyczki wpuszczam tylko według takiej listy albo zrób to ręcznie (docs/install.md)"
    [ -e "$dir/publisher.json" ] || die "the file publisher.json of the release is not in $dir: put it there (it lies beside the list: $(dirname "$RELEASE_LIST")); nothing was changed" \
        "w $dir nie ma pliku publisher.json tego wydania: wstaw go tam (leży obok listy: $(dirname "$RELEASE_LIST")); nic nie zmieniłem"
    lines=$(plugin_lines "$dir") || die "nothing was changed" "nic nie zmieniłem"
    known=$(state_get plugins || true)
    head1 "Plugins of this release" "Wtyczki tego wydania"
    while IFS=$'\t' read -r id version kind name state; do
        case $state in
            here) all+=("$id"); [ "$kind" != language ] || langs+=" $id"
                  printf '  %s %s\n' "$(pad "$id $version" 20)" "$name ($(plugin_kind "$kind"))" ;;
            missing) printf '  %s %s\n' "$(pad "$id $version" 20)" "$(say "its file is not in $dir" "jej pliku nie ma w $dir")" ;;
            *) printf '  %s %s\n' "$(pad "$id $version" 20)" "$(say "the file in $dir is ANOTHER one than the list means: I do not take it" "plik w $dir to INNY plik, niż mówi lista: nie biorę go")" ;;
        esac
    done <<< "$lines"
    # What was chosen here before stays the choice; an existing server that nobody asked about gets nothing by itself.
    default=${A[plugins]:-}
    if [ -z "$default" ]; then
        if [ -n "$known" ]; then default=$known
        elif [ "$INSTALL" = existing ] && [ "$YES" = 1 ]; then default=none
        else default="${all[*]:-none}"; fi
    fi
    while :; do
        ask answer "${default//,/ }" "Which ones (names with spaces, or none)" "Które (nazwy ze spacjami albo none = żadne)" \
            "Languages are what this server can build. Whoever signed them is believed from then on; each can be switched off later." \
            "Języki to to, co ten serwer potrafi zbudować. Podpisującemu od tej chwili ufasz; każdą można później wyłączyć."
        PLUGINS=(); missing=""; PLUGIN_LANGUAGES=0
        if [ "$answer" != none ]; then
            for p in ${answer//,/ }; do
                if [[ " ${all[*]:-} " = *" $p "* ]]; then PLUGINS+=("$p"); else missing+=" $p"; fi
                [[ "$langs " != *" $p "* ]] || PLUGIN_LANGUAGES=1
            done
        fi
        if [ -n "$missing" ]; then
            out "  not to be had here:$missing" "  tego tu nie ma:$missing"
            [ "$YES" = 0 ] || die "nothing was changed" "nic nie zmieniłem"; continue
        fi
        # A new server without a language would refuse every job.
        if [ "$INSTALL" != existing ] && [ $PLUGIN_LANGUAGES = 0 ] && [ -z "$ROOTFS$ROOTFS_C" ]; then
            out "  NO LANGUAGE: without one this server cannot build anything. Choose at least one of:${langs:- (none is here)}" \
                "  ŻADNEGO JĘZYKA: bez niego ten serwer niczego nie zbuduje. Wybierz choć jeden z:${langs:- (żadnego tu nie ma)}"
            [ "$YES" = 0 ] && [ -n "$langs" ] || die "nothing was changed" "nic nie zmieniłem"; continue
        fi
        break
    done
    if [[ " ${PLUGINS[*]:-} " = *" swarog "* ]] && helper_old; then
        out "  SWARog as a plugin needs the helper koval-jail of this version first. When no build runs:
    $(helper_command)
  Then run me again. I leave swarog out now; builds go on with the SWARog of the images." \
            "  SWARog jako wtyczka potrzebuje najpierw pomocnika koval-jail w tej wersji. Gdy nic się nie buduje:
    $(helper_command)
  Potem uruchom mnie jeszcze raz. Na razie pomijam swarog; budowania używają SWARoga z obrazów."
        local rest=(); for p in "${PLUGINS[@]}"; do [ "$p" = swarog ] || rest+=("$p"); done; PLUGINS=(${rest[@]+"${rest[@]}"})
    fi
    PLUGINS_DIR=$dir
}
plugin_kind() { case $1 in language) say "language" "język" ;; scanner) say "scanner" "skaner" ;; compiler-pass) say "compiler pass" "przebieg kompilatora" ;; *) say "$1" "$1" ;; esac; }

# ---- the plan and its execution: one description of every step ---------------------------------------------
PHASE=plan
STEP_TITLE=""
CURRENT_CMD=""
DONE_STEPS=()
show() {   # show <sudo|""> command...
    local prefix=$1 a line=""; shift
    for a in "$@"; do
        a=${a//"$REPO/"/}
        if [[ "$a" =~ ^[A-Za-z0-9_.,:/=+@%-]+$ ]]; then line+=" $a"; else line+=" $(printf '%q' "$a")"; fi
    done
    printf '%s%s' "$prefix" "$line"
}
fail() {   # fail <exit status>
    printf '\n%s\n' "$(say "FAILED in step: $STEP_TITLE" "NIE UDAŁO SIĘ w kroku: $STEP_TITLE")" >&2
    [ -z "$CURRENT_CMD" ] || printf '  %s (%s %s)\n' "$CURRENT_CMD" "$(say "exit status" "kod wyjścia")" "$1" >&2
    if [ ${#DONE_STEPS[@]} -gt 0 ]; then
        printf '%s\n' "$(say "Done before it:" "Zrobione wcześniej:")" >&2
        printf '  - %s\n' "${DONE_STEPS[@]}" >&2
    else
        out "Nothing was finished before it." "Wcześniej nic nie zostało skończone." >&2
    fi
    [ -z "${BACKUP_MADE:-}" ] || out "Settings from before are saved (stamp $STAMP)." "Poprzednie ustawienia są zapisane (znacznik $STAMP)." >&2
    [ -z "${SWITCHING:-}" ] || out "To put them back (helps only while the old server program is installed):  sudo cp /etc/koval/backup-$STAMP/server.env /etc/koval/server.env && sudo systemctl restart koval" \
        "Przywrócenie (pomaga tylko, dopóki zainstalowany jest stary program serwera):  sudo cp /etc/koval/backup-$STAMP/server.env /etc/koval/server.env && sudo systemctl restart koval" >&2
    out "The rest is not done. Fix what the message above says and run deploy/setup.sh again: finished steps are skipped." \
        "Reszta nie jest zrobiona. Popraw to, o czym mówi komunikat wyżej, i uruchom deploy/setup.sh jeszcze raz: gotowe kroki pominę." >&2
    exit 1
}
cmd() {
    if [ $PHASE = plan ]; then printf '     %s\n' "$(show '' "$@")"; return; fi
    CURRENT_CMD=$(show '' "$@")
    "$@" || fail $?
}
root() {
    local label="sudo"; [ ${#SUDO[@]} -gt 0 ] || label="(root)"
    if [ $PHASE = plan ]; then printf '     %s\n' "$(show "$label" "$@")"; return; fi
    CURRENT_CMD=$(show "$label" "$@")
    "${SUDO[@]}" "$@" || fail $?
}
note() { [ $PHASE != plan ] || printf '     # %s\n' "$(say "$1" "$2")"; }

wait_for() {   # wait_for <check function> <what en> <what pl>
    [ $PHASE = run ] || return 0
    local limit=$WAIT start=$SECONDS told=0
    [ "$1" != keycloak_up ] || [ -n "${KOVAL_SETUP_WAIT:-}" ] || limit=1200   # its first start makes a database: 2 minutes, 8 on a busy machine
    CURRENT_CMD=""
    printf '     %s' "$(say "waiting for $2" "czekam: $3")"
    until "$1"; do
        if [ $((SECONDS - start)) -ge "$limit" ]; then
            printf '\n'
            out "     $2 did not answer in $limit s. Look at: systemctl status koval koval-keycloak (a paused container hangs rather than refuses)." \
                "     $3 nie odpowiada od $limit s. Zobacz: systemctl status koval koval-keycloak (wstrzymany kontener wisi, zamiast odmawiać)." >&2
            fail 1
        fi
        if [ $told = 0 ] && [ $((SECONDS - start)) -ge 60 ]; then
            told=1; printf '\n     '; say "(the first start takes a few minutes, longer on a busy computer; I keep waiting)" "(pierwszy start trwa kilka minut, dłużej na zajętym komputerze; czekam dalej)"
        fi
        printf '.'; sleep 1
    done
    printf ' OK\n'
}
server_up() { koval_server_at "$BASE"; }

DOWNLOADS=()
plan_downloads() {
    DOWNLOADS=()
    if [ ${#MISSING_PKGS[@]} -gt 0 ] && [ "$INSTALL" != existing ]; then DOWNLOADS+=("$(say "packages ${MISSING_PKGS[*]} from your distribution (apt)" "pakiety ${MISSING_PKGS[*]} z repozytorium dystrybucji (apt)")"); fi
    if [ $NEED_BUILD = 1 ] || panel_to_build; then DOWNLOADS+=("$(say "Rust libraries from crates.io to build KOVAL (the build takes a few GB of disk)" "biblioteki Rusta z crates.io do zbudowania KOVAL-a (budowanie zajmie kilka GB na dysku)")"); fi
    if [ "$INSTALL" != existing ]; then
        if [ $NEED_TOOLCHAIN = 1 ] && [ ! -x "$R$LIBK/rust-$RUST_VERSION/bin/cargo" ]; then
            DOWNLOADS+=("$(say "Rust $RUST_VERSION from static.rust-lang.org (a few hundred MB)" "Rust $RUST_VERSION ze static.rust-lang.org (kilkaset MB)")"); fi
        if [ $FC_INSTALLED = 0 ] && [ -z "$FC_DIR" ]; then
            DOWNLOADS+=("Firecracker $FC_VERSION: $FC_URL $(say "(some MB; its checksum is verified before installing)" "(kilka-kilkadziesiąt MB; suma kontrolna sprawdzana przed instalacją)")"); fi
    fi
    if [ $ALLOW_BWRAP = 1 ] && [ ! -e "$R$BWRAP_PROFILE" ] && [ ! -e "$R$BWRAP_EXTRA" ]; then
        DOWNLOADS+=("$(say "one file (AppArmor's profile for bwrap) out of the package apparmor-profiles of your distribution; the package is not installed" "jeden plik (profil AppArmor dla bwrap) z pakietu apparmor-profiles Twojej dystrybucji; pakietu nie instaluję")"); fi
    if ! no_keycloak_here && ! keycloak_up && ! kc_installed; then
        DOWNLOADS+=("$(say "the Keycloak container image from quay.io (about 475 MB)" "obraz kontenera Keycloaka z quay.io (ok. 475 MB)")"); fi
}

fetch_firecracker() {
    local cache=$HOME/.cache/koval-setup
    cmd mkdir -p "$cache"
    cmd curl -fL --progress-bar -o "$cache/firecracker.tgz" "$FC_URL"
    cmd tar -xzf "$cache/firecracker.tgz" -C "$cache"
}

# Every step: id, "is it needed?" and what it does. steps() runs them in order, for the plan and for real.
STEPS=()
step() {   # step <title en> <title pl> <function>
    STEPS+=("$(say "$1" "$2")"$'\t'"$3")
}
s_packages() { root apt-get install -y "${MISSING_PKGS[@]}"; }
s_apparmor() {
    note "the profile for bwrap is loaded, one that is there is never overwritten" "profil dla bwrap zostaje załadowany; istniejącego nie nadpisuję"
    root "$REPO/deploy/setup-lib/root.sh" apparmor-bwrap
}
s_bwrap_try() {   # from systemd, not from this terminal: the way the service itself runs it
    root systemd-run --quiet --wait --pipe --uid=koval --gid=koval -p ProtectHome=yes -p PrivateTmp=yes \
        -p ProtectSystem=full -p ProtectKernelModules=yes \
        -p LockPersonality=yes -p RestrictRealtime=yes "${BWRAP_TRY[@]}"
}
s_keys() {
    note "ML-DSA-87 and SLH-DSA keys, readable by the service alone; existing keys are never overwritten" \
        "klucze ML-DSA-87 i SLH-DSA, czytelne tylko dla usługi; istniejących nigdy nie nadpisuję"
    root "$REPO/deploy/setup-lib/root.sh" keys "$DATA"
    [ $PHASE = run ] || return 0
    out "The lines above name the keys by their fingerprints (key ids).
     Public keys: $BASE/keys (file keys.json); give them to whoever checks your builds.
     Secret keys: the *.key files in $DATA/db/provenance-keys (or the directory named above). Put that whole
     directory into your backup, kept where nobody else reads it: without it you cannot sign as this server again." \
        "Wiersze wyżej to odciski kluczy (identyfikatory).
     Klucze publiczne: $BASE/keys (plik keys.json); daj je temu, kto sprawdza Twoje budowania.
     Klucze prywatne: pliki *.key w $DATA/db/provenance-keys (albo w katalogu nazwanym wyżej). Włącz cały ten
     katalog do kopii zapasowej (backup), trzymanej tam, gdzie nikt inny jej nie czyta: bez niego nie podpiszesz
     już niczego jako ten serwer."
}
s_toolchain() { cmd rustup toolchain install "$RUST_VERSION" --profile minimal; }
TARGET=${CARGO_TARGET_DIR:-$REPO/target}
panel_to_build() { [ $((PANEL_WANTED + PANEL_UPDATE)) -gt 0 ] && [ -z "$PANEL_BIN" ] && have cargo; }
s_build() {
    local what=()
    { [ "$INSTALL" = existing ] && ! upgrading; } || what+=(-p server)
    [ $NEED_BUILD = 0 ] || what+=(-p koval-cli)
    ! panel_to_build || what+=(-p koval-panel)
    cmd cargo build --release --locked "${what[@]}"
}
s_backup() { root "$REPO/deploy/setup-lib/root.sh" backup "$DATA" "$STAMP"; BACKUP_MADE=$([ $PHASE = run ] && echo 1 || true); }
s_marker() {
    local own=(); [ $OWN = 0 ] || own=("issuer=$ISSUER" "audience=$AUDIENCE" "cli_client_id=$CLI_ID")
    root "$REPO/deploy/setup-lib/root.sh" state in-progress "data_dir=$DATA" "listen=$LISTEN" "images_dir=$IMG_SRC" ${own[@]+"${own[@]}"}
}
s_host() {   # runs twice (plan, then for real): it must not change what it decides from
    local dir=$FC_DIR
    [ -n "$dir" ] || { fetch_firecracker; dir=$HOME/.cache/koval-setup/release-$FC_VERSION-x86_64; }
    root env "KOVAL_DATA_DIR=$DATA" "$REPO/core/sandbox/setup-host.sh" "$dir"
}
s_sysroot() {
    local src=$SYSROOT_SRC
    if [ -z "$src" ]; then
        if [ $PHASE = plan ]; then src="<rustup: $RUST_VERSION>"; else src=$(rustup run "$RUST_VERSION" rustc --print sysroot) || fail $?; fi
    fi
    root "$REPO/deploy/setup-lib/root.sh" copy-toolchain "$src" "$LIBK/rust-$RUST_VERSION"
}
s_images() {
    local files=()
    local f; for f in "$KERNEL" "$ROOTFS" "$ROOTFS_C"; do [ -z "$f" ] || files+=("$f"); done
    root "$REPO/deploy/setup-lib/root.sh" copy-images "$IMAGES" "${files[@]}"
}
s_roles() {
    note "a file of root: which programs people use, and who is an administrator; one that is there stays" \
        "plik roota: jakich programów używają ludzie i kto jest administratorem; istniejącego nie ruszam"
    root "$REPO/deploy/setup-lib/root.sh" roles "$ISSUER" "$AUDIENCE" "$CLI_ID" "$PANEL_CLIENT"
}
provider_settings() {   # no value holds a space: each was checked
    echo "KOVAL_AUTH_MODE=oidc" "KOVAL_OIDC_ISSUER=$ISSUER"
    if [ "$INSTALL" != existing ]; then echo "KOVAL_ROLE_MAP=/etc/koval/roles.json"; return 0; fi
    [ $OWN = 0 ] || echo "KOVAL_OIDC_AUDIENCE=$AUDIENCE" "KOVAL_OIDC_CLI_CLIENT=$CLI_ID"
}
server_settings() {
    SETTINGS=("KOVAL_BIND=${LISTEN%:*}" "KOVAL_PORT=${LISTEN##*:}" "KOVAL_FETCH_SYSROOT=$LIBK/rust-$RUST_VERSION")
    # Install scripts name the server with https unless it is told its address: over a network that was just agreed to.
    case $LISTEN in 127.*|0.0.0.0:*) ;; *) SETTINGS+=("KOVAL_PUBLIC_URL=http://$LISTEN") ;; esac
    SETTINGS+=($(provider_settings))
    [ $PANEL_WANTED = 0 ] || SETTINGS+=("KOVAL_PANEL_URL=$PANEL_URL")
    [ -z "$KERNEL" ] || SETTINGS+=("KOVAL_FC_KERNEL=$IMAGES/$(basename "$KERNEL")")
    [ -z "$ROOTFS" ] || SETTINGS+=("KOVAL_FC_ROOTFS=$IMAGES/$(basename "$ROOTFS")")
    # always written, empty without a C/C++ image, so that a file name taken from the template does not stay
    SETTINGS+=("KOVAL_FC_ROOTFS_C=${ROOTFS_C:+$IMAGES/$(basename "$ROOTFS_C")}")
}
# the program about to be installed says whether it takes what is about to be written
s_check_config() {
    server_settings
    note "the new server program reads the settings first; if it refuses them, nothing is changed" \
        "nowy program serwera najpierw czyta ustawienia; jeśli ich nie przyjmie, nic się nie zmienia"
    root "$REPO/deploy/setup-lib/root.sh" check-config "$SERVER_BIN" --data "$DATA" "${SETTINGS[@]}"
}
s_settings() { server_settings; root "$REPO/deploy/setup-lib/root.sh" env-set --replace "${SETTINGS[@]}"; }
s_service() {
    note "also a timer that fetches the public list of known vulnerabilities (OSV, about 100 MB once, then hourly what changed), as a user without rights" \
        "także zegar, który pobiera publiczną listę znanych luk (OSV, raz ok. 100 MB, potem co godzinę to, co się zmieniło), jako użytkownik bez uprawnień"
    root env "KOVAL_DATA_DIR=$DATA" "KOVAL_IMAGES_DIR=$IMAGES" "KOVAL_FETCH_SYSROOT=$LIBK/rust-$RUST_VERSION" \
        "$REPO/deploy/systemd/install-service.sh" "$SERVER_BIN"
    wait_for server_up "the KOVAL server" "serwer KOVAL"
}
s_keycloak() {
    local env=("KOVAL_DATA_DIR=$DATA" "OPERATOR=$OPERATOR")
    [ -z "${A[pause_lock]:-}" ] || env+=("KOVAL_PAUSE_LOCK=${A[pause_lock]}")
    root docker pull "$KC_IMAGE"
    root env "${env[@]}" "$REPO/deploy/keycloak/install.sh"
    wait_for keycloak_up Keycloak Keycloak
    note "switch the signing keys to P-384 now (a timer does it from then on)" "od razu klucze podpisu P-384 (potem pilnuje tego zegar)"
    cmd env "KOVAL_DATA_DIR=$R$DATA" "KC_URL=$KC_URL" "$REPO/deploy/keycloak/rotate-keys.sh"
}
s_panel_secret() {   # the secret goes through a pipe: no argument of a program, no file on the way, no line on the screen
    local label="sudo"; [ ${#SUDO[@]} -gt 0 ] || label="(root)"
    local to=("$REPO/deploy/setup-lib/root.sh" panel-secret client-secret)
    if ! no_keycloak_here; then
        CURRENT_CMD="deploy/setup-lib/helper.py kc-panel-secret | $(show "$label" "${to[@]}")"
        [ $PHASE = run ] || { printf '     %s\n' "$CURRENT_CMD"; return 0; }
        helper kc-panel-secret | "${SUDO[@]}" "${to[@]}" || fail $?
    else
        CURRENT_CMD="$(show "$label" "${to[@]}") < $PANEL_SECRET_FILE"
        [ $PHASE = run ] || { printf '     %s\n' "$CURRENT_CMD"; return 0; }
        "${SUDO[@]}" "${to[@]}" < "$PANEL_SECRET_FILE" || fail $?
    fi
}
s_panel() {
    note "two services, each with a user of its own, both only on 127.0.0.1" "dwie usługi, każda na własnym użytkowniku, obie tylko na 127.0.0.1"
    local env=("KOVAL_DATA_DIR=$DATA")   # an installed one keeps its settings
    [ $PANEL_UPDATE = 1 ] || env+=("KOVAL_PANEL_ISSUER=$(panel_issuer)" "KOVAL_PANEL_URL=$PANEL_URL" "KOVAL_PANEL_CLIENT_ID=$PANEL_CLIENT")
    root env "${env[@]}" "$REPO/deploy/systemd/install-panel.sh" "${PANEL_BIN:-$TARGET/release/koval-panel}" "$OXITERM"
}
s_upgrade() {
    note "stops the server (builds that run now end), saves program, settings and database, reads the copy, then replaces; Keycloak stops and starts with it" \
        "zatrzymuje serwer (trwające budowania się kończą), zapisuje program, ustawienia i bazę, sprawdza kopię, potem zastępuje; Keycloak staje i wstaje razem z nim"
    root env "KOVAL_DATA_DIR=$DATA" "KOVAL_IMAGES_DIR=$IMAGES" "KOVAL_BACKUP_STAMP=$STAMP" "$REPO/deploy/systemd/install-service.sh" "$SERVER_BIN"
    wait_for server_up "the KOVAL server" "serwer KOVAL"
    no_keycloak_here || wait_for keycloak_up Keycloak Keycloak
}
s_cli_new() {
    if [ $PHASE = run ] && cmp -s "$CLI_BIN" "$HOME/.local/bin/koval"; then out "     the same already" "     już takie samo"; return 0; fi
    s_cli
}
s_panel_url() {
    note "the restart ends builds that run now; waiting ones stay" "restart przerywa budowania, które teraz trwają; czekające zostają"
    root "$REPO/deploy/setup-lib/root.sh" env-set --replace "KOVAL_PANEL_URL=$PANEL_URL"
    root systemctl restart koval.service
    wait_for server_up "the KOVAL server" "serwer KOVAL"
    no_keycloak_here || wait_for keycloak_up Keycloak Keycloak   # it stops and starts with koval.service
}
PLUGINS_LEFT=""   # those that were wished and are not in use
s_plugins() {
    note "root's own way for a new server: only what the list of the release names, by its digest; every administrator is told" \
        "droga roota dla nowego serwera: tylko to, co lista wydania wymienia po sumie kontrolnej; dowie się każdy administrator"
    local label="sudo" rc=0 p; [ ${#SUDO[@]} -gt 0 ] || label="(root)"
    local call=("$REPO/deploy/setup-lib/root.sh" release "$RELEASE_LIST" "$PLUGINS_DIR" "${PLUGINS[@]}")
    CURRENT_CMD=$(show "$label" "${call[@]}")
    if [ $PHASE = plan ]; then printf '     %s\n' "$CURRENT_CMD"
    else
        # The server itself works, whatever becomes of a plugin: what counts is what is in use afterwards.
        "${SUDO[@]}" "${call[@]}" || rc=$?
        PLUGIN_LANGUAGES=0
        for p in "${PLUGINS[@]}"; do [[ " $(state_get enabled || true) " = *" $p "* ]] || PLUGINS_LEFT+=" $p"; done
        [ $rc = 0 ] || { PLUGINS_LEFT=${PLUGINS_LEFT:- ?}; return 0; }   # tried again by the next run
    fi
    root "$REPO/deploy/setup-lib/root.sh" state-set "plugins=${PLUGINS[*]}" "release=$(release_id)"
}
# What was let in is not done again: the list, by its digest, and the choice.
release_id() { sha256sum "$RELEASE_LIST" | cut -c1-32; }
plugins_to_do() { [ ${#PLUGINS[@]} -gt 0 ] && ! { [ "$(state_get plugins || true)" = "${PLUGINS[*]}" ] && [ "$(state_get release || true)" = "$(release_id)" ]; }; }
s_kc_start() { root systemctl start koval-keycloak.service; wait_for keycloak_up Keycloak Keycloak; }
# An installation from before accounts were the only way in. It is switched only after the account step, and
# only when an administrator has really logged in with a second factor: the owner is never locked out.
s_switch() {
    if [ $PHASE = run ] && takes_only_accounts; then out "     only accounts get in already: nothing to change" "     wpuszczane są już tylko konta: nic nie zmieniam"; return 0; fi
    note "old API tokens stop working; if Keycloak breaks later: server admin break-glass (docs/auth-keycloak.md)" \
        "stare tokeny API przestają działać; gdyby Keycloak później się zepsuł: server admin break-glass (docs/auth-keycloak.md)"
    [ $PHASE = plan ] || SWITCHING=1
    root "$REPO/deploy/setup-lib/root.sh" env-set --replace $(provider_settings)
    root systemctl restart koval.service
    wait_for server_up "the KOVAL server" "serwer KOVAL"
    wait_for takes_only_accounts "accounts in the server (/etc/koval/server.env)" "konta w serwerze (/etc/koval/server.env)"
    SWITCHING=""
}
# Has an administrator shown that they get in? Keycloak: one has set up a second factor, which happens at
# their first login. Another provider: this person's own login carries what the server wants of an administrator.
admin_ready() {
    if [ $OWN = 1 ]; then helper token-admin "$SESSION" "$ISSUER" "$AUDIENCE" "$CLI_ID" >/dev/null 2>&1
    else [[ $(helper kc-state 2>/dev/null) =~ admins=[1-9][0-9]*\ second_factor=yes\ enrolled=[1-9] ]]; fi
}
s_break_glass() {
    root sudo -u koval env "KOVAL_DB=$DATA/db/koval.db" "$LIBK/koval-server" admin break-glass --ttl 24h
}
# May the old sign-in be switched off? On a terminal the administrator logs in now, straight at the provider.
may_switch() {
    ! takes_only_accounts || return 0
    ! admin_ready || return 0
    if [ "$YES" = 0 ] && [ -t 0 ] && [ -n "$CLI" ] && { [ $OWN = 1 ] || [[ $(helper kc-state) =~ admins=[1-9] ]]; }; then
        out "Before the old tokens are switched off, log in once as the administrator (with Keycloak you set up the second
factor then: have an authenticator app ready). The server stays as it is until that worked." \
            "Zanim wyłączę stare tokeny, zaloguj się raz jako administrator (przy Keycloaku ustawisz wtedy drugi składnik:
przygotuj aplikację z kodami). Serwer zostaje bez zmian, dopóki to się nie uda."
        KOVAL_OIDC_ISSUER=$ISSUER KOVAL_OIDC_CLI_CLIENT=$CLI_ID "$CLI" login || true
        ! admin_ready || return 0
        if [ $OWN = 1 ]; then
            out "This login does not make you an administrator of KOVAL (see the note on roles above)." \
                "To logowanie nie daje Ci roli administratora KOVAL-a (patrz uwaga o rolach wyżej)."
            if confirm "Switch anyway, administering KOVAL only with break-glass on this computer?" \
                "Przełączyć mimo to i zarządzać KOVAL-em tylko przez break-glass na tym komputerze?"; then
                STEP_TITLE="break-glass"; s_break_glass; return 0
            fi
        fi
    fi
    out "The server was NOT switched: no administrator has shown that they get in. Its settings are unchanged.
Run deploy/setup.sh again on a terminal." \
        "NIE przełączyłem serwera: żaden administrator nie pokazał, że się dostanie. Ustawienia są bez zmian.
Uruchom deploy/setup.sh jeszcze raz w terminalu."
    server_up || out "The server does not answer: its new program refuses the old settings, so this is urgent." \
        "Serwer nie odpowiada: nowy program nie przyjmuje starych ustawień, więc to pilne."
    return 1
}
s_image_settings() {
    local set=("KOVAL_FC_KERNEL=$IMAGES/$(basename "$KERNEL")" "KOVAL_FC_ROOTFS=$IMAGES/$(basename "$ROOTFS")")
    set+=("KOVAL_FC_ROOTFS_C=${ROOTFS_C:+$IMAGES/$(basename "$ROOTFS_C")}")
    root "$REPO/deploy/setup-lib/root.sh" env-set --replace "${set[@]}"
    root systemctl restart koval.service
    wait_for server_up "the KOVAL server" "serwer KOVAL"
}
s_complete() {
    local images=no; ! can_build || images=yes
    local own=() k v; [ $OWN = 0 ] || own=("issuer=$ISSUER" "audience=$AUDIENCE" "cli_client_id=$CLI_ID")
    for k in plugins release enabled languages panel; do v=$(state_get $k || true); [ -z "$v" ] || own+=("$k=$v"); done
    root "$REPO/deploy/setup-lib/root.sh" state complete "data_dir=$DATA" "listen=$LISTEN" "images=$images" ${own[@]+"${own[@]}"}
}
s_start() {   # one that does not come up may be a new server program still set to the old sign-in: the switch cures it
    root systemctl start koval.service
    [ $PHASE = run ] || return 0
    local i=0
    until server_up || [ $((i += 1)) -gt 5 ]; do sleep 1; done
}
s_selftest() {
    note "one small job in the build sandbox (a virtual machine that says hello)" "jedno małe zadanie w piaskownicy (maszyna wirtualna mówi hello)"
    root "$REPO/core/sandbox/selftest.sh" "$R$IMAGES/$(basename "$KERNEL")" "$R$IMAGES/$(basename "$ROOTFS")"
    if [ $PHASE = run ]; then mkdir -p "$STATE_DIR"; echo "$(basename "$KERNEL") $(basename "$ROOTFS")" > "$STATE_DIR/selftest-ok"; fi
}
s_cli() {
    local to=$HOME/.local/bin/koval
    cmd mkdir -p "$HOME/.local/bin"
    [ ! -e "$to" ] || cmd mv -- "$to" "$to.old-$STAMP"
    cmd install -m 0755 "$CLI_BIN" "$to"
}

build_steps() {
    STEPS=(); LATE_STEPS=()
    local want_kc=1; ! no_keycloak_here || want_kc=0
    [ ${#MISSING_PKGS[@]} -eq 0 ] || [ "$INSTALL" = existing ] || step "Install system programs" "Instalacja programów systemowych" s_packages
    if [ $ALLOW_BWRAP = 1 ]; then
        step "Allow bwrap, and only bwrap, to make user namespaces" "Pozwolenie dla bwrap, i tylko dla niego, na przestrzenie użytkownika" s_apparmor
    fi
    if [ "$INSTALL" != existing ]; then
        [ $NEED_TOOLCHAIN = 0 ] || [ -x "$R$LIBK/rust-$RUST_VERSION/bin/cargo" ] || step "Download Rust $RUST_VERSION" "Pobranie Rusta $RUST_VERSION" s_toolchain
        { [ $NEED_BUILD = 0 ] && ! panel_to_build; } || step "Build KOVAL (a few minutes)" "Zbudowanie KOVAL-a (kilka minut)" s_build
        [ "$STATUS" = in-progress ] && [ "$(state_get listen)" = "$LISTEN" ] ||
            step "Note what is being installed" "Zapisanie, co instaluję" s_marker
        [ $FC_INSTALLED = 1 ] || step "Prepare the host: Firecracker, user koval, directories" "Przygotowanie maszyny: Firecracker, użytkownik koval, katalogi" s_host
        [ -x "$R$LIBK/rust-$RUST_VERSION/bin/cargo" ] || step "Copy Rust for builds" "Skopiowanie Rusta do budowania" s_sysroot
        if [ -n "$KERNEL" ] && images_to_copy; then step "Copy kernel and images" "Skopiowanie jądra i obrazów" s_images; fi
        if ! server_up || [ "$STATUS" != in-progress ]; then
            step "Who may do what: the role file" "Kto co może: plik ról" s_roles
            step "Check the settings with the new server program" "Sprawdzenie ustawień nowym programem serwera" s_check_config
            step "Server settings" "Ustawienia serwera" s_settings
            step "Install and start the server" "Instalacja i start serwera" s_service
        fi
    else
        local change=0 switch=0
        kc_external || configured_oidc || switch=1
        [ $switch = 0 ] || change=1
        [ $want_kc = 0 ] || kc_installed || keycloak_up || change=1
        local add_images=0
        if images_wanted && images_ready; then add_images=1; change=1; fi
        if [ $PANEL_WANTED = 1 ] || plugins_to_do; then change=1; fi
        # the upgrade saves more than this step does; only when the program stays the same it saves nothing
        if upgrading && ! cmp -s "$SERVER_BIN" "$R$LIBK/koval-server"; then change=0; fi
        [ $change = 0 ] || step "Save settings and database first" "Najpierw kopia ustawień i bazy" s_backup
        server_up || upgrading || step "Start the server" "Start serwera" s_start
        { [ $NEED_BUILD = 0 ] && ! panel_to_build; } || step "Build KOVAL's programs" "Zbudowanie programów KOVAL-a" s_build
        ! upgrading || step "Upgrade the server; the version of before is saved first" "Aktualizacja serwera; najpierw zapis poprzedniej wersji" s_upgrade
    fi
    if [ $want_kc = 1 ]; then
        if kc_to_install; then step "Install Keycloak (logins)" "Instalacja Keycloaka (logowanie)" s_keycloak
        elif ! keycloak_up; then step "Start Keycloak" "Start Keycloaka" s_kc_start; fi
    fi
    if [ $PANEL_WANTED = 1 ]; then
        if ! no_keycloak_here || [ -n "$PANEL_SECRET_FILE" ]; then
            step "The panel's secret at the identity provider" "Sekret panelu u dostawcy tożsamości" s_panel_secret
        fi
        step "Install the panel" "Instalacja panelu" s_panel
        [ "$INSTALL" != existing ] || step "Tell the server the address of the panel" "Podanie serwerowi adresu panelu" s_panel_url
    elif [ $PANEL_UPDATE = 1 ]; then step "Upgrade the panel" "Aktualizacja panelu" s_panel
    fi
    if [ "${add_images:-0}" = 1 ]; then
        ! images_to_copy || step "Copy kernel and images" "Skopiowanie jądra i obrazów" s_images
        step "Tell the server about the images" "Wskazanie obrazów serwerowi" s_image_settings
    fi
    if { [ "$INSTALL" != existing ] || [ "${add_images:-0}" = 1 ]; } && images_ready &&
        [ "$(cat "$STATE_DIR/selftest-ok" 2>/dev/null || true)" != "$(basename "$KERNEL") $(basename "$ROOTFS")" ]; then
        step "Test the build sandbox" "Próba piaskownicy budowania" s_selftest
    fi
    [ $MAKE_KEYS = 0 ] || step "Make the keys that sign build results" "Zrobienie kluczy, którymi serwer podpisuje wyniki" s_keys
    ! plugins_to_do || step "Let the plugins of the release in: ${PLUGINS[*]}" "Wpuszczenie wtyczek wydania: ${PLUGINS[*]}" s_plugins
    # where AppArmor limits user namespaces, the sandbox is tried once as the service runs it
    if [ $BWRAP_LEFT = 0 ] && userns_restricted && { [ $ALLOW_BWRAP = 1 ] || [ "$INSTALL" != existing ]; }; then
        step "Try the fetch sandbox as the service user" "Próba piaskownicy pobierania jako użytkownik usługi" s_bwrap_try
    fi
    if upgrading; then step "The new koval command for $OPERATOR" "Nowe polecenie koval dla $OPERATOR" s_cli_new
    else [ $CLI_STATE = ok ] || step "Install the koval command for $OPERATOR" "Instalacja polecenia koval dla $OPERATOR" s_cli; fi
    [ "${add_images:-0}" != 1 ] || step "Note that the images are in" "Zapisanie, że obrazy są już na miejscu" s_complete
    [ "${switch:-0}" != 1 ] || LATE_STEPS+=("$(say "Let only accounts in (switch off API tokens)" "Wpuszczanie już tylko kont (wyłączenie tokenów API)")"$'\t'"s_switch")
}
run_steps() {   # run_steps <plan|run>
    PHASE=$1
    local i=0 s title fn
    for s in "${STEPS[@]}"; do
        i=$((i + 1)); title=${s%%$'\t'*}; fn=${s#*$'\t'}
        printf '[%d/%d] %s\n' "$i" "${#STEPS[@]}" "$title"
        STEP_TITLE=$title; CURRENT_CMD=""
        $fn
        [ $PHASE = plan ] || DONE_STEPS+=("$title")
    done
    PHASE=run; STEP_TITLE=""; CURRENT_CMD=""
}

# ---- the first account and the person's koval --------------------------------------------------------------
helper() { KOVAL_DATA_DIR=$R$DATA KC_URL=$KC_URL python3 -I "$REPO/deploy/setup-lib/helper.py" "$@"; }
BACKUP_NOTE=""
account_keycloak() {
    head1 "The first account" "Pierwsze konto"
    STEP_TITLE=$(say "the first account" "pierwsze konto")
    keycloak_up || die "Keycloak does not answer at $KC_URL (is it running, or paused?)" "Keycloak pod $KC_URL nie odpowiada (działa? nie jest wstrzymany?)"
    [ -r "$R$DATA/keycloak/keycloak.env" ] || die "cannot read $DATA/keycloak/keycloak.env: run me as the user who installed Keycloak" \
        "nie mogę odczytać $DATA/keycloak/keycloak.env: uruchom mnie jako użytkownik, który instalował Keycloaka"
    local state
    state=$(helper kc-state) || fail $?
    if [ $MODE != account ] && [[ $state =~ admins=([1-9][0-9]*)\ second_factor=yes ]]; then
        out "An administrator with a second factor exists (${BASH_REMATCH[1]}). For another one: deploy/setup.sh --account" \
            "Administrator z drugim składnikiem już jest (${BASH_REMATCH[1]}). Kolejnego dodasz: deploy/setup.sh --account"
        theme; return 0
    fi
    if [ "$YES" = 1 ] || [ ! -t 0 ]; then
        out "A password and a second factor need a person. Later, on a terminal:  deploy/setup.sh --account" \
            "Hasło i drugi składnik wymagają człowieka. Później, w terminalu:  deploy/setup.sh --account"
        ACCOUNT_LEFT=1; return 0
    fi
    if [ "$INSTALL" = existing ]; then
        local file=$R$DATA/keycloak/realm-backup-$STAMP.json
        helper kc-backup "$file" || fail $?
        BACKUP_NOTE=$file
        out "Login settings saved first (without users): $file" "Najpierw zapisałem ustawienia logowania (bez użytkowników): $file"
    fi
    theme
    out "You need no password from any file: you make your own account now." \
        "Nie potrzebujesz hasła z żadnego pliku: teraz zakładasz własne konto."
    local rc=0
    KOVAL_DATA_DIR=$R$DATA KC_URL=$KC_URL bash "$REPO/deploy/keycloak/first-account.sh" || rc=$?
    if [ $rc != 0 ]; then
        case $state in
            admins=0*) out "No account was made. Run again when ready: deploy/setup.sh --account" "Konto nie powstało. Gdy zechcesz: deploy/setup.sh --account"; fail $rc ;;
            *) out "An administrator exists. If the script stopped with an error, the new account may lack the role: run again." \
                   "Administrator już jest. Jeśli skrypt skończył się błędem, nowe konto może nie mieć roli: uruchom jeszcze raz." ;;
        esac
    fi
}
theme() {
    [ -f "$REPO/deploy/keycloak/theme.py" ] || return 0
    helper kc-theme || out "Note: KOVAL's look of the login page was not set; logging in works without it." \
        "Uwaga: nie ustawiłem wyglądu KOVAL-a na stronie logowania; logowanie działa i bez niego."
}
client_setup() {   # server address and login for this person
    head1 "Your koval" "Twój koval"
    STEP_TITLE="koval"
    find_cli
    if [ $CLI_STATE != ok ]; then
        out "There is no koval command that can log in; run deploy/setup.sh." "Nie ma polecenia koval z logowaniem; uruchom deploy/setup.sh."
        ACCOUNT_LEFT=1; return 0
    fi
    CURRENT_CMD="$CLI config set-server $BASE"
    if [ $SERVER_FOUND = 0 ]; then
        out "The server does not answer at $BASE: your koval's settings are left as they were." \
            "Serwer nie odpowiada pod $BASE: ustawień Twojego kovala nie ruszam."
        LOGIN_LEFT=1; return 0
    fi
    local before=""
    [ ! -r "$CONFIG" ] || before=$(sed -n 's/.*"server_url": *"\([^"]*\)".*/\1/p' "$CONFIG")
    if [ -n "$before" ] && [ "$before" != "$BASE" ]; then
        cp -p -- "$CONFIG" "$CONFIG.bak-$STAMP"
        out "Your koval pointed at $before; a copy of its settings: $CONFIG.bak-$STAMP" \
            "Twój koval wskazywał na $before; kopia jego ustawień: $CONFIG.bak-$STAMP"
    fi
    "$CLI" config set-server "$BASE" >/dev/null || fail $?
    out "Server address saved: $BASE" "Adres serwera zapisany: $BASE"
    case $(server_mode) in
        oidc) ;;
        *) out "The server still takes the old sign-in. Run deploy/setup.sh (without --account) to switch it to accounts." \
               "Serwer ma jeszcze stare logowanie. Na konta przełączy go deploy/setup.sh (bez --account)."
           ACCOUNT_LEFT=1; return 0 ;;
    esac
    if [ -s "$SESSION" ] && "$CLI" --json job list >/dev/null 2>&1; then
        out "You are logged in already." "Jesteś już zalogowany(-a)."; return 0
    fi
    if [ "$YES" = 1 ] || [ ! -t 0 ]; then LOGIN_LEFT=1; return 0; fi
    out "Now log in: open the address shown below. The first time an administrator sets up a second factor:
have an authenticator app ready (Aegis, FreeOTP, Google Authenticator, 1Password...)." \
        "Teraz zaloguj się: otwórz adres, który się zaraz pokaże. Za pierwszym razem administrator ustawia drugi
składnik: przygotuj aplikację z kodami (Aegis, FreeOTP, Google Authenticator, 1Password...)."
    if ! "$CLI" login; then
        out "Not logged in. Try again with:  koval login" "Nie zalogowano. Spróbuj ponownie:  koval login"
        LOGIN_LEFT=1
    fi
}

# ---- the first administrator and their first computer ------------------------------------------------------
person() { helper person "$SESSION" "$BASE" 2>/dev/null; }   # number=, role=, name= of the login that koval has stored
first_admin() {   # at a provider that sends no roles nobody has one: root writes the first person into the role file
    [ $LOGIN_LEFT = 0 ] && [ $ACCOUNT_LEFT = 0 ] && [ "$YES" = 0 ] && [ -t 0 ] && [ -e "$R/etc/koval/roles.json" ] || return 0
    local seen number; seen=$(person) || return 0
    [ "$(sed -n 's/^role=//p' <<< "$seen")" = no ] || return 0
    number=$(sed -n 's/^number=//p' <<< "$seen"); [ -n "$number" ] || return 0
    head1 "The first administrator" "Pierwszy administrator"
    out "You are signed in, but your provider gives you no role here. I can write you into /etc/koval/roles.json:
    $(sed -n 's/^name=//p' <<< "$seen")  (number $number)" \
        "Zalogowanie działa, ale dostawca nie daje Ci tu żadnej roli. Mogę wpisać Cię do /etc/koval/roles.json:
    $(sed -n 's/^name=//p' <<< "$seen")  (numer $number)"
    confirm "Is this you, and shall you be the administrator?" "Czy to Ty i masz być administratorem?" || return 0
    PHASE=run; STEP_TITLE=$(say "the first administrator" "pierwszy administrator")
    root "$REPO/deploy/setup-lib/root.sh" roles-admin "$number" "$(sed -n 's/^name=//p' <<< "$seen")"
}
here_only() { case $LISTEN in 127.*|0.0.0.0:*) return 0 ;; *) return 1 ;; esac; }   # koval on this computer reaches the address the server signs for
COMPUTER_LEFT=1
first_computer() {
    [ $LOGIN_LEFT = 0 ] && [ $ACCOUNT_LEFT = 0 ] && [ "$YES" = 0 ] && [ -t 0 ] && here_only || return 0
    "$CLI" computer list --help >/dev/null 2>&1 || { COMPUTER_LEFT=0; return 0; }   # an older koval
    local seen number; seen=$(person) || return 0
    number=$(sed -n 's/^number=//p' <<< "$seen"); [ -n "$number" ] || return 0
    if "$CLI" --json computer list 2>/dev/null | grep -q '"count": *[1-9]'; then COMPUTER_LEFT=0; return 0; fi
    head1 "Your computer as the second factor of KOVAL" "Twój komputer jako drugi składnik KOVAL-a"
    out "Dangerous things (letting a plugin in, blocking an account) KOVAL lets you do only with a key on your own computer.
Is this computer one you work at? Then I make a one-time code as root, and koval asks you for it and for a new password." \
        "Groźne czynności (wpuszczenie wtyczki, zablokowanie konta) KOVAL pozwala zrobić tylko z kluczem na Twoim komputerze.
Pracujesz przy tym komputerze? Wtedy jako root zrobię jednorazowy kod, a koval zapyta o niego i o nowe hasło."
    confirm "Add this computer now?" "Dodać teraz ten komputer?" || return 0
    "${SUDO[@]}" "$R$LIBK/koval-server" admin factor code --person "$number" || return 0
    ! "$CLI" computer add || COMPUTER_LEFT=0
}
next_steps() {   # what a person does next, in the order they do it
    local n=0 port=${LISTEN##*:} web
    line() { n=$((n + 1)); printf '  %d. %s\n' $n "$(say "$1" "$2")"; }
    head1 "What to do next" "Co teraz zrobić"
    [ $ACCOUNT_LEFT = 0 ] || line "Make your account, on a terminal:  deploy/setup.sh --account" "Załóż konto, w terminalu:  deploy/setup.sh --account"
    [ $LOGIN_LEFT = 0 ] && [ $ACCOUNT_LEFT = 0 ] || line "Sign in:  koval login" "Zaloguj się:  koval login"
    if [ $COMPUTER_LEFT = 1 ]; then
        if here_only; then
            line "Add your computer as the second factor (needed for dangerous things, such as letting a plugin in):
       koval computer list                      shows your number
       sudo $LIBK/koval-server admin factor code --person NUMBER
       koval computer add                       asks for that code, within 10 minutes" \
                "Dodaj swój komputer jako drugi składnik (potrzebny do groźnych czynności, np. wpuszczenia wtyczki):
       koval computer list                      pokazuje Twój numer
       sudo $LIBK/koval-server admin factor code --person NUMER
       koval computer add                       pyta o ten kod, w ciągu 10 minut"
        else
            line "Add your computer as the second factor (needed for dangerous things, such as letting a plugin in). At a plain http
     address that works only through a tunnel. On your computer:
       ssh -L $port:$LISTEN YOU@THIS-SERVER       leave it open
       koval config set-server http://127.0.0.1:$port && koval login
       koval computer list                      shows your number
     on this server:
       sudo $LIBK/koval-server admin factor code --person NUMBER
     and within 10 minutes on your computer again:
       koval computer add                       asks for that code" \
                "Dodaj swój komputer jako drugi składnik (potrzebny do groźnych czynności, np. wpuszczenia wtyczki). Pod zwykłym
     adresem http działa to tylko przez tunel. Na swoim komputerze:
       ssh -L $port:$LISTEN TY@TEN-SERWER         zostaw otwarte
       koval config set-server http://127.0.0.1:$port && koval login
       koval computer list                      pokazuje Twój numer
     na tym serwerze:
       sudo $LIBK/koval-server admin factor code --person NUMER
     i w ciągu 10 minut znów na swoim komputerze:
       koval computer add                       pyta o ten kod"
        fi
    fi
    if [ $PANEL_WANTED = 1 ]; then
        case $PANEL_URL in
            https://*) line "Put your web server in front of the panel (deploy/web/Caddyfile.example), then open $PANEL_URL" \
                "Postaw przed panelem swój serwer WWW (deploy/web/Caddyfile.example), potem otwórz $PANEL_URL" ;;
            *) web=${PANEL_URL##*:}
               line "Open the panel: $PANEL_URL. From another computer first:  ssh -L $web:127.0.0.1:$web -L 8180:127.0.0.1:8180 YOU@THIS-SERVER" \
                   "Otwórz panel: $PANEL_URL. Z innego komputera najpierw:  ssh -L $web:127.0.0.1:$web -L 8180:127.0.0.1:8180 TY@TEN-SERWER" ;;
        esac
    fi
    if [ "$INSTALL" = existing ] || can_build; then line "Build something:  koval build https://github.com/lz4/lz4 --ref HEAD --output result" "Zbuduj coś:  koval build https://github.com/lz4/lz4 --ref HEAD --output wynik"
    else line "Make the kernel and an image, or it cannot build: docs/install.md" "Zrób jądro i obraz, inaczej niczego nie zbuduje: docs/install.md"; fi
    [ -z "$(state_get enabled || true)" ] || line "See what root let in at the installation:  koval admin root" "Zobacz, co root wpuścił przy instalacji:  koval admin root"
}
finish() {
    head1 "Done" "Gotowe"
    local works try
    if [ $SERVER_FOUND = 0 ]; then
        printf '%s %s\n' "$(say "Works:        " "Działa:        ")" "$(say "the account step only; THE SERVER DOES NOT ANSWER" "tylko krok z kontem; SERWER NIE ODPOWIADA")"
        printf '%s %s\n' "$(say "Address:      " "Adres:         ")" "$BASE $(say "(silent)" "(milczy)")"
        printf '%s %s\n' "$(say "Try first:    " "Na początek:   ")" "sudo systemctl start koval && deploy/setup.sh --account"
        return 0
    fi
    works=$(say "KOVAL server, logins (identity provider)" "serwer KOVAL, logowanie (dostawca tożsamości)")
    if [ "$INSTALL" = existing ]; then works+=$(say ", builds as before" ", budowanie jak dotąd")
    elif can_build; then works+=$(say ", builds in the sandbox" ", budowanie w piaskownicy")
    else
        works+=$(say "; BUILDS DO NOT WORK YET (no kernel and images, see docs/install.md)" "; BUDOWANIE JESZCZE NIE DZIAŁA (brak jądra i obrazów, patrz docs/install.md)")
    fi
    if [ $SWITCH_LEFT = 1 ]; then try="deploy/setup.sh"
    elif [ $ACCOUNT_LEFT = 1 ]; then try="deploy/setup.sh --account"
    elif [ $LOGIN_LEFT = 1 ]; then try="koval login"
    elif ! { [ "$INSTALL" = existing ] || can_build; }; then try="koval job list"
    elif [ -n "$CLI" ] && "$CLI" build --help >/dev/null 2>&1; then try="koval build https://github.com/lz4/lz4 --ref HEAD --output wynik"
    else try="koval probe --save hw.json && koval plan https://github.com/lz4/lz4 --ref v1.10.0 --profile hw.json"; fi
    case ":$PATH:" in
        *":$HOME/.local/bin:"*) ;;
        *) [[ $CLI != "$HOME"/.local/bin/* ]] || out "(add ~/.local/bin to your PATH to type just 'koval')" "(dodaj ~/.local/bin do PATH, żeby wpisywać samo „koval”)" ;;
    esac
    printf '%s %s\n' "$(say "Works:        " "Działa:        ")" "$works"
    printf '%s %s\n' "$(say "Address:      " "Adres:         ")" "$BASE"
    printf '%s %s\n' "$(say "Try first:    " "Na początek:   ")" "$try"
    if [ "${BWRAP_LEFT:-0}" = 1 ]; then
        out "BUT: AppArmor refuses bwrap, so Rust projects will NOT build (deploy/setup.sh; unattended: apparmor=yes)." \
            "ALE: AppArmor odmawia bwrap, więc projekty w Ruscie się NIE zbudują (deploy/setup.sh; bez obsługi: apparmor=yes)."
    fi
    [ $MODE != account ] || return 0
    if [ -n "$PLUGINS_LEFT" ]; then
        out "BUT: these plugins are not in use:$PLUGINS_LEFT. The lines of that step say why (docs/install.md, Plugins of a release)." \
            "ALE: tych wtyczek serwer nie używa:$PLUGINS_LEFT. Dlaczego, mówią wiersze tamtego kroku (docs/install.md, Plugins of a release)."
        if [ "$INSTALL" != existing ] && [ -z "$ROOTFS$ROOTFS_C" ] && [ -z "$(state_get languages || true)" ]; then
            NO_LANGUAGE=1
            out "ERROR: NO LANGUAGE is switched on, so this server refuses every build." \
                "BŁĄD: ŻADEN JĘZYK nie jest włączony, więc ten serwer odmówi każdego budowania."
        fi
    fi
    if helper_old; then
        out "The helper koval-jail is another version than this checkout. When no build runs:  $(helper_command)" \
            "Pomocnik koval-jail jest w innej wersji niż ten katalog. Gdy nic się nie buduje:  $(helper_command)"
    fi
    find_keys
    case $KEYS in
        none) out "BUT: there are no signing keys: build results are NOT signed (deploy/setup.sh; unattended: signing_keys=yes)." \
                  "ALE: nie ma kluczy podpisu: wyniki NIE są podpisywane (deploy/setup.sh; bez obsługi: signing_keys=yes)." ;;
        off) out "BUT: no active pair of signing keys: build results are NOT signed (docs/provenance.md: provenance-keys rotate)." \
                 "ALE: nie ma aktywnej pary kluczy: wyniki NIE są podpisywane (docs/provenance.md: provenance-keys rotate)." ;;
        unknown) out "Cannot tell whether build results are signed: the server does not show its key list (later: deploy/setup.sh --check)." \
                     "Nie wiadomo, czy wyniki są podpisywane: serwer nie pokazuje listy kluczy (później: deploy/setup.sh --check)." ;;
    esac
}

# ---- the three ways in -------------------------------------------------------------------------------------
trap 'printf "\n" >&2; CURRENT_CMD=${CURRENT_CMD:-}; STEP_TITLE=${STEP_TITLE:-$(say "stopped by you" "przerwane przez Ciebie")}; fail 130' INT TERM
ACCOUNT_LEFT=0
LOGIN_LEFT=0
NO_LANGUAGE=0
SWITCH_LEFT=0
head1 "KOVAL installation" "Instalacja KOVAL-a"

if [ $MODE = account ]; then
    [ "$INSTALL" != new ] || die "no installation here; run deploy/setup.sh" "nie ma tu instalacji; uruchom deploy/setup.sh"
    out "Only the account. Nothing is installed or restarted." "Tylko konto. Niczego nie instaluję ani nie restartuję."
    DATA=${KOVAL_DATA_DIR:-${JAIL_DATA:-$(pick data_dir "$DATA_DEFAULT")}}
    find_images; find_binaries; find_cli
    [ $SERVER_FOUND = 1 ] || out "Note: the KOVAL server does not answer at $BASE (nor at the address your koval has). The account can
be made, but logging in has to wait. Start it (sudo systemctl start koval) or give listen= in an answers file." \
        "Uwaga: serwer KOVAL nie odpowiada pod $BASE (ani pod adresem zapisanym w Twoim kovalu). Konto mogę założyć,
ale logowanie musi poczekać. Uruchom go (sudo systemctl start koval) albo podaj listen= w pliku odpowiedzi."
    if kc_external; then
        out "Accounts are made at your identity provider ($(server_issuer))." "Konta tworzy się u Twojego dostawcy tożsamości ($(server_issuer))."
    elif ! keycloak_up && ! kc_installed && [ ! -e "$R$DATA/keycloak/keycloak.env" ]; then
        die "there is no Keycloak here yet; run deploy/setup.sh (without --account)" "nie ma tu jeszcze Keycloaka; uruchom deploy/setup.sh (bez --account)"
    else
        account_keycloak
    fi
    if [ $CLI_STATE != ok ] && ! cli_logs_in "$CLI_BIN" && ! have cargo; then
        out "No koval that can log in here: give cli_binary= in an answers file." "Nie ma tu kovala z logowaniem: podaj cli_binary= w pliku odpowiedzi."
    elif [ $CLI_STATE != ok ]; then
        STEPS=()
        cli_logs_in "$CLI_BIN" || ! have cargo || step "Build the koval command (downloads Rust libraries)" "Zbudowanie polecenia koval (pobiera biblioteki Rusta)" s_build
        step "Install the koval command for $OPERATOR" "Instalacja polecenia koval dla $OPERATOR" s_cli
        head1 "The koval command" "Polecenie koval"
        run_steps plan
        if [ "$YES" = 1 ] || confirm "Do this?" "Zrobić to?"; then run_steps run; fi
    fi
    client_setup
    first_admin
    first_computer
    finish
    [ $SERVER_FOUND = 0 ] || next_steps
    [ -z "$BACKUP_NOTE" ] || out "Saved before the change: $BACKUP_NOTE" "Kopia sprzed zmiany: $BACKUP_NOTE"
    exit 0
fi

if upgrading && [ "$INSTALL" != existing ]; then
    die "there is no finished installation to upgrade; run deploy/setup.sh" "nie ma tu gotowej instalacji do aktualizacji; uruchom deploy/setup.sh"
fi
head1 "What is here" "Co tu jest"
look
print_table
if [ $MODE = check ]; then
    admin_notes
    if [ $BLOCKERS = 0 ]; then out $'\nNothing stands in the way. Nothing was changed.' $'\nNic nie stoi na przeszkodzie. Niczego nie zmieniłem.'; exit 0; fi
    out $'\nSolve the lines marked STOPS first. Nothing was changed.' $'\nNajpierw rozwiąż wiersze oznaczone STOP. Niczego nie zmieniłem.'; exit 1
fi
[ $BLOCKERS = 0 ] || die "solve the lines marked STOPS, then run me again; nothing was changed" "rozwiąż wiersze oznaczone STOP i uruchom mnie ponownie; nic nie zmieniłem"

questions
if [ "$INSTALL" != existing ] && ! can_build; then
    out $'\nWithout a kernel and images the server installs, but cannot build. How to make them: docs/install.md.' \
        $'\nBez jądra i obrazów serwer się zainstaluje, ale nie będzie budować. Jak je zrobić: docs/install.md.'
fi
build_steps

head1 "The plan" "Plan"
if [ ${#STEPS[@]} -eq 0 ]; then
    out "Everything is installed; only the account and your koval are checked." "Wszystko jest zainstalowane; sprawdzę tylko konto i Twojego kovala."
else
    out "Lines with sudo run as root. Nothing has been changed yet." "Wiersze z sudo działają jako root. Jeszcze nic nie zmieniłem."
    run_steps plan
fi
if kc_external; then out "The server takes accounts from $(configured_issuer): that provider is not mine to change." \
    "Serwer bierze konta z $(configured_issuer): tego dostawcy nie ruszam."
elif [ $OWN = 1 ]; then out "Accounts and roles are made at $ISSUER. Then: logging your koval in." "Konta i role tworzy się u $ISSUER. Potem: zalogowanie Twojego kovala."
else out "Then: the first administrator (you), and logging your koval in." "Potem: pierwszy administrator (Ty) i zalogowanie Twojego kovala."; fi
if [ ${#LATE_STEPS[@]} -gt 0 ]; then
    out "After that, and only if an administrator has shown that they get in:" "Następnie, i tylko gdy administrator pokaże, że się dostanie:"
    FIRST_STEPS=("${STEPS[@]}"); STEPS=("${LATE_STEPS[@]}"); run_steps plan; STEPS=("${FIRST_STEPS[@]}")
fi
if [ "$YES" = 0 ]; then
    confirm $'\nDo it?' $'\nZrobić to?' || { out "Nothing was changed." "Niczego nie zmieniłem."; exit 0; }
fi

if [ ${#STEPS[@]} -gt 0 ]; then
    head1 "Doing it" "Robię"
    if [ ${#SUDO[@]} -gt 0 ] && [ "$YES" = 1 ] && ! sudo -n true 2>/dev/null; then
        die "unattended use needs sudo without a password; nothing was changed" "tryb bez obsługi wymaga sudo bez hasła; nic nie zmieniłem"
    fi
    run_steps run
fi

head1 "Check" "Sprawdzenie"
PHASE=run
STEP_TITLE=$(say check sprawdzenie)
[ "$INSTALL" = existing ] || wait_for server_up "the KOVAL server" "serwer KOVAL"
if ! no_keycloak_here; then
    wait_for keycloak_up Keycloak Keycloak
    account_keycloak
fi
if [ ${#LATE_STEPS[@]} -gt 0 ]; then
    find_cli
    if may_switch; then
        head1 "Switching to accounts" "Przełączenie na konta"
        STEPS=("${LATE_STEPS[@]}"); run_steps run
    else SWITCH_LEFT=1; fi
fi
[ $SWITCH_LEFT = 1 ] || wait_for server_up "the KOVAL server" "serwer KOVAL"
client_setup
if [ "$INSTALL" != existing ]; then
    STEP_TITLE=$(say "marking the installation complete" "oznaczenie instalacji jako skończonej")
    s_complete
fi
first_admin
first_computer
[ "$INSTALL" != existing ] || admin_notes
finish
if [ "$INSTALL" != existing ] || [ $PANEL_WANTED = 1 ]; then next_steps; fi
[ -z "$BACKUP_NOTE" ] || out "Saved before the change: $BACKUP_NOTE" "Kopia sprzed zmiany: $BACKUP_NOTE"
[ $NO_LANGUAGE = 0 ] || exit 1
