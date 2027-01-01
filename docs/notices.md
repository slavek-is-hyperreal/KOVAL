# Notices

KOVAL tells its administrators when something happens that they should know of. **Each administrator decides for themselves, reason by reason**, how: at once by mail, in the daily summary, only
in the panel and in `koval`, or never. Nobody can set it for somebody else, root neither: root only sets the mail server as a whole.

**State: mail, `koval` and the [panel](panel.md) (`More`, `Notices`) do all of this today.**

```bash
koval admin notices                     # what you have not looked at yet
koval admin notices settings            # how you are told
koval admin notices set waiting daily   # another way for one reason
```

| Reason | What it is | At first |
|---|---|---|
| `acts` | A dangerous act was done: by another administrator, by root on the server, or in your name | `now` |
| `guard` | A known vulnerability, with a repair, in what the server itself runs | `now` |
| `server` | The event log cannot be written, the disk is nearly full, there are no signing keys, no language can be built | `now` |
| `factors` | Your phone code was switched off after ten wrong ones, a second factor of yours was added or removed; an administrator was blocked or lost one | `now` |
| `reading` | An administrator has read more than 50 different programs, job logs and results of plugins of others within an hour | `now` |
| `access` | Somebody asks for access: at once for whoever made the invitation, in the summary for the others | `invited` |
| `disowned` | Somebody said "I did not ask for this" of an act | `now` |
| `refused` | 100 or more refused sign-ins within an hour | `daily` |
| `waiting` | A plugin waits for consent | `panel` |
| `activity` | Builds of others, done or failed; sign-ins; downloads | `never` |

Ways: `now`, `daily`, `panel`, `never`; `access` has `invited` too.

- **To get less of a reason that is told at once at first, or later, is a dangerous act** (`notice.lower`): `koval` asks for it and you approve it with your second factor. Otherwise a stolen
  sign-in would first of all make you deaf. More is set at once.
- **A change is told once in the old way**, so that you hear of one that you did not make. When it was approved as a dangerous act it comes as you are told of those, if that is sooner; it is still one letter.
- **The event log keeps everything**, whatever is set here.
- **A dangerous act stays in `koval` and in the panel until you have looked at it yourself**, also with all notices off. `koval` says so after every command, the panel above the list of builds.

## Mail

- "At once" waits a minute, so that what comes together is one letter. The same reason comes again after 15 minutes at the earliest, with the number of what happened meanwhile.
- At most 20 letters a day to one person; what is more comes in the summary. The reasons that are `now` at first have no such limit, nor has a change of how you are told of them; `access` has it.
- The summary is one letter a day, after 6:00 UTC, and only when there is something.
- What is wrong with the server is told when it begins. What was in order for less than an hour is the same trouble, not a new one.
- **Your address is the one that your identity provider vouches for** (`email` with `email_verified`). It cannot be typed at KOVAL: whoever has your sign-in could lead your notices away. If the provider
  names another one, the old address is told. Administrators without such an address are told through the common mailbox, `KOVAL_MAIL_TO`: one letter for all of them.
  KOVAL keeps the address only of administrators and of people with a second factor here.
- Whoever is blocked, or is no administrator any more, gets nothing that was still waiting to be sent.
- **No letter holds a link, and nothing can be approved with a letter.** Names of projects, plugins and people stand in it as one line, without what a mail program would make a link of.
- A mail server that is slow, silent or refuses holds nothing up: letters wait in a queue and are tried again for a day (its settings are the `KOVAL_SMTP_*` and `KOVAL_MAIL_*` lines of `deploy/systemd/server.env.example`). Without a mail server all stays in the panel and in `koval`.

## For programs

All of it is for people with `notice.write` (`koval-admin`), and about their own.

| Address | Gives |
|---|---|
| `GET /notices` | `unseen_acts` (the number), `acts` (`id`, `act`, `name`, `by`: an account, `mine`, `at`, `factor`, `text` in both languages) and `notices` (`id`, `reason`, `text`, `count`, `lines`, `first_at`, `last_at`, `mailed_at`), oldest first, 100 of each. Reading marks nothing |
| `POST /notices/seen` | takes `{"acts": [1], "notices": [{"id": 2, "count": 5}]}`: this person has looked at **just these**; send only what stood on the screen, with the `count` that stood there: a notice that has grown since stays. Whoever has a second factor needs the administrator's part open, else **403** `part` |
| `GET /notices/choices` | `mail_server`, `address` (or `null`) and `choices`: `reason`, `text`, `way`, `way_text`, `first`, `at_once` |
| `POST /notices/choices` | takes `{"reason": "waiting", "way": "daily"}`. **409** `notice_lower` when that is less of a reason with `at_once`: nothing was changed, and `ask` is the body for `POST /acts` |

Every answer to an administrator has the header `koval-acts-unseen: N` while there are N dangerous acts that this person has not looked at.
