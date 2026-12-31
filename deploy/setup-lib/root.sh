#!/bin/bash
# The few things deploy/setup.sh does as root that no other script of deploy/ does. Run through sudo by the
# wizard, which shows each call in its plan first.
#   root.sh state <in-progress|complete> [key=value ...]   what the wizard was doing (no secrets)
#   root.sh env-set [--replace] <key=value> ...            settings of /etc/koval/server.env; an empty value replaces
#                                                          only an earlier template's C/C++ image name, no file there
#   root.sh env-get <key> ...                              the sign-in settings of server.env, as key=value lines
#   root.sh backup <data dir> <stamp> [--program]          settings and database, before a change; with --program also the
#                                                          server program and its units
#   root.sh restore <stamp>                                puts back such a copy as a whole; what is there now is kept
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
#   root.sh panel-programs <koval-panel> <oxiterm-cli>     can these two become the panel? changes nothing
#   root.sh panel-secret <client-secret|app-token|panel-key> < FILE  a secret of the panel, encrypted for this computer where
#                                                          systemd can do that; the same one again changes nothing
#   root.sh panel-client <client>                          does the installed server take sign-ins of this client as the panel's?
#   root.sh panel-answers <port>                           does the running panel answer, with the rules for its pages?
#   root.sh roles <issuer> <audience> <cli client> <panel client>
#                                                          the role file of a new installation; one that is there stays
#   root.sh roles-admin <person's number> [note]           one more administrator in "people" of that file
#   root.sh release <list> <folder> <plugin> ...           lets the publisher and these plugins of a release in; the list
#                                                          is copied to /etc/koval first, so that it is root's
#   root.sh state-set key=value ...                        changes these lines of setup.state
set -euo pipefail
umask 022
R=${KOVAL_SETUP_TEST_ROOT:-}   # tests only; sudo does not pass it on
ETC=$R/etc/koval
own() { [ "$(id -u)" -ne 0 ] || chown "$@"; }
say() {   # say <English> <Polish>
    case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in pl*|PL*) printf '%s\n' "$2" ;; *) printf '%s\n' "$1" ;; esac
}
as_service() {   # what touches the database does it as the service user: no file of root appears beside it
    if [ "$(id -u)" -ne 0 ]; then "$@"; else runuser -u koval -- "$@"; fi
}
# db_copy <from> <to>: SQLite's own backup, consistent while the server runs; then the copy is read and compared
db_copy() {
    as_service python3 -I -c 'import os, sqlite3, sys
src, dst = sys.argv[1:]
facts = lambda c: (c.execute("PRAGMA user_version").fetchone(), c.execute("SELECT count(*) FROM jobs").fetchone())
try:
    a = sqlite3.connect(src, timeout=30, isolation_level=None); b = sqlite3.connect(dst)
    a.execute("BEGIN"); want = facts(a); a.backup(b); b.close(); a.execute("COMMIT"); a.close()
    c = sqlite3.connect(dst); good = c.execute("PRAGMA integrity_check").fetchone() == ("ok",) and facts(c) == want; c.close()
    if not good: raise sqlite3.Error("the copy differs from the database, or the database is damaged")
    f = os.open(dst, os.O_RDONLY); os.fsync(f); os.close(f)
except (sqlite3.Error, OSError) as e:
    try: os.remove(dst)
    except OSError: pass
    sys.exit("%s -> %s: %s" % (src, dst, e))' "$1" "$2"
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
state-set)
    shift; f=$ETC/setup.state
    install -d -m 0755 "$ETC"; [ -e "$f" ] || : > "$f"
    { cat "$f"; printf '%s\n' "$@"; } | awk -F= '{ if (!($1 in v)) o[++n] = $1; v[$1] = $0 } END { for (i = 1; i <= n; i++) print v[o[i]] }' > "$f.new"
    chmod 0644 "$f.new"; mv -f -- "$f.new" "$f"
    ;;
release)
    list=$2 folder=$3; shift 3
    install -d -m 0755 "$ETC"
    python3 -I "$(dirname "$0")/plugins.py" choose "$list" "$@" > "$ETC/release.json.new"
    own root:root "$ETC/release.json.new"; chmod 0644 "$ETC/release.json.new"; mv -f -- "$ETC/release.json.new" "$ETC/release.json"
    server=$R/usr/local/lib/koval/koval-server rc=0
    "$server" admin release "$ETC/release.json" --from "$folder" || rc=$?
    # What is in use now, whatever was wished: somebody may have switched one off, and that stays.
    used=$(KOVAL_LANG=en "$server" admin plugin list | sed -n 's/^\([a-z][a-z0-9-]*\) [^ ]*  in use  sha384:.*/\1/p' | tr '\n' ' ') || used=""
    langs=$(python3 -I "$(dirname "$0")/plugins.py" list "$ETC/release.json" "$folder" |
        awk -F'\t' -v used=" $used" '$3 == "language" && index(used, " " $1 " ") { printf "%s%s", n++ ? " " : "", $1 }') || langs=""
    "$0" state-set "enabled=${used% }" "languages=$langs"
    exit $rc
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
        [[ $key =~ ^KOVAL_(AUTH_MODE|OIDC_ISSUER|OIDC_AUDIENCE|OIDC_CLI_CLIENT|PANEL_URL|FC_ROOTFS|FC_ROOTFS_C)$ ]] || { echo "not a setting this script reads" >&2; exit 2; }
        [ -r "$ETC/server.env" ] || continue
        printf '%s=%s\n' "$key" "$(sed -n "s/^$key=//p" "$ETC/server.env" | tail -n 1 | tr -d "\"' \t\r")"
    done
    ;;
backup)
    # With --program (install-service.sh, while the server is stopped) also the program and its units: a whole set, which
    # "restore" puts back together.
    data=$2 stamp=$3 whole=${4:-}
    to=$ETC/backup-$stamp dbto=$R$data/backup/$stamp
    [ ! -e "$to" ] && [ ! -e "$dbto" ] || { say "koval: a copy with the name $stamp is there already" "koval: kopia o nazwie $stamp już jest" >&2; exit 1; }
    undone() { local d; for d in "$to" "$dbto"; do [ ! -d "$d" ] || rm -r --one-file-system -- "$d"; done; }   # only the two made below
    trap undone EXIT
    install -d -m 0700 "$to"
    for f in server.env jail.conf roles.json panel.env setup.state; do
        [ ! -e "$ETC/$f" ] || cp -a -- "$ETC/$f" "$to/"
    done
    for f in koval.service koval.service.d/keycloak.conf koval-advisories.service koval-advisories.timer; do
        [ ! -e "$R/etc/systemd/system/$f" ] || cp -a -- "$R/etc/systemd/system/$f" "$to/"
    done
    if [ "$whole" = --program ]; then cp -a -- "$R/usr/local/lib/koval/koval-server" "$to/"; fi
    if [ -e "$R$data/db/koval.db" ]; then
        install -d -m 0755 "$R$data/backup"
        install -d -m 0700 "$dbto"; own koval:koval "$dbto"
        db_copy "$R$data/db/koval.db" "$dbto/koval.db" ||
            { say "koval: the database could not be saved (above)" "koval: nie udało się zapisać kopii bazy (wyżej)" >&2; exit 1; }
        printf 'data=%s\ndb=%s\n' "$data" "$data/backup/$stamp/koval.db" > "$to/set"
    fi
    trap - EXIT
    echo "settings saved in ${to#"$R"}"
    [ ! -e "$dbto" ] || echo "database saved in $data/backup/$stamp/koval.db"
    ;;
restore)
    stamp=${2:-}
    [[ $stamp =~ ^[0-9]{8}-[0-9]{6}(-[a-z0-9]+)?$ ]] && from=$ETC/backup-$stamp && [ -d "$from" ] || {
        say "koval: which copy? Those that hold everything:" "koval: którą kopię? Te, które mają wszystko:" >&2
        for f in "$ETC"/backup-*/koval-server; do [ ! -e "$f" ] || { f=${f%/koval-server}; echo "  ${f##*/backup-}"; }; done >&2; exit 2; }
    [ -e "$from/koval-server" ] && [ -e "$from/set" ] ||
        { say "koval: that copy holds no program or no database: it cannot be put back as a whole" "koval: ta kopia nie ma programu albo bazy: nie da się jej przywrócić w całości" >&2; exit 1; }
    data=$(sed -n 's/^data=//p' "$from/set") db=$(sed -n 's/^db=//p' "$from/set")
    [[ $data =~ ^/[A-Za-z0-9._/+-]*$ && $db =~ ^/[A-Za-z0-9._/+-]*$ ]] || { echo "koval: $from/set is damaged" >&2; exit 1; }
    live=$R$data/db now=$(date +%Y%m%d-%H%M%S)-after
    while [ -e "$R$data/backup/$now" ] || [ -e "$ETC/backup-$now" ]; do sleep 1; now=$(date +%Y%m%d-%H%M%S)-after; done
    aside=$R$data/backup/$now keep=$ETC/backup-$now
    # everything that can fail for want of room happens beside the files in use, and before the server is stopped
    trap 'as_service rm -f -- "$live/koval.db.back"; rm -f -- "$R/usr/local/lib/koval/koval-server.back"' EXIT
    as_service rm -f -- "$live/koval.db.back"
    db_copy "$R$db" "$live/koval.db.back" || { say "koval: the saved database cannot be used (above): nothing was changed" "koval: zapisanej bazy nie da się użyć (wyżej): nic nie zmieniłem" >&2; exit 1; }
    cp -a -- "$from/koval-server" "$R/usr/local/lib/koval/koval-server.back"
    systemctl stop koval.service
    # What is there now is kept as a set of its own: "restore" with its name goes forward again. The files beside the
    # database belong to it: a journal of the newer one must never meet the older one.
    install -d -m 0700 "$keep"
    for f in server.env roles.json setup.state; do [ ! -e "$ETC/$f" ] || cp -a -- "$ETC/$f" "$keep/"; done
    for f in koval.service koval-advisories.service koval-advisories.timer; do
        [ ! -e "$R/etc/systemd/system/$f" ] || cp -a -- "$R/etc/systemd/system/$f" "$keep/"; done
    printf 'data=%s\ndb=%s\n' "$data" "$data/backup/$now/koval.db" > "$keep/set"
    install -d -m 0755 "$R$data/backup"; install -d -m 0700 "$aside"; own koval:koval "$aside"
    for f in koval.db-journal koval.db-wal koval.db-shm koval.db; do [ ! -e "$live/$f" ] || as_service mv -- "$live/$f" "$aside/"; done
    as_service mv -- "$live/koval.db.back" "$live/koval.db"
    mv -- "$R/usr/local/lib/koval/koval-server" "$keep/koval-server"
    mv -- "$R/usr/local/lib/koval/koval-server.back" "$R/usr/local/lib/koval/koval-server"
    for f in server.env roles.json setup.state; do [ ! -e "$from/$f" ] || cp -a -- "$from/$f" "$ETC/"; done
    for f in koval.service koval-advisories.service koval-advisories.timer; do
        [ ! -e "$from/$f" ] || cp -a -- "$from/$f" "$R/etc/systemd/system/"; done
    systemctl daemon-reload
    systemctl start koval.service
    say "Put back: program, settings and database of $stamp. What was there until now is kept: root.sh restore $now goes forward again.
Builds, accounts, second factors and plugins since that copy are not in this database (docs/install.md, Upgrade)." \
        "Przywrócone: program, ustawienia i baza z $stamp. To, co było do teraz, zostaje: root.sh restore $now wraca do przodu.
Budowań, kont, drugich składników i wtyczek późniejszych niż ta kopia w tej bazie nie ma (docs/install.md, Upgrade)."
    [ ! -e "$ETC/panel/panel-key.pub" ] || say "The panel's own key may be unknown to this database. If the panel says it is no place for this:
    sudo /usr/local/lib/koval/koval-server admin panel key /etc/koval/panel/panel-key.pub" \
        "Ta baza może nie znać klucza panelu. Jeśli panel powie, że nie jest miejscem do tego:
    sudo /usr/local/lib/koval/koval-server admin panel key /etc/koval/panel/panel-key.pub"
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
panel-programs)
    panel=$2 oxiterm=$3
    # Asked by a sentence that is in the program, as with check-config: an older one would take the word for a mistake.
    grep -qaF "The settings of the panel are good." "$panel" ||
        { say "koval: $panel is not the koval-panel of this version" "koval: $panel to nie jest koval-panel z tej wersji" >&2; exit 1; }
    grep -qaF "Cross-Origin-Opener-Policy" "$oxiterm" && grep -qaF "frame-ancestors 'none'" "$oxiterm" || {
        say "koval: this OxiTerm ($oxiterm) is too old for the panel. Two things are missing: each tab of the browser must have a
sign-in of its own (in this version a link that somebody sends you can put you into THEIR session), and no other
page may show the panel inside itself. Take a newer OxiTerm. The KOVAL server works without the panel." \
            "koval: ten OxiTerm ($oxiterm) jest za stary na panel. Brakuje dwóch rzeczy: każda karta przeglądarki musi mieć własne
logowanie (w tej wersji link od kogoś obcego może wpuścić Cię do JEGO sesji), a żadna inna strona nie może pokazać
panelu wewnątrz siebie. Weź nowszego OxiTerma. Serwer KOVAL działa i bez panelu." >&2
        exit 1; }
    ;;
panel-secret)
    name=$2
    case $name in client-secret|app-token|panel-key) ;; *) echo "not a secret of the panel: $name" >&2; exit 2 ;; esac
    dir=$ETC/panel
    install -d -m 0755 "$ETC"; install -d -m 0700 "$dir"; own root:root "$dir"
    umask 077
    # /run is memory: the plain text never touches the disk when it can be encrypted
    tmp=$(mktemp -d "$([ -d "$R/run" ] && echo "$R/run" || echo "$dir")/koval-secret.XXXXXX"); trap 'rm -r -- "$tmp"' EXIT
    IFS= read -r -n 16385 secret || true   # the first line, never an argument of a program
    printf '%s' "${secret%$'\r'}" > "$tmp/plain"
    [ -s "$tmp/plain" ] && [ "${#secret}" -le 16384 ] ||
        { say "koval: no secret came for the panel" "koval: nie dostałem sekretu dla panelu" >&2; exit 1; }
    old() {
        if [ -e "$dir/$name.cred" ]; then systemd-creds decrypt --name="$name" "$dir/$name.cred" - 2>/dev/null
        elif [ -e "$dir/$name" ]; then cat "$dir/$name"; else return 1; fi
    }
    if old > "$tmp/old" && cmp -s "$tmp/old" "$tmp/plain"; then echo "panel: $name is the same as before"; exit 0; fi
    # What systemd says it can do counts only when it can also read it back.
    if command -v systemd-creds >/dev/null && systemd-creds encrypt --name="$name" "$tmp/plain" "$tmp/cred" 2>/dev/null &&
        systemd-creds decrypt --name="$name" "$tmp/cred" "$tmp/back" 2>/dev/null && cmp -s "$tmp/plain" "$tmp/back"; then
        install -m 0600 "$tmp/cred" "$dir/$name.cred.new"; mv -f -- "$dir/$name.cred.new" "$dir/$name.cred"; rm -f -- "$dir/$name"
        say "panel: $name stored, encrypted: only this computer can read it (a copy of the file elsewhere is worth nothing)" \
            "panel: $name zapisany i zaszyfrowany: odczyta go tylko ten komputer (kopia pliku gdzie indziej nic nie daje)"
    else
        install -m 0600 "$tmp/plain" "$dir/$name.new"; mv -f -- "$dir/$name.new" "$dir/$name"; rm -f -- "$dir/$name.cred"
        say "panel: $name stored in $dir/$name, readable by root alone, but NOT encrypted: this systemd cannot do it. Backups of /etc hold it as it is." \
            "panel: $name zapisany w $dir/$name, czytelny tylko dla roota, ale NIE zaszyfrowany: ten systemd tego nie umie. Kopie /etc zawierają go wprost."
    fi
    : > "$dir/.new"   # install-panel.sh starts the panel again
    ;;
panel-client)
    env_of() { [ ! -r "$ETC/server.env" ] || sed -n "s/^$1=//p" "$ETC/server.env" | tail -n 1 | tr -d "\"' \t\r"; }
    map=$(env_of KOVAL_ROLE_MAP); clients=$(env_of KOVAL_OIDC_CLIENTS); cli=$(env_of KOVAL_OIDC_CLI_CLIENT)
    if [ -z "$map" ]; then
        # without a role file only a client with this very name is the panel, and only when it is let in
        [ "$2" != koval-panel ] || [[ ",${clients:-${cli:-koval-cli},koval-panel}," != *",koval-panel,"* ]] || exit 0
        say "koval: this server would refuse the panel's sign-ins: without a role file it takes only a client named koval-panel, and not when
KOVAL_OIDC_CLIENTS leaves it out. For $2: a role file (docs/roles.md), with KOVAL_ROLE_MAP in /etc/koval/server.env." \
            "koval: ten serwer odrzucałby logowania z panelu: bez pliku ról przyjmuje tylko klienta o nazwie koval-panel, i nie wtedy, gdy
KOVAL_OIDC_CLIENTS go pomija. Dla $2: plik ról (docs/roles.md) i KOVAL_ROLE_MAP w /etc/koval/server.env." >&2
        exit 1
    fi
    rc=0; python3 -I - "$R$map" "$2" <<'PY' || rc=$?
import json, sys
c = json.load(open(sys.argv[1], encoding="utf-8"))["providers"][0]["clients"].get("koval-panel")
sys.exit(3 if c is None or c.get("id", "koval-panel") != sys.argv[2] else 0 if c.get("protected_place") is True and "koval-admin" in c.get("ceiling", []) else 4)
PY
    [ $rc != 0 ] || exit 0
    id=""; [ "$2" = koval-panel ] || id="\"id\": \"$2\", "
    line="\"koval-panel\": {$id\"ceiling\": [\"koval-admin\"], \"protected_place\": true}"
    case $rc in
        3) say "koval: the role file $map does not name the panel's client $2, so the server would refuse its sign-ins. Put this into \"clients\":
    $line
then: sudo systemctl reload koval" "koval: plik ról $map nie wymienia klienta panelu $2, więc serwer odrzucałby logowania. Wpisz to w \"clients\":
    $line
potem: sudo systemctl reload koval" >&2; exit 1 ;;
        4) say "Note: in the role file $map the panel is no place for an administrator's work. If it shall be:
    $line" "Uwaga: w pliku ról $map panel nie jest miejscem do pracy administratora. Jeśli ma być:
    $line" ;;
        *) say "koval: the role file $map cannot be read" "koval: nie da się odczytać pliku ról $map" >&2; exit 1 ;;
    esac
    ;;
panel-answers)
    port=$2 i=0 head=""
    until head=$(curl -s --max-time 5 -D - -o /dev/null "http://127.0.0.1:$port/" | tr -d '\r') && [ -n "$head" ]; do
        i=$((i + 1)); [ $i -lt "${KOVAL_PANEL_TRIES:-20}" ] ||
            { say "nothing answers at http://127.0.0.1:$port/" "nic nie odpowiada pod http://127.0.0.1:$port/" >&2; exit 1; }
        sleep 1
    done
    want() { grep -qi -- "$1" <<< "$head" || { say "the page came without the rule: $2" "strona przyszła bez reguły: $2" >&2; exit 1; }; }
    want '^HTTP/[0-9.]* 200' "200 OK"
    want '^cross-origin-opener-policy: same-origin$' "Cross-Origin-Opener-Policy: same-origin"
    want "^content-security-policy:.*frame-ancestors 'none'" "frame-ancestors 'none'"
    want '^x-frame-options: DENY$' "X-Frame-Options: DENY"
    want '^cache-control: no-store$' "Cache-Control: no-store"
    ;;
roles)
    f=$ETC/roles.json
    for v in "${@:2}"; do [[ $v =~ ^[A-Za-z0-9._~:/%-]+$ ]] || { echo "odd value: $v" >&2; exit 2; }; done
    [ $# -eq 5 ] || { echo "usage: root.sh roles <issuer> <audience> <cli client> <panel client>" >&2; exit 2; }
    # what an interrupted run has made and nobody has touched may be made anew, for another provider for example
    made=$(cat "$ETC/.roles-made" 2>/dev/null || true)
    if [ -e "$f" ] && [ "$(sha256sum < "$f")" != "$made" ]; then say "roles.json is there already, left as it is" "roles.json już jest, zostawiam bez zmian"; exit 0; fi
    install -d -m 0755 "$ETC"
    python3 -I - "$@" > "$f.new" <<'PY'
import json, sys
issuer, audience, cli, panel = sys.argv[2:]
def client(name, given):   # "id" only where the provider calls it otherwise
    return dict({"id": given} if given != name else {}, ceiling=["koval-admin"], protected_place=True)
print(json.dumps({"schema": 1, "roles": {}, "providers": [{
    "issuer": issuer, "audience": audience, "sign_in_algs": ["ES384"], "token": "access",
    "roles_at": ["resource_access", "koval-api", "roles"], "client_at": ["azp"], "subject_at": ["sub"],
    "map": [{"provider_role": r, "koval_roles": [r]} for r in ("koval-read", "koval-build", "koval-admin")],
    "people": [], "clients": {"koval-cli": client("koval-cli", cli), "koval-panel": client("koval-panel", panel)},
    "services": []}]}, indent=2, ensure_ascii=False))
PY
    sha256sum < "$f.new" > "$ETC/.roles-made"
    own root:koval "$f.new"; chmod 0640 "$f.new"; mv -f -- "$f.new" "$f"
    say "roles.json written: who may do what (docs/roles.md)" "roles.json zapisany: kto co może (docs/roles.md)"
    ;;
roles-admin)
    f=$ETC/roles.json
    [ -f "$f" ] || { say "there is no $f" "nie ma $f" >&2; exit 1; }
    python3 -I - "$f" "$2" "${3:-}" > "$f.new" <<'PY'
import json, sys
path, number, note = sys.argv[1:]
if not number or number != number.strip() or len(number) > 255 or not number.isprintable():
    sys.exit("koval: that is no number of a person")
data = json.load(open(path, encoding="utf-8"))
people = data["providers"][0].setdefault("people", [])
for line in people:
    if line.get("subject") == number:
        if "koval-admin" not in line["koval_roles"]:
            line["koval_roles"].append("koval-admin")
        break
else:
    people.append(dict({"subject": number, "koval_roles": ["koval-admin"]}, **({"note": note[:200]} if note.isprintable() and note else {})))
print(json.dumps(data, indent=2, ensure_ascii=False))
PY
    own root:koval "$f.new"; chmod 0640 "$f.new"
    server=$R/usr/local/lib/koval/koval-server
    if [ -x "$server" ]; then
        as=(); [ "$(id -u)" -ne 0 ] || as=(runuser -u koval --)
        "${as[@]}" env KOVAL_ROLE_MAP="$f" "$server" admin roles check "$f.new" > /dev/null ||
            { say "koval: the server would not take that line: nothing was changed" "koval: serwer nie przyjąłby tego wiersza: nic nie zmieniłem" >&2; rm -f -- "$f.new"; exit 1; }
    fi
    if cmp -s "$f" "$f.new"; then rm -f -- "$f.new"; say "this person is an administrator there already" "ta osoba jest tam już administratorem"; exit 0; fi
    cp -p -- "$f" "$f.before"; mv -f -- "$f.new" "$f"
    # the server says in its log why it does not take a file, and keeps the roles of before
    systemctl reload koval.service
    say "added to roles.json (the file of before: $f.before)" "dopisane do roles.json (poprzedni plik: $f.before)"
    ;;
*)
    echo "usage: see the head of $0" >&2; exit 2 ;;
esac
