# Install

## With the wizard

On the machine that will build (Linux x86_64 with KVM and systemd), from a fresh checkout, as yourself
(not with `sudo`):

```bash
deploy/setup.sh --check    # only looks: what is there, what is missing, what to do about it
deploy/setup.sh            # asks a few questions, shows the plan, asks once, does it
```

It ends with your own administrator account (with a second factor), your `koval` logged in, the server's
address and one command to try. It speaks Polish with a Polish locale, else English.

- It shows every command that runs as root before anything changes, and asks for `sudo` only for those.
- Stopped or failed? Run it again: finished steps are skipped.
- An existing installation is not overwritten. Before a change to it, settings and the database are saved
  (`/etc/koval/backup-<stamp>`, `<data dir>/backup/<stamp>`).
- It asks before downloading anything: system packages (apt), Rust libraries (crates.io), Rust
  (static.rust-lang.org), Firecracker (GitHub), the Keycloak image (quay.io).
- You need no password from any file. You make your account in the wizard and set up the second factor at
  the first login, with an authenticator app.

You need beforehand: `rustup` (to build KOVAL and for the toolchain of Rust builds), and, unless you have an identity
provider of your own, Docker with the compose plugin (for Keycloak). The server needs `git` 2.37 or newer to fetch sources.

### Only the account

For an installation that exists:

```bash
deploy/setup.sh --account
```

Run it as the user who installed Keycloak. It installs and restarts nothing: it saves the realm's login
settings (without users), creates the account, updates your `koval` command if it cannot log in, and logs
you in. If the server still has the old sign-in, run `deploy/setup.sh`.

### Unattended

```bash
deploy/setup.sh --yes --answers answers.txt
```

With an identity provider of your own, the answers file holds `keycloak=no`, `issuer=<address>` and, where they
differ from `koval-api` and `koval-cli`, `audience=` and `cli_client_id=`. What the provider has to offer, and what it
cannot do yet (roles), is in [auth-keycloak.md](auth-keycloak.md#a-provider-of-your-own).

`key=value` lines: `data_dir`, `keycloak` (yes/no), `listen` (ADDRESS:PORT), `download` (yes/no, default
no), `images_dir`, `firecracker_dir`, `rust_toolchain`, `server_binary`, `cli_binary`, `pause_lock`,
`signing_keys` (yes/no, [signing keys](#signing-keys)), `apparmor` (yes/no, [AppArmor](#ubuntu-bwrap-and-apparmor)). Never a
password: the account needs a person, so finish with `deploy/setup.sh --account` on a terminal. `sudo` must
work without a password.

## Guest kernel and images

Builds run in virtual machines that need a kernel and root filesystems. **Nobody publishes them**; build
them yourself. Without them the server installs and runs, but no build works.

| File | What | Size | How |
|---|---|---|---|
| `vmlinux*` | guest kernel | | `core/sandbox/kernel/build.sh OUTDIR`: Linux 6.18 from kernel.org, based on Firecracker's microVM configuration, no modules ([details](deployment-firecracker.md#guest-images)). Its result is `OUTDIR/vmlinux`; give it a name with the version, `vmlinux-6.18.71-koval` |
| `koval-rust-*.squashfs` | Rust builds | about 0.9 GB | `plugins/rust/build-rust-image.sh KEYRING MMDEBSTRAP` |
| `koval-c-*.squashfs` | C/C++ builds (optional) | about 0.4 GB | `plugins/c/build-c-image.sh KEYRING MMDEBSTRAP` |

What the scripts need is written at their top (network, and gcc 13 for the kernel; a Debian keyring, `mmdebstrap`
and `uidmap` for the images).
Put the files in one directory outside your home and give it to the wizard. If the wizard already installed
without them, run `deploy/setup.sh` again and name the directory.

### C, C++ and Rust as plugins

A language can also come as a signed [plugin](plugins.md#a-plugin-in-a-build) that an administrator authorizes: `c` instead of
`koval-c-*.squashfs`, `rust` instead of `koval-rust-*.squashfs`. **An installation without them goes on as before**, and an update
of the server changes nothing by itself. The wizard does not do these steps. For C and C++ (for Rust write `rust` for `c`):

```bash
# once: keys for signing; the secret ones stay with you
koval plugin keygen --publisher my-koval --name "My KOVAL" --keys ~/koval-plugin-keys
# the package: from the finished image, without network or root
plugins/c/build.sh --image koval-c-*.squashfs --sha256 "$(cut -d' ' -f1 koval-c-*.sha256)" \
    --publisher ~/koval-plugin-keys/publisher.json --koval ~/.local/bin/koval --output .
koval plugin sign c-0.1.0.kovalplugin-unsigned --keys ~/koval-plugin-keys --output .
koval plugin check c-0.1.0.kovalplugin --publisher ~/koval-plugin-keys/publisher.json
# the publisher first: approve it (below), or the import is refused
koval admin plugin publisher add ~/koval-plugin-keys/publisher.json
# into the import folder of the server
sudo install -o koval -g koval -m 0640 c-0.1.0.kovalplugin /srv/koval/db/plugin-store/import/
koval admin plugin import c-0.1.0.kovalplugin
koval admin plugin list                        # the digest
koval admin plugin authorize sha384:...
```

`publisher add` and `authorize` only ask: you approve each with `koval approve`, on a computer that you
[added](second-factor.md). A new server where nobody has a computer yet: root does both on the server
([emergency.md](emergency.md)). Builds of the language use the server's own image until `authorize` is approved, and the plugin
alone from the next build on. Then `KOVAL_FC_ROOTFS_C` (for Rust `KOVAL_FC_ROOTFS`) may stay empty. The
way back is `koval admin plugin remove`: with the own image still set, it builds again. The first build of each project after
such a change is not answered from the cache.

### SWARog as a plugin

The two images hold SWARog, so nothing has to be done for it. It can also come as a signed plugin of its own, which an
administrator can authorize, switch off and block apart from the compilers ([what that changes](plugins.md#a-plugin-in-a-build)).

1. Install the jail helper of this version again: `sudo core/sandbox/setup-host.sh /path/to/release-v1.19.0-x86_64`. With an
   older one a build that needs SWARog from the plugin says that the helper is too old.
2. Make the package from both finished images. They must come from the same source of SWARog, and the images that your builds
   run in must have the same compilers:

```bash
plugins/swarog/build.sh --c-image koval-c-*.squashfs --c-sha256 "$(cut -d' ' -f1 koval-c-*.sha256)" \
    --rust-image koval-rust-*.squashfs --rust-sha256 "$(cut -d' ' -f1 koval-rust-*.sha256)" \
    --publisher ~/koval-plugin-keys/publisher.json --koval ~/.local/bin/koval --output .
```

3. Sign, check, import and authorize `swarog-0.1.0.kovalplugin-unsigned` as above.

Now the images may also be made without SWARog, with `SWAROG=0` before both image scripts. The way back is
`koval admin plugin remove`; then the images need their own SWARog again.

## Installing a program on another computer

On a computer that is signed in: `koval install-code <project>` (or the panel). On the other one, run the line it
prints and type the code. It needs `curl`; with `wget` alone it works, and BusyBox `wget` shows the pass to other
users of that computer while it runs (`ps`). [api.md](api.md#installing-on-another-computer).

Programs go to `~/.local/bin`, or with `sudo` to `/usr/local/bin`; libraries, headers and other files into `lib`,
`include` and `share` beside it. The installer asks once, with a list, before it

- installs a program with the name of a command that the computer already has,
- replaces any file that it did not put there itself for the same project and from the same server,
- installs a library that programs would load instead of one of the system's (in your home: once `~/.local/lib` is in
  `LD_LIBRARY_PATH`),
- installs a file that the desktop or the system starts by itself (systemd, D-Bus, udev, autostart) or that a language
  runs at every start (such as Python's `*.pth`), or an entry of the menu that takes the place of one the system has. With
  `sudo` it asks about every entry of the menu.

Without a terminal it stops instead, installs nothing and shows the line that accepts exactly that list
(`curl ... | KOVAL_INSTALL_REPLACE='...' sh`). Its own files are updated without a question.

## Signing keys

A new installation gets the keys that sign build results ([provenance.md](provenance.md)): the wizard runs the
server's own command as the service user and shows the two fingerprints. The public keys are at `GET /keys` of the
server. The secret keys are the `*.key` files in `<data dir>/db/provenance-keys` (readable by the service alone):
**put that directory into your backup**, somewhere nobody else reads. The wizard's own backup does not hold them.

On an installation that has none, `deploy/setup.sh --check` says so and `deploy/setup.sh` offers to make them
(unattended: `signing_keys=yes`). Existing keys are never overwritten. By hand:

```bash
sudo deploy/setup-lib/root.sh keys /srv/koval
```

In the same directory lies `factor.key`, with which the server checks the one-time codes of the
[second factor](second-factor.md). The server makes it at its first start. If it is lost, no new computer can be added
until the old file is back; those that were added stay. If it is gone for good, stop the server, make it forget the
old one (`sudo -u koval sqlite3 /srv/koval/db/koval.db "DELETE FROM server_facts WHERE name = 'key'"`) and start it: it makes a new one.

**Putting back an older database** puts the second factors back as they were on that day. A computer that was removed
since then counts again, one that was added since then is unknown, and a one-time code that was used since then can be
used again until its 10 minutes are over. Afterwards let every administrator look at `koval computer list`.

## Ubuntu, bwrap and AppArmor

Ubuntu 23.10 and later restrict unprivileged user namespaces through AppArmor
([Ubuntu security documentation](https://documentation.ubuntu.com/security/security-features/privilege-restriction/apparmor/),
[explanation](https://discourse.ubuntu.com/t/understanding-apparmor-user-namespace-restriction/58007)). KOVAL
fetches Rust dependencies inside `bwrap`, so without a profile for it Rust projects do not build, and the server
reports the failure as a problem of `Cargo.lock` or crates.io.

`deploy/setup.sh --check` tries `bwrap`. Where it is refused, the wizard asks before it installs the
distribution's own profile `bwrap-userns-restrict` (unattended: `apparmor=yes`) and then tries `bwrap` once more the
way the service runs it. The profile allows `bwrap` for every user of the computer and gives programs started
inside it no extra rights; Ubuntu had to withdraw it once from the default set because it broke Flatpak
([bug 2072811](https://bugs.launchpad.net/ubuntu/noble/+source/apparmor/+bug/2072811)). KOVAL never switches the
restriction off for the whole machine (`kernel.apparmor_restrict_unprivileged_userns`). By hand:

```bash
sudo deploy/setup-lib/root.sh apparmor-bwrap
```

It takes the profile from `/usr/share/apparmor/extra-profiles`, or else takes that one file out of the package
`apparmor-profiles` without installing the package (its other profiles are experimental), puts it into
`/etc/apparmor.d` and loads it.

To undo: `sudo apparmor_parser -R /etc/apparmor.d/bwrap-userns-restrict` and remove the file.

## Where it listens

The server listens on `127.0.0.1:8090` and Keycloak on `127.0.0.1:8180`. From another computer:

```bash
ssh -L 8090:127.0.0.1:8090 -L 8180:127.0.0.1:8180 you@the-build-machine
```

A public address needs your own TLS proxy, which the wizard does not set up; accounts work only on the
machine itself or through such a tunnel.

### The web server in front

KOVAL's programs (`koval`, the panel, and the server when it asks the identity provider) accept only these key
exchanges, the strongest first: SecP384r1MLKEM1024 and X25519MLKEM768, which stay closed to a quantum computer, and
P-384 for servers without them. A web server that knows only X25519 and P-256 is refused, and `koval` says so. The same holds for the
web server in front of Keycloak, for the receivers of webhooks and for the mail server.

| Web server | Post-quantum | What to do |
|---|---|---|
| nginx with OpenSSL 3.5 or newer (Debian 13) | yes | nothing (`X25519MLKEM768` is in OpenSSL's own list), or the stricter line below |
| nginx with an older OpenSSL (Debian 12, Ubuntu 24.04) | no, P-384 | works; do not take `secp384r1` out of `ssl_ecdh_curve`. Plan the update |
| Caddy 2.10 or newer | yes | nothing; the stricter line below adds P-384 |
| Caddy 2.9 | no, P-384 | works; update it |
| Caddy 2.8 or older | no | does not work without `curves secp384r1`; update it |

```nginx
# nginx, in server { }: the strongest first, no 256-bit curve alone
ssl_protocols TLSv1.3;
ssl_ecdh_curve "SecP384r1MLKEM1024:X25519MLKEM768 / secp384r1";
```

```text
# Caddyfile, in the site block (Caddy 2.11 has no secp384r1mlkem1024 yet)
tls {
    curves x25519mlkem768 secp384r1
}
```

Which one is used, seen from another computer (OpenSSL 3.5 or newer):

```bash
openssl s_client -connect koval.example.org:443 -groups SecP384r1MLKEM1024:X25519MLKEM768:P-384 </dev/null | grep -i 'group'
```

Browsers of the last years know X25519MLKEM768 or P-384, so people notice nothing. Sources: nginx,
[ssl_ecdh_curve](https://nginx.org/en/docs/http/ngx_http_ssl_module.html#ssl_ecdh_curve); Caddy,
[tls](https://caddyserver.com/docs/caddyfile/directives/tls).

## Roles and mail

`KOVAL_ROLE_MAP` in `/etc/koval/server.env` names a file with the identity provider and the roles of people and programs
([roles.md](roles.md), with examples for Keycloak and Google). Without it the server works with the `KOVAL_OIDC_*`
settings. After a change of the file: `systemctl reload koval`; a file with a mistake changes nothing.
The `KOVAL_SMTP_*` settings in the same place switch on mail to administrators about requests for access.
The mail server must know one of the key exchanges [above](#the-web-server-in-front). Gmail, Office 365, Fastmail,
Amazon SES, OVH, Interia and Onet did on 31 December 2026; `smtp.wp.pl` and `poczta.o2.pl` knew only P-256. For such a
server there is `KOVAL_SMTP_OLD_CURVES=1`: whoever records the connection today may read the password of the mailbox once
such a curve is broken, so use a mailbox that serves nothing else.

## Restarts and updates

`sudo systemctl restart koval.service` is safe at any time, but it ends the builds that are running: they are
`failed` with `KV-I0001` and have to be started again. Waiting jobs stay in the queue. The first update to a server
that keeps the whole request also ends the jobs that were waiting at that moment, because the older server did not
record all of it. An install script that is asking for the status while the server is down asks up to 60
times in all, 2 seconds apart, then stops with an error; run it again. Details: [architecture.md](architecture.md#what-a-restart-does).

Before a server program is replaced, `install-service.sh` (and the wizard) asks the new one, as the service user,
whether it starts with the settings (`koval-server --check-config`). If not, it says why and nothing is changed.

After an update look at these (`deploy/setup.sh --check` prints them too):

- `KOVAL_TRUSTED_PROXY` is one plain IP address, else the server does not start.
- `KOVAL_PUBLIC_URL` is `http(s)://host[:port]`; else the installer of programs answers 400.
- An identity provider of your own answers over https (plain http only on the same computer) without redirects.
- A panel with a client secret needs `KOVAL_OIDC_ISSUER` ([panel.md](panel.md)).
- A build in a VM wants about 8 GiB free (7 GiB and three times its source).
- `MAX_RUNS` and `MAX_TOTAL_MEM_MIB` of `/etc/koval/jail.conf` limit all VMs together
  ([deployment-firecracker.md](deployment-firecracker.md)); they come with the jail helper (`setup-host.sh`).

## Known vulnerabilities

The installation also starts `koval-advisories.timer`. Every hour it fetches the public lists of known vulnerabilities, as a user
of its own without any right. Without it, or without a network, builds go on and every verdict says that the data are missing or old.
Policy and trouble: [guard.md](guard.md).

## By hand

The wizard runs these; you can too. First build the kernel and the images ([above](#guest-kernel-and-images)):
the two scripts leave `build/rust-image/koval-rust-1.101.0-swarog-<commit12>-trixie.squashfs` and
`build/c-image/koval-c-swarog-<commit12>-trixie.squashfs`, where `<commit12>` is the commit they were built from.
In the block below put the path of your kernel; without a C/C++ image leave out the two mentions of `C_IMAGE`.

```bash
cargo build --release --locked -p server -p koval-cli
sudo core/sandbox/setup-host.sh /path/to/release-v1.19.0-x86_64

# your three files: the kernel (its name must start with vmlinux) and the images, one of each
KERNEL=/path/to/vmlinux-6.18.71-koval
RUST_IMAGE=$(ls -t build/rust-image/koval-rust-*.squashfs | head -n 1)   # the newest one
C_IMAGE=$(ls -t build/c-image/koval-c-*.squashfs | head -n 1)
IMAGES=/usr/local/lib/koval/images              # where the server looks for them
sudo deploy/setup-lib/root.sh copy-images "$IMAGES" "$KERNEL" "$RUST_IMAGE" "$C_IMAGE"
sudo core/sandbox/selftest.sh "$IMAGES/$(basename "$KERNEL")" "$IMAGES/$(basename "$RUST_IMAGE")"

# the toolchain of Rust builds, outside your home: the service cannot read a home directory
rustup toolchain install 1.101.0 --profile minimal
sudo deploy/setup-lib/root.sh copy-toolchain "$(rustup run 1.101.0 rustc --print sysroot)" \
    /usr/local/lib/koval/rust-1.101.0
sudo KOVAL_FETCH_SYSROOT=/usr/local/lib/koval/rust-1.101.0 \
    deploy/systemd/install-service.sh target/release/server

sudo KOVAL_DATA_DIR=/srv/koval OPERATOR="$USER" deploy/keycloak/install.sh
# the P-384 signing keys at once (a timer does it from then on); Keycloak's first start takes a few minutes
until curl -sf http://127.0.0.1:8180/realms/koval/.well-known/openid-configuration >/dev/null; do sleep 5; done
KOVAL_DATA_DIR=/srv/koval deploy/keycloak/rotate-keys.sh
install -D -m 0755 target/release/koval ~/.local/bin/koval      # ~/.local/bin must be on your PATH
```

`install-service.sh` writes into `/etc/koval/server.env` the newest file of `/usr/local/lib/koval/images` that
matches `vmlinux*`, `koval-rust-*.squashfs` and `koval-c-*.squashfs`, and leaves a line empty when there is none.
It never changes a line that is already there: for images added or replaced later, write their names into
`KOVAL_FC_KERNEL`, `KOVAL_FC_ROOTFS` and `KOVAL_FC_ROOTFS_C` yourself.

`install-service.sh` makes no [signing keys](#signing-keys) and says so; make them with `root.sh keys` as shown there.

`install-service.sh` also writes `KOVAL_AUTH_MODE=oidc` and `KOVAL_OIDC_ISSUER` of this local Keycloak into a new
`server.env`; change the issuer there if yours is another one.

And make the account and log in:

```bash
deploy/keycloak/first-account.sh
koval config set-server http://127.0.0.1:8090
koval login
```

More: [deployment-firecracker.md](deployment-firecracker.md), [auth-keycloak.md](auth-keycloak.md).
