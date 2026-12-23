#!/bin/sh
set -e

# Configured variables replaced by the Koval server during serving:
# Values are rendered as single-quoted shell literals (already validated server-side).
# The token is preferably supplied by the caller via the KOVAL_TOKEN environment
# variable (curl ... | KOVAL_TOKEN=... sh) so it need not appear in URLs or logs;
# the value embedded from the ?token= query parameter is only a fallback.
SERVER_URL={{SERVER_URL}}
PROJECT={{PROJECT}}
REF={{REF}}
TOKEN="${KOVAL_TOKEN:-}"
if [ -z "$TOKEN" ]; then
    TOKEN={{TOKEN}}
fi

# Texts for people: English stands here, the translations are in server/lang/ and the server puts them in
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

# Create a secure temp directory
TMP_DIR=$(mktemp -d -t koval-install-XXXXXX)
cleanup() {
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT

say "--> Downloading static hardware probe for %s..." "${TARGET_ARCH}"
PROBE_PATH="${TMP_DIR}/koval-probe"

# Check if curl or wget is available
if command -v curl >/dev/null 2>&1; then
    curl -sSfL "${SERVER_URL}/probe/static/${TARGET_ARCH}" -o "$PROBE_PATH"
elif command -v wget >/dev/null 2>&1; then
    wget -qO "$PROBE_PATH" "${SERVER_URL}/probe/static/${TARGET_ARCH}"
else
    warn "Error: Neither curl nor wget was found. Please install one of them."
    exit 1
fi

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
if command -v curl >/dev/null 2>&1; then
    RESPONSE=$(curl -sSf -X POST \
        -H "Content-Type: application/json" \
        -H "Authorization: Bearer ${TOKEN}" \
        -d @"$PROFILE_PATH" \
        "${SERVER_URL}/forge/install?project={{PROJECT_Q}}&ref={{REF_Q}}${TARGET_QUERY}")
else
    RESPONSE=$(wget -qO- --post-file="$PROFILE_PATH" \
        --header="Content-Type: application/json" \
        --header="Authorization: Bearer ${TOKEN}" \
        "${SERVER_URL}/forge/install?project={{PROJECT_Q}}&ref={{REF_Q}}${TARGET_QUERY}")
fi

STATUS=$(echo "$RESPONSE" | grep -o '"status":"[^"]*' | grep -o '[^"]*$')

if [ "$STATUS" = "cached" ]; then
    DOWNLOAD_URL=$(echo "$RESPONSE" | grep -o '"download_url":"[^"]*' | grep -o '[^"]*$')
    EXPECTED_SHA=$(echo "$RESPONSE" | grep -o '"sha256":"[^"]*' | grep -o '[^"]*$')
    say "--> Found optimized cached build!"
elif [ "$STATUS" = "building" ]; then
    JOB_ID=$(echo "$RESPONSE" | grep -o '"job_id":"[^"]*' | grep -o '[^"]*$')
    say "--> Build not cached. Enqueued build job: %s" "${JOB_ID}"
    say "--> Waiting for compilation to finish..."
    
    SPENT=0
    SHOWN=""
    while true; do
        sleep 2
        SPENT=$((SPENT + 2))
        if command -v curl >/dev/null 2>&1; then
            STATUS_RESP=$(curl -sSf -H "Authorization: Bearer ${TOKEN}" "${SERVER_URL}/build/${JOB_ID}/status")
        else
            STATUS_RESP=$(wget -qO- --header="Authorization: Bearer ${TOKEN}" "${SERVER_URL}/build/${JOB_ID}/status")
        fi
        
        JOB_STATUS=$(echo "$STATUS_RESP" | grep -o '"status":"[^"]*' | grep -o '[^"]*$')
        case "$JOB_STATUS" in
            queued|building) ;;
            *) if [ "$SHOWN" = "live" ]; then printf '\r\033[K'; fi ;;
        esac
        
        if [ "$JOB_STATUS" = "completed" ] || [ "$JOB_STATUS" = "done" ]; then
            DOWNLOAD_URL="/build/${JOB_ID}/binary"
            # Get expected SHA from status response
            EXPECTED_SHA=$(echo "$STATUS_RESP" | grep -o '"artifact_sha256":"[^"]*' | grep -o '[^"]*$')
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
if command -v curl >/dev/null 2>&1; then
    curl -sSfL -H "Authorization: Bearer ${TOKEN}" "$FULL_DOWNLOAD_URL" -o "$BIN_PATH"
else
    wget -qO "$BIN_PATH" --header="Authorization: Bearer ${TOKEN}" "$FULL_DOWNLOAD_URL"
fi

# Verify SHA256 checksum if coreutils / sha256sum exists
if [ -n "$EXPECTED_SHA" ] && [ "$EXPECTED_SHA" != "null" ]; then
    if command -v sha256sum >/dev/null 2>&1; then
        say "--> Verifying checksum..."
        ACTUAL_SHA=$(sha256sum "$BIN_PATH" | awk '{print $1}')
        if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
            warn "Error: Checksum verification failed."
            warn "Expected: %s" "${EXPECTED_SHA}"
            warn "Actual:   %s" "${ACTUAL_SHA}"
            exit 1
        fi
        say "--> Checksum matches!"
    fi
fi

say "--> Extracting archive..."
EXTRACT_DIR="${TMP_DIR}/extracted"
mkdir -p "$EXTRACT_DIR"
tar -xzf "$BIN_PATH" -C "$EXTRACT_DIR"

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
    say "Ready, run it: %s" "${RUN_PREFIX}${FIRST}"
    printf '%s' "$PROGRAMS" | tail -n +2 | while IFS= read -r more; do
        echo "    ${RUN_PREFIX}${more}"
    done
else
    say "Installation complete!"
fi
