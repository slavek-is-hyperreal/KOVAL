# Deploying the Firecracker build sandbox

Each build job runs in its own Firecracker microVM, started through the
Firecracker **jailer**. The jailer needs root: it sets up the chroot, mount
namespace, cgroups and device nodes, then drops to the job's uid. KOVAL
keeps root to one small helper, `core/sandbox/koval-jail`. The service
user may run that helper, and only that helper, through sudo.

## Isolation per job

| Layer | How |
|---|---|
| Hardware virtualisation | KVM microVM with 2 vCPUs by default, no network interface |
| VMM process | Firecracker's default seccomp filters (release build) |
| Filesystem | jailer chroot holding only the job's images; root image read-only |
| Identity | its own numeric uid/gid from 400000–400999, one per slot. A slot is free again when no process of it is left |
| Processes | new PID, IPC and UTS namespaces; the VM ends with the helper, also when the helper is killed |
| Network | empty network namespace for the VMM, and no NIC in the guest |
| Resources | cgroup v2 `koval/s<slot>-<job>`: `cpu.max`, `memory.max`, no swap (`memory.swap.max=0`, where the kernel counts swap), `pids.max=64`; one memory limit for all VMs together (`koval/memory.max`) and a number of runs at the same time, see [Limits for all runs](#limits-for-all-runs); `fsize` and `no-file` rlimits; wall-clock timeout |
| Data out | one raw output disk. The host extracts it strictly: regular files and directories only, size caps, no links or absolute paths |
| Live log | the guest's serial port (no network device): Firecracker's stdout, passed through the helper's stdout to the server, read as untrusted text (cleaned, capped at 16 MiB per job) |
| Cancel | the service user cannot signal the root helper, so the server creates the file `cancel` in the job directory; the helper's supervisor loop checks for it every 0.5 s (existence only), kills the VM and runs the same cleanup as on a timeout (exit 12) |

The helper never trusts the caller:

- It accepts only a job UUID, bounded numbers and the words `pass` and
  `blocks=N`.
- It writes the Firecracker configuration itself.
- It opens the files of the job directory only as the service user and never
  through a link, and copies them into files of its own. The service user
  never owns anything in the jail tree.
- The jail and the cgroup of a run carry the number of its slot, and only the
  holder of the slot's lock touches them. Two runs of one job id are two
  slots. What a killed helper left is swept by the next run.

### Change of 2027-01-01: blocks (reinstall the helper)

`koval-jail run` takes `blocks=N` (1 to 8) as its last word: then
`block1.squashfs` to `blockN.squashfs` of the job directory become further
read-only disks, in this order, after that of a pass. The same rules hold for them
as for `pass.squashfs`. The guest's first program lays their `usr` over `/usr` with
overlayfs, without a layer to write to, and stops the build when a file is in two
places. Only builds with a [block](koval-toml.md#tools-that-the-build-image-does-not-have-image-blocks)
ask for it. An older server works with the new helper; an older helper refuses the
word, and the build says that the helper is too old.

### Change of 2026-12-31: the disk of a compiler pass (reinstall the helper)

`koval-jail run` takes one more word at the end, `pass`: then the file
`pass.squashfs` of the job directory becomes a fifth disk, read-only, which the
guest's first program mounts at `/run/pass` and puts in the place of the image's
SWARog. It must be a regular file with one
name that belongs to the service user, of whole sectors and at most 1 GiB. Only
builds with SWARog from the plugin `swarog` ask for it. An older server works with the new helper; an older
helper refuses the word, so no build runs without the disk that it should have.
`selftest.sh` tries it in a real VM.

### Change of 2026-12-25: slots own their files (reinstall the helper)

Names in `<data dir>/jail/firecracker` and `/sys/fs/cgroup/koval` now start
with the slot (`s0-<job>`), and `<data dir>/jail/staging` is not used any more.
Arguments and exit codes are the same, so an older server works with the new
helper. The digest of the helper is part of the cache key: the first build of
each project after the update is slower. Leftovers of the older helper, if
any, are not swept: with no build running, look into the two directories and
into `jail/staging` and remove what is there.

### Change of 2026-12-20: live log and cancel (reinstall the helper)

`koval-jail` changed: the kernel command line no longer has
`8250.nr_uarts=0` (the guest gets its serial port), Firecracker's stdout is
no longer sent to `/dev/null` but to the helper's stdout, and the supervisor
loop stops on a `cancel` file, and SIGTERM, INT and HUP run the cleanup. `guest-init.sh` (on the control disk, so it comes
with the server) mirrors the build log to the serial port. Until the
reviewed helper is installed with `setup-host.sh` and `selftest.sh` passes
again, the server works as before; the live stream then shows status changes
and the stored log at the end, and a cancel of a running VM takes effect only
when that VM ends. Install the new server together with the new helper: an
older server would collect the console output in memory. The serial device itself was already
emulated by Firecracker; only the guest driver is new. Kernel messages stay
on tty0 (no `console=ttyS0`).

Measured on the development host (Firecracker 1.18, kernel 6.18.68, direct
mode, 2026-12-19): the serial port carries about 78 KiB/s and 256 KiB arrived
byte-identical. Writing 1 MiB at full speed slowed a CPU-bound loop from 778
to 1869 ms with one vCPU and not measurably with two (735 / 755 ms), so the
guest limits the mirror to 8 KiB per 0.25 s. Boot time is unchanged (0.14 to
0.30 s to init in both modes).

## One-time setup (root)

1. Review `core/sandbox/koval-jail` and `core/sandbox/setup-host.sh`.
2. Run:
   ```bash
   sudo core/sandbox/setup-host.sh /path/to/release-v1.19.0-x86_64 [service-user]
   ```
   The script checks the pinned SHA-256 of `firecracker` and `jailer`
   v1.19.0, installs them under `/usr/local/lib/koval/firecracker/`, creates
   `/srv/koval/{jobs,jail}`, installs the helper and one sudoers line, and
   enables `koval-cgroup.service`.
3. Run the self-test:
   ```bash
   sudo core/sandbox/selftest.sh <guest vmlinux> <guest rootfs.squashfs>
   ```
   It checks that malformed arguments, a missing job and a symlinked input
   are refused, and that other users cannot call the helper. It then runs
   one hello-world job end to end and confirms that the jail and the cgroup
   are cleaned up. Small jobs then check that two runs of one job id have
   nothing in common, that a VM ends with a killed helper, and the stop file.
   `core/sandbox/test-jail.sh` tests the helper without root and without a VM.

**Use the dedicated `koval` user, also on a development machine.** The
service user can run the helper as root without a password. If that user
were your own login account, every process running as you could reach that
root entry point: build scripts of untrusted projects, other agents, the
browser. A bug in the helper would then become root without a password.
`setup-host.sh` accepts another user name only for special cases.

### Limits for all runs

Two settings in `/etc/koval/jail.conf` (`NAME=number`, one per line) hold for
all VMs together. `setup-host.sh` keeps them when it runs again.

| Setting | Without it | Meaning |
|---|---|---|
| `MAX_RUNS` | one per CPU, at least 4 | VMs at the same time; one more is refused. Not below `KOVAL_MAX_CONCURRENT_BUILDS` of the server |
| `MAX_TOTAL_MEM_MIB` | three quarters of the memory | memory that all VMs use together, at least 128 |

The memory limit does not keep a VM from starting. When the VMs reach it, the
kernel ends one of them and that build fails with code 137 in its message. On a
small machine choose `KOVAL_FC_MEM_MIB` at least 256 MiB below the limit. A new
value holds from the next build on; a value below what running VMs use ends
some of them. The file is part of the cache key, so the next build of each
project runs again.

## Running the server as a service

`deploy/systemd/` holds the unit, an environment template and an installer:

```bash
cargo build --release -p server
sudo KOVAL_FETCH_SYSROOT=/path/to/pinned/rust/toolchain \
     deploy/systemd/install-service.sh target/release/server
```

Paths are filled in at install time:

- `KOVAL_DATA_DIR`: defaults to the data directory that `setup-host.sh`
  configured (`/etc/koval/jail.conf`), otherwise `/srv/koval`.
- `KOVAL_IMAGES_DIR`: the guest kernel and root filesystems; defaults to
  `/usr/local/lib/koval/images`.
- `KOVAL_FETCH_SYSROOT`: a pinned Rust toolchain readable by `koval`;
  needed when `server.env` is first created.

The build scripts put the SWARog commit into the image names, so the template
holds the patterns `vmlinux*`, `koval-rust-*.squashfs` and `koval-c-*.squashfs`.
For a line that `server.env` does not have yet, the installer writes the newest
matching file of the images directory, or leaves it empty and says so. It never
changes a line that is there: after adding or replacing images set
`KOVAL_FC_KERNEL`, `KOVAL_FC_ROOTFS` and `KOVAL_FC_ROOTFS_C` in
`/etc/koval/server.env` to your files and restart `koval.service`. Without a
C/C++ image `KOVAL_FC_ROOTFS_C` stays empty. Builds need the kernel; those of a
language also its image, or a [plugin](plugins.md#a-plugin-in-a-build) that builds
it. While a name points to no file, every job fails with "sandbox not
configured": the installer warns about such a line. `KOVAL_FC_BLOCKS` names the
[blocks](install.md#blocks-more-tools-for-the-build-images) of the server, `name=/path`
with commas between them; the installer does not set it, and does not look for its
files.

- The service runs as `koval`. Its data lives in
  `<data dir>/{db,artifacts,tmp,jobs}`, and its settings in
  `/etc/koval/server.env` (`root:koval 0640`). That file is not
  overwritten on reinstall; only keys that are new in the template are
  added.
- It listens on `127.0.0.1:8090` (`KOVAL_BIND`, `KOVAL_PORT`). The template gives each VM 2 vCPUs and 4096 MiB (`KOVAL_FC_VCPUS`, `KOVAL_FC_MEM_MIB`; the server's own default is 2048 MiB). Put a
  TLS-terminating reverse proxy with hybrid post-quantum key exchange in
  front of it before exposing it to other machines ([settings](install.md#key-exchanges-in-the-web-server)).
- Nobody signs in without the identity provider of `KOVAL_OIDC_ISSUER`
  ([auth-keycloak.md](auth-keycloak.md)).
- `NoNewPrivileges`, `ProtectKernelTunables`, `ProtectControlGroups` and
  `PrivateDevices` are not set, on purpose. `ProtectKernelTunables`
  overmounts parts of `/proc`, after which the kernel refuses the fresh
  procfs mount that the bwrap fetch sandbox needs. The service reaches the root helper through sudo, the
  helper creates per-job cgroups in the service's mount namespace, and VMs
  need `/dev/kvm`.
- On Ubuntu, AppArmor can refuse `bwrap` its user namespace:
  [install.md](install.md#ubuntu-bwrap-and-apparmor).
- Build results are signed only when the server has keys:
  [install.md](install.md#signing-keys).

### Updating the server

Install the new build with `install-service.sh` as above. Programs stored by
the old server are not served again: the cache key names the running
executable (and the jail helper and the vendoring `cargo`), so the first build
of each project after an update is slower, and `koval plan` answers `miss`
until then. A restart without an update keeps the cache. The old archives stay
in `<data dir>/artifacts` and take the same space as before; see
[architecture.md](architecture.md#cache-key-and-optimization-mapping).

### Updating Firecracker and the guest kernel

`deploy/setup.sh` does not do this: it leaves an installed Firecracker and a kernel named in `server.env` as they
are. By hand, in one terminal, from the new checkout, with no build running (a restart ends running builds).

**1. Read the present settings.** Note what is printed. If one of the values is empty, stop here.

```bash
DATA=$(sudo sed -n 's/^JOBS_BASE=\(.*\)\/jobs$/\1/p' /etc/koval/jail.conf)
OLD=$(sudo sed -n 's/^KOVAL_FC_KERNEL=//p' /etc/koval/server.env)
ROOTFS=$(sudo sed -n 's/^KOVAL_FC_ROOTFS=//p' /etc/koval/server.env)
KERNEL=/path/to/vmlinux-6.18.71-koval      # the new kernel, under a name of its own
RELEASE=/path/to/release-v1.19.0-x86_64
IMAGES=$(dirname "$OLD"); NEW=$IMAGES/$(basename "$KERNEL"); BEFORE=/usr/local/lib/koval/before-$(date +%Y%m%d%H%M%S)
printf '%s\n' "data: $DATA" "old kernel: $OLD" "new kernel: $NEW" "image: $ROOTFS" "way back: $BEFORE"
```

**2. Install and test.** This is one command that ends at the first error. `cmp` is there because `copy-images` never
replaces a file of the same name. `setup-host.sh` needs the data directory again (without it the helper would point
to `/srv/koval`) and installs the helper of the checkout too.

```bash
sudo systemctl stop koval.service && sudo mkdir "$BEFORE" &&
sudo cp -a /usr/local/lib/koval/firecracker/{firecracker,jailer} /usr/local/libexec/koval/koval-jail "$BEFORE/" &&
sudo KOVAL_DATA_DIR="${DATA:?}" core/sandbox/setup-host.sh "$RELEASE" &&
sudo deploy/setup-lib/root.sh copy-images "$IMAGES" "$KERNEL" && sudo cmp "$KERNEL" "$NEW" &&
sudo core/sandbox/selftest.sh "$NEW" "$ROOTFS" && echo "GOOD: go on with step 3"
```

**3. Only after `GOOD`:** use the new kernel and start. Otherwise take the way back below.

```bash
sudo deploy/setup-lib/root.sh env-set --replace "KOVAL_FC_KERNEL=$NEW"
sudo systemctl start koval.service
```

Then build one project of each language. The kernel and the helper are part of the cache key, so the first build of
each project is slower. The kernels 6.18.68 and 6.18.71 start with Firecracker 1.18.0 and 1.19.0 in every combination.

**The way back**, from any point after the copies were made. The old kernel file stays where it was. In a new terminal
set `BEFORE` (`ls -d /usr/local/lib/koval/before-*`) and `OLD` (the old kernel of step 1) again.

```bash
sudo systemctl stop koval.service
sudo install -m 0755 "${BEFORE:?}/firecracker" "$BEFORE/jailer" /usr/local/lib/koval/firecracker/ &&
sudo install -m 0755 "$BEFORE/koval-jail" /usr/local/libexec/koval/koval-jail &&
sudo deploy/setup-lib/root.sh env-set --replace "KOVAL_FC_KERNEL=${OLD:?}" &&
sudo systemctl start koval.service
```

## Undo

```bash
sudo systemctl disable --now koval.service koval-advisories.timer      # if they were installed
sudo rm /etc/systemd/system/koval.service /etc/systemd/system/koval-advisories.{service,timer} /etc/koval/server.env
sudo systemctl disable --now koval-cgroup.service
sudo rm /etc/systemd/system/koval-cgroup.service /etc/sudoers.d/koval-jail /etc/koval/jail.conf
sudo rm -r /usr/local/libexec/koval /usr/local/lib/koval
sudo rmdir /sys/fs/cgroup/koval            # once no jobs are running
sudo userdel koval                         # only if it was created by setup
# /srv/koval holds job data; remove it after checking its contents.
```

## Guest images

The guest kernel is built from kernel.org sources (signature verified) with
Firecracker's minimal microVM configuration and no loadable modules. The
root filesystem is Debian stable (trixie), built with `mmdebstrap` from the
signed Debian archive. All images are hashed and will be signed with the
server's post-quantum keys (`provenance.md`).

### Status

On 2026-12-17 setup was run on the development host with the dedicated
`koval` user. `selftest.sh` passed 9/9: refusals, the symlinked-input
refusal, helper access limited to `koval`, a hello-world job through the
jailer, and cleanup of both the jail and the cgroup.

End-to-end on 2026-12-17, as the `koval` user, in `firecracker` (jailed)
mode: a project depending on `itoa` from crates.io was vendored in the bwrap
fetch phase and built `--offline --locked` in a jailed microVM. The returned
binary ran on the host and printed the expected output (test
`test_build_in_vm_with_vendored_dependency`, 8.7 s). After the self-test
changes, an 8 GiB sparse input disk is staged in about 1 s (12/12).

First build through the API on 2026-12-17, with the service running as
`koval` in jailed mode: `sharkdp/hexyl` v0.17.0, 68 crates.io packages
vendored in the fetch phase, built in a jailed microVM in 56 s. The
downloaded archive matched the server's SHA-256, and the binary ran on the
host.

Finding at the time: hexyl has no `koval.toml`, so no rule applied and the
binary targeted baseline x86-64, with no AVX despite the profile. This was
fixed afterwards by server-side default hardware rules (profile →
`target-feature`) for projects without `koval.toml`; see `koval-toml.md`.

### Images

The two images of 2026-12-24 are the current ones, installed with server commit
`27780eb` on 2026-12-25.

| Image | Version | SHA-256 |
|---|---|---|
| Guest kernel `vmlinux` | Linux 6.18.68 (LTS), signature by Greg Kroah-Hartman `647F 2865 4894 E3BD 4571 99BE 38DB BDC8 6092 693E` verified; config based on Firecracker v1.18.0 `microvm-kernel-ci-x86_64-6.18.config`, no modules, no virtio-net or vsock, `INIT_ON_ALLOC_DEFAULT_ON`; gcc 13.3 | `3c110bd01fd64064ffa554cd6243d4bc7da3e5da7e4dab7da34da48e572d2608` |
| Guest kernel `vmlinux`, 2026-12-25 | Linux 6.18.71 (LTS), the same signing key; built by `core/sandbox/kernel/build.sh` with the `config` beside it: as above, without `/dev/cpu/*/msr`, `iopl`/`ioperm` and the memory probe file, with kernel lockdown in integrity mode; gcc 13.3. The VM tests of the server passed with it and Firecracker 1.19.0. File `vmlinux-6.18.71-koval`. Not installed yet | `04e044f8a4140e1e98a4df68fa64379be13a9b52ec3a496b92d72b7fa3827922` |
| Root filesystem (squashfs, zstd) | Debian 13.8 trixie, `mmdebstrap --mode=unshare --variant=minbase`, 195 packages (gcc 14.2, clang/lld/llvm 19.1.7, cmake 3.31, git 2.47); trust chain from the bookworm release key | `fa945da8cfc74eb9fec53f69e54a210b5fe872f6d729c1767657c230120f4982` |
| Rust plugin root filesystem (squashfs, zstd) | Debian 13 trixie + Rust 1.100.1 (LLVM 23.1.5) in `/opt/rust`, targets x86_64 gnu/musl, i686 gnu/musl, aarch64, armv7, armv6 and wasm32; cross gcc for aarch64/armhf, musl-tools; `llvm-profdata` matching rustc; `/etc/koval/plugin.json`. The Rust channel manifest's signature is verified against the pinned release key `108F 6620 5EAE B0AA A8DD 5E1C 85AB 96E6 FA1B E5FE`. Built by `plugins/rust/build-rust-image.sh` | `aa990ccae83dc7783fdac67b45fc8e671a8300a333614e2813c833e30a30c18b` |
| C/C++ root filesystem with SWARog (squashfs, zstd), 2026-12-18 | Debian 13 trixie, `mmdebstrap --mode=unshare --variant=minbase`, 216 packages (gcc 14.2, clang-19 / llvm-19-dev `1:19.1.7-3+b1`, cmake 3.31, python3 3.13), archive keys limited to the two RSA-4096 trixie automatic keys. SWARog 0.5 from commit `dc3afb0d81fb` built inside against Debian's shared libLLVM 19 (`/usr/lib/koval/swarog/`, manifest `/etc/koval/swarog.json`, plugin sha256 `370775e1...2e58`); smoke test and SWARog `ctest` without SDE (13/13) passed during the build. File `koval-c-swarog-dc3afb0d81fb-trixie.squashfs`, built by `plugins/c/build-c-image.sh`. Installed 2026-12-18 | `8f12c21eeb262076297d8e94916079d347332cbaefac15d6246a2db8bec7964a` |
| Rust plugin root filesystem with SWARog (squashfs, zstd), 2026-12-19 | As the Rust image above (Rust 1.100.1), 254 packages including python3, plus SWARog 0.5 from commit `e81cec3b30de`: the plugin built inside against the LLVM 23.1.5 sources of this rustc, and the `RUSTC_WRAPPER` (`/usr/lib/koval/swarog/`, manifest `/etc/koval/swarog.json`, plugin sha256 `580f4b1b...7d48`); smoke test passed during the build. File `koval-rust-1.100.1-swarog-e81cec3b30de-trixie.squashfs`, built by `plugins/rust/build-rust-image.sh`. A validation build, not installed; replaced by the build from `4009f3cb62c0` below | `be98530278baea24736063a70a2071467af0aa788eeca451fa4093d2c1bde3c8` |
| C/C++ root filesystem with SWARog (squashfs, zstd), 2026-12-19 | As the C/C++ image with SWARog above (216 packages, the same LLVM packages), with SWARog from commit `4009f3cb62c0`: rule core, plain `fma-unfused`. Plugin sha256 `8487bd95...1b26`; smoke test and `ctest` without SDE and without the mutation test (14/14) passed during the build. File `koval-c-swarog-4009f3cb62c0-trixie.squashfs`. Installed 2026-12-19; replaced 2026-12-21 | `d85fb38a2d8de2de8918ee910233b2fc0d8584df273d15d3444040b585ba17e3` |
| Rust plugin root filesystem with SWARog (squashfs, zstd), 2026-12-19 | As the Rust image with SWARog above (254 packages), from commit `4009f3cb62c0`. Plugin sha256 `18855fee...7aa7`, wrapper sha256 `15149b5a...0e45`; smoke test passed during the build. File `koval-rust-1.100.1-swarog-4009f3cb62c0-trixie.squashfs`. Installed 2026-12-19; replaced 2026-12-21 | `fb36c0ad9b61dafe9a5fb4ab337775c3637404e8b624cb604e7399254932f1a9` |
| Rust plugin root filesystem with SWARog (squashfs, zstd), 2026-12-21 | As the Rust image with SWARog above (254 packages), SWARog 0.5 from commit `3712bfc03e38`. Smoke test passed during the build. File `koval-rust-1.100.1-swarog-3712bfc03e38-trixie.squashfs`. Installed with server commit `80aa32d`; replaced 2026-12-22 | `8a0f622bcbb9a3c6f22269affd8a3017cbde3020f801e7f60a61295b0954f6cb` |
| C/C++ root filesystem with SWARog (squashfs, zstd), 2026-12-21 | As the C/C++ image with SWARog above (216 packages), SWARog 0.5 from commit `3712bfc03e38`. Smoke test and `ctest` without SDE and without the mutation test (17/17) passed during the build. File `koval-c-swarog-3712bfc03e38-trixie.squashfs`. Installed with server commit `80aa32d`; replaced 2026-12-22 | `0c36f948fb9b013eecaefe5302f3110e0f3d89a812b8ab4266e3aa1748dac2ae` |
| Rust plugin root filesystem with SWARog (squashfs, zstd), 2026-12-22 | As the Rust image with SWARog above (254 packages, LLVM 23.1.5), SWARog 0.5 from commit `d597d89758a4`. Smoke test passed during the build. File `koval-rust-1.100.1-swarog-d597d89758a4-trixie.squashfs`. Installed with server commit `4faacba` | `157b9fda25635c2462a0eb032d9d640608c0d9743db129a0597aaa1ff7588554` |
| C/C++ root filesystem with SWARog (squashfs, zstd), 2026-12-22 | As the C/C++ image with SWARog above (216 packages, LLVM 19.1.7), SWARog 0.5 from commit `3c55ea188cf0`. Smoke test and `ctest` without SDE and without the mutation test (17/17) passed during the build. File `koval-c-swarog-3c55ea188cf0-trixie.squashfs`. Installed with server commit `4faacba` | `63cd5f144115199531a3d1413760fc06a2e4d621f6f7e3e8e113d5e8e8496bb7` |
| Rust plugin root filesystem with SWARog (squashfs, zstd), 2026-12-24 | As the Rust image with SWARog above (254 packages), with Rust 1.101.0 (LLVM 23.1.8), SWARog 0.5 from commit `a557ba5dc98d`. Plugin sha256 `ef4728a4...874f`; smoke test passed during the build, the 17 VM tests of the server passed with it. File `koval-rust-1.101.0-swarog-a557ba5dc98d-trixie.squashfs`. Installed with server commit `27780eb` | `773170a46d7951e53c9b2f82d1c455cc67cebee7a51eccb262adc6e6b46fbce1` |
| C/C++ root filesystem with SWARog (squashfs, zstd), 2026-12-24 | As the C/C++ image with SWARog above (245 packages, LLVM 19.1.7), SWARog 0.5 from commit `a557ba5dc98d`. Smoke test and `ctest` without SDE and without the mutation test (26/26) passed during the build. File `koval-c-swarog-a557ba5dc98d-trixie.squashfs`. Installed with server commit `27780eb` | `70e39120baca77a25d560bbe732f645876729f24e24c64337885f97579663c54` |

The server uses the kernel (`KOVAL_FC_KERNEL`) and the **Rust plugin image**
(`KOVAL_FC_ROOTFS`) for Rust jobs, and the C/C++ image (`KOVAL_FC_ROOTFS_C`)
for C/C++ jobs. The C/C++ image with SWARog replaces the plain Debian image
once `KOVAL_FC_ROOTFS_C` points to it. Without the SWARog manifest in the image,
C/C++ jobs still build. Under `[swarog] enable = "auto"`, an out-of-target build
then fails with `KV-B0002`, and `enable = true` fails with `KV-B0003`. The same
holds for Rust jobs and the Rust image since 2026-12-19. Many Rust crates contain
CPUID-guarded AVX2 code, so switch `KOVAL_FC_ROOTFS` to an image with SWARog
together with that server version.

The server reads the SWARog manifest out of the images with
`unsquashfs -cat`. The host therefore needs `squashfs-tools`, which the image
build also uses.

Archives of [`[[fetch]]`](koval-toml.md#sources-the-build-would-download-fetch) are unpacked in `bwrap` with
`gzip`, `xz`, `bzip2` and `zstd` of the host. Without one of the four, archives of
that kind are refused and the message names the program.

The kernel is built by `core/sandbox/kernel/build.sh OUTDIR` with the `config` beside it, the images by
`plugins/rust/build-rust-image.sh` and `plugins/c/build-c-image.sh`.

Known gaps:

- `i686-unknown-linux-musl` links through a `gcc -m32` wrapper, as the
  Dockerfile does. That is enough for pure Rust; crates that link C code
  would see glibc headers. A pinned musl cross toolchain is still to do.
- The Rust release key fingerprint was checked against the key served by
  static.rust-lang.org only, with no second channel.

- The rootfs is not bit-reproducible yet: `build-c-image.sh` can pin a snapshot.debian.org date (`SNAPSHOT`, optional), `build-rust-image.sh` cannot.
- The kernel keeps PCI and ACPI on (the VM boots with `pci=off`).
- No image is signed yet. Signing them with the post-quantum keys is still open (`provenance.md`, "Deferred").
