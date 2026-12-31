#!/bin/bash
# The whole way of a new user, on two throwaway virtual machines in a private network of their own:
#   machine 1  a clean Ubuntu; deploy/setup.sh installs KOVAL there (as root where it has to)
#   machine 2  a clean Ubuntu with an older processor; "curl ... | sh" asks machine 1 for a program,
#              installs it, and the program is run
# Nothing is installed on this computer and nothing here needs root. The machines share a socket file, not
# your network; they reach the internet through QEMU for packages.
#   deploy/test-two-machines.sh            run it; asks before the first download
#   deploy/test-two-machines.sh --yes      without the question
#   deploy/test-two-machines.sh --by-hand  the machines are prepared, and YOU answer the wizard: directories, address,
#                                          your account, the code from your phone; then you build and install programs
#   deploy/test-two-machines.sh --keep     leave both machines running and say how to look inside
#   deploy/test-two-machines.sh --continue after a failure and a repair: the new checkout goes to the machines that
#                                          are still running, and the wizard finishes what it began
#   deploy/test-two-machines.sh --stop     switch them off
#   deploy/test-two-machines.sh --clean    switch them off and delete their disks (the Ubuntu image stays)
# Needs: qemu-system-x86, xorriso, ssh, KVM with nested virtualisation, 9 GB of free memory, 30 GB of disk.
# Settings (environment):
#   KOVAL_VM_DIR        where the disks live (default ~/.cache/koval-vm-test)
#   KOVAL_VM_IMAGES     directory with vmlinux*, koval-rust-*.squashfs, koval-c-*.squashfs (docs/install.md)
#   KOVAL_VM_BINARIES   directory with koval-server and koval, built for glibc 2.43 or older
#   KOVAL_VM_RUST       Rust toolchain for the builds (default: the one rustup has)
#   KOVAL_VM_OXITERM    the program oxiterm-cli, new enough for the panel (docs/install.md): then the panel is installed too;
#                       koval-panel must lie in KOVAL_VM_BINARIES
#   KOVAL_VM_PLUGINS    folder of a release: *.kovalplugin, publisher.json and release.json: they are let in
#   KOVAL_VM_PROJECT, KOVAL_VM_REF   what machine 2 installs (default lz4 v1.10.0, which is also checked)
set -euo pipefail
umask 077
REPO=$(cd "$(dirname "$0")/.." && pwd)
D=${KOVAL_VM_DIR:-$HOME/.cache/koval-vm-test}
IMG_URL=https://cloud-images.ubuntu.com/releases/resolute/release/ubuntu-26.04-server-cloudimg-amd64.img
IMG_SHA=3deac6366b7ab3a2f0c60e96292362ec707ea245c8a5d3cbdff02f5afaa6f1c0
IMG=ubuntu-26.04-server-cloudimg-amd64.img
PROJECT=${KOVAL_VM_PROJECT:-https://github.com/lz4/lz4} REF=${KOVAL_VM_REF:-v1.10.0}
SERVER_IP=10.77.0.1 CLIENT_IP=10.77.0.2 PORT1=22801 PORT2=22802 PORT_WEB=22803 GUEST_HOME=/home/developer
RUST_VERSION=$(sed -n 's/^RUST_VERSION=\${RUST_VERSION:-\(.*\)}$/\1/p' "$REPO/plugins/rust/build-rust-image.sh")

case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in pl*|PL*) PL=1 ;; *) PL=0 ;; esac
say() { if [ "$PL" = 1 ]; then printf '%s\n' "$2"; else printf '%s\n' "$1"; fi; }
die() { say "koval: $1" "koval: $2" >&2; exit 1; }
step() { printf '\n== %s == %s\n' "$(date +%H:%M:%S)" "$(say "$1" "$2")"; }

ASK=1 KEEP=0 AGAIN=0 HAND=0 DO=run
for a in "$@"; do case $a in
    --yes) ASK=0 ;; --keep) KEEP=1 ;; --by-hand) HAND=1 KEEP=1 ;; --continue) AGAIN=1 ;; --stop) DO=stop ;; --clean) DO=clean ;;
    -h|--help) sed -n '2,/^set /s/^# \{0,1\}//p' "$0"; exit 0 ;;
    *) die "unknown option $a" "nieznana opcja $a" ;;
esac; done

# ---- the machines ------------------------------------------------------------------------------------------
running() {   # only a process that really is our machine: a pid can be reused
    local pid; pid=$(cat "$D/$1.pid" 2>/dev/null) || return 1
    tr '\0' ' ' < "/proc/$pid/cmdline" 2>/dev/null | grep -qF "$D/$1.qcow2"
}
stop() {
    local n i
    for n in client server; do
        running $n || continue
        kill "$(cat "$D/$n.pid")"
        for i in $(seq 30); do running $n || break; sleep 0.5; done
    done
}
wipe() { local n; for n in server client; do rm -f -- "$D/$n.qcow2" "$D/$n.seed.iso" "$D/$n.pid" "$D/$n.console" "$D/$n.user" "$D/$n.net"; done
    rm -f -- "$D/link.sock" "$D/key" "$D/key.pub" "$D/repo.tar" "$D/known_hosts" "$D/answers" "$D/screen"
    [ ! -d "$D/browser" ] || rm -r --one-file-system -- "$D/browser"; }
if [ $DO != run ]; then
    stop; [ $DO = stop ] || wipe
    say "The machines are off." "Maszyny są wyłączone."; exit 0
fi

# QEMU hands on only the first name server of this computer, which may be a local one that does not answer.
DNS=$( { resolvectl dns 2>/dev/null; sed -n 's/^nameserver //p' /etc/resolv.conf; } | grep -oE '\b([0-9]{1,3}\.){3}[0-9]{1,3}\b' |
    grep -v '^127\.' | awk '!seen[$0]++' | head -n 3 | paste -sd, || true)
DNS=${DNS:-1.1.1.1,8.8.8.8}
make_vm() {   # make_vm <name> <private address> <mac> <disk size>
    qemu-img create -q -f qcow2 -F qcow2 -b "$D/$IMG" "$D/$1.qcow2" "$4"
    cat > "$D/$1.user" <<USER
#cloud-config
hostname: koval-$1
users:
  - name: developer
    shell: /bin/bash
    sudo: "ALL=(ALL) NOPASSWD:ALL"
    ssh_authorized_keys: ["$(cat "$D/key.pub")"]
ssh_pwauth: false
USER
    cat > "$D/$1.net" <<NET
version: 2
ethernets:
  out:
    match: {macaddress: "52:54:00:77:01:$3"}
    dhcp4: true
    dhcp4-overrides: {use-dns: false}
    nameservers: {addresses: [$DNS]}
  priv: {match: {macaddress: "52:54:00:77:02:$3"}, addresses: ["$2/24"]}
NET
    echo "instance-id: $1-$(date +%s)" > "$D/meta"
    xorriso -report_about WARNING -as mkisofs -quiet -V cidata -J -r -o "$D/$1.seed.iso" -graft-points \
        "user-data=$D/$1.user" "network-config=$D/$1.net" "meta-data=$D/meta"
    rm -f -- "$D/meta"
}
start_vm() {   # start_vm <name> <mac> <ssh port> <memory MB> <processors> <cpu> <server=on|off>
    local wait=""; [ "$7" = on ] || wait=,reconnect=1
    qemu-system-x86_64 -name "koval-$1" -enable-kvm -machine q35 -cpu "$6" -smp "$5" -m "$4" -display none \
        -drive "file=$D/$1.qcow2,if=virtio,discard=unmap" -drive "file=$D/$1.seed.iso,if=virtio,format=raw,readonly=on" \
        -netdev "user,id=out,ipv6=off,hostfwd=tcp:127.0.0.1:$3-:22" -device "virtio-net-pci,netdev=out,mac=52:54:00:77:01:$2" \
        -netdev "stream,id=priv,server=$7,addr.type=unix,addr.path=$D/link.sock$wait" -device "virtio-net-pci,netdev=priv,mac=52:54:00:77:02:$2" \
        -device virtio-rng-pci -serial "file:$D/$1.console" -daemonize -pidfile "$D/$1.pid"
}
SSH=(-i "$D/key" -o "UserKnownHostsFile=$D/known_hosts" -o StrictHostKeyChecking=accept-new -o IdentitiesOnly=yes -o LogLevel=ERROR -o ConnectTimeout=5)
on() { local p=$1; shift; ssh "${SSH[@]}" -p "$p" developer@127.0.0.1 "$@"; }
wait_vm() {
    local i
    for i in $(seq 90); do
        if on "$2" true 2>/dev/null; then on "$2" 'cloud-init status --wait >/dev/null || [ $? = 2 ]'; return 0; fi
        running "$1" || break
        sleep 2
    done
    tail -n 20 "$D/$1.console" >&2 || true
    die "machine $1 did not start; its console: $D/$1.console" "maszyna $1 nie wystartowała; jej konsola: $D/$1.console"
}

# ---- can it work here? -------------------------------------------------------------------------------------
step "Looking at this computer" "Sprawdzam ten komputer"
for t in qemu-system-x86_64:qemu-system-x86 qemu-img:qemu-utils xorriso:xorriso ssh:openssh-client curl:curl; do
    command -v "${t%%:*}" >/dev/null || die "${t%%:*} is missing (package ${t#*:})" "brakuje programu ${t%%:*} (pakiet ${t#*:})"
done
[ -w /dev/kvm ] || die "no access to /dev/kvm (is your user in the group kvm?)" "brak dostępu do /dev/kvm (czy użytkownik jest w grupie kvm?)"
case $(cat /sys/module/kvm_intel/parameters/nested /sys/module/kvm_amd/parameters/nested 2>/dev/null) in
    *Y*|*1*) ;; *) die "nested virtualisation is off: KOVAL builds in virtual machines of its own" "wirtualizacja zagnieżdżona jest wyłączona, a KOVAL buduje we własnych maszynach" ;;
esac
if [ $AGAIN = 1 ]; then running server || die "machine 1 is not running" "maszyna 1 nie działa"
elif running server || running client; then die "the machines are running already: --stop or --clean first" "maszyny już działają: najpierw --stop albo --clean"; fi
IMAGES=${KOVAL_VM_IMAGES:-} BINARIES=${KOVAL_VM_BINARIES:-$REPO/target/release}
newest() { local f found=""; for f in "$IMAGES"/$1; do [ -f "$f" ] || continue; [ -n "$found" ] && [ ! "$f" -nt "$found" ] || found=$f; done; echo "$found"; }
KERNEL=$(newest 'vmlinux*') ROOTFS=$(newest 'koval-rust-*.squashfs') ROOTFS_C=$(newest 'koval-c-*.squashfs')
[ -n "$IMAGES" ] && [ -n "$KERNEL" ] && [ -n "$ROOTFS" ] && [ -n "$ROOTFS_C" ] ||
    die "KOVAL_VM_IMAGES must name a directory with the kernel and both images" "KOVAL_VM_IMAGES musi wskazywać katalog z jądrem i obydwoma obrazami"
SERVER_BIN=$BINARIES/koval-server; [ -x "$SERVER_BIN" ] || SERVER_BIN=$BINARIES/server
[ -x "$SERVER_BIN" ] && [ -x "$BINARIES/koval" ] || die "no koval-server and koval in $BINARIES" "nie ma programów koval-server i koval w $BINARIES"
OXITERM=${KOVAL_VM_OXITERM:-} PLUGINS=${KOVAL_VM_PLUGINS:-}
[ -z "$OXITERM" ] || { [ -x "$OXITERM" ] && [ -x "$BINARIES/koval-panel" ]; } ||
    die "KOVAL_VM_OXITERM is no program, or there is no koval-panel in $BINARIES" "KOVAL_VM_OXITERM to nie program albo nie ma koval-panel w $BINARIES"
[ -z "$PLUGINS" ] || { [ -f "$PLUGINS/release.json" ] && [ -f "$PLUGINS/publisher.json" ]; } ||
    die "no release.json and publisher.json in $PLUGINS" "nie ma release.json i publisher.json w $PLUGINS"
RUST=${KOVAL_VM_RUST:-$(rustup run "$RUST_VERSION" rustc --print sysroot 2>/dev/null || true)}
"$RUST/bin/rustc" --version 2>/dev/null | grep -q "^rustc $RUST_VERSION " || die "KOVAL_VM_RUST must name Rust $RUST_VERSION" "KOVAL_VM_RUST musi wskazywać Rusta $RUST_VERSION"
BROWSER=""
if [ $HAND = 1 ]; then
    for t in google-chrome chromium chromium-browser; do [ -n "$BROWSER" ] || BROWSER=$(command -v $t || true); done
    [ -n "$BROWSER" ] || die "Chrome or Chromium is needed to see the login page of the machine" "potrzebny Chrome albo Chromium, żeby zobaczyć stronę logowania z maszyny"
    [ -t 0 ] || die "--by-hand needs a terminal" "--by-hand wymaga terminala"
fi
mem=$(awk '/^MemAvailable:/ { print int($2 / 1048576) }' /proc/meminfo)
[ "$mem" -ge 9 ] || [ $AGAIN = 1 ] || die "only $mem GB of memory are free, 9 are needed" "wolnej pamięci jest tylko $mem GB, potrzeba 9"
mkdir -p "$D"
disk=$(df -PBG "$D" | awk 'NR==2 { sub("G", "", $4); print $4 }')
[ "$disk" -ge 30 ] || die "only $disk GB are free in $D, 30 are needed" "w $D jest tylko $disk GB, potrzeba 30"
say "OK: $mem GB of memory, $disk GB of disk in $D" "OK: $mem GB pamięci, $disk GB dysku w $D"

if [ ! -f "$D/$IMG" ]; then
    say "To download: Ubuntu 26.04 (807 MB) from cloud-images.ubuntu.com, checked by its SHA-256." \
        "Do pobrania: Ubuntu 26.04 (807 MB) z cloud-images.ubuntu.com, sprawdzane sumą SHA-256."
fi
say "Machine 1 itself downloads Docker, system packages, Firecracker and Keycloak (about 0.8 GB), all removed by --clean." \
    "Maszyna 1 sama pobierze Dockera, pakiety, Firecrackera i Keycloaka (ok. 0,8 GB); --clean usuwa to razem z nią."
if [ $ASK = 1 ] && [ $AGAIN = 0 ]; then
    read -r -p "$(say "Go on? [y/N] " "Zaczynamy? [t/N] ")" ok
    case $ok in y|Y|yes|t|T|tak) ;; *) die "nothing was done" "nic nie zrobiłem" ;; esac
fi
if [ ! -f "$D/$IMG" ]; then
    step "Downloading Ubuntu" "Pobieram Ubuntu"
    curl -fL --progress-bar -C - -o "$D/$IMG.part" "$IMG_URL"
    echo "$IMG_SHA  $D/$IMG.part" | sha256sum -c --quiet - || die "wrong checksum: $D/$IMG.part was not used" "zła suma kontrolna: nie używam $D/$IMG.part"
    chmod a-w "$D/$IMG.part"; mv -- "$D/$IMG.part" "$D/$IMG"
fi

STARTED=$SECONDS
WEB_PID="" WATCH_PID=""
finish() {
    local rc=$?
    [ -z "$WEB_PID" ] || kill "$WEB_PID" 2>/dev/null || true
    [ -z "$WATCH_PID" ] || kill "$WATCH_PID" 2>/dev/null || true
    if [ $rc = 0 ] && [ $KEEP = 0 ]; then stop; wipe; exit 0; fi
    if [ $rc != 0 ]; then
        printf '\n'; say "FAILED. The machines are left as they are." "NIE UDAŁO SIĘ. Maszyny zostawiam tak, jak są."
    fi
    say "Look inside:   ssh -i $D/key -o UserKnownHostsFile=$D/known_hosts -p $PORT1 developer@127.0.0.1   (machine 2: port $PORT2)" \
        "Zajrzyj tak:   ssh -i $D/key -o UserKnownHostsFile=$D/known_hosts -p $PORT1 developer@127.0.0.1   (maszyna 2: port $PORT2)"
    say "Remove them:   deploy/test-two-machines.sh --clean" "Usuń je tak:   deploy/test-two-machines.sh --clean"
    exit $rc
}
trap finish EXIT

# ---- machine 1: the server ---------------------------------------------------------------------------------
if [ $AGAIN = 0 ]; then
wipe
step "Machine 1: a clean Ubuntu starts" "Maszyna 1: startuje czyste Ubuntu"
ssh-keygen -q -t ed25519 -N '' -C koval-vm-test -f "$D/key"
make_vm server $SERVER_IP 01 60G
make_vm client $CLIENT_IP 02 10G
start_vm server 01 $PORT1 7168 4 host on
wait_vm server $PORT1
step "Machine 1: this checkout, the images and Docker go in" "Maszyna 1: wchodzą pliki KOVAL-a, obrazy i Docker"
fi
git -C "$REPO" archive --format=tar --prefix=KOVAL/ HEAD > "$D/repo.tar"
on $PORT1 'tar -xf - && mkdir -p in/images in/rust' < "$D/repo.tar"
if [ $AGAIN = 0 ]; then
scp -q "${SSH[@]}" -P $PORT1 "$KERNEL" "$ROOTFS" "$ROOTFS_C" developer@127.0.0.1:in/images/
scp -q "${SSH[@]}" -P $PORT1 "$SERVER_BIN" developer@127.0.0.1:in/koval-server
scp -q "${SSH[@]}" -P $PORT1 "$BINARIES/koval" developer@127.0.0.1:in/koval
if [ -n "$OXITERM" ]; then
    scp -q "${SSH[@]}" -P $PORT1 "$OXITERM" developer@127.0.0.1:in/oxiterm-cli
    scp -q "${SSH[@]}" -P $PORT1 "$BINARIES/koval-panel" developer@127.0.0.1:in/koval-panel
fi
if [ -n "$PLUGINS" ]; then
    on $PORT1 'mkdir -p in/plugins'
    scp -q "${SSH[@]}" -P $PORT1 "$PLUGINS"/*.kovalplugin "$PLUGINS/publisher.json" "$PLUGINS/release.json" developer@127.0.0.1:in/plugins/
fi
tar -C "$RUST" -cf - . | on $PORT1 'tar -xf - -C in/rust'
on $PORT1 'sudo apt-get update -qq && sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq docker.io docker-compose-v2 >/dev/null 2>&1 && docker compose version'
fi
if [ $HAND = 1 ]; then
    # Only what a visitor cannot know: where the prepared files are, and the address the second machine can reach,
    # which is only offered. Everything is asked.
    printf '%s\n' listen="$SERVER_IP:8090" images_dir="$GUEST_HOME/in/images" rust_toolchain="$GUEST_HOME/in/rust" server_binary="$GUEST_HOME/in/koval-server" \
        cli_binary="$GUEST_HOME/in/koval" | on $PORT1 'cat > answers'
    # The login page lives inside the machine at 127.0.0.1:8180. A browser window of its own sees it there, through
    # ssh, even when this computer has a KOVAL and a Keycloak at the same addresses.
    ssh "${SSH[@]}" -p $PORT1 -N -D 127.0.0.1:$PORT_WEB developer@127.0.0.1 & WEB_PID=$!
    : > "$D/screen"
    ( seen=""
      while sleep 1; do
          url=$(grep -aoE 'http://127\.0\.0\.1:8180/[^[:space:]]*user_code=[A-Z0-9-]+' "$D/screen" | tail -n 1 || true)
          [ -n "$url" ] && [ "$url" != "$seen" ] || continue
          seen=$url
          "$BROWSER" --user-data-dir="$D/browser" --no-first-run --no-default-browser-check --new-window \
              --proxy-server="socks5://127.0.0.1:$PORT_WEB" --proxy-bypass-list='<-loopback>' "$url" >/dev/null 2>&1 &
      done ) & WATCH_PID=$!
    step "Machine 1 is yours: the installation wizard" "Maszyna 1 jest Twoja: kreator instalacji"
    say "Type what you like, or Enter for the value in brackets. Keep the server address, so that the second machine can reach it.
The login page opens by itself in a separate browser window. Have the phone with your code app ready." \
        "Wpisuj, co chcesz, albo Enter, żeby przyjąć wartość z nawiasu. Adres serwera zostaw, żeby widziała go druga maszyna.
Strona logowania otworzy się sama w osobnym oknie przeglądarki. Przygotuj telefon z aplikacją do kodów."
    remote="export LANG=C.UTF-8 LC_MESSAGES=$([ $PL = 1 ] && echo pl_PL.UTF-8 || echo C.UTF-8) PATH=\$HOME/.local/bin:\$PATH; KOVAL/deploy/setup.sh --answers answers; echo; echo '$(
        say "You are inside machine 1. Try:  koval build https://github.com/lz4/lz4 --output result  (the programs are in result/*.tar.gz),  koval --help,  koval job list.  The wizard again:  KOVAL/deploy/setup.sh --answers answers.  Go on to machine 2:  exit" \
            "Jesteś w maszynie 1. Spróbuj:  koval build https://github.com/lz4/lz4 --output wynik  (programy są w wynik/*.tar.gz),  koval --help,  koval job list.  Kreator jeszcze raz:  KOVAL/deploy/setup.sh --answers answers.  Dalej, do maszyny 2:  exit")'; exec bash"
    printf -v cmd '%q ' ssh "${SSH[@]}" -t -p $PORT1 developer@127.0.0.1 "$remote"
    script -q -f -e -c "$cmd" "$D/screen" || true
else
cat > "$D/answers" <<ANSWERS
data_dir=/srv/koval
keycloak=yes
listen=$SERVER_IP:8090
download=yes
images_dir=$GUEST_HOME/in/images
rust_toolchain=$GUEST_HOME/in/rust
server_binary=$GUEST_HOME/in/koval-server
cli_binary=$GUEST_HOME/in/koval
ANSWERS
[ -z "$OXITERM" ] || printf '%s\n' panel=yes oxiterm_binary="$GUEST_HOME/in/oxiterm-cli" panel_binary="$GUEST_HOME/in/koval-panel" >> "$D/answers"
[ -z "$PLUGINS" ] || printf '%s\n' plugins_dir="$GUEST_HOME/in/plugins" release_list="$GUEST_HOME/in/plugins/release.json" >> "$D/answers"
on $PORT1 'cat > answers' < "$D/answers"
step "Machine 1: the installation wizard" "Maszyna 1: kreator instalacji"
on $PORT1 "LANG=${LANG:-C.UTF-8} KOVAL/deploy/setup.sh --yes --answers answers"
on $PORT1 'curl -fsS http://127.0.0.1:8180/realms/koval/device | grep -q /login/koval/' ||
    die "the login page does not have KOVAL's look" "strona logowania nie ma wyglądu KOVAL-a"
step "Machine 1: a second run must change nothing" "Maszyna 1: drugie uruchomienie nie może nic zmienić"
state() { on $PORT1 'sudo sh -c "sha256sum /etc/koval/*.env /etc/koval/*.json /etc/koval/panel/* /usr/local/lib/koval/koval-* 2>/dev/null"; systemctl show -p MainPID koval.service koval-panel.service koval-panel-web.service'; }
before=$(state)
on $PORT1 "LANG=${LANG:-C.UTF-8} KOVAL/deploy/setup.sh --yes --answers answers" | tail -n 8
[ "$before" = "$(state)" ] || die "the second run changed the installation" "drugie uruchomienie zmieniło instalację"
if [ -n "$OXITERM" ]; then
    step "Machine 1: the panel" "Maszyna 1: panel"
    on $PORT1 'set -e; systemctl is-active koval-panel.service koval-panel-web.service; KOVAL/deploy/setup-lib/root.sh panel-answers 8081
        sudo sh -c "stat -c \"%U %a %n\" /etc/koval/panel /etc/koval/panel/* /etc/koval/panel.env"
        if sudo -u koval-panel cat /etc/koval/panel.env 2>/dev/null || sudo -u koval-panel-web ls /etc/koval/panel 2>/dev/null; then echo "a service can read the secrets of root"; exit 1; fi
        if ss -ltnH | awk "{ print \$4 }" | grep -E ":(8081|8092|2222)$" | grep -v "^127\.0\.0\.1:"; then echo "open to the network"; exit 1; fi' ||
        die "the panel is not as it must be (above)" "panel nie jest taki, jak musi być (wyżej)"
fi
if [ -n "$PLUGINS" ]; then
    step "Machine 1: the plugins of the release" "Maszyna 1: wtyczki wydania"
    on $PORT1 'sudo /usr/local/lib/koval/koval-server admin plugin list; grep "^languages=." /etc/koval/setup.state' ||
        die "no language came in as a plugin" "żaden język nie wszedł jako wtyczka"
fi
step "Machine 1: an upgrade, and the way back" "Maszyna 1: aktualizacja i droga powrotna"
# the same program with one byte more at its end is another program for the installer
on $PORT1 "set -e; cp in/koval-server in/koval-server-next; printf x >> in/koval-server-next
    { cat answers; echo server_binary=$GUEST_HOME/in/koval-server-next; } > answers-next
    LANG=C.UTF-8 KOVAL/deploy/setup.sh --upgrade --yes --answers answers-next > upgrade.log 2>&1 || { tail -n 30 upgrade.log; exit 1; }
    cmp in/koval-server-next /usr/local/lib/koval/koval-server
    stamp=\$(sed -n 's/.*root.sh restore //p' upgrade.log | head -n 1); [ -n \"\$stamp\" ]
    LANG=C.UTF-8 sudo KOVAL/deploy/setup-lib/root.sh restore \"\$stamp\"
    cmp in/koval-server /usr/local/lib/koval/koval-server
    curl -fsS --retry 30 --retry-delay 1 --retry-all-errors http://$SERVER_IP:8090/auth/config >/dev/null
    curl -fsS --retry 60 --retry-delay 5 --retry-all-errors http://127.0.0.1:8180/realms/koval/.well-known/openid-configuration >/dev/null" ||
    die "the upgrade or the way back failed" "aktualizacja albo droga powrotna się nie udała"
fi

# ---- machine 2: a user's computer --------------------------------------------------------------------------
step "Machine 2: another clean Ubuntu, with an older processor (Nehalem, no AVX)" "Maszyna 2: drugie czyste Ubuntu, ze starszym procesorem (Nehalem, bez AVX)"
running client || start_vm client 02 $PORT2 1536 2 Nehalem off
wait_vm client $PORT2
if ! on $PORT2 "curl -fsS --retry $([ $HAND = 1 ] && echo 2 || echo 10) --retry-delay 2 --retry-all-errors -m 5 http://$SERVER_IP:8090/auth/config"; then
    die "machine 2 does not reach the server at $SERVER_IP:8090 (did the wizard finish, with that address?)" \
        "maszyna 2 nie widzi serwera pod $SERVER_IP:8090 (czy kreator doszedł do końca i dostał ten adres?)"
fi
echo
if [ $HAND = 1 ]; then
    say "What should machine 2 install? The address of a git project." "Co ma zainstalować maszyna 2? Adres projektu git."
    read -r -p "[$PROJECT]: " typed || typed=""
    if [ -n "$typed" ] && [ "$typed" != "$PROJECT" ]; then PROJECT=$typed REF=HEAD
        read -r -p "$(say "Version (tag or branch)" "Wersja (tag albo gałąź)") [$REF]: " typed || typed=""; REF=${typed:-$REF}
    fi
fi
[[ $PROJECT =~ ^https://[A-Za-z0-9._/~-]+$ && $REF =~ ^[A-Za-z0-9._/-]+$ ]] || die "not an address and version I can use" "to nie jest adres i wersja, których mogę użyć"
step "Machine 2: curl ... | sh installs $PROJECT" "Maszyna 2: curl ... | sh instaluje $PROJECT"
# a person logs in with an account and a second factor; here a token that ends in an hour stands in. It goes
# from machine to machine through a pipe and is never shown.
enc=$(python3 -I -c 'import sys, urllib.parse as u; print(u.quote(sys.argv[1], safe=""))' "$PROJECT")
token() { on $PORT1 '. /etc/koval/jail.conf; data=$(dirname "$JOBS_BASE"); cd / &&
    sudo -u koval env KOVAL_DB="$data/db/koval.db" /usr/local/lib/koval/koval-server admin break-glass --ttl 1h >/dev/null &&
    sudo cat "$data/db/break_glass_token" && echo'; }
get="curl -fsS 'http://$SERVER_IP:8090/install/$enc?ref=$REF' | sh"
if [ $HAND = 1 ]; then
    token | on $PORT2 'umask 077; cat > token; [ -s token ]' || die "no token from the server" "serwer nie dał tokenu"
    ssh "${SSH[@]}" -t -p $PORT2 developer@127.0.0.1 "KOVAL_TOKEN=\$(cat token); rm token; export KOVAL_TOKEN PATH=\$HOME/.local/bin:\$PATH; $get; unset KOVAL_TOKEN; echo; echo '$(
        say "You are inside machine 2; the program is in ~/.local/bin. Leave:  exit" "Jesteś w maszynie 2; program jest w ~/.local/bin. Koniec:  exit")'; exec bash" || true
    exit 0
fi
token | on $PORT2 "read -r KOVAL_TOKEN; export KOVAL_TOKEN KOVAL_PROBE_LEVEL=quick; [ -n \"\$KOVAL_TOKEN\" ] || { echo no token >&2; exit 1; }; $get"
if [ "$PROJECT" = https://github.com/lz4/lz4 ]; then
    step "Machine 2: does the program work?" "Maszyna 2: czy program działa?"
    on $PORT2 'set -e; L=$HOME/.local/bin/lz4; $L --version; head -c 20000000 /dev/urandom > a; cat /usr/bin/* >> a 2>/dev/null || true; $L -q -f a a.lz4; $L -q -d -f a.lz4 b; cmp a b; ls -l a a.lz4 | awk "{print \$5, \$9}"'
fi
step "DONE in $(((SECONDS - STARTED) / 60)) min: wizard, server, build and installation work on clean machines" \
     "GOTOWE w $(((SECONDS - STARTED) / 60)) min: kreator, serwer, budowanie i instalacja działają na czystych maszynach"
