# Dangerous acts: for whoever writes a frontend

**State: programs can ask, and a person approves with the key of an added computer** ([second-factor.md](second-factor.md)),
in `koval approve`, or with a phone code through a panel that proves itself with its own key ([api.md](api.md#the-panels-own-key)). `POST /admin/tokens/{id}/restore` still works beside it as
[api.md](api.md) says; that ends when signatures are required.

An act is dangerous when it gives rights, takes a protection away, opens a way out for the data of others, or destroys
something of others. **Any program may ask for it. Only the person approves it, in the panel or with `koval approve`, and the
server does it.** Your program never sees the text, never handles a factor, and needs no right of its own for asking: only
the sign-in of a person whose roles have the act.

| Act | Object | Values |
|---|---|---|
| `rights.grant` | number of a blocked account: it works again | none |
| `admin.lock` | number of an administrator's account: it is blocked; never the last one | none |
| `plugin.authorize` | digest of a plugin: consent, on again, other grants | `{"do": "plugin", "grants": {"doctor.report.read": ["koval-read"]}}` |
| `plugin.authorize` | id of a publisher | `{"do": "add_publisher", "file": "…"}`, `{"do": "replace_publisher", "file": "…"}` (no old key signed it), `{"do": "renew_publisher", "signed": "…"}` |
| `plugin.remove` | digest of a plugin | `{"do": "block", "reason": "…"}`, `{"do": "remove"}` |
| `plugin.remove` | id of a publisher | `{"do": "revoke_publisher"}` |
| `notice.lower` | a reason of [notices.md](notices.md) that is told at once at first, such as `acts`: this person hears less of it, or later | `{"way": "daily"}` |
| `policy.write` | `policy` | `{"policy": {"languages": [], "scanners": [], "every_file_scanned": false}}` |

`file` and `signed` are the text of the publisher's file. What a plugin is and how it gets to the server: [api.md](api.md#plugins).
The acts about factors, keys and results of others come later.

## Ask

`POST /acts` from **your own server**: KOVAL allows no calls from pages of other addresses (no CORS).

```json
{"act": "rights.grant", "object": "17", "values": {}}
```

The answer is `202`: accepted, **not done**.

```json
{"schema": 1, "act": "rights.grant", "number": "482913", "status": "waiting",
 "message": "Nothing has happened yet. A person must approve this in KOVAL.",
 "text": {"en": "…", "pl": "…"}, "link": "https://panel.koval.example/?act=482913",
 "koval": "koval approve 482913", "until": "2026-12-25T12:10:00+00:00", "interval": 2}
```

- Show `text` in the person's language, the number, and `link` or `koval`. `link` is `null` when the server
  has no `KOVAL_PANEL_URL`. The wish also stands at the start of the panel, so nobody needs the link.
- **The answer says nothing about the server.** It is the same whether account 17 exists, is blocked, or not. If the act is not
  possible, the person reads why; you see `waiting` until the time is over.
- Never put a secret into `object` or `values`. Never ask for a factor: only the panel and `koval` do that.

## See how it ends

`GET /acts/482913`, at most every 2 seconds, with the same person's sign-in through the same program:
`{"schema": 1, "act": "rights.grant", "number": "482913", "status": "approved", "message": "…"}`

| `status` | Meaning |
|---|---|
| `waiting` | nothing has happened |
| `approved` | approved **and done** |
| `refused` | the person said no |
| `expired` | the time is over: 10 minutes after the asking, or 5 after the text was last shown, 20 at most; or the server was restarted |
| `failed` | approved, but nothing was changed. It is not tried again: ask anew |

No reasons are given. An hour after its end a wish cannot be read any more. What the act brought you read with the ordinary routes.

## Refusals

Every refusal has `code` and `message` (English); those named in the table also have `reason`, a word for programs.

| Status | `reason` | When |
|---|---|---|
| 422 | `body`, `form`, `unknown_act` | the JSON has not the right form; object or values have not the right form (`text` says it in both languages); no such act |
| 403 | | the person's roles do not have this act; a service account, break-glass or a pass asks: nobody stands behind them |
| 403 | `stopped` | the person said "I did not ask for this": your program cannot ask this person again for 24 hours |
| 404 | `not_found` | not this person's, asked through another program, over for an hour, or never there: one answer for all |
| 429 | `too_fast` | the status was asked for within 2 seconds; see `Retry-After` |
| 429 | `too_many_waiting`, `too_many_today` | 3 waiting, or 20 within a day, for one person through one program |

## For the panel and `koval` only

These need a proof by the program's own key; for every other program they answer 403 with `reason` `place`.

| Route | Body | Answer |
|---|---|---|
| `GET /acts` | | what waits for this person: number, act, program, whether it is proven, address, time |
| `POST /acts/{number}/show` | `{}` with the administrator's part open, else `{"proof": …}` | `number`, `snapshot`, `word`, `text` (`en`, `pl`), `address`, `until` |
| `POST /acts/{number}/approve` | `{"snapshot": …, "word": …, "proof": …}`, and `secrets` where the act takes them | 200 when it is done |
| `POST /acts/{number}/refuse` | as `show` | this wish ends |
| `POST /acts/{number}/disown` | as `show` | "I did not ask for this": all wishes of that program end (`ended` says how many), and it is stopped for a day; `stopped` is `false` for the panel and `koval` with their key, which are never stopped |

`proof` is `{"phone": "123456"}` or `{"computer": "koval1-act.…"}`.

- **The proof of an approval** (`approve`) holds the language and the text in it that the person has read, `en` or `pl`, as the server
  sent it. The server takes either. Do not let a person sign a text that you had to clean before you could show it.
- **Show `text` whole and add none of your own**, but for `address`: where the request came from. It stands beside the text because it is
  deleted after 30 days, and the text of an approved act is kept. The person types `word`, such as `account 17 7K2M`; then comes a **new** proof.
  What opened the text, or the administrator's part, never approves.
- 409 `changed`: something changed since the text was shown. Nothing was done; the answer holds the new text. 409 `impossible`:
  `text` says why. 409 `over`: `status` says how it ended. 422 `word`: the word does not fit.
- **A phone code** (`phone`) works once: the one that opened the text or the part never approves, and what comes within the same 30 seconds is refused. Ask for the next one.
  The answer to a right one has the header `koval-wrong-codes: N` when wrong ones came before it: show that. A request without the panel's key gets `place`, and its code is
  neither looked at nor counted.
- `koval approve` opens a part for its one command, so it needs no `koval unlock`. An open part never approves.
- 403 `no_factor`, `wrong_proof`, `clock` (with `ahead`), `needs_computer` (before a phone code is looked at), `phone_off` (after ten wrong ones); 503 `unavailable` (the server has no key for phone codes); 429 `wait` with `Retry-After`. After every answer but `needs_computer`,
  `right`, `place`, 422 `body` and 404 take the proof for used.
- 403 `right`: the roles of the person, through this program, do not have the act. How a wish ended (409 `over`) is told only with a factor.
- 503 `KV-L0001`: the event log cannot be written, so nothing was done; the wish goes on waiting. 500 `failed`: nothing was changed.
