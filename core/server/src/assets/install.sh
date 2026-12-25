#!/bin/sh
set -e

# Configured variables replaced by the Koval server during serving:
# Values are rendered as single-quoted shell literals (already validated server-side).
# The script holds no secret. It asks for a one-time code (KOVAL_INSTALL_CODE without a terminal), or takes
# KOVAL_TOKEN, for automation: a short-lived access token of a service account.
SERVER_URL={{SERVER_URL}}
PROJECT={{PROJECT}}
REF={{REF}}
WHAT={{WHAT_JSON}}
TOKEN="${KOVAL_TOKEN:-}"
# not handed on to the programs run below
unset KOVAL_TOKEN

# Texts for people: English stands here, the translations are in core/server/lang/ and the server puts them in
# (docs/translations.md). The language is that of the system, or KOVAL_LANG.
KOVAL_L="${KOVAL_LANG:-${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}}"
KOVAL_L="${KOVAL_L%%[_.@-]*}"
translate() {
    T=$1
{{TRANSLATIONS}}
}
say() {
    translate "$1"
    shift
    # shellcheck disable=SC2059
    printf -- "$T\n" "$@"
}
warn() { say "$@" >&2; }
# A line that replaces itself in a terminal; elsewhere every new state is a line of its own.
LIVE=""
[ -t 1 ] && [ "${TERM:-dumb}" != "dumb" ] && LIVE="yes"

echo "======================================================"
say " Starting Koval Smart Installer for %s (%s)" "${PROJECT}" "${REF}"
echo "======================================================"

# 1. Detect architecture
OS=$(uname -s)
ARCH=$(uname -m)

if [ "$OS" != "Linux" ]; then
    warn "Error: Only Linux is supported at the moment."
    exit 1
fi

case "$ARCH" in
    x86_64)
        TARGET_ARCH="x86_64"
        ;;
    aarch64)
        TARGET_ARCH="aarch64"
        ;;
    i686)
        TARGET_ARCH="i686"
        ;;
    armv6l)
        TARGET_ARCH="armv6"
        ;;
    *)
        warn "Error: Unsupported architecture: %s" "${ARCH}"
        exit 1
        ;;
esac

# A 32-bit userland (also on a 64-bit CPU and kernel) needs 32-bit programs:
# neither "uname -m" nor the CPU flags show it, so the server is told.
TARGET_QUERY=""
if [ "$TARGET_ARCH" = "x86_64" ] || [ "$TARGET_ARCH" = "i686" ]; then
    USERLAND_BITS=$(getconf LONG_BIT 2>/dev/null || true)
    if [ -z "$USERLAND_BITS" ]; then
        # The class byte of an ELF program: 1 is 32-bit.
        case "$(od -An -tu1 -j4 -N1 /bin/sh 2>/dev/null | tr -d ' ')" in
            1) USERLAND_BITS=32 ;;
        esac
    fi
    if [ "$USERLAND_BITS" = "32" ]; then
        TARGET_ARCH="i686"
        TARGET_QUERY="&target=i686-unknown-linux-gnu"
    fi
fi

# >>> checksum
# The SHA-256 of a file, by the first program here that can compute it.
digest_with() {
    case "$1" in
        sha256sum) sha256sum < "$2" ;;
        shasum) shasum -a 256 < "$2" ;;
        openssl) openssl dgst -sha256 < "$2" | sed 's/^.*= *//' ;;
        busybox) busybox sha256sum < "$2" ;;
    esac 2>/dev/null
}
sha256_of() {
    for tool in sha256sum shasum openssl busybox; do
        command -v "$tool" >/dev/null 2>&1 || continue
        hex=$(digest_with "$tool" "$1") || continue
        hex=${hex%% *}
        case "$hex" in *[!0-9a-f]*) continue ;; esac
        [ "${#hex}" -eq 64 ] || continue
        printf '%s' "$hex"
        return 0
    done
    return 1
}
# <<< checksum
# Said before anything is measured or built, not after a long wait.
if [ "${KOVAL_ALLOW_NO_CHECKSUM:-}" != "1" ] && ! sha256_of /dev/null >/dev/null; then
    warn "Error: no program here can compute SHA-256 (tried sha256sum, shasum, openssl and busybox). Install one, or accept an unchecked download with KOVAL_ALLOW_NO_CHECKSUM=1."
    exit 1
fi

# Create a secure temp directory
TMP_DIR=$(mktemp -d -t koval-install-XXXXXX)
cleanup() {
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT

say "--> Downloading static hardware probe for %s..." "${TARGET_ARCH}"
PROBE_PATH="${TMP_DIR}/koval-probe"

# The server is asked at its own address only: a redirect ends the installer, so that the token and the
# program that is run here are those of this server.
HEADERS="${TMP_DIR}/headers"
ERRORS="${TMP_DIR}/errors"
NO_REDIRECT=""
SHOW_HEADERS=""
# Check if curl or wget is available
if command -v curl >/dev/null 2>&1; then
    CLIENT="curl"
elif command -v wget >/dev/null 2>&1; then
    CLIENT="wget"
    WGET_HELP=$(wget --help 2>&1 || true)
    case "$WGET_HELP" in
        *--max-redirect*) NO_REDIRECT="--max-redirect=0" ;;
    esac
    # Not every wget can show the headers of an answer (-S).
    if printf '%s\n' "$WGET_HELP" | grep -qE '^[[:space:]]+-S([[:space:]]|,)'; then SHOW_HEADERS="-S"; fi
else
    warn "Error: Neither curl nor wget was found. Please install one of them."
    exit 1
fi

# Stops the installer when the answer whose headers were kept is a redirect.
refuse_redirect() {
    grep -qE '^ *HTTP/[0-9.]+ +30[12378]' "$HEADERS" 2>/dev/null || return 0
    # The origin only: no user name, path or query of the other address.
    MOVED=$(tr -d '\r' < "$HEADERS" | sed -n 's|^ *[Ll]ocation: *\(https\{0,1\}://\)\([^/?#@ ]*@\)\{0,1\}\([][A-Za-z0-9.:_-]*\).*|\1\3|p' | sed -n 1p)
    warn "Error: the server answered with a redirect (to %s). The installer does not follow redirects, so nothing was installed. If http is sent on to https there, set KOVAL_PUBLIC_URL on the server to the https address and start the installer from that address." "${MOVED:-?}"
    exit 1
}

# The bearer goes to the program on its standard input (curl) or in a file that only this user can read (GNU
# wget): never on a command line, where "ps" shows it. BusyBox wget can take it no other way.
WITH_AUTH=""
WGET_CONFIG=""
case "${WGET_HELP:-}" in *--config*) WGET_CONFIG="${TMP_DIR}/auth" ;; esac
keep_token() {
    case "$TOKEN" in
        *[!A-Za-z0-9._~+/=-]*)
            warn "Error: KOVAL_TOKEN holds characters that no token has."
            exit 1
            ;;
    esac
    [ "$CLIENT" = "wget" ] || return 0
    if [ -n "$WGET_CONFIG" ]; then
        (umask 077; printf 'header = Authorization: Bearer %s\n' "$TOKEN" > "$WGET_CONFIG")
    else
        warn "Warning: with this wget other users of this computer can see the pass in the list of processes while the installer runs. With curl they cannot."
    fi
}

# ask FILE URL [options of the program]: the answer goes to FILE, what the program says to ERRORS.
ask() {
    OUT=$1
    URL=$2
    shift 2
    : > "$HEADERS"
    ASKED=0
    if [ "$CLIENT" = "curl" ] && [ -n "$WITH_AUTH" ]; then
        printf 'header = "Authorization: Bearer %s"\n' "$TOKEN" |
            curl -sSf -D "$HEADERS" -o "$OUT" -K - "$@" "$URL" 2>"$ERRORS" || ASKED=$?
    elif [ "$CLIENT" = "curl" ]; then
        curl -sSf -D "$HEADERS" -o "$OUT" "$@" "$URL" 2>"$ERRORS" || ASKED=$?
    else
        if [ -n "$WITH_AUTH" ] && [ -n "$WGET_CONFIG" ]; then
            set -- "$@" "--config=$WGET_CONFIG"
        elif [ -n "$WITH_AUTH" ]; then
            set -- "$@" "--header=Authorization: Bearer ${TOKEN}"
        fi
        # The headers of the answer go to standard error.
        # shellcheck disable=SC2086
        wget -q $SHOW_HEADERS $NO_REDIRECT -O "$OUT" "$@" "$URL" 2>"$HEADERS" || ASKED=$?
        grep -v '^ ' "$HEADERS" > "$ERRORS" || true
    fi
    refuse_redirect
    return "$ASKED"
}
# The same, and a failed request ends the installer.
fetch() {
    ask "$@" && return 0
    cat "$ERRORS" >&2
    exit 1
}

# The same two, signed in.
ask_signed() {
    WITH_AUTH="yes"
    SIGNED=0
    ask "$@" || SIGNED=$?
    WITH_AUTH=""
    return "$SIGNED"
}
fetch_signed() {
    ask_signed "$@" && return 0
    cat "$ERRORS" >&2
    pass_over
    exit 1
}
# Ends the installer when the server no longer takes the pass. Asking again would not help.
pass_over() {
    [ -n "$PAIRED" ] && grep -qE '^ *HTTP/[0-9.]+ +40[13]' "$HEADERS" 2>/dev/null || return 0
    warn "Error: the install pass is over (it lasts 60 minutes at most, and can be withdrawn). A build that has started goes on. Make a new code and run the installer again."
    exit 1
}

# The code is exchanged for a pass: one build of this project, nothing else.
exchange() {
    BODY="{\"code\":\"${CODE}\",${WHAT}}"
    HTTP=""
    if [ "$CLIENT" = "curl" ]; then
        ANSWER=$(printf '%s' "$BODY" | curl -sS -w '\n%{http_code}' -H "Content-Type: application/json" --data-binary @- "${SERVER_URL}/install-pass" 2>"$ERRORS") || { cat "$ERRORS" >&2; exit 1; }
        HTTP=$(printf '%s\n' "$ANSWER" | tail -n 1)
    else
        (umask 077; printf '%s' "$BODY" > "${TMP_DIR}/code")
        : > "$HEADERS"
        # shellcheck disable=SC2086
        if ANSWER=$(wget -q $SHOW_HEADERS $NO_REDIRECT -O - --post-file="${TMP_DIR}/code" --header="Content-Type: application/json" "${SERVER_URL}/install-pass" 2>"$HEADERS"); then
            HTTP=200
        else
            HTTP=$(sed -n 's|^ *HTTP/[0-9.]* *\([0-9][0-9][0-9]\).*|\1|p' "$HEADERS" | tail -n 1)
            [ -n "$HTTP" ] || HTTP=$(grep -o 'HTTP/1\.[01] [0-9][0-9][0-9]' "$HEADERS" | tail -n 1 | cut -d' ' -f2)
        fi
        rm -f "${TMP_DIR}/code"
        refuse_redirect
    fi
    BODY=""
    case "$HTTP" in
        200)
            TOKEN=$(printf '%s' "$ANSWER" | grep -o '"pass":"kip_[0-9a-f]*' | grep -o 'kip_[0-9a-f]*')
            MAKER=$(printf '%s' "$ANSWER" | grep -o '"maker":"[^"]*' | sed 's/^"maker":"//' | tr -d '\001-\037\177')
            ANSWER=""
            [ -n "$TOKEN" ] && return 0
            warn "Error: Unexpected answer from the server."
            exit 1
            ;;
        403) warn "The code is not valid." ;;
        429) warn "Too many tries; wait a minute." ;;
        *)
            warn "Error: Unexpected answer from the server."
            exit 1
            ;;
    esac
    return 1
}

PAIRED=""
if [ -z "$TOKEN" ]; then
    echo ""
    say "To install, a one-time code is needed."
    say "Server:  %s" "${SERVER_URL}"
    say "Project: %s (%s)" "${PROJECT}" "${REF}"
    say "Make the code on a device where you are signed in, in the KOVAL panel or with:"
    echo "  koval install-code ${PROJECT} --ref ${REF}"
    warn "Type this code only into an installer that you started yourself. Do not tell it to anybody, KOVAL never asks for it by phone or mail."
    case "$SERVER_URL" in
        https://*|http://127.0.0.1|http://127.0.0.1:*|http://localhost|http://localhost:*) ;;
        *) warn "Warning: %s is plain http: others on the network can read what is sent." "${SERVER_URL}" ;;
    esac
    GIVEN="${KOVAL_INSTALL_CODE:-}"
    unset KOVAL_INSTALL_CODE
    TTY=""
    if (: < /dev/tty) 2>/dev/null; then TTY="yes"; fi
    if [ -z "$GIVEN" ] && [ -z "$TTY" ]; then
        warn "Error: there is no terminal to type the code at. Give it in KOVAL_INSTALL_CODE, or a token in KOVAL_TOKEN."
        exit 1
    fi
    TRIES=0
    while :; do
        CODE="$GIVEN"
        if [ -z "$CODE" ]; then
            translate "Code: "
            printf '%s' "$T" > /dev/tty
            read -r CODE < /dev/tty || exit 1
        fi
        CODE=$(printf '%s' "$CODE" | tr -cd 'A-Za-z0-9')
        if exchange; then break; fi
        TRIES=$((TRIES + 1))
        if [ -n "$GIVEN" ] || [ "$TRIES" -ge 3 ]; then
            say "Make a new code: koval install-code %s --ref %s" "${PROJECT}" "${REF}"
            exit 1
        fi
    done
    CODE=""
    PAIRED="yes"
    say "The code was made by %s. The description of this computer (processor, memory, disks, graphics) goes to that account, and what you install is their build." "${MAKER}"
    if [ -z "$GIVEN" ]; then
        translate "Enter to go on, Ctrl+C to stop: "
        printf '%s' "$T" > /dev/tty
        read -r CHOICE < /dev/tty || exit 1
    fi
    GIVEN=""
fi
keep_token

fetch "$PROBE_PATH" "${SERVER_URL}/probe/static/${TARGET_ARCH}"

chmod +x "$PROBE_PATH"

# >>> probe level
# How long the hardware may be measured: quick (seconds), standard (about 30 s) or full (at most 5 minutes).
# KOVAL_PROBE_LEVEL (the user's machine, the user's choice) goes before what the author of the installer
# fixed with ?probe=. Without either the user is asked, when the server is set to and there is a terminal.
PROBE_LEVEL={{PROBE_LEVEL}}
PROBE_ASK={{PROBE_ASK}}
if [ -n "${KOVAL_PROBE_LEVEL:-}" ]; then
    PROBE_LEVEL="$KOVAL_PROBE_LEVEL"
elif [ -z "$PROBE_LEVEL" ] && [ "$PROBE_ASK" = "1" ] && (: < /dev/tty) 2>/dev/null; then
    {
        say "How long may this machine be measured for a better build?"
        say "  1) quick     a few seconds (default)"
        say "  2) standard  about 30 seconds"
        say "  3) full      at most 5 minutes"
        translate "Choice [1]: "
        printf '%s' "$T"
    } > /dev/tty
    read -r CHOICE < /dev/tty || CHOICE=""
    case "$CHOICE" in
        2|standard) PROBE_LEVEL="standard" ;;
        3|full) PROBE_LEVEL="full" ;;
    esac
fi
PROBE_LEVEL="${PROBE_LEVEL:-quick}"
case "$PROBE_LEVEL" in
    quick|standard|full) ;;
    *)
        warn "Error: KOVAL_PROBE_LEVEL must be quick, standard or full."
        exit 1
        ;;
esac
set -- --level "$PROBE_LEVEL"
# The result is kept on this machine, so that a long measurement is made once.
case "${XDG_CACHE_HOME:-}" in
    /*) set -- "$@" --cache "${XDG_CACHE_HOME}/koval/probe.json" ;;
    *)
        case "${HOME:-}" in
            /?*) set -- "$@" --cache "${HOME}/.cache/koval/probe.json" ;;
        esac
        ;;
esac
# <<< probe level

say "--> Profiling host hardware (%s)..." "${PROBE_LEVEL}"
# Run the probe and save the profile
PROFILE_PATH="${TMP_DIR}/profile.json"
if [ "$PROBE_LEVEL" != "quick" ]; then
    say "    Ctrl+C ends the longer measurements and continues with the quick ones."
    # The signal also reaches this shell: it must wait for the probe, not stop.
    trap : INT
fi
"$PROBE_PATH" "$@" > "$PROFILE_PATH"
trap - INT

# Send the profile to Koval server and get build status
say "--> Requesting optimal build from Koval Server..."
INSTALL_URL="${SERVER_URL}/forge/install?project={{PROJECT_Q}}&ref={{REF_Q}}${TARGET_QUERY}"
if [ "$CLIENT" = "curl" ]; then
    fetch_signed "${TMP_DIR}/response" "$INSTALL_URL" -X POST -H "Content-Type: application/json" -d @"$PROFILE_PATH"
else
    fetch_signed "${TMP_DIR}/response" "$INSTALL_URL" --post-file="$PROFILE_PATH" --header="Content-Type: application/json"
fi
RESPONSE=$(cat "${TMP_DIR}/response")

STATUS=$(echo "$RESPONSE" | grep -o '"status":"[^"]*' | grep -o '[^"]*$')

if [ "$STATUS" = "cached" ]; then
    DOWNLOAD_URL=$(echo "$RESPONSE" | grep -o '"download_url":"[^"]*' | grep -o '[^"]*$')
    EXPECTED_SHA=$(echo "$RESPONSE" | grep -o '"sha256":"[^"]*' | grep -o '[^"]*$' || true)
    say "--> Found optimized cached build!"
elif [ "$STATUS" = "building" ]; then
    JOB_ID=$(echo "$RESPONSE" | grep -o '"job_id":"[^"]*' | grep -o '[^"]*$')
    say "--> Build not cached. Enqueued build job: %s" "${JOB_ID}"
    say "--> Waiting for compilation to finish..."
    
    SPENT=0
    SHOWN=""
    MISSED=0
    while true; do
        sleep 2
        SPENT=$((SPENT + 2))
        ANSWERED="yes"
        if [ "$CLIENT" = "curl" ]; then
            ask_signed "${TMP_DIR}/status" "${SERVER_URL}/build/${JOB_ID}/status" --max-time 30 || ANSWERED=""
        else
            ask_signed "${TMP_DIR}/status" "${SERVER_URL}/build/${JOB_ID}/status" -T 30 || ANSWERED=""
        fi
        [ -n "$ANSWERED" ] || pass_over
        STATUS_RESP=$(cat "${TMP_DIR}/status" 2>/dev/null || true)
        # A server that is restarted does not answer for a while; its jobs stay. busybox wget cannot tell
        # that from a refusal, so every failed request is repeated and the last error is shown.
        if [ -z "$ANSWERED" ]; then
            MISSED=$((MISSED + 1))
            if [ "$SHOWN" = "live" ]; then printf '\r\033[K'; fi
            SHOWN=""
            if [ "$MISSED" -ge 60 ]; then
                cat "$ERRORS" >&2
                warn "Error: the status requests keep failing. The build job %s stays on the server; run the installer again later." "${JOB_ID}"
                exit 1
            fi
            if [ "$MISSED" -eq 1 ]; then
                warn "The status request failed; trying again, up to 60 times..."
            fi
            continue
        fi
        MISSED=0
        
        JOB_STATUS=$(echo "$STATUS_RESP" | grep -o '"status":"[^"]*' | grep -o '[^"]*$' || true)
        case "$JOB_STATUS" in
            queued|building) ;;
            *) if [ "$SHOWN" = "live" ]; then printf '\r\033[K'; fi ;;
        esac
        
        if [ "$JOB_STATUS" = "completed" ] || [ "$JOB_STATUS" = "done" ]; then
            DOWNLOAD_URL="/build/${JOB_ID}/binary"
            # Get expected SHA from status response
            EXPECTED_SHA=$(echo "$STATUS_RESP" | grep -o '"artifact_sha256":"[^"]*' | grep -o '[^"]*$' || true)
            GLIBC_REQUIRED=$(echo "$STATUS_RESP" | grep -o '"glibc_required":"[0-9.]*' | grep -o '[0-9.]*$' || true)
            say "--> Build completed successfully!"
            break
        elif [ "$JOB_STATUS" = "failed" ]; then
            warn "Error: Compilation job failed:"
            echo "$STATUS_RESP" | grep -o '"error_msg":"\(\\.\|[^"\\]\)*' | sed 's/^"error_msg":"//; s/\\n/ /g' | cut -c1-600 >&2
            exit 1
        elif [ "$JOB_STATUS" = "cancelled" ]; then
            warn "Error: The build job %s was cancelled." "${JOB_ID}"
            exit 1
        elif [ -z "$JOB_STATUS" ]; then
            warn "Error: Unexpected status response from server: %s" "${STATUS_RESP}"
            exit 1
        else
            translate "--> Build in progress"
            if [ -n "$LIVE" ]; then
                printf '\r\033[K%s... %d:%02d' "$T" $((SPENT / 60)) $((SPENT % 60))
                SHOWN="live"
            elif [ "$SHOWN" != "$JOB_STATUS" ]; then
                echo "$T..."
                SHOWN="$JOB_STATUS"
            fi
        fi
    done
else
    warn "Error: Unexpected response from server: %s" "${RESPONSE}"
    exit 1
fi

# A 32-bit result says which glibc it needs: refuse before installing
# anything that would not start here.
if [ -n "${GLIBC_REQUIRED:-}" ]; then
    GLIBC_HERE=$(getconf GNU_LIBC_VERSION 2>/dev/null | sed -n 's/^glibc //p' || true)
    if [ -z "$GLIBC_HERE" ]; then
        warn "Error: these programs need glibc %s or newer, and this system has no glibc." "${GLIBC_REQUIRED}"
        exit 1
    fi
    if [ "$(printf '%s\n%s\n' "$GLIBC_REQUIRED" "$GLIBC_HERE" | sort -V | head -n 1)" != "$GLIBC_REQUIRED" ]; then
        warn "Error: these programs need glibc %s or newer; this system has %s." "${GLIBC_REQUIRED}" "${GLIBC_HERE}"
        warn "Nothing was installed. 32-bit builds are made for Debian 12 (glibc 2.36) and newer."
        exit 1
    fi
fi

# Ensure DOWNLOAD_URL is full URL
case "$DOWNLOAD_URL" in
    http://*|https://*)
        FULL_DOWNLOAD_URL="$DOWNLOAD_URL"
        ;;
    *)
        FULL_DOWNLOAD_URL="${SERVER_URL}${DOWNLOAD_URL}"
        ;;
esac

say "--> Downloading optimized binary archive..."
BIN_PATH="${TMP_DIR}/archive.tar.gz"
fetch_signed "$BIN_PATH" "$FULL_DOWNLOAD_URL"

# The archive is compared with the SHA-256 the server states: always, unless the
# user has said that an unchecked download is acceptable.
case "${EXPECTED_SHA:-}" in
    *[!0-9a-f]*) EXPECTED_SHA="" ;;
esac
ACTUAL_SHA=$(sha256_of "$BIN_PATH") || ACTUAL_SHA=""
if [ -z "${EXPECTED_SHA:-}" ] || [ -z "$ACTUAL_SHA" ]; then
    if [ "${KOVAL_ALLOW_NO_CHECKSUM:-}" != "1" ]; then
        if [ -z "${EXPECTED_SHA:-}" ]; then
            warn "Error: the server stated no SHA-256 for this archive, so it cannot be compared. Nothing was installed. To accept that, set KOVAL_ALLOW_NO_CHECKSUM=1."
        else
            warn "Error: the SHA-256 of the downloaded file could not be computed. Nothing was installed. To accept that, set KOVAL_ALLOW_NO_CHECKSUM=1."
        fi
        exit 1
    fi
    warn "Warning: the checksum was NOT compared (KOVAL_ALLOW_NO_CHECKSUM=1)."
elif [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
    warn "Error: the downloaded file does not have the SHA-256 the server states. Nothing was installed."
    warn "Expected: %s" "${EXPECTED_SHA}"
    warn "Actual:   %s" "${ACTUAL_SHA}"
    exit 1
else
    say "--> The SHA-256 of the downloaded file equals the one the server states. This finds transfer damage, not who made the file."
fi

# The signed provenance of the archive is checked by an installed koval with the
# keys the user has pinned; this script has no verifier of its own.
KEYS_CONFIG="${KOVAL_CONFIG:-${HOME-.}/.config/koval/config.json}"
case "$KEYS_CONFIG" in
    */*) KEYS_FILE="${KEYS_CONFIG%/*}/trusted-keys.json" ;;
    *) KEYS_FILE="trusted-keys.json" ;;
esac
KEYS_PINNED=""
if [ -e "$KEYS_FILE" ] || [ -L "$KEYS_FILE" ]; then KEYS_PINNED="yes"; fi
SIGNATURE=""
if [ -n "$KEYS_PINNED" ] && command -v koval >/dev/null 2>&1; then
    say "--> Checking the signatures of the archive with koval and the keys in %s..." "${KEYS_FILE}"
    BUNDLE_PATH="${TMP_DIR}/provenance.json"
    BUNDLE_URL="${FULL_DOWNLOAD_URL%/binary}/provenance"
    GOT_BUNDLE="yes"
    ask_signed "$BUNDLE_PATH" "$BUNDLE_URL" || GOT_BUNDLE=""
    if [ -z "$GOT_BUNDLE" ]; then cat "$ERRORS" >&2; fi
    if [ -z "$GOT_BUNDLE" ]; then
        warn "Error: keys are pinned in %s, but the server gave no signed provenance for this build. Nothing was installed." "${KEYS_FILE}"
        if [ -n "${JOB_ID:-}" ]; then
            warn "To download it without that check: koval job download %s --allow-unsigned" "${JOB_ID}"
        fi
        exit 1
    fi
    # Standard input is this script when it is piped into sh: koval must not read it.
    if ! KOVAL_SERVER="$SERVER_URL" koval verify "$BIN_PATH" --bundle "$BUNDLE_PATH" </dev/null; then
        warn "Error: the signature check with koval did not succeed. Nothing was installed."
        exit 1
    fi
    SIGNATURE="verified"
    say "--> Signature verified: the archive matches the statement signed with the pinned keys. The project and commit named in it were not compared."
fi

# Unpacking: only files, directories and links between files of one directory.
# The archive is listed and judged first, unpacked into a new empty directory,
# then looked at again; nothing is installed before that.
check_listing() {
    LC_ALL=C tar -tzf "$BIN_PATH" > "${TMP_DIR}/names" 2> "${TMP_DIR}/tar-errors" || return 0
    LC_ALL=C tar -tvzf "$BIN_PATH" > "${TMP_DIR}/long" 2>> "${TMP_DIR}/tar-errors" || return 0
    # A warning means that tar would not take the archive as it is.
    [ ! -s "${TMP_DIR}/tar-errors" ] || return 0
    # One line of each listing per entry: the name, and its type and mode.
    LC_ALL=C awk '
        FILENAME == ARGV[1] { name[FNR] = $0; names = FNR; next }
        {
            long = FNR
            p = name[FNR]
            type = substr($0, 1, 1)
            if (p ~ /[^ -~]/ || p ~ /[\\>]/) why = "characters"
            else if (p ~ /^\// || p ~ /(^|\/)\.\.(\/|$)/) why = "path"
            else if (type != "-" && type != "d" && type != "l") why = (type == "h") ? "hard" : "type"
            else if (type == "-" && index($0, " -> ")) why = "hard"
            else if (type == "-" && substr($0, 2, 9) ~ /[sS]/) why = "setuid"
            else if (type == "d" && substr($0, 2, 3) !~ /^rw[xs]$/) why = "closed"
            if (why != "") exit
            gsub(/\/\/+/, "/", p)
            while (sub(/\/\.\//, "/", p)) { }
            while (sub(/^\.\//, "", p)) { }
            sub(/\/\.$/, "", p)
            sub(/\/$/, "", p)
            if (p != "" && p != ".") {
                if (p in seen) { why = "twice"; exit }
                seen[p] = 1
                if (type == "l") link[p] = 1
            }
        }
        END {
            if (why == "" && long != names) why = "lines"
            if (why == "") for (p in seen) {
                while (sub(/\/[^\/]*$/, "", p)) if (p in link) why = "through"
            }
            if (why == "") why = "ok"
            print why
        }
    ' "${TMP_DIR}/names" "${TMP_DIR}/long"
}
check_tree() {
    NEWLINE='
'
    # What cannot be walked through has not been looked at.
    find "$EXTRACT_DIR" > "${TMP_DIR}/tree" 2>/dev/null || { echo closed; return; }
    [ -z "$(find "$EXTRACT_DIR" -name "*${NEWLINE}*")" ] || { echo characters; return; }
    [ -z "$(find "$EXTRACT_DIR" ! -type f ! -type d ! -type l)" ] || { echo type; return; }
    find "$EXTRACT_DIR" -type l | while IFS= read -r link; do
        target=$(readlink "$link") || target=""
        case "$target" in
            ''|.|..|*/*) echo link; break ;;
        esac
        # Follows the whole chain, which cannot leave the directory.
        [ -f "$link" ] || { echo link; break; }
    done
}
why_refused() {
    case "$1" in
        characters)
            translate "a name in it has characters the installer does not accept"
            ;;
        path)
            translate "a name in it is an absolute path or contains .."
            ;;
        type)
            translate "it has an entry that is not a file, a directory or a link"
            ;;
        hard)
            translate "it has a hard link"
            ;;
        setuid)
            translate "it has a set-uid or set-gid file"
            ;;
        twice)
            translate "a name is in it twice"
            ;;
        through)
            translate "the path of an entry passes through a link"
            ;;
        link)
            translate "a link does not end at a file in its own directory"
            ;;
        closed)
            translate "it has a directory that its owner cannot read, write and enter"
            ;;
        unpack)
            translate "tar could not unpack it"
            ;;
        *)
            cat "${TMP_DIR}/tar-errors" >&2 2>/dev/null || true
            translate "tar cannot list it exactly"
            ;;
    esac
    warn "Error: the archive was not unpacked: %s. Nothing was installed." "$T"
    exit 1
}

say "--> Extracting archive..."
WHY=$(check_listing)
[ "$WHY" = "ok" ] || why_refused "$WHY"
EXTRACT_DIR="${TMP_DIR}/extracted"
mkdir "$EXTRACT_DIR"
tar -xzf "$BIN_PATH" -C "$EXTRACT_DIR" -o || why_refused unpack
WHY=$(check_tree)
[ -z "$WHY" ] || why_refused "$WHY"
chmod -R u+rwX,go-w "$EXTRACT_DIR"

# Ask user where to install
INSTALL_DIR=""
CONFIRM=""
echo ""
# With "curl ... | sh" standard input is this script, so the answer comes from
# the terminal; without one the default (no) applies.
if (: < /dev/tty) 2>/dev/null; then
    translate "Install for all users to /usr/local/bin (needs sudo)? [y/N]: "
    printf '%s' "$T"
    read -r CONFIRM < /dev/tty || CONFIRM=""
fi

USE_SUDO="false"
case "$CONFIRM" in
    [yYtT]*) CONFIRM="y" ;;
esac
if [ "$CONFIRM" = "y" ]; then
    INSTALL_DIR="/usr/local/bin"
    USE_SUDO="true"
else
    INSTALL_DIR="${HOME}/.local/bin"
    mkdir -p "$INSTALL_DIR"
fi

PROGRAMS=""
for f in "$EXTRACT_DIR"/*; do
    if [ -f "$f" ]; then
        fname=$(basename "$f")
        chmod +x "$f"
        if [ "$USE_SUDO" = "true" ]; then
            say "--> Installing %s to %s (using sudo)..." "${fname}" "${INSTALL_DIR}"
            sudo cp "$f" "${INSTALL_DIR}/${fname}"
        else
            say "--> Installing %s to %s..." "${fname}" "${INSTALL_DIR}"
            cp "$f" "${INSTALL_DIR}/${fname}"
        fi
        PROGRAMS="${PROGRAMS}${fname}
"
    fi
done

# Libraries, headers and pkg-config files, when the project installs any: they
# go next to the programs, into lib/, include/ and share/ of the same prefix.
PREFIX_DIR=$(dirname "$INSTALL_DIR")
as_user() {
    if [ "$USE_SUDO" = "true" ]; then sudo "$@"; else "$@"; fi
}
HAS_LIBS=""
for d in lib lib64 include share; do
    [ -d "$EXTRACT_DIR/$d" ] || continue
    HAS_LIBS="yes"
    say "--> Installing %s/ to %s/%s..." "${d}" "${PREFIX_DIR}" "${d}"
    # pkg-config files name the build prefix /usr: point them at this one.
    repl=$(printf '%s' "$PREFIX_DIR" | sed 's/[\\&|]/\\&/g')
    find "$EXTRACT_DIR/$d" -type f -path '*/pkgconfig/*.pc' | while IFS= read -r pc; do
        sed "s|=/usr/|=${repl}/|; s|=/usr\$|=${repl}|" "$pc" > "$pc.new" && mv "$pc.new" "$pc"
    done
    (cd "$EXTRACT_DIR" && find "$d" \( -type f -o -type l \)) | while IFS= read -r f; do
        as_user mkdir -p "$PREFIX_DIR/$(dirname "$f")"
        # Remove first: never write through a link that is already there.
        as_user rm -f "$PREFIX_DIR/$f"
        as_user cp -P "$EXTRACT_DIR/$f" "$PREFIX_DIR/$f"
    done
done
if [ -n "$HAS_LIBS" ]; then
    if [ "$USE_SUDO" = "true" ]; then
        if command -v ldconfig >/dev/null 2>&1; then sudo ldconfig || true; fi
    else
        say "--> Libraries are in %s/lib. A program that does not find them needs:" "${PREFIX_DIR}"
        echo "  export LD_LIBRARY_PATH=\"${PREFIX_DIR}/lib\""
        echo "  export PKG_CONFIG_PATH=\"${PREFIX_DIR}/lib/pkgconfig:${PREFIX_DIR}/share/pkgconfig\""
    fi
fi

# Check if INSTALL_DIR is in PATH
RUN_PREFIX=""
if [ "$USE_SUDO" = "false" ]; then
    case ":${PATH}:" in
        *:"${INSTALL_DIR}":*)
            ;;
        *)
            echo ""
            RUN_PREFIX="${INSTALL_DIR}/"
            say "The shell does not look for programs in %s yet. To run them by name, add this to ~/.bashrc or ~/.zshrc:" "${INSTALL_DIR}"
            echo "  export PATH=\"\$PATH:${INSTALL_DIR}\""
            ;;
    esac
fi

echo ""
FIRST=$(printf '%s' "$PROGRAMS" | head -n 1)
if [ -n "$FIRST" ]; then
    # "Ready" is said only for a verified result, as koval itself does.
    if [ "$SIGNATURE" = "verified" ]; then
        say "Ready, run it: %s" "${RUN_PREFIX}${FIRST}"
    else
        say "Program: %s" "${RUN_PREFIX}${FIRST}"
    fi
    printf '%s' "$PROGRAMS" | tail -n +2 | while IFS= read -r more; do
        echo "    ${RUN_PREFIX}${more}"
    done
else
    say "Installation complete!"
fi

if [ "$SIGNATURE" != "verified" ]; then
    echo ""
    if ! command -v koval >/dev/null 2>&1; then
        say "Signature NOT checked: the command koval is not installed here."
    else
        say "Signature NOT checked: no keys are pinned in %s." "${KEYS_FILE}"
    fi
    say "To check it: save the server's keys (%s/keys) as %s after comparing them with the operator, then sign in (koval login) and run:" "${SERVER_URL}" "${KEYS_FILE}"
    echo "  KOVAL_SERVER=${SERVER_URL} koval job download ${JOB_ID:-JOB_ID} --extract"
    if [ -n "$ACTUAL_SHA" ]; then
        say "The SHA-256 of the archive installed here: %s" "${ACTUAL_SHA}"
    fi
fi
