"""KOVAL's letters by e-mail: the template in mail/template.html, filled with the real words of the server as samples.

The words are read from core/server (the English ones stand in the source, the Polish ones in lang/pl.po), so a sample
always says what the server says today. Nothing in the server uses the template yet; mail/README.md says what wiring needs.
Used by build.py."""
import html
import os
import re

# What a letter must not have. The server's own test forbids links in the text; the rest would fetch or run something.
FORBIDDEN = ("://", "www.", "mailto:", "<a", "<img", "src=", "url(", "@import", "<script", "<form", "<link", "javascript")
LARGEST = 100_000           # Gmail cuts a letter at about 102 kB

INTRO = "Somebody who is signed in but has no role in KOVAL asks for access."
FACTS = "Number: {number}\nProvider: {provider}\nName: {name}\nE-mail: {email}\nInvitation: no. {invitation} ({label})\nTime: {time} UTC"
PROVE = "Name and e-mail are what the person wrote at the provider. They prove nothing. Ask the person, in a way you trust, whether this number is theirs."
ROOT_ONLY = ("Nothing has been granted, and this message cannot grant anything. Access is given only by root on the server: in the role file, add this line "
             "to \"people\" and write the roles into the empty list. With an empty list the server refuses the file.")
CLOSE = "If you do not know this person, do nothing, or close the request in the panel. Open the panel yourself: KOVAL never sends a link to approve something."
UNCHECKED = "{address} (NOT checked by the provider)"
SUBJECT = "KOVAL: request for access no. {id}"
SAMPLE = {"number": "000000000000000000001", "provider": "accounts.google.com", "invitation": "1", "time": "2026-06-21 08:15"}
PERSON = {"en": ("Ann Example", "ann@example.org", "workshop"), "pl": ("Anna Przykładowa", "anna@example.org", "warsztat")}
ENTRY = '{"subject":"000000000000000000001","koval_roles":[],"note":"request 1, invitation 1, 2026-06-21"}'


def catalogue(text):
    """msgid -> msgstr of a .po file."""
    out, part, one = {}, None, {}
    unquote = lambda s: re.sub(r"\\(.)", lambda m: {"n": "\n", "t": "\t"}.get(m.group(1), m.group(1)), s)
    for row in text.split("\n") + ["msgid \"\""]:
        m = re.match(r'(?:(msgid|msgstr) )?"(.*)"$', row)
        if not m:
            continue
        if m.group(1) == "msgid" and "msgstr" in one:
            out[one["msgid"]] = one["msgstr"]
            one = {}
        part = m.group(1) or part
        one[part] = one.get(part, "") + unquote(m.group(2))
    return out


def blocks(template):
    first, *rest = re.split(r"<!-- block:(\w+) -->\n", template)
    return first.rstrip() + "\n", {name: text.strip() for name, text in zip(rest[::2], rest[1::2])}


def fill(form, **values):
    """Every {{name}} once, all at the same time: a value that looks like a placeholder stays what it is."""
    return re.sub(r"\{\{(\w+)\}\}", lambda m: values[m.group(1)], form)


PINS = "<tr>%s</tr>" % "".join('<td width="%d" height="9"%s style="width:%dpx;height:9px;line-height:9px;font-size:0">&nbsp;</td>' % (n, ' bgcolor="#141414"' if pin else "", n)
                                for n, pin in ((20, 0), (13, 1), (28, 0), (13, 1), (28, 0), (13, 1), (28, 0), (13, 1), (20, 0)))


def letter(template, lang, title, parts):
    """parts: (kind, text) in the order of the plain text. Every word is escaped here and nowhere else."""
    page, block = blocks(template)
    safe = lambda t: html.escape(t, quote=True)
    out = []
    for kind, text in parts:
        if kind == "facts":
            rows = [fill(block["fact"], name=safe(name), value=safe(value)) for name, value in (row.split(": ", 1) for row in text.split("\n"))]
            out.append(fill(block["facts"], rows="\n".join(rows)))
        else:
            out.append(fill(block[kind], text=safe(text)))
    return fill(page, lang=lang, title=safe(title), pins=PINS, blocks="\n".join(out))


def make(root, read, write, problems):
    server = os.path.join(root, "core", "server")
    source = read(server, "src", "access_request.rs")
    polish = catalogue(read(server, "lang", "pl.po"))
    template = read("mail", "template.html")
    for text in (INTRO, FACTS, PROVE, ROOT_ONLY, CLOSE, UNCHECKED, SUBJECT):
        if '"%s"' % text.replace('"', '\\"').replace("\n", "\\n") not in source or text not in polish:
            problems.append("the server no longer says: " + text[:60])
            return
    for lang in ("pl", "en"):
        say = lambda text, **values: re.sub(r"\{(\w+)\}", lambda m: values[m.group(1)], polish[text] if lang == "pl" else text)
        name, address, label = PERSON[lang]
        title = say(SUBJECT, id="1")
        parts = [("paragraph", say(INTRO)), ("facts", say(FACTS, name=name, email=say(UNCHECKED, address=address), label=label, **SAMPLE)), ("care", say(PROVE)),
                 ("paragraph", say(ROOT_ONLY)), ("code", ENTRY), ("paragraph", say(CLOSE))]
        page = letter(template, lang, title, parts)
        found = [f for f in FORBIDDEN if f in page.lower()]
        if found or len(page.encode()) > LARGEST or "{{" in page:
            problems.append("the letter (%s) is too long or holds %s" % (lang, found))
        write("mail/access-request.%s.html" % lang, page)
        write("mail/access-request.%s.txt" % lang, "\n\n".join(text for _, text in parts) + "\n")
