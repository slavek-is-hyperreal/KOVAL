#!/bin/bash
# The few things deploy/setup.sh does as root that no other script of deploy/ does. Run through sudo by the
# wizard, which shows each call in its plan first.
#   root.sh state <in-progress|complete> [key=value ...]   what the wizard was doing (no secrets)
#   root.sh env-set [--replace] <key=value> ...            settings of /etc/koval/server.env; an empty value replaces
#                                                          only an earlier template's C/C++ image name, no file there
#   root.sh env-get <key> ...                              the sign-in settings of server.env, as key=value lines
#   root.sh backup <data dir> <stamp>                      settings and database, before a change
#   root.sh copy-toolchain <dir> <destination>             Rust toolchain the service user can read
#   root.sh copy-images <destination> <file> ...           guest kernel and root filesystems
#   root.sh check-config <binary> --file <settings file>   would this NEW server program start with these settings?
#   root.sh check-config <binary> --data <dir> [key=value ...]   the template, server.env and these, in that order
#                                                          asked as the service user; nothing is changed
#   root.sh keys <data dir>                                keys that sign build results, made by the server's own
#                                                          command as the service user; existing ones stay
#   root.sh apparmor-bwrap                                 the distribution's AppArmor profile for bwrap, loaded;
#                                                          without the file here, that one file is taken out of the
#                                                          package apparmor-profiles, which is not installed
set -euo pipefail
umask 022
R=${KOVAL_SETUP_TEST_ROOT:-}   # tests only; sudo does not pass it on
ETC=$R/etc/koval
own() { [ "$(id -u)" -ne 0 ] || chown "$@"; }
say() {   # say <English> <Polish>
    case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in pl*|PL*) printf '%s\n' "$2" ;; *) printf '%s\n' "$1" ;; esac
}
leftover() {   # leftover <file> <key>: the value is what install-service.sh once took from an earlier template, and no file is there
    local v; v=$(sed -n "s/^$2=//p" "$1" | tail -n 1)
    [[ $v == */koval-c-trixie.squashfs ]] && [ ! -f "$R$v" ]
}

case "${1:-}" in
state)
    status=$2; shift 2
    install -d -m 0755 "$ETC"
    { echo "status=$status"; printf '%s\n' "$@"; } > "$ETC/setup.state.new"
    chmod 0644 "$ETC/setup.state.new"; mv -f -- "$ETC/setup.state.new" "$ETC/setup.state"
    ;;
env-set)
    shift; replace=0
    [ "${1:-}" != --replace ] || { replace=1; shift; }
    f=$ETC/server.env
    install -d -m 0755 "$ETC"
    if [ ! -e "$f" ]; then
        (umask 027; : > "$f")
        own "root:koval" "$f"; chmod 0640 "$f"
    fi
    for kv in "$@"; do
        [[ $kv =~ ^[A-Z][A-Z0-9_]*=[^\|\&\\[:cntrl:]]*$ ]] || { echo "not a setting this script writes: ${kv%%=*}" >&2; exit 2; }
    done
    for kv in "$@"; do
        key=${kv%%=*}
        if ! grep -q "^${key}=" "$f"; then
            printf '%s\n' "$kv" >> "$f"; echo "server.env: added $key"
        elif grep -qxF -- "$kv" "$f"; then
            :
        elif [ "$replace" = 1 ] && { [ -n "${kv#*=}" ] || leftover "$f" "$key"; }; then
            sed -i "s|^${key}=.*|${kv}|" "$f"; echo "server.env: set $key"
        else
            echo "server.env: $key is already set, left as it is"
            v=$(sed -n "s/^${key}=//p" "$f" | tail -n 1)
            if [ -z "${kv#*=}" ] && [ -n "$v" ] && [ ! -f "$R$v" ]; then   # install-service.sh, which warns, may not run
                case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in
                    pl*|PL*) echo "UWAGA: server.env: $key wskazuje na plik, którego nie ma: $v. Serwer odrzuca każde zadanie, dopóki tego nie poprawisz." ;;
                    *) echo "WARNING: server.env: $key names no file: $v. The server refuses every job until this is repaired." ;;
                esac >&2
            fi
        fi
    done
    ;;
env-get)
    shift
    for key in "$@"; do
        [[ $key =~ ^KOVAL_(AUTH_MODE|OIDC_ISSUER|OIDC_AUDIENCE|OIDC_CLI_CLIENT)$ ]] || { echo "not a setting this script reads" >&2; exit 2; }
        [ -r "$ETC/server.env" ] || continue
        printf '%s=%s\n' "$key" "$(sed -n "s/^$key=//p" "$ETC/server.env" | tail -n 1 | tr -d "\"' \t\r")"
    done
    ;;
backup)
    data=$2; stamp=$3
    to=$ETC/backup-$stamp
    install -d -m 0700 "$to"
    for f in "$ETC/server.env" "$ETC/jail.conf" "$R/etc/systemd/system/koval.service" \
             "$R/etc/systemd/system/koval.service.d/keycloak.conf"; do
        [ ! -e "$f" ] || cp -a -- "$f" "$to/"
    done
    echo "settings saved in ${to#"$R"}"
    if [ -e "$R$data/db/koval.db" ]; then
        dbto=$R$data/backup/$stamp
        install -d -m 0755 "$R$data/backup"
        install -d -m 0700 "$dbto"; own koval:koval "$dbto"
        # SQLite's own backup, as the service user: consistent while the server runs, and no root-owned files
        # appear beside the database.
        as=(); [ "$(id -u)" -ne 0 ] || as=(runuser -u koval --)
        "${as[@]}" python3 -I -c 'import sqlite3, sys
a = sqlite3.connect(sys.argv[1], timeout=30); b = sqlite3.connect(sys.argv[2]); a.backup(b); b.close(); a.close()' \
            "$R$data/db/koval.db" "$dbto/koval.db"
        echo "database saved in $data/backup/$stamp/koval.db"
    fi
    ;;
copy-toolchain)
    src=$2; dst=$R$3
    [ -x "$src/bin/cargo" ] || { echo "no cargo in $src" >&2; exit 1; }
    [ ! -x "$dst/bin/cargo" ] || { echo "$3 is already there"; exit 0; }
    [ ! -e "$dst" ] || { echo "$3 exists but has no cargo; look at it and remove it" >&2; exit 1; }
    install -d -m 0755 "$(dirname "$dst")"
    [ ! -e "$dst.partial" ] || rm -r --one-file-system -- "$dst.partial"   # left by an interrupted run
    cp -a -- "$src" "$dst.partial"
    own -R root:root "$dst.partial"; chmod -R a+rX,go-w "$dst.partial"
    mv -- "$dst.partial" "$dst"
    ;;
copy-images)
    dst=$R$2; shift 2
    install -d -m 0755 "$dst"
    for f in "$@"; do
        to=$dst/$(basename "$f")
        if [ -e "$to" ]; then echo "$(basename "$f") is already there"; continue; fi
        cp -- "$f" "$to.partial"; chmod 0644 "$to.partial"; mv -f -- "$to.partial" "$to"
    done
    ;;
check-config)
    new=$2; shift 2
    [ -f "$new" ] || { echo "no server program at $new" >&2; exit 1; }
    # Only a program that knows the word is asked: an older one takes it for a start. These words are in it
    # exactly when it does (core/server/src/admin.rs).
    if ! grep -qaF "The settings are good." "$new"; then
        say "cannot check the settings beforehand: this server program is too old for --check-config" \
            "nie mogę zawczasu sprawdzić ustawień: ten program serwera jest za stary na --check-config"
        exit 0
    fi
    files=(); extra=()
    case ${1:-} in
        --file) files=("$2") ;;
        --data) data=$2; shift 2
            template=$(mktemp); sed -e "s|@DATA@|$data|g" -e '/@[A-Z]*@/d' "$(dirname "$0")/../systemd/server.env.example" > "$template"
            files=("$template" "$ETC/server.env"); extra=("$@") ;;
        *) echo "usage: root.sh check-config <binary> --file F | --data DIR [key=value ...]" >&2; exit 2 ;;
    esac
    # a copy in a directory of root's: the service user may not be able to read where it was built
    install -d -m 0755 "$R/usr/local/lib/koval"
    tmp=$(mktemp -d "$R/usr/local/lib/koval/.check.XXXXXX")
    trap 'rm -r -- "$tmp"; [ -z "${template:-}" ] || rm -f -- "$template"' EXIT
    chmod 0755 "$tmp"; install -m 0755 "$new" "$tmp/koval-server"
    as=(); [ "$(id -u)" -ne 0 ] || as=(runuser -u koval --)
    rc=0
    (
        for k in $(compgen -e); do [[ $k != KOVAL_* ]] || unset "$k"; done   # only what the service will have
        set_one() {   # KEY=VALUE, as systemd reads a line of an EnvironmentFile (quotes around the value dropped)
            local k=${1%%=*} v=${1#*=}
            [[ $1 == *=* && $k =~ ^[A-Za-z_][A-Za-z0-9_]*$ && $k != PATH ]] || return 0
            v=${v%"${v##*[![:space:]]}"}
            case $v in \"*\") v=${v#\"}; v=${v%\"} ;; \'*\') v=${v#\'}; v=${v%\'} ;; esac
            export "$k=$v"
        }
        for f in "${files[@]}"; do
            [ -f "$f" ] || continue
            while IFS= read -r line || [ -n "$line" ]; do set_one "$line"; done < "$f"
        done
        for kv in ${extra[@]+"${extra[@]}"}; do set_one "$kv"; done
        cd /
        exec timeout 60 "${as[@]}" "$tmp/koval-server" --check-config
    ) || rc=$?
    if [ $rc != 0 ]; then
        say "koval: the new server program does not take these settings (above; exit status $rc): nothing was changed." \
            "koval: nowy program serwera nie przyjmuje tych ustawień (wyżej; kod wyjścia $rc): nic nie zmieniłem." >&2
        exit 1
    fi
    ;;
keys)
    data=$2
    setting() { [ ! -r "$ETC/server.env" ] || sed -n "s/^$1=//p" "$ETC/server.env" | tail -n 1 | tr -d "\"' \t\r"; }
    under() { case $1 in /*) echo "$R$1" ;; *) echo "$R$data/$1" ;; esac; }   # relative to the service's directory
    db=$(setting KOVAL_DB); dir=$(setting KOVAL_PROVENANCE_KEYS_DIR)
    env=("KOVAL_DB=$(under "${db:-$data/db/koval.db}")")
    [ -z "$dir" ] || env+=("KOVAL_PROVENANCE_KEYS_DIR=$(under "$dir")")
    # as the service user: the files are then its own, mode 0600 in a directory of mode 0700, and nobody else's
    as=(); [ "$(id -u)" -ne 0 ] || as=(runuser -u koval --)
    keys() { "${as[@]}" env "${env[@]}" "$R/usr/local/lib/koval/koval-server" admin provenance-keys "$@"; }
    cd "$R$data"
    list=$(keys list)
    if [ -z "$list" ]; then keys generate; exit; fi
    say "keys are there already, left as they are:" "klucze już są, zostawiam je bez zmian:"
    printf '%s\n' "$list"
    grep -q '^active' <<< "$list" || say "none of them is active: see docs/provenance.md, then: server admin provenance-keys rotate" \
        "żaden nie jest aktywny: zobacz docs/provenance.md, potem: server admin provenance-keys rotate"
    ;;
apparmor-bwrap)
    name=bwrap-userns-restrict; dir=$R/etc/apparmor.d; to=$dir/$name
    [ ! -e "$dir/disable/$name" ] || { say "$name was switched off ($dir/disable/$name): left that way" \
        "$name ktoś wyłączył ($dir/disable/$name): zostawiam wyłączony" >&2; exit 1; }
    if [ ! -e "$to" ]; then
        src=$R/usr/share/apparmor/extra-profiles/$name
        if [ ! -f "$src" ]; then
            # installing the package would bring its other profiles too: only this file is taken out of it
            tmp=$(mktemp -d); trap 'rm -r -- "$tmp"' EXIT
            (cd "$tmp" && apt-get download apparmor-profiles && dpkg-deb -x apparmor-profiles_*.deb x)
            src=$tmp/x/usr/share/apparmor/extra-profiles/$name
            [ -f "$src" ] || { say "the package apparmor-profiles of this system holds no $name" \
                "pakiet apparmor-profiles tego systemu nie zawiera $name" >&2; exit 1; }
        fi
        install -m 0644 "$src" "$to"
    fi
    apparmor_parser -r -W "$to"
    say "AppArmor: $name loaded (/etc/apparmor.d/$name)" "AppArmor: załadowany $name (/etc/apparmor.d/$name)"
    ;;
*)
    echo "usage: see the head of $0" >&2; exit 2 ;;
esac
