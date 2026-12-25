#!/bin/bash
# The live test on a throwaway GitHub runner: ci-live.sh IMAGES_DIR BIN_DIR
#   the wizard installs KOVAL with Keycloak, a second run changes nothing, a build of the fixture, its signature,
#   installation as a "client" (another user), a cancelled job. NOT covered: the sign-in of a person and the
#   installation with a one-time code.
# It installs a service and users on the machine it runs on: it refuses outside GitHub Actions.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "only for a GitHub runner" >&2; exit 1; }
REPO=$(cd "$(dirname "$0")/.." && pwd); cd "$REPO"
IMAGES=$(realpath -e "$1"); BINS=$(realpath -e "$2")
FIXTURE=https://github.com/slavek-is-hyperreal/koval-e2e-fixture FIXTURE_REF=main
SLOW=https://github.com/sharkdp/hexyl SLOW_REF=v0.17.0
URL=http://127.0.0.1:8090
W=$(mktemp -d)
say() { printf '\n== %s\n' "$*" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"; }
json() { python3 -I -c 'import json,sys; d=json.load(sys.stdin); print(eval(sys.argv[1], {"d": d}))' "$1"; }

say "1. the wizard"
df -h / | tail -1 | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
rust=$(rustup run "$RUSTUP_TOOLCHAIN" rustc --print sysroot)
printf '%s\n' data_dir=/srv/koval keycloak=yes listen=127.0.0.1:8090 download=yes images_dir="$IMAGES" \
    rust_toolchain="$rust" server_binary="$BINS/server" cli_binary="$BINS/koval" > "$W/answers"
deploy/setup.sh --yes --answers "$W/answers"
curl -fsS http://127.0.0.1:8180/realms/koval/device | grep -q /login/koval/

say "2. a second run changes nothing"
state() { sudo sha256sum /etc/koval/server.env /usr/local/lib/koval/koval-server; systemctl show -p MainPID koval.service; }
before=$(state); deploy/setup.sh --yes --answers "$W/answers" > "$W/second.log"
[ "$before" = "$(state)" ] || { echo "the second run changed the installation"; exit 1; }

say "3. signing keys (EXTRA STEP: the wizard does not make them, so without this every build is unsigned)"
admin() { sudo -u koval env KOVAL_DB=/srv/koval/db/koval.db /usr/local/lib/koval/koval-server admin "$@"; }
( cd / && admin provenance-keys generate )
sudo systemctl restart koval.service
curl -fsS --retry 30 --retry-delay 2 --retry-all-errors "$URL/auth/config" > /dev/null

say "4. build of the fixture, signature"
( cd / && admin break-glass --ttl 1h > /dev/null )
KOVAL_TOKEN=$(sudo cat /srv/koval/db/break_glass_token); echo "::add-mask::$KOVAL_TOKEN"
export KOVAL_TOKEN KOVAL_SERVER=$URL
K=$BINS/koval
"$K" build "$FIXTURE" --ref "$FIXTURE_REF" --output "$W/out"
job=$("$K" --json job list | json 'd["jobs"][0]["id"]')
archive=$W/out/$job.tar.gz
"$K" verify "$archive" --job "$job" --fetch-keys --project "$FIXTURE"
# the check must be able to say no
cp "$archive" "$W/bad.tar.gz"; printf 'x' >> "$W/bad.tar.gz"
rc=0; "$K" verify "$W/bad.tar.gz" --job "$job" --fetch-keys || rc=$?
[ "$rc" = 20 ] || { echo "a changed archive: exit $rc, expected 20 (verification failed)"; exit 1; }

say "5. a cancelled job"
"$K" build "$SLOW" --ref "$SLOW_REF" > /dev/null
slow=$("$K" --json job list | json "[j['id'] for j in d['jobs'] if j['id'] != '$job'][0]")
# cancel only when the microVM runs: before that there would be nothing to stop
seen=0
for _ in $(seq 300); do pgrep -f "firecracker .*$slow" > /dev/null && { seen=1; break; }; sleep 1; done
[ $seen = 1 ] || { echo "no microVM appeared for the job to cancel"; exit 1; }
"$K" job cancel "$slow"
for _ in $(seq 60); do s=$("$K" --json job status "$slow" | json 'd.get("status") or d["job"]["status"]'); [ "$s" = cancelled ] && break; sleep 2; done
[ "$s" = cancelled ] || { echo "the job ended $s, not cancelled"; exit 1; }
sleep 3
if pgrep -f "firecracker .*$slow"; then echo "a VM process is left"; exit 1; fi
if compgen -G "/sys/fs/cgroup/koval/*$slow*" > /dev/null; then echo "a cgroup is left"; exit 1; fi

client() {   # client <user> <VAR=value>: "curl ... | sh" as a user with an empty home and nothing else
    sudo useradd -m "$1"
    local enc; enc=$(python3 -I -c 'import sys, urllib.parse as u; print(u.quote(sys.argv[1], safe=""))' "$FIXTURE")
    # the secret goes through a pipe, never through the arguments of a process
    printf '%s\n' "${2#*=}" | sudo -u "$1" -H bash -c "set -o pipefail; cd; IFS= read -r ${2%%=*}; export ${2%%=*} KOVAL_PROBE_LEVEL=quick; curl -fsS '$URL/install/$enc?ref=$FIXTURE_REF' | sh"
    # the program of the fixture compares its SIMD kernel with a scalar one and exits 1 on a difference
    sudo -u "$1" -H "/home/$1/.local/bin/koval_e2e" | tee "$W/$1.out"
    grep -q ' match$' "$W/$1.out" || { echo "$1: the installed program did not say match"; exit 1; }
}
say "6. a client installs with a token"
client klient1 "KOVAL_TOKEN=$KOVAL_TOKEN"

say "live test passed"
