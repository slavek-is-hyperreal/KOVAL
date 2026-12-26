# The letter by e-mail

`template.html` is one frame and four blocks: a paragraph, a list of facts, a place that asks for care, and a line to copy.
`access-request.*` are samples: the server's one real letter (`letter()` in `core/server/src/access_request.rs`), its words read
from the source and from `lang/pl.po` at every build. **Nothing in the server uses the template yet; letters go out as plain text.**

What it keeps to, checked by `../build.py`: no link, no picture, no script, nothing that is fetched, under 100 kB. So there is
nothing that could count who opens it. The name in the head is text on a coloured cell; no logo file is needed. There is no figure
and no joke, because the letter is about access.
The server forbids links in this letter on purpose ("KOVAL never sends a link to approve something"); a new letter keeps to that.

## Wiring it in

1. `Letter` (`core/server/src/mail.rs`) gets a list of parts (kind and text) beside `subject`; the plain text stays as it is today:
   the parts with an empty line between them. `letter()` already builds these parts in this order.
2. The page is made from the parts by one function. It escapes `& < > " '` in every value there and nowhere else, and fills all
   places at once, so that a name that looks like `{{title}}` stays a name. `letter()` in `../mail.py` is the model.
   Facts are one text with a line for each; split at the first `": "` only, or better, hand them over as pairs.
3. `mail_outbox` gets a column `html TEXT NOT NULL DEFAULT ''`, with a step in `migrate()`; `enqueue` and `take` carry it, and
   `close()` empties it together with `body`: it holds the same personal data.
4. `message()` writes `multipart/alternative`: first `text/plain`, then `text/html`, both UTF-8 in base64 as now. The boundary must not
   occur in base64, for example one that begins with `=_`. An empty `html` gives today's letter.
5. The template goes into the binary with `include_str!`, from a copy inside the crate, and `lang` is `pl` or `en`.
6. Tests: the fake mail server's `letters()` must read both parts; the test that finds no link in `body` runs on the page too, with a
   name such as `<a href=...>`; the row to copy must come out of the page unchanged after unescaping.

Letters of the login server (Keycloak) are not covered: they have a theme of their own type (`email`), and KOVAL has none yet.

Looked at in Chromium only. Before it goes live, send the samples to Gmail, Outlook, Thunderbird and a telephone and look at them there.
