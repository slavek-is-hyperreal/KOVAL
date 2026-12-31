#!/bin/bash
# The guest kernel and images on a GitHub runner (workflow vm-tests). One subcommand per step:
#   key KIND              KIND: kernel, c, rust, plain-c or plain-rust (images without SWARog); cache key: digest of what the output is made of (for images also the ISO week)
#   host                  packages, /dev/kvm access, user namespaces, the pinned Firecracker
#   kernel OUTDIR         core/sandbox/kernel/build.sh
#   image KIND OUTDIR     the image builders with their pinned outside inputs
#   digest DIR            one sha256 over the files the tests use
#   boot KERNEL           one microVM with busybox: does Firecracker boot here at all?
# `host` changes the machine it runs on (sudo): it is meant for a throwaway runner and refuses elsewhere.
set -euo pipefail
REPO=$(cd "$(dirname "$0")/.." && pwd)
# ---- paths after the move (PACZKA.md section 4) ----
SANDBOX=core/sandbox
C_DIR=plugins/c
RUST_DIR=plugins/rust
PLUGIN_TOOLS=formats/plugin/tools
SWAROG=plugins/swarog
FIXTURES=core/server/tests/fixtures
# ---- outside inputs, pinned ----
SNAP=http://snapshot.debian.org/archive/debian/20261217T000000Z/pool/main
KEYRING_DEB=debian-archive-keyring_2023.3+deb12u2_all.deb
KEYRING_SHA=f699e2f88dca05212f2a452b58475f2993cb6993dfbafb1d0205a3291eb8b4b8
MMD_TAR=mmdebstrap_1.5.7.orig.tar.gz
MMD_SHA=b6bed09d6f86755aaf1a98c1d23438d7b160a43923fe8d3074c311eb295ac994
MMD_DEB=mmdebstrap_1.5.7-1+deb13u1.debian.tar.xz
MMD_DEB_SHA=f043e5c6fa7cdb698c02779aea2a89f7399d6a5aa76c07ed0087016c7ea5802e

die() { echo "ci-vm-images: $*" >&2; exit 1; }
fetch() { curl -fsSL --retry 3 -o "$3" "$1" && echo "$2  $3" | sha256sum -c --quiet - || die "bad download: $1"; }

key() {
    local inputs=() week="" p
    case $1 in
        kernel) inputs=("$SANDBOX/kernel") ;;
        c) inputs=("$C_DIR" "$PLUGIN_TOOLS" "$SWAROG" "$FIXTURES/c/cmake-avx2" "$FIXTURES/c/i686-make"); week=-$(date -u +%G-W%V) ;;
        plain-c) inputs=("$C_DIR" "$PLUGIN_TOOLS" "$FIXTURES/c/cmake-avx2" "$FIXTURES/c/i686-make"); week=-$(date -u +%G-W%V) ;;
        plain-rust) inputs=("$RUST_DIR" "$PLUGIN_TOOLS"); week=-$(date -u +%G-W%V) ;;
        rust) inputs=("$RUST_DIR" "$PLUGIN_TOOLS" "$SWAROG" "$FIXTURES/rust/avx2-demo"); week=-$(date -u +%G-W%V) ;;
        *) die "key kernel|c|rust|plain-c|plain-rust" ;;
    esac
    # git object ids of the content, not the commit: an unrelated commit keeps the cache
    local ids=""
    for p in "${inputs[@]}" scripts/ci-vm-images.sh; do ids+="$(git -C "$REPO" rev-parse --verify "HEAD:$p") $p"$'\n'; done
    echo "vm-$1$week-$(printf '%s' "$ids" | sha256sum | cut -c1-32)"
}

host() {
    [ "${GITHUB_ACTIONS:-}" = true ] || die "host is only for a GitHub runner"
    sudo apt-get update -q
    sudo apt-get install -y -q --no-install-recommends squashfs-tools bubblewrap uidmap mmdebstrap zstd xz-utils gpg \
        flex bison bc libelf-dev libssl-dev busybox-static gcc-multilib g++-multilib
    # A rule of udev, not setfacl as in Firecracker's guide: KVM sends an event whenever a VM starts or ends, udev then
    # sets the owner and mode of its rules again, and an ACL given by hand is gone before the second VM.
    echo 'KERNEL=="kvm", GROUP="kvm", MODE="0666", OPTIONS+="static_node=kvm"' | sudo tee /etc/udev/rules.d/99-koval-ci-kvm.rules
    sudo udevadm control --reload-rules
    sudo udevadm trigger --name-match=kvm
    sudo udevadm settle
    [ -r /dev/kvm ] && [ -w /dev/kvm ] || die "no access to /dev/kvm"
    sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0 || true
    grep -q "^$USER:" /etc/subuid || sudo usermod --add-subuids 200000-265535 --add-subgids 200000-265535 "$USER"
    # one place says which Firecracker and which hashes: the files the installer uses
    local ver sha dir=$HOME/fc
    ver=$(sed -n 's/^FC_VERSION=//p' "$REPO/deploy/setup.sh")
    sha=$(sed -n 's/^FC_SHA=//p' "$REPO/$SANDBOX/setup-host.sh")
    [ -n "$ver" ] && [ -n "$sha" ] || die "cannot read the Firecracker version or hash"
    mkdir -p "$dir"
    curl -fsSL --retry 3 "https://github.com/firecracker-microvm/firecracker/releases/download/$ver/firecracker-$ver-x86_64.tgz" | tar -xz -C "$dir"
    echo "$sha  $dir/release-$ver-x86_64/firecracker-$ver-x86_64" | sha256sum -c -
    { echo "KOVAL_FC_BIN=$dir/release-$ver-x86_64/firecracker-$ver-x86_64"; echo "FC_RELEASE_DIR=$dir/release-$ver-x86_64"; } >> "$GITHUB_ENV"
    { echo "### Runner"; grep -m1 'model name' /proc/cpuinfo | cut -d: -f2-; free -h | sed -n 2p; df -h / | tail -1; } >> "$GITHUB_STEP_SUMMARY"
}

kernel() { "$REPO/$SANDBOX/kernel/build.sh" "$1"; }

image() {
    local kind=${1#plain-} out=$2 w=${RUNNER_TEMP:?}/image-$1 swarog=1
    [ "$kind" = "$1" ] || swarog=0
    mkdir -p "$w/in" "$w/keys" "$out"
    # mmdebstrap runs its hooks under a mapped uid: every directory above must let others through
    # mmdebstrap works as another (mapped) user and must be able to pass through the home of the runner
    [ ! -d /home/runner ] || chmod o+x /home/runner
    namei -l "$w"
    df -h / /mnt 2>/dev/null || true
    fetch "$SNAP/d/debian-archive-keyring/$KEYRING_DEB" "$KEYRING_SHA" "$w/in/$KEYRING_DEB"
    fetch "$SNAP/m/mmdebstrap/$MMD_TAR" "$MMD_SHA" "$w/in/$MMD_TAR"
    fetch "$SNAP/m/mmdebstrap/$MMD_DEB" "$MMD_DEB_SHA" "$w/in/$MMD_DEB"
    dpkg-deb -x "$w/in/$KEYRING_DEB" "$w/keys"
    mkdir -p "$w/mmd" && tar -xzf "$w/in/$MMD_TAR" -C "$w/mmd" --strip-components=1
    # Debian's own patch (numeric ids in /etc/subuid), as `dpkg-source -x` would apply it
    tar -xJf "$w/in/$MMD_DEB" -C "$w/mmd"
    ( cd "$w/mmd" && while read -r p; do patch -s -p1 < "debian/patches/$p"; done < <(grep -v -e '^#' -e '^$' debian/patches/series) )
    cat "$w"/keys/usr/share/keyrings/debian-archive-trixie-*.gpg > "$w/trixie.gpg"
    echo "dbc72305245c79a3087dd1cffb35e9fdf56ee0df7cc0a8637a5662a9110305db  $w/trixie.gpg" | sha256sum -c --quiet -
    ( while sleep 60; do df -Pk / | awk 'NR==2 {print $3}'; done > "$w/used" ) & local watch=$!
    local script=$REPO/$C_DIR/build-c-image.sh
    [ "$kind" = c ] || script=$REPO/$RUST_DIR/build-rust-image.sh
    local rc=0
    SWAROG=$swarog BOOKWORM_KEYRING="$w/keys/usr/share/keyrings/debian-archive-keyring.gpg" WORK="$w/work" \
        "$script" "$w/trixie.gpg" "$w/mmd/mmdebstrap" || rc=$?
    kill "$watch" || true
    echo "disk, peak seen: $(sort -n "$w/used" | tail -1) KiB used; $(df -h / /mnt 2>/dev/null | tail -n +2 | tr '\n' ' ')" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
    [ $rc = 0 ] || return $rc
    cp "$w"/work/*.squashfs "$w"/work/*.sha256 "$w"/work/*.packages "$out/"
    [ $swarog = 0 ] || cp "$w"/work/*.swarog.json "$out/"
    # with the program of the plugin: the VM tests start it, and the server's own script needs nothing of it
    local f; f=$(ls "$out"/koval-"$kind"-*.squashfs)
    "$REPO/plugins/$kind/add-program.sh" "$f"
    sha256sum "$f" > "${f%.squashfs}.sha256"
    rm -rf -- "$w/work" 2>/dev/null || sudo rm -rf -- "$w/work"
}

digest() { (cd "$1" && find . -type f \( -name vmlinux -o -name '*.squashfs' \) | sort | xargs -r sha256sum | sha256sum | cut -d' ' -f1); }

boot() {
    local k=$1 d; d=$(mktemp -d)
    mkdir -p "$d/root/bin" "$d/root/dev" "$d/root/proc"
    cp /usr/bin/busybox "$d/root/bin/busybox"
    mksquashfs "$d/root" "$d/root.sqfs" -quiet -noappend -all-root
    cat > "$d/vm.json" <<JSON
{"boot-source":{"kernel_image_path":"$k","boot_args":"console=ttyS0 reboot=k panic=1 pci=off ro root=/dev/vda rootfstype=squashfs init=/bin/busybox -- sh -c \"echo koval-boot-ok; /bin/busybox reboot -f\""},
 "drives":[{"drive_id":"rootfs","path_on_host":"$d/root.sqfs","is_root_device":true,"is_read_only":true}],
 "machine-config":{"vcpu_count":2,"mem_size_mib":256}}
JSON
    timeout 60 "${KOVAL_FC_BIN:?}" --no-api --config-file "$d/vm.json" > "$d/console" 2>&1 || true
    grep -q '^koval-boot-ok' "$d/console" || { tail -40 "$d/console"; die "the guest did not boot"; }
    echo "the guest booted" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
}

case ${1:-} in
    key) key "${2:?}" ;;
    host) host ;;
    kernel) kernel "${2:?}" ;;
    image) image "${2:?}" "${3:?}" ;;
    digest) digest "${2:?}" ;;
    boot) boot "${2:?}" ;;
    *) die "usage: key|host|kernel|image|digest|boot (see the file)" ;;
esac
