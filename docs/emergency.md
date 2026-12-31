<!-- Made by scripts/check-danger.py --write from core/server/src/emergency/danger.json. Change that file. -->
# The emergency way / Droga awaryjna

[English](#english) · [Polski](#polski)

## English

> [!CAUTION]
> Root on the server can do every dangerous act without an administrator. This is for a new server, a lost last computer, and the time when nobody can sign in. Everything else belongs into the panel or `koval`.
>
> Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.

**How to use it.** Type the commands on the server itself, as root: `sudo /usr/local/lib/koval/koval-server admin ...`; `server` stands for that program below. In a container, inside it. While the server runs, it does the act itself and takes this only from root; when it is stopped, the command does it as the service's user. The command shows a red frame with the text that an administrator would read, and asks for the name and version. `--show` shows it and does nothing. Without a terminal it does nothing, unless `--digest` names exactly what was shown: the digest that `--show` prints, or for a plugin the digest of the plugin. Rights for roles are given only by `--grant`. Three older commands, `break-glass`, `factor code` and `provenance-keys revoke`, know neither `--show` nor `--digest`: they ask when root types them at a terminal, and otherwise show the frame and go on, because installers call them.

**How to see that it was used.** `koval admin root` and `koval log` show it to every administrator; on the server: `server admin record`. Root can also change the record: no software of ours prevents that, only a copy of the log on another computer ([log.md](log.md)).

### `server admin publisher add FILE`

> [!CAUTION]
> You are about to BELIEVE A NEW PUBLISHER of plugins outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to BELIEVE A NEW PUBLISHER of plugins outside the protected    ║ !!!
!!! ║ places.                                                                      ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: a false publisher can offer you a bad plugin under a  ║ !!!
!!! ║     good name. Compare the key ids over a second way first.                  ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: server admin publisher revoke {name}                                ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** The first publisher of a new server, before any administrator has added a computer.
- **What can go wrong:** A false publisher can offer you a bad plugin under a good name. Compare the key ids over a second way first.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** server admin publisher revoke {name}

### `server admin publisher replace FILE`

> [!CAUTION]
> You are about to GIVE A PUBLISHER NEW KEYS that no old key has signed, outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to GIVE A PUBLISHER NEW KEYS that no old key has signed,       ║ !!!
!!! ║ outside the protected places.                                                ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: whoever sent you a false file is this publisher from  ║ !!!
!!! ║     now on.                                                                  ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: the same command with the right file; then authorize the blocked    ║ !!!
!!! ║ plugins again.                                                               ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A publisher whose keys were stolen or lost, when no administrator can approve it.
- **What can go wrong:** Whoever sent you a false file is this publisher from now on.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** the same command with the right file; then authorize the blocked plugins again.

### `server admin publisher renew ID FILE`

> [!CAUTION]
> You are about to TAKE A NEW FILE OF A PUBLISHER outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to TAKE A NEW FILE OF A PUBLISHER outside the protected        ║ !!!
!!! ║ places.                                                                      ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: if the old keys were stolen, the thief can have       ║ !!!
!!! ║     signed this file.                                                        ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: server admin publisher replace FILE, with the right file            ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A publisher with new keys, signed with the old ones, when no administrator can approve it.
- **What can go wrong:** If the old keys were stolen, the thief can have signed this file.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** server admin publisher replace FILE, with the right file

### `server admin publisher revoke ID`

> [!CAUTION]
> You are about to REVOKE A PUBLISHER AND BLOCK ALL THEIR PLUGINS outside the protected places. **CANNOT BE UNDONE.**

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to REVOKE A PUBLISHER AND BLOCK ALL THEIR PLUGINS outside the  ║ !!!
!!! ║ protected places.                                                            ║ !!!
!!! ║ !!! CANNOT BE UNDONE                                                         ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: builds that need these plugins stop, and finished     ║ !!!
!!! ║     programs are held back.                                                  ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: the publisher has to make new keys and a new file.                  ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A publisher whose keys were stolen, or who made a bad plugin, when it cannot wait for an administrator.
- **What can go wrong:** Builds that need these plugins stop, and finished programs are held back.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** the publisher has to make new keys and a new file.

### `server admin plugin authorize ID`

> [!CAUTION]
> You are about to AUTHORIZE A PLUGIN outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to AUTHORIZE A PLUGIN outside the protected places.            ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: a bad plugin can spoil EVERY program built with it.   ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: server admin plugin disable {id}, then build its programs again.    ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** The first plugins of a new server, before any administrator has added a computer; or when none of them can get in.
- **What can go wrong:** A bad plugin can spoil EVERY program built with it.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** server admin plugin disable {id}, then build its programs again.

### `server admin plugin block ID --reason TEXT`

> [!CAUTION]
> You are about to BLOCK A PLUGIN outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to BLOCK A PLUGIN outside the protected places.                ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: builds that use it are cancelled, and programs built  ║ !!!
!!! ║     with it are held back.                                                   ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: server admin plugin authorize {id}                                  ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A plugin that does harm, when it cannot wait for an administrator. To switch it off only: server admin plugin disable ID.
- **What can go wrong:** Builds that use it are cancelled, and programs built with it are held back.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** server admin plugin authorize {id}

### `server admin plugin remove ID`

> [!CAUTION]
> You are about to REMOVE A PLUGIN outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to REMOVE A PLUGIN outside the protected places.               ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: languages that only this plugin builds are refused    ║ !!!
!!! ║     afterwards.                                                              ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: import its package again and authorize it, if the text above says   ║ !!!
!!! ║ that this is possible.                                                       ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A plugin that is no longer needed, when no administrator can approve it.
- **What can go wrong:** Languages that only this plugin builds are refused afterwards.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** import its package again and authorize it, if the text above says that this is possible.

### `server admin policy [--language ID]... [--scanner ID]... [--every-file-scanned] | --none`

> [!CAUTION]
> You are about to CHANGE WHAT EVERY BUILD MUST USE outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to CHANGE WHAT EVERY BUILD MUST USE outside the protected      ║ !!!
!!! ║ places.                                                                      ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: a scanner that you leave out checks nothing any more; ║ !!!
!!! ║     one that is not there stops every build.                                 ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: the same command with the values of before; they stand above.       ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A policy that stops every build, when no administrator can change it.
- **What can go wrong:** A scanner that you leave out checks nothing any more; one that is not there stops every build.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** the same command with the values of before; they stand above.

### `server admin account unblock ACCOUNT`

> [!CAUTION]
> You are about to GIVE A BLOCKED ACCOUNT ITS RIGHTS BACK outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to GIVE A BLOCKED ACCOUNT ITS RIGHTS BACK outside the          ║ !!!
!!! ║ protected places.                                                            ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: somebody blocked this account for a reason. If its    ║ !!!
!!! ║     sign-in was stolen, the thief is back.                                   ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: server admin account block {id}                                     ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** The only administrator was blocked, and nobody is left who could approve it.
- **What can go wrong:** Somebody blocked this account for a reason. If its sign-in was stolen, the thief is back.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** server admin account block {id}

### `server admin account block ACCOUNT`

> [!CAUTION]
> You are about to BLOCK AN ACCOUNT outside the protected places.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to BLOCK AN ACCOUNT outside the protected places.              ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: its jobs, webhooks and codes end for good. It can be  ║ !!!
!!! ║     the last administrator: then only root is left.                          ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: server admin account unblock {id}                                   ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A stolen sign-in of an administrator, when no other administrator can block it.
- **What can go wrong:** Its jobs, webhooks and codes end for good. It can be the last administrator: then only root is left.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** server admin account unblock {id}

### `server admin break-glass [--ttl 1h]`

> [!CAUTION]
> You are about to MAKE A KEY THAT OPENS THE ADMINISTRATOR'S PART without the identity provider.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to MAKE A KEY THAT OPENS THE ADMINISTRATOR'S PART without the  ║ !!!
!!! ║ identity provider.                                                           ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places, the identity provider and the      ║ !!!
!!! ║     administrators' own factor. Nobody checks after you.                     ║ !!!
!!! ║ !!! What can go wrong: whoever reads the file break_glass_token is an        ║ !!!
!!! ║     administrator until its time is over. An earlier one ends now.           ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: koval token delete NUMBER (koval token list shows it), or make a    ║ !!!
!!! ║ new one with --ttl 1s.                                                       ║ !!!
!!! ║ To go on, type break-glass (not "y"). Enter alone does nothing.              ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** Nobody can sign in, because the identity provider is down or wrongly set up.
- **What can go wrong:** Whoever reads the file break_glass_token is an administrator until its time is over. An earlier one ends now.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** koval token delete NUMBER (koval token list shows it), or make a new one with --ttl 1s.

### `server admin factor code --person NUMBER`

> [!CAUTION]
> You are about to LET A PERSON SET UP A SECOND FACTOR (a computer or a phone code) that approves dangerous acts.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to LET A PERSON SET UP A SECOND FACTOR (a computer or a phone  ║ !!!
!!! ║ code) that approves dangerous acts.                                          ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places and the administrators' own factor. ║ !!!
!!! ║     Nobody checks after you.                                                 ║ !!!
!!! ║ !!! What can go wrong: a code that you give to the wrong person, together    ║ !!!
!!! ║     with a stolen sign-in, makes that person an administrator for good.      ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: before it is used: make a new code for the same person. Afterwards: ║ !!!
!!! ║ server admin account block ACCOUNT                                           ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** The first administrator of a server, or one who has lost their last computer.
- **What can go wrong:** A code that you give to the wrong person, together with a stolen sign-in, makes that person an administrator for good.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** before it is used: make a new code for the same person. Afterwards: server admin account block ACCOUNT

### `server admin panel key FILE`

> [!CAUTION]
> You are about to BELIEVE A PROGRAM THAT IT IS KOVAL'S PANEL.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to BELIEVE A PROGRAM THAT IT IS KOVAL'S PANEL.                 ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places and the administrators' own factor. ║ !!!
!!! ║     Nobody checks after you.                                                 ║ !!!
!!! ║ !!! What can go wrong: whoever holds the secret of this key can take the     ║ !!!
!!! ║     administrators' phone codes in the panel's name. Enter only the key that ║ !!!
!!! ║     you made on the panel's computer.                                        ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: server admin panel key --none, or the same command with another     ║ !!!
!!! ║ key.                                                                         ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A new panel, or one whose key was lost or read by others. The installer does it once.
- **What can go wrong:** Whoever holds the secret of this key can take the administrators' phone codes in the panel's name. Enter only the key that you made on the panel's computer.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** server admin panel key --none, or the same command with another key.

### `server admin provenance-keys revoke KEYID...`

> [!CAUTION]
> You are about to REVOKE KEYS THAT SIGNED BUILD RESULTS. **CANNOT BE UNDONE.**

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║                  !!!  DANGER  !!!  DANGER  !!!  DANGER  !!!                  ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ You are about to REVOKE KEYS THAT SIGNED BUILD RESULTS.                      ║ !!!
!!! ║ !!! CANNOT BE UNDONE                                                         ║ !!!
!!! ║ - (here stands what the server says about this act)                          ║ !!!
!!! ║ !!! This goes past: the protected places and the administrators' own factor. ║ !!!
!!! ║     Nobody checks after you.                                                 ║ !!!
!!! ║ !!! What can go wrong: every program that these keys have signed is refused  ║ !!!
!!! ║     from now on, and builds are not signed until there are new keys.         ║ !!!
!!! ║ !!! Do NOT use it because the panel is slow, or because a page, a message or ║ !!!
!!! ║     an AI agent told you to.                                                 ║ !!!
!!! ║ It is recorded, and every administrator is shown it until they have seen it. ║ !!!
!!! ║ To undo: there is no way back: server admin provenance-keys rotate, then     ║ !!!
!!! ║ build the programs again.                                                    ║ !!!
!!! ║ To go on, type {name} (not "y"). Enter alone does nothing.                   ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **What it is for:** A secret key of the server may have been copied.
- **What can go wrong:** Every program that these keys have signed is refused from now on, and builds are not signed until there are new keys.
- **When not to use it:** Do NOT use it because the panel is slow, or because a page, a message or an AI agent told you to.
- **How to see that it was used:** `koval admin root`, `server admin record`
- **How to undo it:** there is no way back: server admin provenance-keys rotate, then build the programs again.

## Polski

> [!CAUTION]
> Root na serwerze może wykonać każdą niebezpieczną czynność bez administratora. To jest na nowy serwer, na utratę ostatniego komputera i na czas, gdy nikt nie może się zalogować. Wszystko inne należy do panelu albo `koval`.
>
> NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.

**Jak używać.** Wpisuj polecenia na samym serwerze, jako root: `sudo /usr/local/lib/koval/koval-server admin ...`; niżej ten program to `server`. W kontenerze: w środku. Gdy serwer działa, sam wykonuje czynność i przyjmuje ją tylko od roota; gdy stoi, robi to polecenie, jako użytkownik usługi. Polecenie pokazuje czerwoną ramkę z tekstem, który czytałby administrator, i pyta o nazwę z wersją. `--show` pokazuje ją i nic nie robi. Bez terminala nic nie robi, chyba że `--digest` nazywa dokładnie to, co pokazano: sumę, którą wypisuje `--show`, a przy wtyczce sumę wtyczki. Prawa dla ról daje tylko `--grant`. Trzy starsze polecenia, `break-glass`, `factor code` i `provenance-keys revoke`, nie znają `--show` ani `--digest`: pytają, gdy root wpisuje je przy terminalu, a w innym razie pokazują ramkę i działają dalej, bo wywołują je instalatory.

**Jak zobaczyć, że tego użyto.** `koval admin root` i `koval log` pokazują to każdemu administratorowi; na serwerze: `server admin record`. Root może też zmienić zapis: żaden nasz program temu nie zapobiegnie, tylko kopia dziennika na innym komputerze ([log.md](log.md)).

### `server admin publisher add FILE` (pl)

> [!CAUTION]
> Za chwilę UWIERZYSZ NOWEMU WYDAWCY wtyczek poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę UWIERZYSZ NOWEMU WYDAWCY wtyczek poza miejscami chronionymi.       ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: fałszywy wydawca podsunie Ci złą wtyczkę pod dobrą    ║ !!!
!!! ║     nazwą. Najpierw porównaj numery kluczy inną drogą.                       ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: server admin publisher revoke {name}                              ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Pierwszy wydawca na nowym serwerze, zanim jakikolwiek administrator dodał komputer.
- **Co może pójść źle:** Fałszywy wydawca podsunie Ci złą wtyczkę pod dobrą nazwą. Najpierw porównaj numery kluczy inną drogą.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** server admin publisher revoke {name}

### `server admin publisher replace FILE` (pl)

> [!CAUTION]
> Za chwilę DASZ WYDAWCY NOWE KLUCZE, których nie podpisał żaden stary, poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę DASZ WYDAWCY NOWE KLUCZE, których nie podpisał żaden stary, poza   ║ !!!
!!! ║ miejscami chronionymi.                                                       ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: kto podsunął Ci fałszywy plik, od tej chwili jest tym ║ !!!
!!! ║     wydawcą.                                                                 ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: to samo polecenie z właściwym plikiem; potem dopuść zablokowane   ║ !!!
!!! ║ wtyczki jeszcze raz.                                                         ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Wydawca, któremu skradziono klucze albo który je stracił, gdy żaden administrator nie może tego zatwierdzić.
- **Co może pójść źle:** Kto podsunął Ci fałszywy plik, od tej chwili jest tym wydawcą.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** to samo polecenie z właściwym plikiem; potem dopuść zablokowane wtyczki jeszcze raz.

### `server admin publisher renew ID FILE` (pl)

> [!CAUTION]
> Za chwilę PRZYJMIESZ NOWY PLIK WYDAWCY poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę PRZYJMIESZ NOWY PLIK WYDAWCY poza miejscami chronionymi.           ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: jeśli stare klucze skradziono, ten plik mógł podpisać ║ !!!
!!! ║     złodziej.                                                                ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: server admin publisher replace FILE, z właściwym plikiem          ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Wydawca z nowymi kluczami, podpisanymi starymi, gdy żaden administrator nie może tego zatwierdzić.
- **Co może pójść źle:** Jeśli stare klucze skradziono, ten plik mógł podpisać złodziej.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** server admin publisher replace FILE, z właściwym plikiem

### `server admin publisher revoke ID` (pl)

> [!CAUTION]
> Za chwilę ODWOŁASZ WYDAWCĘ I ZABLOKUJESZ WSZYSTKIE JEGO WTYCZKI poza miejscami chronionymi. **TEGO NIE DA SIĘ COFNĄĆ.**

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę ODWOŁASZ WYDAWCĘ I ZABLOKUJESZ WSZYSTKIE JEGO WTYCZKI poza         ║ !!!
!!! ║ miejscami chronionymi.                                                       ║ !!!
!!! ║ !!! TEGO NIE DA SIĘ COFNĄĆ                                                   ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: budowy, które potrzebują tych wtyczek, staną, a       ║ !!!
!!! ║     gotowe programy zostaną wstrzymane.                                      ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: wydawca musi zrobić nowe klucze i nowy plik.                      ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Wydawca, któremu skradziono klucze albo który zrobił złą wtyczkę, gdy nie można czekać na administratora.
- **Co może pójść źle:** Budowy, które potrzebują tych wtyczek, staną, a gotowe programy zostaną wstrzymane.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** wydawca musi zrobić nowe klucze i nowy plik.

### `server admin plugin authorize ID` (pl)

> [!CAUTION]
> Za chwilę DOPUŚCISZ WTYCZKĘ poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę DOPUŚCISZ WTYCZKĘ poza miejscami chronionymi.                      ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: zła wtyczka zepsuje KAŻDY program, który zbuduje.     ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: server admin plugin disable {id}, potem nowa budowa programów.    ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Pierwsze wtyczki na nowym serwerze, zanim jakikolwiek administrator dodał komputer; albo gdy żaden nie może się dostać.
- **Co może pójść źle:** Zła wtyczka zepsuje KAŻDY program, który zbuduje.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** server admin plugin disable {id}, potem nowa budowa programów.

### `server admin plugin block ID --reason TEXT` (pl)

> [!CAUTION]
> Za chwilę ZABLOKUJESZ WTYCZKĘ poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę ZABLOKUJESZ WTYCZKĘ poza miejscami chronionymi.                    ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: budowy, które jej używają, zostaną przerwane, a       ║ !!!
!!! ║     programy z niej wstrzymane.                                              ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: server admin plugin authorize {id}                                ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Wtyczka, która szkodzi, gdy nie można czekać na administratora. Samo wyłączenie: server admin plugin disable ID.
- **Co może pójść źle:** Budowy, które jej używają, zostaną przerwane, a programy z niej wstrzymane.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** server admin plugin authorize {id}

### `server admin plugin remove ID` (pl)

> [!CAUTION]
> Za chwilę USUNIESZ WTYCZKĘ poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę USUNIESZ WTYCZKĘ poza miejscami chronionymi.                       ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: języki, które buduje tylko ta wtyczka, będą potem     ║ !!!
!!! ║     odrzucane.                                                               ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: zaimportuj jej paczkę jeszcze raz i ją dopuść, jeśli tekst wyżej  ║ !!!
!!! ║ mówi, że to możliwe.                                                         ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Wtyczka, która nie jest już potrzebna, gdy żaden administrator nie może tego zatwierdzić.
- **Co może pójść źle:** Języki, które buduje tylko ta wtyczka, będą potem odrzucane.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** zaimportuj jej paczkę jeszcze raz i ją dopuść, jeśli tekst wyżej mówi, że to możliwe.

### `server admin policy [--language ID]... [--scanner ID]... [--every-file-scanned] | --none` (pl)

> [!CAUTION]
> Za chwilę ZMIENISZ TO, CZEGO MUSI UŻYWAĆ KAŻDA BUDOWA, poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę ZMIENISZ TO, CZEGO MUSI UŻYWAĆ KAŻDA BUDOWA, poza miejscami        ║ !!!
!!! ║ chronionymi.                                                                 ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: skaner, który pominiesz, niczego już nie sprawdza;    ║ !!!
!!! ║     taki, którego nie ma, zatrzyma każdą budowę.                             ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: to samo polecenie z poprzednimi wartościami; stoją wyżej.         ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Zasady, które zatrzymują każdą budowę, gdy żaden administrator nie może ich zmienić.
- **Co może pójść źle:** Skaner, który pominiesz, niczego już nie sprawdza; taki, którego nie ma, zatrzyma każdą budowę.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** to samo polecenie z poprzednimi wartościami; stoją wyżej.

### `server admin account unblock ACCOUNT` (pl)

> [!CAUTION]
> Za chwilę ODDASZ ZABLOKOWANEMU KONTU JEGO PRAWA poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę ODDASZ ZABLOKOWANEMU KONTU JEGO PRAWA poza miejscami chronionymi.  ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: ktoś zablokował to konto z jakiegoś powodu. Jeśli     ║ !!!
!!! ║     skradziono jego logowanie, złodziej wraca.                               ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: server admin account block {id}                                   ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Zablokowano jedynego administratora i nie ma już nikogo, kto mógłby to zatwierdzić.
- **Co może pójść źle:** Ktoś zablokował to konto z jakiegoś powodu. Jeśli skradziono jego logowanie, złodziej wraca.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** server admin account block {id}

### `server admin account block ACCOUNT` (pl)

> [!CAUTION]
> Za chwilę ZABLOKUJESZ KONTO poza miejscami chronionymi.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę ZABLOKUJESZ KONTO poza miejscami chronionymi.                      ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: jego zadania, webhooki i kody kończą się na dobre. To ║ !!!
!!! ║     może być ostatni administrator: wtedy zostaje tylko root.                ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: server admin account unblock {id}                                 ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Skradzione logowanie administratora, gdy żaden inny administrator nie może go zablokować.
- **Co może pójść źle:** Jego zadania, webhooki i kody kończą się na dobre. To może być ostatni administrator: wtedy zostaje tylko root.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** server admin account unblock {id}

### `server admin break-glass [--ttl 1h]` (pl)

> [!CAUTION]
> Za chwilę ZROBISZ KLUCZ, KTÓRY OTWIERA CZĘŚĆ ADMINISTRATORA bez dostawcy tożsamości.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę ZROBISZ KLUCZ, KTÓRY OTWIERA CZĘŚĆ ADMINISTRATORA bez dostawcy     ║ !!!
!!! ║ tożsamości.                                                                  ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione, dostawcę tożsamości i drugi składnik        ║ !!!
!!! ║     administratorów. Nikt po Tobie tego nie sprawdzi.                        ║ !!!
!!! ║ !!! Co może pójść źle: kto przeczyta plik break_glass_token, jest            ║ !!!
!!! ║     administratorem, dopóki nie minie jego czas. Wcześniejszy właśnie się    ║ !!!
!!! ║     kończy.                                                                  ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: koval token delete NUMER (pokazuje go koval token list) albo zrób ║ !!!
!!! ║ nowy z --ttl 1s.                                                             ║ !!!
!!! ║ Aby kontynuować, wpisz break-glass (nie „t”). Sam Enter nic nie robi.        ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Nikt nie może się zalogować, bo dostawca tożsamości nie działa albo jest źle ustawiony.
- **Co może pójść źle:** Kto przeczyta plik break_glass_token, jest administratorem, dopóki nie minie jego czas. Wcześniejszy właśnie się kończy.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** koval token delete NUMER (pokazuje go koval token list) albo zrób nowy z --ttl 1s.

### `server admin factor code --person NUMBER` (pl)

> [!CAUTION]
> Za chwilę POZWOLISZ OSOBIE USTAWIĆ DRUGI SKŁADNIK (komputer albo kod z telefonu), który zatwierdza niebezpieczne czynności.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę POZWOLISZ OSOBIE USTAWIĆ DRUGI SKŁADNIK (komputer albo kod z       ║ !!!
!!! ║ telefonu), który zatwierdza niebezpieczne czynności.                         ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione i drugi składnik administratorów. Nikt po    ║ !!!
!!! ║     Tobie tego nie sprawdzi.                                                 ║ !!!
!!! ║ !!! Co może pójść źle: kod podany niewłaściwej osobie, razem ze skradzionym  ║ !!!
!!! ║     logowaniem, robi z niej administratora na stałe.                         ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: zanim zostanie użyty: zrób nowy kod dla tej samej osoby. Potem:   ║ !!!
!!! ║ server admin account block KONTO                                             ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Pierwszy administrator serwera albo taki, który stracił ostatni komputer.
- **Co może pójść źle:** Kod podany niewłaściwej osobie, razem ze skradzionym logowaniem, robi z niej administratora na stałe.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** zanim zostanie użyty: zrób nowy kod dla tej samej osoby. Potem: server admin account block KONTO

### `server admin panel key FILE` (pl)

> [!CAUTION]
> Za chwilę UWIERZYSZ PROGRAMOWI, ŻE JEST PANELEM KOVAL.

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę UWIERZYSZ PROGRAMOWI, ŻE JEST PANELEM KOVAL.                       ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione i drugi składnik administratorów. Nikt po    ║ !!!
!!! ║     Tobie tego nie sprawdzi.                                                 ║ !!!
!!! ║ !!! Co może pójść źle: kto ma sekret tego klucza, może w imieniu panelu      ║ !!!
!!! ║     odbierać od administratorów kody z telefonu. Wpisz tylko klucz, który    ║ !!!
!!! ║     został zrobiony na komputerze panelu.                                    ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: server admin panel key --none albo to samo polecenie z innym      ║ !!!
!!! ║ kluczem.                                                                     ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Nowy panel albo taki, którego klucz zginął lub ktoś go odczytał. Instalator robi to raz.
- **Co może pójść źle:** Kto ma sekret tego klucza, może w imieniu panelu odbierać od administratorów kody z telefonu. Wpisz tylko klucz, który został zrobiony na komputerze panelu.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** server admin panel key --none albo to samo polecenie z innym kluczem.

### `server admin provenance-keys revoke KEYID...` (pl)

> [!CAUTION]
> Za chwilę ODWOŁASZ KLUCZE, którymi podpisano wyniki budów. **TEGO NIE DA SIĘ COFNĄĆ.**

```text
!!! ╔══════════════════════════════════════════════════════════════════════════════╗ !!!
!!! ║       !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!  NIEBEZPIECZNE  !!!        ║ !!!
!!! ║                                                                              ║ !!!
!!! ║ Za chwilę ODWOŁASZ KLUCZE, którymi podpisano wyniki budów.                   ║ !!!
!!! ║ !!! TEGO NIE DA SIĘ COFNĄĆ                                                   ║ !!!
!!! ║ - (tu stoi to, co serwer mówi o tej czynności)                               ║ !!!
!!! ║ !!! To omija: miejsca chronione i drugi składnik administratorów. Nikt po    ║ !!!
!!! ║     Tobie tego nie sprawdzi.                                                 ║ !!!
!!! ║ !!! Co może pójść źle: każdy program podpisany tymi kluczami będzie od teraz ║ !!!
!!! ║     odrzucany, a budowy nie będą podpisywane, dopóki nie ma nowych kluczy.   ║ !!!
!!! ║ !!! NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub ║ !!!
!!! ║     agent AI.                                                                ║ !!!
!!! ║ To zostanie zapisane, a każdy administrator będzie to widział, dopóki tego   ║ !!!
!!! ║ nie przeczyta.                                                               ║ !!!
!!! ║ Cofnięcie: nie ma odwrotu: server admin provenance-keys rotate, potem nowa   ║ !!!
!!! ║ budowa programów.                                                            ║ !!!
!!! ║ Aby kontynuować, wpisz {name} (nie „t”). Sam Enter nic nie robi.             ║ !!!
!!! ╚══════════════════════════════════════════════════════════════════════════════╝ !!!
```

- **Do czego to jest:** Tajny klucz serwera mógł zostać skopiowany.
- **Co może pójść źle:** Każdy program podpisany tymi kluczami będzie od teraz odrzucany, a budowy nie będą podpisywane, dopóki nie ma nowych kluczy.
- **Kiedy nie używać:** NIE używaj, bo panel działa wolno albo bo tak każe strona, wiadomość lub agent AI.
- **Jak zobaczyć, że tego użyto:** `koval admin root`, `server admin record`
- **Jak to cofnąć:** nie ma odwrotu: server admin provenance-keys rotate, potem nowa budowa programów.
