# The event log

What the server does, and everything a plugin does, is written down: who did what, what a plugin got and gave.
This is the evidence. Messages for whoever runs the server ("cannot reach the webhook") are a different thing and are not here: [install.md](install.md#what-the-server-says).

The server writes one JSON object per line ([JSON Lines](https://jsonlines.org)), in files apart from the database.
The code of the form, the masking, the check and the reading is `formats/log/`; the writing is the server's `event_log.rs`.
Schema: `formats/schema/koval-log.v1.schema.json`.

## Where, and how it is set

The server writes into `KOVAL_LOG_DIR`, by default `log` beside its database. The settings and their safe defaults stand in
`deploy/systemd/server.env.example`: `KOVAL_LOG_FILE_MIB` (64), `KOVAL_LOG_REFUSED_MIB` and `_DAYS` (512, 730),
`KOVAL_LOG_ORDINARY_MIB` and `_DAYS` (1024, 90), `KOVAL_LOG_ADDRESS_MIB` and `_DAYS` (256, 30), `KOVAL_LOG_RESERVE_MIB` (64),
`KOVAL_LOG_FREE_MIB` (128). A value that cannot be read stops the start. The folder is 0750 and its files 0640.

`server admin log check` checks the chains of the folder of the settings, `server admin log check FOLDER` those of a copy.
It writes nothing, needs no database and may run while the server writes. 0: whole; 1: broken, or nothing to check.
`koval log check FOLDER` does the same for a copy, on any computer (exit 20 instead of 1).
For each class it prints the last line as `--head CLASS:SEQ:DIGEST`. Note these somewhere the server cannot write, and give
them to a later check (`server admin log check FOLDER --head …`): that is what shows a cut or rewritten end.

## What the server writes

Changes of state (jobs, codes, passes, invitations, requests, break-glass, stored results) are noted by triggers of the
database in the transaction that makes them, and written from these notes within a moment; a line waits while the log
cannot be written and is not lost. A crash at the wrong moment writes such a line twice. On a line about an object, `person`
is whose it is; who asked stands on the `access` line. `access` is written for requests that change something or give
contents (programs, job logs), and for every refusal; lists and states that are only read are not, and status polls are a
number per minute. Its `scope` follows the address: `all` under `/admin/`, also when an administrator looks at a job of their
own there, else `own`. `allowed: true` with `own` says that the caller may do this with their own things; when the job was
somebody else's or none, the answer was still "not found". A look for one build in everybody's log (`/admin/events?job=`) names that
build. For an address of a plugin ([api.md](api.md#the-interface-of-a-plugin))
`action` is `plugin.action`, `what` the name that the plugin gives the address, and `plugin`, `version` and `digest` say which one.
A line that an install pass made has the number of the pass in `grant`; `person` is who made it. The first request with a token is its `sign.in`. Not written yet: what a plugin does while it runs,
settings, how long a fetch took and what it fetched.

A program that asks for a dangerous act ([frontends.md](frontends.md)) leaves `act.asked`. A step the server refused (no factor, a wrong
proof, a program that may not) leaves `act.denied` with `why`. "Refuse" leaves `act.refused`, and
"I did not ask for this" `act.disowned` with the number of wishes that ended. An approved act has `act.begun`, with the factor
and the digest of what the person has read, and then `act.done` or `act.not_done`. An act of root on the server
([emergency.md](emergency.md)) has the same lines with `by: root`; `factor` is then `root`, or `release-list` when the list of
a release named the plugin and no person read the text. The name that `sudo` gave stands in `foreign.sudo`: a claim,
because whoever is root can write any name there. When the server was stopped, there is no `server.start` before it.

While the log cannot be written: no new job, no code, pass or invitation, no unblocking, no advisory accepted for a time ([guard.md](guard.md)), and no role file that gives more
than the one in force (`503` `KV-L0001`). Cancelling, blocking, withdrawing and a role file that only takes away go on; the
answer then carries the header `koval-log: not-written` and the server's messages say it.

## A class is closed after a damaged last line

A class whose newest file ends in a whole line that is not a line of the log is closed at every start: nothing is added after
something the server did not write. If it is `lasting` or `ordinary`, no new job starts. To mend it, as root:

1. `server admin log check` names the file and the line.
2. Stop the server and copy the whole folder away: it is the evidence.
3. Take that line, and anything after it, out of the file, keeping the line end of the line before. Do not change any
   other line.
4. Start the server and run the check again. Say in your own records what was taken out and why.

A half line without a line end needs none of this: the server moves it into `torn/` by itself.

## Files

| Class | Holds | Kept | Room |
|---|---|---|---|
| `lasting` | consents, signing, acts, blocks, roles, factors, keys; the end of every finished file of the other classes | for ever | warns from 1 GiB |
| `refused` | refusals, asks to send | 2 years | 512 MiB |
| `ordinary` | the rest | 90 days | 1 GiB |
| `address` | network addresses, with the `id` of the line they belong to and 128 random bits | 30 days | 256 MiB |

The numbers are proposals; root sets them. A file is named `<class>-<first seq>-<day>.jsonl`. A new one begins each day
or at 64 MiB. A finished file is never renamed or changed; it is only deleted as a whole. Its name, first and last `seq` and
last digest go into `lasting` (`file.closed`), and so does its deletion (`file.deleted`), before the file goes.
Each class loses only its own oldest files. A day is the UTC day; when the clock goes back, the newer file is kept on writing.
When the wall clock leaps forward by more than a day while the server runs, nothing is deleted by age until the next start.
A clock that is wrong already at the start is not noticed.

`torn/` holds halves of lines a crash left, `reserve` the room kept back for a full disk, `lock` keeps a second writer out.

## The chain

`seq` counts from 1 inside a class. `prev` is `sha384:` and the SHA-384 of the line before in the same class, byte for byte,
without its line end. The first line of a class has 96 zeros. A line is at most 48 KiB.

`koval_log::check::check` reads the server's folder or a copy, however the lines were cut into files, and names the first
broken place of each class: `missing`, `repeated`, `prev` (the line before was changed, or this `prev` was), `changed`,
`cut off`, `start unrecorded`, `unreadable`, `too long`, `too many records` (more than two million lines that speak of other
lines: nothing was compared). Links, pipes and folders with the name of a file of the log are not read, and are told.

**What a check without a known head cannot find.** Somebody who can write the folder can change, remove or add lines at the
end of a class that no other record names, can rewrite a whole chain and every record that names it, and can append a
`file.deleted` line that excuses the oldest files of a class (never of `lasting`, which must start at 1). The check trusts
only what stands in the folder. With a head of `lasting` noted elsewhere, everything in `lasting` up to it is as it was, and
so are the records of files of the other classes up to it; records after it confirm nothing, and a deletion recorded after
it is shown with the line that says so, to be judged. `still.here` lines do not count as confirmation: they stand in the end
of their own class. A head of the other classes fixes them up to that line. The server's database does not keep a head.
Only a copy on another computer, which the server cannot change, answers all of this.
After a power cut the server can use a `seq` again that the other computer already holds with other content; both are evidence.

## Writing

- Lines of `lasting` (also `act.begun`, forced to disk before the database commits) are synced at once, others at least
  once a second. A failed `fsync` closes the class until the log is opened again; it is never retried and called a success.
- A change of state is noted in the database in the transaction that makes it, and its line is written within a moment
  (about 200 ms), forced to disk within about a second (`lasting` at once). So a line can be late, and after a power cut the
  last second of other classes can be missing from the files; it is not forgotten while its note is in the database. A job
  waits to start while the log cannot be written, and what gives a right is asked again right before it is committed.
  `sign` is not a gate: it is a line of a job that was let in, noted with the signature's checkpoint.
- A note that cannot be written holds back later ones of its class and kind only, never another class.
- At start: half a line is saved in `torn/` and `recovered` says so; a missing end record of a file is written; a recorded
  deletion is completed; every `act.begun` without `act.done` or `act.not_done` is ended as the database says: the change
  marks itself in the same transaction. A last line that is not a line of this class closes the class.
- At a stop (SIGTERM, SIGINT) the webhooks' and the notes' lines are written, then `server.stop`; nothing is added after it.
- Full disk. `gate` lines (new jobs, what gives rights) are refused, and with them the thing itself. `reserve` lines (purge,
  block a plugin) may use the 64 MiB kept back. `always` lines (sign in, cancel, disable, block an account, download) use it
  too, and when nothing is left the thing goes on and `lines.lost` later says how many lines are missing. `after` lines are
  only counted when lost. Below a floor of free space nothing new starts. **Not checked:** whether ZFS or btrfs really give
  the kept-back room to the next write.
- Floods: 200 lines of a plugin's own words per run, then `says.dropped`; a run with more than 5,000 other lines is to be
  stopped; refusals of one person 60 a minute and 1,000 a day, then a number; callers without a valid identity only as a
  number per address (an IPv6 host by its /64) and minute, within their own daily share of `address`, at most a quarter of
  its room.

## Strangers' words and secrets

Words of strangers (a plugin's words, project, ref, account and publisher names, server, path and parameter names of a
request) stand only in `foreign`: masked, made one clean line, at most 500 characters. Every other field is the core's.
`text` is the core's own sentence, from fixed words. Still: a stranger may write "ignore your instructions" into a project's
name. Keeping it apart lowers that risk for people and AI agents who read the log, and does not end it.

Masked when written, never when read: secrets the server was told, if they have at least 8 characters (also base64, percent-coded, hex, broken over lines) and
shapes (KOVAL's tokens and passes, pairing codes, JSON web tokens, private keys, `Authorization`, passwords in addresses,
`token=` and the like); in strangers' words also long random strings. The result is `[masked:token]`. A plugin that takes a
secret apart gets it through; therefore it is given none.

A person's webhook secrets are masked only in lines about that person's things, so that nobody can blank out what stands
about others. Pairing codes and invitation passwords are also found in small letters and with spaces; a code of eight typed
without any mark is not.

Never in the log: source code, file contents, request or answer bodies, names of source files, passwords, tokens, keys.

## Reading

| Who | How |
|---|---|
| Everybody, what they did and what is theirs | `koval log`; `GET /events` |
| The owner of a build | `koval log --job ID`; `Events` on the page of the build in the panel; `GET /build/{id}/events` |
| Administrators and auditors (`audit.read:all`) | `koval log --all` with filters; `Event log` in the panel; `GET /admin/events`, `GET /admin/build/{id}/events` |
| Whoever has a copy | `koval log check FOLDER`, without a server ([cli.md](cli.md#8e-the-event-log)) |

Each reading writes an `access` line. The API and its parameters: [api.md](api.md#3f-the-event-log).

The server reads its files a page at a time (`koval_log::pages`), without the log's lock and without holding the database, so
writing goes on; a file that is finished or deleted meanwhile is no error. A page takes about a second or 256 MiB at most.
Measured on 2026-12-25 with 1 GiB in one class (2.5 million lines, files already in memory): the newest 100 lines 1 ms, one job in
all of it 1.1 s, a filter that finds nothing 0.6 s. `since` and `until` leave out whole days by the names of the files. After
the clock was put back over midnight, lines that stand in the file of the later day are not found with `until`.

`koval_log::read::query` reads a folder however it was cut into files, oldest first, in small memory. `read::shown` gives a
line for `--json` and the API: without `foreign`, with `foreign_left_out`, unless asked. The sentences for people, in Polish
and English, are `koval_log::tell`; `koval` and the panel show the same ones. Words of strangers keep at most two accents on a
letter, and those written from the right stand between isolates, so that they change nothing beside them. New fields and event names may come at any time and readers skip unknown ones; a changed
meaning is `v: 2`.
The closed lists of values in the schema (`action`, `why`, `act` and the like) may also grow within version 1, so check a line
against the current schema.

## Events

| `event` | class | on a full disk |
|---|---|---|
| `plugin.import` | ordinary | gate |
| `plugin.authorize` | lasting | gate |
| `plugin.disable` | lasting | always |
| `plugin.block` | lasting | reserve |
| `plugin.remove` | lasting | reserve |
| `publisher.add` | lasting | gate |
| `publisher.revoke` | lasting | reserve |
| `start` | ordinary | gate |
| `end` | ordinary | after |
| `permission.used` | ordinary | after |
| `file.in` | ordinary | after |
| `file.out` | ordinary | after |
| `answer` | ordinary | after |
| `refused` | refused | after |
| `send.asked` | refused | gate |
| `send.done` | ordinary | after |
| `send.refused` | refused | after |
| `limit.hit` | ordinary | after |
| `says` | ordinary | after |
| `sign.in` | ordinary | always |
| `sign.refused` | refused | always |
| `callers.unknown` | address | after |
| `address` | address | after |
| `access` | ordinary | after |
| `changed` | lasting | gate |
| `account.block` | lasting | always |
| `job.created` | ordinary | gate |
| `job.started` | ordinary | after |
| `job.ended` | ordinary | after |
| `job.cancelled` | ordinary | always |
| `fetch` | ordinary | after |
| `cache.hit` | ordinary | after |
| `cache.stored` | ordinary | after |
| `cache.purged` | ordinary | reserve |
| `sign` | lasting | reserve |
| `download` | ordinary | always |
| `webhook.sent` | ordinary | after |
| `act.begun` | lasting | gate |
| `act.done` | lasting | reserve |
| `act.not_done` | lasting | reserve |
| `act.asked` | ordinary | always |
| `act.denied` | refused | after |
| `act.refused` | lasting | always |
| `act.disowned` | lasting | always |
| `server.start` | ordinary | always |
| `server.stop` | ordinary | always |
| `still.here` | ordinary | after |
| `status.polls` | ordinary | after |
| `says.dropped` | ordinary | after |
| `refusals.counted` | refused | after |
| `lines.lost` | lasting | reserve |
| `recovered` | lasting | reserve |
| `restored` | lasting | reserve |
| `file.closed` | lasting | reserve |
| `file.deleted` | lasting | reserve |
| `code.made` | ordinary | gate |
| `pass.given` | ordinary | gate |
| `pass.used` | ordinary | after |
| `code.withdrawn` | ordinary | always |
| `invitation.made` | lasting | gate |
| `invitation.withdrawn` | lasting | always |
| `password.wrong` | refused | always |
| `request.made` | ordinary | after |
| `request.closed` | ordinary | always |
| `break_glass.made` | lasting | reserve |
| `guard.verdict` | ordinary | after |
| `guard.alert` | ordinary | after |
| `guard.alert_closed` | ordinary | after |
| `guard.taken_back` | lasting | after |
| `guard.server_alert` | lasting | after |
| `guard.allowed` | lasting | gate |
| `guard.allow_ended` | lasting | always |
| `factor.code` | lasting | reserve |
| `factor.code_tried` | lasting | always |
| `factor.code_foreign` | lasting | always |
| `factor.added` | lasting | gate |
| `factor.removed` | lasting | always |
| `factor.off` | lasting | always |
| `factor.denied` | refused | after |
| `part.opened` | lasting | gate |
| `account.unblocked` | lasting | reserve |
| `roles.loaded` | lasting | gate; `always` when it gives no more than before |
| `roles.refused` | lasting | always |
| `key.made` | lasting | gate |
| `key.revoked` | lasting | reserve |

`access` with `allowed: false` goes to `refused`. `act.begun` takes its place on a full disk from the act: stopping and
blocking an account `always`; removing a plugin, purging, revoking a key and locking an administrator `reserve`; the rest `gate`.

## Fields and OpenTelemetry

The names are ours. Where each would go in the OpenTelemetry
[log data model](https://opentelemetry.io/docs/specs/otel/logs/data-model/) (stable) and semantic conventions.
Read on 2026-12-25: the data model, and the registry pages for `user` (development), `client` (`client.address`: stable) and
`cicd` (release candidate). **Assumed, not checked:** `log.record.uid`, `http.request.method`, `process.exit.code`,
`service.name` and `service.version`. `koval.*` names are ours. `job` and `person` do not carry the OpenTelemetry names in the
file, because those are not stable.

| Field | Meaning | OpenTelemetry |
|---|---|---|
| `v` | version of the form; a changed meaning is 2 | attribute koval.v |
| `class` | lasting, refused, ordinary or address | attribute koval.class |
| `seq` | count inside the class, from 1 | attribute koval.seq |
| `id` | 128 random bits | attribute log.record.uid (assumed, not checked) |
| `time` | UTC, RFC 3339 with milliseconds | Timestamp |
| `severity` | info, warn or error | SeverityText; SeverityNumber 9, 13, 17 |
| `event` | what happened | EventName |
| `by` | core, person or root | attribute koval.by |
| `person` | internal number of the person who did it | attribute user.id (development) |
| `target` | internal number of the person it was done to | attribute koval.target.user.id |
| `run` | one run of a plugin | attribute cicd.pipeline.task.run.id (release candidate) |
| `job` | the job | attribute cicd.pipeline.run.id (release candidate) |
| `plugin` | plugin id | attribute koval.plugin.id |
| `version` | version of the plugin or the server | attribute koval.plugin.version; service.version on server.start |
| `digest` | digest of the plugin file | attribute koval.plugin.digest |
| `permission` | the permission used or refused | attribute koval.permission |
| `action` | action of the permission table | attribute koval.action |
| `scope` | own, all or global | attribute koval.scope |
| `role` | the role that decided | attribute koval.role (user.roles is a list, development) |
| `allowed` | yes or no of a permission decision | attribute koval.allowed |
| `method` | method of an outgoing request | attribute http.request.method (assumed, not checked) |
| `what` | which setting, role, key or file; never its value | attribute koval.what |
| `key` | id of a signing key | attribute koval.key.id |
| `bytes` | size | attribute koval.bytes |
| `sha384` | digest of what was moved, signed or listed | attribute koval.content.digest |
| `ms` | duration | attribute koval.duration_ms |
| `memory` | most memory of a run | attribute koval.memory_bytes |
| `exit` | exit code | attribute process.exit.code (assumed, not checked) |
| `count` | how many | attribute koval.count |
| `result` | ok, refused or failed | attribute koval.result (cicd.pipeline.result has other values) |
| `why` | reason, from a fixed list | attribute koval.reason |
| `limit` | which limit was hit | attribute koval.limit |
| `act` | dangerous act or stop | attribute koval.act |
| `factor` | computer, phone, root, release-list or none | attribute koval.factor |
| `of` | id of the line this one belongs to | attribute koval.of |
| `of_class` | class a file or a recovery is about | attribute koval.of_class |
| `file` | name of a file of the log | attribute koval.file (log.file.name is the collector's) |
| `first` | first seq in that file | attribute koval.first |
| `grant` | number of a code, pass, invitation or request | attribute koval.grant |
| `last` | last seq in that file | attribute koval.last |
| `last_digest` | digest of that last line | attribute koval.last_digest |
| `heads` | last seq and digest of each class | attribute koval.heads |
| `address` | network address, only in class address | attribute client.address (stable) |
| `nonce` | 128 random bits beside an address | attribute koval.nonce |
| `minute` | the minute a number counts | attribute koval.minute |
| `text` | the core's own sentence, from fixed words | attribute koval.text |
| `foreign` | words of strangers, cleaned | attributes koval.foreign.* |
| `prev` | digest of the line before in the class | attribute koval.prev |

## A copy on another computer

**This recipe was read, not tried.** The OpenTelemetry Collector (contrib) reads the files and sends them on.
Its [filelog receiver](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/receiver/filelogreceiver)
is beta and needs `start_at: beginning` (the default is `end`); with the
[file_storage extension](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/extension/storage/filestorage)
(beta) it remembers its place. It runs as a member of a group that may only read the log's folder. Replace the paths and the
receiver's address.

```yaml
extensions:
  file_storage:
    directory: /var/lib/otelcol/koval
receivers:
  filelog/koval:
    include: [ "/path/to/koval/log/*.jsonl" ]
    start_at: beginning
    storage: file_storage
    max_log_size: 64KiB
    # No operator may rewrite the body: the chain is checked over its bytes.
exporters:
  otlphttp:
    endpoint: https://logs.example.org:4318
service:
  extensions: [ file_storage ]
  pipelines:
    logs:
      receivers: [ filelog/koval ]
      exporters: [ otlphttp ]
```

For syslog over TLS there is the [syslog exporter](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/exporter/syslogexporter)
(alpha). It builds the message from the attribute `message`, not from the body, so the line would have to be copied there.

To try before relying on it: that the body arrives byte for byte (without operators it should be the line; the documentation
does not say so); that the receiver's copy passes the check; that a restart neither skips nor repeats; that a new file whose
first bytes resemble an old one is still read (the receiver tells files apart by their first 1,000 bytes, and ours differ in
the random `id` there). The server there must not be able to delete what arrived.

A line may arrive twice; class and `seq` show it.
