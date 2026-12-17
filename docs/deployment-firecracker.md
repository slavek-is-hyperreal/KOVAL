# Deploying the Firecracker build sandbox

Each build job runs in its own Firecracker microVM, started through the
Firecracker **jailer**. The jailer needs root: it sets up the chroot, mount
namespace, cgroups and device nodes, then drops to the job's uid. KOVAL
keeps root to one small helper, `deploy/firecracker/koval-jail`. The service
user may run that helper, and only that helper, through sudo.

## Isolation per job

| Layer | How |
|---|---|
| Hardware virtualisation | KVM microVM with 2 vCPUs by default, no network interface |
| VMM process | Firecracker's default seccomp filters (release build) |
| Filesystem | jailer chroot holding only the job's images; root image read-only |
| Identity | its own numeric uid/gid from 400000–400999, released when the job ends |
| Processes | new PID namespace; killing the supervisor kills everything in it |
| Network | empty network namespace for the VMM, and no NIC in the guest |
| Resources | cgroup v2 `koval/<job>`: `cpu.max`, `memory.max`, `pids.max=64`; `fsize` and `no-file` rlimits; wall-clock timeout |
| Data out | one raw output disk. The host extracts it strictly: regular files and directories only, size caps, no links or absolute paths |

The helper never trusts the caller:

- It accepts only a job UUID and bounded numbers.
- It writes the Firecracker configuration itself.
- It reads and writes the job directory only as the service user, so a
  swapped-in symlink cannot make root touch other files.

## One-time setup (root)

1. Review `deploy/firecracker/koval-jail` and `deploy/firecracker/setup-host.sh`.
2. Run:
   ```bash
   sudo deploy/firecracker/setup-host.sh /path/to/release-v1.18.0-x86_64 [service-user]
   ```
   The script checks the pinned SHA-256 of `firecracker` and `jailer`
   v1.18.0, installs them under `/usr/local/lib/koval/firecracker/`, creates
   `/srv/koval/{jobs,jail}`, installs the helper and one sudoers line, and
   enables `koval-cgroup.service`.
3. Run the self-test:
   ```bash
   sudo deploy/firecracker/selftest.sh <guest vmlinux> <guest rootfs.squashfs>
   ```
   It checks that malformed arguments, a missing job and a symlinked input
   are refused, and that other users cannot call the helper. It then runs
   one hello-world job end to end and confirms that the jail and the cgroup
   are cleaned up.

**Use the dedicated `koval` user, also on a development machine.** The
service user can run the helper as root without a password. If that user
were your own login account, every process running as you could reach that
root entry point: build scripts of untrusted projects, other agents, the
browser. A bug in the helper would then become root without a password.
`setup-host.sh` accepts another user name only for special cases.

## Undo

```bash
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
signed Debian archive. Both images are hashed and will be signed with the
server's post-quantum keys (`provenance.md`).
