# Install

## With the wizard

On the machine that will build (Linux x86_64 with KVM and systemd), from a fresh checkout, as yourself
(not with `sudo`):

```bash
deploy/setup.sh --check    # only looks: what is there, what is missing, what to do about it
deploy/setup.sh            # asks a few questions, shows the plan, asks once, does it
```

It ends with your own administrator account (with a second factor), your `koval` logged in, the server's
address and [what to do next](#the-first-administrator). It speaks Polish with a Polish locale, else English.

- It shows every command that runs as root before anything changes, and asks for `sudo` only for those.
- Stopped or failed? Run it again: finished steps are skipped.
- An existing installation is not overwritten; [`--upgrade`](#upgrade) does that. Before a change to it, settings and the
  database are saved (`/etc/koval/backup-<stamp>`, `<data dir>/backup/<stamp>`).
- The [panel](#the-panel) and the [plugins](#plugins-of-a-release) are offered; the server works without both.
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
`signing_keys` (yes/no, [signing keys](#signing-keys)), `apparmor` (yes/no, [AppArmor](#ubuntu-bwrap-and-apparmor)). For the
[panel](#the-panel): `panel` (yes/no), `oxiterm_binary`, `panel_binary`, `panel_url`, and with an identity provider of your own
`panel_client_id` and `panel_client_secret_file` (the path of a file, never the secret). For [plugins](#plugins-of-a-release):
`plugins_dir`, `plugins` (names with commas, or `none`), `release_list`. Never a password: the account needs a person, so finish
with `deploy/setup.sh --account` on a terminal. `sudo` must work without a password.

## The first administrator

Whoever has the role `koval-admin` at the identity provider does an administrator's ordinary work. Dangerous things, such as
letting a plugin in, need also a key on a computer of yours ([second-factor.md](second-factor.md)). The first person gets the
code for it from root. On a terminal the wizard offers to do all of this; by hand:

1. `koval login`.
2. `koval computer list` shows your number at the identity provider.
3. On the server: `sudo /usr/local/lib/koval/koval-server admin factor code --person NUMBER`. It shows a red frame, asks for the
   number and prints a code for 10 minutes.
4. `koval computer add`, and type that code.

**The server listens on an address of your network with plain http?** Then a computer can be added only through a tunnel, also on
the server itself, because a key signs for the server's own address. On your computer, with 192.168.1.5:8090 as the example:

```bash
ssh -L 8090:192.168.1.5:8090 you@the-server          # leave it open
koval config set-server http://127.0.0.1:8090 && koval login
koval computer add                                   # the code as above
```

**Your provider sends no roles?** Then nobody is an administrator after the first login. The wizard shows your name and number and
asks whether it shall write you into `/etc/koval/roles.json`; by hand `sudo deploy/setup-lib/root.sh roles-admin NUMBER`.
A new installation always has that file ([roles.md](roles.md)); it names `koval` and the panel as the two places where dangerous
acts can be approved. An existing one is never changed.

## Plugins of a release

A release brings a folder with signed plugins (languages, the scanner `doctor`, `swarog`) and the publisher's file
`publisher.json`. The list of what belongs to it, `deploy/release/release.json` with key ids and digests, comes with the
checkout and not with the folder: so a changed file is noticed.

```bash
deploy/setup.sh            # asks for the folder and which ones; unattended: plugins_dir=/path plugins=c,rust
```

- For each file the wizard says what it is, and does not offer one that differs from the list.
- What you choose is let in by root's own command, `server admin release` ([emergency.md](emergency.md)): the publisher once, each
  plugin once. Every administrator is told (`koval admin root`).
- A new server needs at least one language: an image of its own, or a plugin. Without either the wizard says so and stops.
- **What somebody has switched off, blocked or removed stays so,** also at an upgrade; the wizard names it at the end.
- The list also says which built-in roles may [ask the plugins](plugins.md#the-interface-of-a-plugin): whoever may read builds (`koval-read`)
  may read what the doctor found in their own ones. What you have given or taken away yourself for the same version stays:
  `koval admin plugin authorize DIGEST --grant doctor.report.read=koval-read`, then approve it.
- `swarog` as a plugin needs the helper `koval-jail` of this version. If yours is another one, the wizard leaves `swarog` out and
  prints the command that installs the helper. Run it when no build runs, then the wizard again.

There is no release with a list yet. Until then: plugins of your own, as [below](#c-c-and-rust-as-plugins).

## The panel

The [panel](panel.md) shows your builds in a browser or a terminal. It is optional. It needs the program `oxiterm-cli` of the
project OxiTerm, in a version in which every tab of the browser has a sign-in of its own and no address carries a session; the
wizard looks for that and refuses an older one, because there a link from a stranger could put you into *their* session.

```bash
deploy/setup.sh            # asks; unattended: panel=yes oxiterm_binary=/path/to/oxiterm-cli
```

| What it makes | |
|---|---|
| `koval-panel.service`, user `koval-panel` | signs people in and asks the server for them; keeps the sign-ins in memory only |
| `koval-panel-web.service`, user `koval-panel-web` | the pages (OxiTerm), on `127.0.0.1:8081`, and for terminals over SSH on `127.0.0.1:2222`. It reaches nothing but this computer and sees no sign-in |
| `/etc/koval/panel.env` | settings, no secret. Your changes stay |
| `/etc/koval/panel/` | secrets, for root alone: that of the panel's client at the identity provider, and the one the two services share |

**The secrets** are encrypted for this computer with `systemd-creds` (systemd 250 or newer; with the TPM where there is one), and
each service gets only its own, as a [credential](https://systemd.io/CREDENTIALS/). A copy of these files on another computer is
worth nothing: after a move install the panel again. Where systemd cannot do that they are plain files of root, and the
installer says so. With our Keycloak the wizard fetches the client's secret itself. If you change it there, or with a provider of
your own:

```bash
sudo deploy/setup-lib/root.sh panel-secret client-secret < FILE
sudo deploy/systemd/install-panel.sh target/release/koval-panel /usr/local/lib/koval/oxiterm-cli
```

From another computer: `ssh -L 8081:127.0.0.1:8081 -L 8180:127.0.0.1:8180 you@the-server`, then `http://127.0.0.1:8081`.
For the panel in a terminal put public SSH keys into `/var/lib/koval-panel-web/authorized_keys`.

**Taken ports.** The panel wants 8081, 8092 and 2222. Take another one for the pages with `panel_url=http://127.0.0.1:PORT`; the
other two stand in `panel.env`, so with those taken install by hand: write the file first, then run `install-panel.sh`.

**Switched off stays off:** after `systemctl disable --now koval-panel koval-panel-web` an upgrade brings the files up to date and
starts nothing. An installation that did not end (the panel gave no answer) is finished by the next `deploy/setup.sh`.

**A provider of your own, on a server that exists:** the server has to know the panel's client. The wizard looks into the role file and
prints the line that is missing; it does not write into that file.

**To take it away:** `sudo systemctl disable --now koval-panel-web koval-panel`, then delete the two units, `/etc/koval/panel.env` and
`/etc/koval/panel`. The server does not notice.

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

### Blocks: more tools for the build images

A block is a file with tools that the build images do not have; a build that needs them gets them beside those of the image
([what that means](koval-toml.md#tools-that-the-build-image-does-not-have-image-blocks)). There is one, `meson`, with Meson,
ninja and nasm: without it projects with only a `meson.build` are not built. It is made from Debian packages for one
finished image, and serves every image with the same versions of the packages that it needs (libc and Python):

```bash
# 1. the jail helper of this version: an older one cannot give a build blocks
sudo core/sandbox/setup-host.sh /path/to/release-v1.19.0-x86_64
# 2. the block: downloads about 2.5 MB of packages that the image lacks; no root. SNAPSHOT: the one the image was made with, if any
deploy/blocks/build.sh meson --base koval-c-*.squashfs --base-sha256 "$(cut -d' ' -f1 koval-c-*.sha256)" --keyring KEYRING --output .
# 3. beside the images, and its name in the settings
BLOCK=$(ls -t koval-block-meson-*.squashfs | head -n 1)
sudo deploy/setup-lib/root.sh copy-images /usr/local/lib/koval/images "$BLOCK"
sudo deploy/setup-lib/root.sh env-set --replace "KOVAL_FC_BLOCKS=meson=/usr/local/lib/koval/images/$BLOCK"
sudo systemctl restart koval.service
```

**With new build images make the block again**: a block for other versions is refused, and the message names both. The way
back is an empty `KOVAL_FC_BLOCKS`. Builds without a block keep their cache. Instead of `--keyring`, `--debs FOLDER` takes
packages that are already there. KOVAL Guard looks at the packages of a block as at those of the images.

### C, C++ and Rust as plugins

A language can also come as a signed [plugin](plugins.md#a-plugin-in-a-build) that an administrator authorizes: `c` instead of
`koval-c-*.squashfs`, `rust` instead of `koval-rust-*.squashfs`. **An installation without them goes on as before**, and an update
of the server changes nothing by itself. These are the steps for a package of your own; those of a release the wizard
[lets in](#plugins-of-a-release). For C and C++ (for Rust write `rust` for `c`):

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

**The key of the phone codes** lies in a file of its own, which `KOVAL_PHONE_KEY_FILE` names (a whole path). The server makes it at its first start with the
setting, 0600, and takes it only when it is its own and nobody else can read it. It must **not** lie in the folder of the database, also not through a link: a
copy of that folder would hold the secrets of the phones and the key to them. Put it into your backup, apart from the database. Without the setting there are no phone codes. **Set it only when the panel has its own key** ([api.md](api.md#the-panels-own-key)): before that a phone code opens nothing, and
still counts as a second factor of its person. If the file is lost,
no phone code counts until it is back; the server says so at its start and never makes another one by itself. Gone for good: stop the server, let it forget the old one
(`sudo -u koval sqlite3 /srv/koval/db/koval.db "DELETE FROM server_facts WHERE name = 'phone_key'"`), start it, and let everybody set up their phone again.

**Putting back an older database** puts the second factors back as they were on that day. A computer that was removed
since then counts again, one that was added since then is unknown, and a one-time code that was used since then can be
used again until its 10 minutes are over. A phone code that was removed or switched off since then counts again, too. Afterwards let every administrator look at `koval computer list`.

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

### A web server in front

A public address needs a web server of your own with TLS, which the wizard does not set up, and an identity provider that people
reach over https: the login pages of the Keycloak that the wizard installs open only on this computer.
[deploy/web/Caddyfile.example](../deploy/web/Caddyfile.example) is a ready configuration for [Caddy](https://caddyserver.com/docs/),
for the server and the panel; its head says which lines belong into `server.env`. `deploy/web/test-caddy.py` tries its rules
with the real Caddy, without installing anything.

Very old programs know no other curve than P-256, and this configuration does not let them in. The file holds a second block for
them, `koval_tls_with_p256`, with a warning; it counts only where you write its name yourself. **Such a connection may be read later
by whoever records it today**, so use it only for the name that needs it, best never for the panel.

Another web server in front of the panel (nginx, Apache) has to do the same. We have not tried one:

- send every address with `session` in its query to `/`;
- answer `/sessions/` and `/metrics` with 404;
- set `Content-Security-Policy: frame-ancestors 'none'` beside the panel's own, `X-Frame-Options: DENY`,
  `Cross-Origin-Opener-Policy: same-origin` and, for the page itself, `Cache-Control: no-store`;
- drop `X-Forwarded-User`; pass `Host` on, and the WebSocket at `/ws` with a time limit longer than a minute;
- in front of the server allow a header line of 7 kB (nginx: `large_client_header_buffers 4 16k`).

### Key exchanges in the web server

KOVAL's programs (`koval`, the panel, and the server when it asks the identity provider) accept only these key
exchanges, the strongest first: SecP384r1MLKEM1024 and X25519MLKEM768, which stay closed to a quantum computer, and
P-384 for servers without them. A web server that knows only X25519 and P-256 is refused, and `koval` says so. The same holds for the
web server in front of Keycloak, for the receivers of webhooks and for the mail server.

A server that has only TLS 1.2 also needs a certificate of RSA or P-384: with one of P-256 it is refused, for in TLS 1.2 the curves
of the key exchange are also those of the certificate. Switch TLS 1.3 on, or change the certificate.

| Web server | Post-quantum | What to do |
|---|---|---|
| nginx with OpenSSL 3.5 or newer (Debian 13) | yes | nothing (`X25519MLKEM768` is in OpenSSL's own list), or the stricter line below |
| nginx with an older OpenSSL (Debian 12, Ubuntu 24.04) | no, P-384 | works with TLS 1.3 on; do not take `secp384r1` out of `ssl_ecdh_curve`. Plan the update |
| Caddy 2.10 or newer | yes | nothing, or the stricter line of our example |
| Caddy 2.9 | no, P-384 | works; update it |
| Caddy 2.8 or older | no | does not work without `curves secp384r1`; update it |

```nginx
# nginx, in server { }: the strongest first, no 256-bit curve alone
ssl_protocols TLSv1.3;
ssl_ecdh_curve "SecP384r1MLKEM1024:X25519MLKEM768 / secp384r1";
```

For Caddy the line is in [deploy/web/Caddyfile.example](../deploy/web/Caddyfile.example) (Caddy 2.11 has no SecP384r1MLKEM1024 yet).

Which one is used, seen from another computer (OpenSSL 3.5 or newer):

```bash
openssl s_client -connect koval.example.org:443 -groups SecP384r1MLKEM1024:X25519MLKEM768:P-384 </dev/null | grep -iE 'negotiated|temp key'
```

Programs of other people that know neither do not get in with these lines (the block for them is
[above](#a-web-server-in-front)). Sources: nginx,
[ssl_ecdh_curve](https://nginx.org/en/docs/http/ngx_http_ssl_module.html#ssl_ecdh_curve); Caddy,
[tls](https://caddyserver.com/docs/caddyfile/directives/tls).

## Roles and mail

`KOVAL_ROLE_MAP` in `/etc/koval/server.env` names a file with the identity provider and the roles of people and programs
([roles.md](roles.md), with examples for Keycloak and Google). Without it the server works with the `KOVAL_OIDC_*`
settings. After a change of the file: `systemctl reload koval`; a file with a mistake changes nothing.
The `KOVAL_SMTP_*` and `KOVAL_MAIL_*` settings in the same place switch on mail to the administrators. What is sent to whom, each of them
chooses ([notices.md](notices.md)); `KOVAL_MAIL_TO` is for those whose address the identity provider does not vouch for.
The mail server must know one of the key exchanges [above](#key-exchanges-in-the-web-server). Gmail, Office 365, Fastmail,
Amazon SES, OVH, Interia and Onet did on 31 December 2026; `smtp.wp.pl` and `poczta.o2.pl` knew only P-256. For such a
server there is `KOVAL_SMTP_OLD_CURVES=1`: whoever records the connection today may read the password of the mailbox once
such a curve is broken, so use a mailbox that serves nothing else.

## Restarts and updates

`sudo systemctl restart koval.service` is safe at any time, but it ends the builds that are running: they are
`failed` with `KV-I0001` and have to be started again. Waiting jobs stay in the queue. The first update to a server
that keeps the whole request also ends the jobs that were waiting at that moment, because the older server did not
record all of it. An install script that is asking for the status while the server is down asks up to 60
times in all, 2 seconds apart, then stops with an error; run it again. Details: [architecture.md](architecture.md#what-a-restart-does).

### Upgrade

```bash
git pull                          # or the checkout of the release
deploy/setup.sh --upgrade         # shows the plan, asks once
```

It builds the programs, and then, in this order: asks the new server whether it starts with your settings; looks whether there is
room for a copy; stops the server; saves program, settings and database as one set; reads the copy again; and only then replaces.
If anything fails before that, the server that was there is started again. Your `koval` and an installed panel come along; images,
the Rust for builds and the helper `koval-jail` do not. A second run changes nothing. A server that still takes API tokens is moved to
accounts first (`deploy/setup.sh` without `--upgrade`). By hand `install-service.sh` does the same for the server alone.

**The way back** stands at the end of the output:

```bash
sudo deploy/setup-lib/root.sh restore 20270115-101500
```

It puts program, settings and database of that moment back together. **Do not put only the old program back:** the new one has
changed the form of the database at its first start. Some older programs refuse it, others start and do not know what it means that
a plugin is blocked.

- What happened since the copy is not in the old database: builds, accounts, added and removed computers, plugins. An account that
  was blocked since then is open again.
- Nothing is thrown away: what was there is kept as a set too, and the command prints its name; `restore` with it goes forward again.
- Packages of plugins that the old database does not know are deleted when the server starts. After going forward again, import them again.
- The panel is not turned back: it keeps the newer program. If the older database does not know the panel's own key, `restore`
  prints the command that enters it again.
- The [event log](log.md) goes on; it is not turned back.

The sets are in `/etc/koval/backup-<stamp>` and `<data dir>/backup/<stamp>`. Nobody deletes them for you.

Before a server program is replaced, `install-service.sh` (and the wizard) asks the new one, as the service user,
whether it starts with the settings (`koval-server --check-config`). If not, it says why and nothing is changed.

After an update look at these (`deploy/setup.sh --check` prints them too):

- `KOVAL_TRUSTED_PROXY` is one plain IP address, else the server does not start.
- `KOVAL_PUBLIC_URL` is `http(s)://host[:port]`; else the installer of programs answers 400.
- An identity provider of your own answers over https (plain http only on the same computer) without redirects.
- A panel that you run by hand with a client secret needs `KOVAL_OIDC_ISSUER` ([panel.md](panel.md)).
- A build in a VM wants about 8 GiB free (7 GiB and three times its source).
- `MAX_RUNS` and `MAX_TOTAL_MEM_MIB` of `/etc/koval/jail.conf` limit all VMs together
  ([deployment-firecracker.md](deployment-firecracker.md)); they come with the jail helper (`setup-host.sh`).

## What the server says

`sudo journalctl -u koval` shows the server's messages, `-p warning` only what may need you. `ERROR`: something does not
work until somebody puts it right, or is lost; `WARN`: look at it when you have time; `INFO`: the rest. A message that exists in Polish has
it on the line below. `job …:` names the build, with the same number as in the [event log](log.md), which is the record of who did what.

- `KOVAL_MESSAGES_LEVEL` in `/etc/koval/server.env`: `error`, `warn` or `info` (default). There is no `debug`: the server has
  nothing to say there, and its libraries would write the headers of requests.
- `KOVAL_MESSAGES_FORMAT`: `text` (default) or `json`, one object on a line with `time`, `level`, `message` and, where there are, `pl` and `job`.
  The reasons why the server does not start and the report on the role file have their Polish in objects of their own.
  Another value of either stops the start.

Everything goes to stderr. In the journal a line has no time of its own, elsewhere (a container, a file) it begins with the time in UTC. There are never colours.
Words of strangers (addresses, names, what `git` or `cargo` said) are in these lines. Each message is one line of at most 4,000 characters, without control
signs and without a stranger's direction signs (a line with letters written from the right stands between two of ours), and what looks like a secret, or is the password of the mail server, is `[masked:token]`.
That makes them safe to show, not true: a stranger's word in a line can still claim anything.
When the program runs out of memory or its stack overflows, the last words come from the system and not from KOVAL.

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
cargo build --release --locked -p server -p koval-cli -p koval-panel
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

# the panel, if you want it
KOVAL_DATA_DIR=/srv/koval KC_URL=http://127.0.0.1:8180 python3 -I deploy/setup-lib/helper.py kc-panel-secret |
    sudo deploy/setup-lib/root.sh panel-secret client-secret
sudo deploy/systemd/install-panel.sh target/release/koval-panel /path/to/oxiterm-cli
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
