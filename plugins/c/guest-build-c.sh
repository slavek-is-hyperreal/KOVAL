#!/bin/bash
# Runs inside the build microVM for the C/C++ backend (started by
# guest-init.sh via /run/ctl/cmd, or as /koval/build.sh by the plugin's own
# program, which puts the same files into the folder KOVAL_CTL). Same contract as
# guest-build-rust.sh: every input is a NUL-separated file, no value is
# ever parsed by a shell (no eval, no word splitting of inputs):
#   /run/ctl/env      KEY=VALUE\0...   environment (CC, CXX, CFLAGS, CXXFLAGS, LDFLAGS, ...)
#   /run/ctl/args     system\0arg\0... system is one of: cmake, autotools, make,
#                     meson; the args are those of the configure step (-D
#                     definitions for cmake and meson, options for
#                     ./configure), then optionally
#                     --koval-make-- and the variables and goals of make (the
#                     host validates all of them)
#   /run/ctl/collect  mode\0name\0...  mode "single" (installed bin/<name>, or
#                     several names joined with commas) or "multi"
# The checkout is at /run/in/src (read-write copy), the project in its root or
# in KOVAL_SOURCE_DIR (set and checked by the host), server files at /run/in/meta.
# The build tree is /run/in/build, the install staging tree /run/in/stage.
# There is no network: dependencies are in the source, or the host fetched what
# [[fetch]] names into /run/in/fetched/<name> (KOVAL_FETCHED_DIR; CMake is told
# by the arguments the host puts first). When a CMake build fails, what it wanted
# to download is written to $OUT/.koval-downloads for the host's suggestions.
# Copied to $OUT: the executables of <stage>/usr/bin (at the top of $OUT), and
# the libraries, headers and pkg-config files of the install tree under their
# paths below usr/. The disk carries no links back, so library links are listed
# in $OUT/.koval-links and the host checks and makes them.
# With KOVAL_C_TARGET=i686-unknown-linux-gnu the build is 32-bit: the image's
# wrappers (/usr/lib/koval/i686/bin, first on PATH, so also a hard-coded "gcc"
# is 32-bit) compile against a Debian 12 i386 sysroot, the build tools run
# under "setarch i686" (uname -m), and pkg-config sees 32-bit files only. The
# wrappers add KOVAL_CC_FLAGS in front of the project's own flags.
# With KOVAL_SWAROG=1 (set by the host, never by koval.toml) CC/CXX are the
# image's SWARog wrappers; the pass writes one JSON report per module, and
# the reports are returned in $OUT/.koval-swarog/ (not part of the artifact;
# the host treats them as claims and scans the binaries itself). An "as" that
# replaces missing instructions is then first on PATH; gcc, make rules and CMake
# find it there, and the wrappers name it to clang.
set -euo pipefail

CTL=${KOVAL_CTL:-/run/ctl}
for f in /etc/profile.d/*.sh; do [ -r "$f" ] && . "$f"; done
while IFS= read -r -d '' kv; do export "$kv"; done < "$CTL/env"
mapfile -d '' ARGS < "$CTL/args"
mapfile -d '' COLLECT < "$CTL/collect"

system=${ARGS[0]:-}
# Variables go to every make call, goals only to the one that builds.
CONFIG=() VARS=() GOALS=() after=0
for a in "${ARGS[@]:1}"; do
    if [ "$a" = --koval-make-- ]; then after=1
    elif [ "$after" = 0 ]; then CONFIG+=("$a")
    elif [[ $a == *=* ]]; then VARS+=("$a")
    else GOALS+=("$a")
    fi
done
mode=${COLLECT[0]:-}
name=${COLLECT[1]:-}

SRC=/run/in/src${KOVAL_SOURCE_DIR:+/$KOVAL_SOURCE_DIR}
BUILD=/run/in/build
STAGE=/run/in/stage
PREFIX=/usr
# The files keep the owner they had on the host, and the build runs as root: git
# would refuse the repository (a project that asks git for its version gets
# none). The machine holds this project only, so there is nobody to protect from
# its settings. A file, not GIT_CONFIG_COUNT: git drops that for submodules.
export GIT_CONFIG_GLOBAL=/run/in/.koval-gitconfig
printf '[safe]\n\tdirectory = *\n' > "$GIT_CONFIG_GLOBAL"
export CC=${CC:-gcc} CXX=${CXX:-g++}
JOBS=$(nproc)
mkdir -p "$BUILD" "$STAGE"
# Put in front of every build tool that looks at the machine.
ARCH_RUN=()
CMAKE_TARGET=()
if [ "${KOVAL_C_TARGET:-}" = i686-unknown-linux-gnu ]; then
    I686=/usr/lib/koval/i686
    for w in "$I686/bin/gcc" "$I686/toolchain.cmake" "$I686/sysroot/usr/include/stdio.h"; do
        [ -e "$w" ] || { echo "koval: this build image has no 32-bit toolchain ($w is missing); rebuild it with plugins/c/build-c-image.sh" >&2; exit 4; }
    done
    export PATH="$I686/bin:$PATH"
    export PKG_CONFIG_LIBDIR="$I686/sysroot/usr/lib/i386-linux-gnu/pkgconfig:$I686/sysroot/usr/share/pkgconfig"
    ARCH_RUN=(setarch i686)
    CMAKE_TARGET=("-DCMAKE_TOOLCHAIN_FILE=$I686/toolchain.cmake")
    if [ -n "${KOVAL_FETCHED_DIR:-}" ]; then
        # The image's file lets CMake look in the sysroot and the project only.
        printf 'include("%s")\nlist(APPEND CMAKE_FIND_ROOT_PATH "%s")\n' "$I686/toolchain.cmake" "$KOVAL_FETCHED_DIR" > /run/in/.koval-toolchain.cmake
        CMAKE_TARGET=("-DCMAKE_TOOLCHAIN_FILE=/run/in/.koval-toolchain.cmake")
    fi
    echo "koval: 32-bit build for $KOVAL_C_TARGET; compiler flags added to every call: ${KOVAL_CC_FLAGS:-}"
    trap 'rc=$?; [ "$rc" = 0 ] || echo "koval: this was a 32-bit (i686) build: x86-64 assembly, -m64 and 64-bit-only code cannot be built for it" >&2' EXIT
fi
if [ "${KOVAL_SWAROG:-}" = 1 ]; then
    for w in "$CC" "$CXX" /usr/lib/koval/swarog/SWARogLower-llvm19.so; do
        [ -e "$w" ] || { echo "swarog: $w is missing from the build image" >&2; exit 4; }
    done
    export KOVAL_AS=/usr/lib/koval/swarog/as/as
    if [ ! -e "$KOVAL_AS" ]; then
        echo "swarog: this build image has no swarog-as: assembly files are not changed" >&2
        KOVAL_AS=/usr/bin/as
    elif [ "${KOVAL_C_TARGET:-}" != i686-unknown-linux-gnu ]; then
        # In a 32-bit build the image's own "as" comes first and runs it with --32.
        export PATH="${KOVAL_AS%/*}:$PATH"
    fi
    export SWAROG_REPORT=/run/in/swarog-report
    mkdir -p "$SWAROG_REPORT"
    echo "swarog: building with $CC / $CXX, target ${SWAROG_TARGET_CPU:-} ${SWAROG_TARGET_FEATURES:-}, allow '${SWAROG_ALLOW:-}'"
fi
: > /run/in/.koval-start

# The downloads a CMake project declares, with every variable as CMake sees it:
# a second configure run that only looks, in a directory of its own. The lines
# are the project's words; the host checks them like a request.
downloads() {
    local trace=/run/in/.koval-trace
    grep -rqsiE --include=CMakeLists.txt --include='*.cmake' 'FetchContent_|ExternalProject_Add' "$SRC" || return 0
    echo "koval: the build failed; looking for sources that it would download"
    timeout 60 "$@" -B /run/in/.koval-look -DFETCHCONTENT_FULLY_DISCONNECTED=ON -DCMAKE_POLICY_DEFAULT_CMP0170=OLD \
        --trace-expand --trace-format=json-v1 "--trace-redirect=$trace" >/dev/null 2>&1 || true
    [ -f "$trace" ] || return 0
    { grep -aiE '"cmd":"(FetchContent_Declare|_*FetchContent_Populate|ExternalProject_Add)"' "$trace" || true; } \
        | awk 'length($0) < 8192 && n < 400 { n++; print }' > "$OUT/.koval-downloads" || true
}

case "$system" in
cmake)
    gen="Unix Makefiles"
    command -v ninja >/dev/null 2>&1 && gen=Ninja
    # Koval's own definitions come first; the validated extra ones are passed
    # as separate words and never contain CMAKE_* variables.
    # Libraries go to <prefix>/lib (not Debian's multiarch directory), and
    # installed programs look for their own libraries next to themselves: in
    # lib/ of the unpacked archive, then in ../lib of a prefix. A project that
    # sets its own run path overrides CMAKE_INSTALL_RPATH; the linker flags
    # stay in front of it, also when CMake replaces the build tree's part of
    # the run path at installation. LDFLAGS is where CMake takes its linker
    # flags from; the backslash is for the shell of the generated build.
    CONFIGURE=(env "LDFLAGS=-Wl,-rpath,\\\$ORIGIN/lib:\\\$ORIGIN/../lib${LDFLAGS:+ $LDFLAGS}" "${ARCH_RUN[@]}" cmake "${CMAKE_TARGET[@]}" \
        -S "$SRC" -G "$gen" -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$PREFIX" \
        -DCMAKE_INSTALL_LIBDIR=lib '-DCMAKE_INSTALL_RPATH=$ORIGIN/lib;$ORIGIN/../lib' "${CONFIG[@]}")
    rc=0
    { "${CONFIGURE[@]}" -B "$BUILD" && "${ARCH_RUN[@]}" cmake --build "$BUILD" --parallel "$JOBS"; } || rc=$?
    if [ "$rc" != 0 ]; then
        downloads "${CONFIGURE[@]}"
        exit "$rc"
    fi
    DESTDIR="$STAGE" "${ARCH_RUN[@]}" cmake --install "$BUILD"
    ;;
autotools)
    # The configure script is untrusted code; the prefix and the build
    # directory are ours, not the project's.
    cd "$BUILD"
    "${ARCH_RUN[@]}" "$SRC/configure" --prefix="$PREFIX" "${CONFIG[@]}"
    "${ARCH_RUN[@]}" make -j "$JOBS" "${VARS[@]}" "${GOALS[@]}"
    "${ARCH_RUN[@]}" make install DESTDIR="$STAGE" "${VARS[@]}"
    ;;
meson)
    for t in meson ninja; do
        command -v "$t" >/dev/null || { echo "koval: this build image has no $t: a Meson project needs the block meson" >&2; exit 4; }
    done
    # The same decisions as for CMake: a release build, libraries in <prefix>/lib,
    # programs that look for their own libraries next to themselves. Meson takes
    # the compilers and flags from the environment at its first run, which is the
    # only one here. What a wrap file would download is not there: that is said at
    # once, and not after a wait for a network.
    export LDFLAGS="-Wl,-rpath,\$ORIGIN/lib:\$ORIGIN/../lib${LDFLAGS:+ $LDFLAGS}"
    "${ARCH_RUN[@]}" meson setup --prefix="$PREFIX" --libdir=lib --buildtype=release --wrap-mode=nodownload "${CONFIG[@]}" "$BUILD" "$SRC"
    "${ARCH_RUN[@]}" meson compile -C "$BUILD" -j "$JOBS"
    "${ARCH_RUN[@]}" meson install -C "$BUILD" --no-rebuild --destdir "$STAGE"
    ;;
make)
    # Plain Makefiles build in the (disposable) source copy. In SWARog mode the
    # compilers are also given on the command line, where they override a
    # Makefile's own `CC = gcc` (the environment would not).
    cd "$SRC"
    MAKEVARS=("${VARS[@]}")
    [ "${KOVAL_SWAROG:-}" = 1 ] && MAKEVARS+=("CC=$CC" "CXX=$CXX")
    # Koval's own link flags (rules, link layer, PGO) must reach the link even
    # when the Makefile assigns LDFLAGS, so they are given on the command line.
    # That replaces the Makefile's value, so the value is read first (with no
    # LDFLAGS in the environment) and kept in front of Koval's flags.
    if [ -n "${KOVAL_LDFLAGS:-}" ]; then
        P=/run/in/.koval-ldflags
        rm -f "$P".origin "$P".flavor "$P".value
        ldflags=${KOVAL_LDFLAGS//\$/\$\$}
        # Single quotes: the functions are make's, not the shell's.
        probe='koval-ldflags-probe: ; @: $(file >'$P'.origin,$(origin LDFLAGS))$(file >'$P'.flavor,$(flavor LDFLAGS))$(file >'$P'.value,$(value LDFLAGS))'
        if env -u LDFLAGS "${ARCH_RUN[@]}" make -s --no-print-directory "${MAKEVARS[@]}" --eval="$probe" koval-ldflags-probe >/dev/null && [ -f "$P".value ]; then
            project=$(<"$P".value)
            project=${project//$'\n'/ }
            # A simple (:=) value is already expanded: keep its dollar signs.
            [ "$(<"$P".flavor)" = simple ] && project=${project//\$/\$\$}
            # `override LDFLAGS += ...` appends to the command line by itself.
            [ "$(<"$P".origin)" = override ] && project=
            MAKEVARS+=("LDFLAGS=${project:+$project }$ldflags")
        else
            echo "koval: warning: cannot read the Makefile's LDFLAGS; Koval's link flags are only in the environment"
        fi
    fi
    "${ARCH_RUN[@]}" make -j "$JOBS" "${MAKEVARS[@]}" "${GOALS[@]}"
    if "${ARCH_RUN[@]}" make -n install "${MAKEVARS[@]}" >/dev/null 2>&1; then
        "${ARCH_RUN[@]}" make install DESTDIR="$STAGE" prefix="$PREFIX" PREFIX="$PREFIX" "${MAKEVARS[@]}"
    else
        # No install target: take executables the build just produced in the root.
        mkdir -p "$STAGE$PREFIX/bin"
        n=0
        for f in "$SRC"/*; do
            [ -f "$f" ] && [ ! -L "$f" ] && [ -x "$f" ] && [ "$f" -nt /run/in/.koval-start ] || continue
            cp -- "$f" "$STAGE$PREFIX/bin/"; n=$((n + 1))
        done
        [ "$n" -gt 0 ] || { echo "make built nothing executable and has no install target" >&2; exit 3; }
    fi
    ;;
*)
    echo "unknown build system: $system" >&2; exit 2
    ;;
esac

bindir="$STAGE$PREFIX/bin"
tree="$STAGE$PREFIX"

# Copies the install-tree file $1 (a path below usr/) to $OUT. A link is listed
# for the host, and what it names is copied too.
declare -A TAKEN=()
take() {
    local rel=$1 to
    [ -z "${TAKEN[$rel]:-}" ] || return 0
    TAKEN[$rel]=1
    if [ -L "$tree/$rel" ]; then
        to=$(readlink -- "$tree/$rel")
        # "./name" and "/usr/<same directory>/name" mean "name".
        case "$to" in "./"*|"$PREFIX/${rel%/*}/"*) to=${to##*/} ;; esac
        case "$to" in
            ''|*/*) echo "koval: warning: $rel is a link out of its directory and is not returned" ;;
            *)
                if [ -f "$tree/${rel%/*}/$to" ]; then
                    printf '%s\0%s\0' "$rel" "$to" >> "$OUT/.koval-links"
                    take "${rel%/*}/$to"
                else
                    echo "koval: warning: $rel is a link to no file and is not returned"
                fi
                ;;
        esac
    elif [ -f "$tree/$rel" ]; then
        mkdir -p "$OUT/${rel%/*}"
        cp -- "$tree/$rel" "$OUT/$rel"
    fi
}

# Libraries, their pkg-config and CMake files, and headers: NUL-separated.
tree_files() {
    cd "$tree" 2>/dev/null || return 0
    local d
    for d in lib lib64; do
        if [ -d "$d" ] && [ ! -L "$d" ]; then
            find "$d" \( -type f -o -type l \) \( -name '*.so' -o -name '*.so.*' -o -name '*.a' \
                -o -path '*/pkgconfig/*.pc' -o -path "$d/cmake/*" \) -print0
        fi
    done
    if [ -d include ] && [ ! -L include ]; then find include \( -type f -o -type l \) -print0; fi
    if [ -d share/pkgconfig ] && [ ! -L share ]; then find share/pkgconfig \( -type f -o -type l \) -name '*.pc' -print0; fi
}

# The shared libraries of this install that the program $1 loads, and theirs.
needed() {
    local lib d
    while IFS= read -r lib; do
        case "$lib" in ''|*/*) continue ;; esac
        for d in lib lib64 lib/x86_64-linux-gnu lib/i386-linux-gnu; do
            if [ -f "$tree/$d/$lib" ] && [ -z "${TAKEN[$d/$lib]:-}" ]; then
                take "$d/$lib"
                needed "$tree/$d/$lib"
                break
            fi
        done
    done < <(LC_ALL=C readelf -d -- "$1" 2>/dev/null | sed -n 's/.*(NEEDED).*\[\(.*\)\]$/\1/p')
}

case "$mode" in
single)
    IFS=, read -r -a names <<< "$name"
    [ "${#names[@]}" -gt 0 ] || { echo "invalid binary name" >&2; exit 2; }
    for name in "${names[@]}"; do
        case "$name" in */*|.*|'') echo "invalid binary name" >&2; exit 2 ;; esac
        f="$bindir/$name"
        [ -f "$f" ] && [ ! -L "$f" ] || { echo "binary not found: bin/$name" >&2; exit 3; }
        cp -- "$f" "$OUT/"
        # Programs were asked for: with them only the libraries they need.
        needed "$f"
    done
    ;;
multi)
    n=0
    for f in "$bindir"/*; do
        [ -f "$f" ] && [ ! -L "$f" ] && [ -x "$f" ] || continue
        cp -- "$f" "$OUT/"; n=$((n + 1))
    done
    while IFS= read -r -d '' rel; do
        take "$rel"; n=$((n + 1))
    done < <(tree_files)
    [ "$n" -gt 0 ] || { echo "build succeeded but nothing was installed: no programs in bin/, no libraries, no headers" >&2; exit 3; }
    ;;
*)
    echo "unknown collect mode: $mode" >&2; exit 2
    ;;
esac

if [ "${KOVAL_SWAROG:-}" = 1 ]; then
    mkdir -p "$OUT/.koval-swarog"
    n=0
    for f in "$SWAROG_REPORT"/*.json; do
        [ -f "$f" ] || continue
        cp -- "$f" "$OUT/.koval-swarog/"; n=$((n + 1))
    done
    echo "swarog: $n module report(s)"
fi
