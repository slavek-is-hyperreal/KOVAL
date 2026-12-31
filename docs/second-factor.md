# Your computer as a second factor

A sign-in can be stolen: from a browser, from a file, by a program that runs as you. KOVAL's own second factor is
something a thief of the sign-in does not have: a key on your computer, locked with a password that never leaves it.
It has nothing to do with the second factor of your identity provider (the six digits at the login of Keycloak, Google
or Microsoft); that one stays as it is.

There is a second kind for the panel, where no such computer is at hand: [the six digits of your phone](#the-phone-code). The
computer is the stronger one: it signs just the text that you have read, while for the phone code you have to believe the page in front of you.

**State: you can add your computer, open the administrator's part with it, and approve dangerous acts. A phone code can be set up; it opens and approves something only in a panel that has its own key.** Ordinary
administrator's work does not ask for it yet: whoever has your sign-in can still do that without your computer.

## Adding your computer

1. Sign in: `koval login`.
2. Ask the server's administrator for a one-time code. They need your number at the identity provider: `koval computer
   list` shows it.
3. Within 10 minutes, in a terminal:

```bash
koval computer add --name laptop
```

`koval` shows which server the key is for, asks twice for a new password of at least 12 characters, then for the code. It
never asks for your Google, Microsoft or Keycloak password. A question that nobody answers for 10 minutes ends the command and leaves no key behind. Right after a start of the server it waits some
seconds and goes on by itself.

`koval computer list` shows your computers and says which one you sit at. You can have ten.
`koval computer remove ID` takes one away, after `koval unlock`: a stolen sign-in alone cannot do it. If you have lost your
only computer, add a new one with a new code and remove the lost one from there. The last one of the last administrator stays.
Everybody who can add a computer can remove it, also without the role of an administrator.

**Administrators who remain.** Before an administrator goes (their last computer is removed, or they are blocked), the server
asks who else is there. Only another administrator counts who has used a second factor here within 30 days: opened the
administrator's part or approved something. Whoever was away longer loses nothing: their computer works, and with
the next `koval unlock` they count again.

## The administrator's part

```bash
koval unlock              # asks for the password of the key on this computer
koval unlock --read-only  # lists and states of others, no contents, no change
koval lock
```

`koval unlock` starts a small process that stays. It holds a fresh key that the key of your computer has signed for
this one purpose, and signs with it what only an administrator does: requests under `/admin` and about acts. It cannot
confirm a dangerous act. The part ends after 15 minutes without use, after 8 hours, when the computer has slept, with
`koval lock` and `koval logout`, when the identity provider does not renew your sign-in, when your account is blocked, and when
the server restarts. The end of the sign-in ends the parts at all your servers.

- **Every program that runs as you can use an open part.** `--read-only` is meant for an AI agent. *In this version it
  does not hold one back:* a program that simply does not sign still has all the rights of your sign-in, because the
  server does not ask for signatures yet. What such a part signs can read lists and states, and change nothing. To ask for a
  dangerous act no part is needed, so with this one `koval` asks without it.
- The key of the open part is locked into memory, away from the swap, as far as the limits of your system let it.
- Before `koval` hands the password to that process, it waits until that process has closed its memory to other programs.
- A second `koval unlock` ends the first and takes its place. The server keeps four open parts of one person.

## The phone code

Six digits that change every 30 seconds (TOTP, [RFC 6238](https://www.rfc-editor.org/rfc/rfc6238)), from the program that you use for other sign-ins too.
They work **only in KOVAL's panel**, which proves itself to the server with a key of its own ([api.md](api.md#the-panels-own-key)). Sent
from anywhere else a code is refused before anybody looks at it, so a stolen sign-in can neither use one nor spoil yours.

```bash
koval phone add        # asks for the administrator's one-time code, shows the secret once, then asks for the first digits
koval phone remove     # needs koval unlock
```

The panel can do the same. `koval computer list` shows the phone beside your computers. You have one phone code; a new one replaces the old one as soon as
its first digits were right.

- **Each code works once.** An act needs one to open the administrator's part or the text, and the next one to approve. The code of now counts, the one before and the one after.
- **Ten wrong ones in a row switch it off**, for good: ask for a new one-time code and set it up again. What it had opened closes. Your computers go on working.
- After a right code you are told how many wrong ones came before it. **Were they not yours, somebody at the panel is signed in as you:** sign out
  everywhere at the identity provider.
- It cannot add a computer or another phone, neither yours nor anybody else's: that takes a one-time code.
- **What it does not protect from:** a false page that looks like the panel and passes your digits on at once. Open the panel yourself, never through a link in a message;
  KOVAL sends none. With `koval approve` this cannot happen.
- Right after a start of the server wait for the next digits.

## Dangerous acts

Giving a blocked account its rights back, blocking an administrator, letting a plugin in: any program may *ask* for such an
act with your sign-in, and only you *approve* it, here:

```bash
koval approve                      # what waits for you
koval approve 482913               # shows the text, asks for the word in it, and does the act
koval approve 482913 --refuse
koval approve 482913 --not-mine    # you did not ask: everything of that program ends, and it cannot ask you for a day
```

`koval approve` takes the text from the server itself and signs exactly what it has shown, in the language in which
it has shown it. A text with characters that cannot be seen is neither shown nor signed. Read it: which
act, about whom, what cannot be undone. The word stands in the question and changes with the text. Enter alone does nothing.
It asks for the password each time, also after `koval unlock`, so a program that uses your open part cannot approve anything.

For scripts and AI agents: `koval act ask ACT OBJECT` ends with exit 13 (asked, not done), `koval act wait NUMBER` with 0
(approved and done), 5 (refused), 12 (its time is over), 1 (failed) or 13 (still waiting).

## Through a tunnel

A key signs for one server, named by its address and its identity (`K7QM-2XRP-9ABT-WX4D`), so that nobody can use its
signature elsewhere. The identity is random and made at the server's first start; `koval computer add` shows it, and the
administrator's command shows it beside the code: they must be the same. The server says which address
that is. If it is not the one your `koval` is configured for, `koval` shows both and stops:

- **You opened the tunnel yourself** (`ssh -L`): look at both addresses and at the identity, then add `--tunnel`. Many servers are
  `http://127.0.0.1:PORT` at the far end; only the identity tells them apart.
- **You did not**: do not go on. Either the server has another name (`koval config set-server`), or somebody stands
  between you and the server.

A server without a sound `KOVAL_PUBLIC_URL` (`https://NAME` or `https://NAME:PORT`) names itself `http://127.0.0.1:PORT`.
Then a computer can be added only on the server itself or through a tunnel; the administrator's command prints the line for it.

## When it does not work

| `koval` says | What to do |
|---|---|
| this code is not valid for you | It is mistyped, older than 10 minutes, used, replaced by a newer one, or for somebody else. After three tries ask for a new one. You are sure it was right? Tell the administrator: somebody else may have used it |
| the clock differs by so many seconds | Set the clock. The code is still good |
| the server's answer was lost | `koval computer list`. Is this computer in it, all is well; if not, delete the file that `koval` names and add the computer again |
| this computer already has a key for this server | The same: the list says whether the server knows it |
| ATTENTION: the key was made for … | The server's address was changed, it has a new database, or this is another server. Ask the administrator before you do anything else |

## The key file

It lies in the folder `keys` beside your configuration (`~/.config/koval/keys`), for you alone (0600, the folder 0700);
`koval` takes neither if it is a link or if others have access. It is locked with AES-256-GCM under Argon2id (64 MiB, 3 rounds). **Nobody
can reset the password.** Forgotten: delete the file and add the computer again. Do not copy the file to another
computer; add that one with a code of its own.

## For the administrator

```bash
sudo /usr/local/lib/koval/koval-server admin factor code --person NUMBER
```

Started as root, the command goes on as the user the database belongs to. At a terminal it shows a red frame and asks for
the person's number first: [emergency.md](emergency.md).

`NUMBER` is the person's number at the identity provider (`sub`, or what `subject_at` of the [role file](roles.md) names).
Give the code to that person in a way that is not their sign-in here: by word or by telephone, after you have
recognised them. The code works once, for 10 minutes, for this person alone; a new one ends the earlier one. The
database keeps only a digest of it, under a key that lies elsewhere (`factor.key`, [install.md](install.md#signing-keys)).

The next time you make a code for the same person, the command first says what happened to the earlier ones:

- **five or more wrong one-time codes were typed**: if it was not the person, somebody else is signed in as them. Have them sign out
  everywhere at the identity provider.
- **somebody else typed the code**, with the number of that account: they got it from somewhere.

Does the log have `factor.denied` for one person every minute, and it is not them? Then somebody else uses their sign-in: end its
sessions at the identity provider, or block the account.

The [event log](log.md) keeps `factor.code`, `factor.code_tried`, `factor.code_foreign`, `factor.off` (a phone code after ten wrong ones) and `factor.added` (`first` for the first one
of a person: ask them whether it was them).

**Blocking an administrator** (`koval token delete`, "Revoke" in the panel) depends on whether they have added a computer:

- With a computer it is a dangerous act: `koval act ask admin.lock NUMBER`, and a person approves it with `koval approve`.
- Without one, any other administrator who signs in blocks them at once, as every other account. So a server where nobody has
  added a computer yet can still stop a stolen sign-in.
- Never the last administrator, and never by a service account. Root on the server can block and unblock everybody, also the
  only administrator, whom nobody else could give the rights back: [emergency.md](emergency.md).

**What root did on the server** ([emergency.md](emergency.md)) is told to each administrator by `koval` after every command
until that person has read it: `koval admin root`. Whoever has added a computer reads it with the administrator's part open
(`koval unlock`), else it goes on being told: a stolen sign-in cannot put it out of their sight.
