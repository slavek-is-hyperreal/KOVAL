# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""What every page of the site shares: head, menu, footer, cut headlines, and the release (used by all generators).

RELEASE is the one place that knows about the release. Empty: there is none yet. When it is out write its number
here, such as "0.1.0", and run `python3 -I site/pages/build.py`: every text that depends on it changes. The roadmap's own
list (roadmap.py) is news, not a state: whoever makes the release brings it up to date as before.
"""
import functools
import hashlib
import os
import re
import sys

RELEASE = os.environ.get("KOVAL_SITE_RELEASE", "")   # the variable is only for looking at the other state

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
SITE = os.environ.get("KOVAL_SITE_OUT") or os.path.normpath(os.path.join(HERE, ".."))   # where pages are written
BRAND = os.path.normpath(os.path.join(HERE, "..", "..", "docs", "brand"))
sys.path.insert(0, BRAND)
sys.path.insert(0, HERE)
import cut as K  # noqa: E402
import words  # noqa: E402

ORIGIN = "https://koval.slavekm.pl"
REPO = "https://github.com/slavek-is-hyperreal/KOVAL"
PREFIX = ("", "/pl")
LANG = ("en", "pl")
# address, name in English, name in Polish: the same order everywhere. The first stands beside the menu on a phone.
MENU = [("/start/", "Start", "Zacznij"), ("/compat/", "Will it work?", "Czy zadziała?"), ("/trust/", "Safety", "Bezpieczeństwo"), ("/blog/", "Blog", "Blog")]
FOOT = [("/roadmap/", "Roadmap", "Roadmapa"), ("/help/", "Help and reporting", "Pomoc i zgłoszenia"), ("/brand/", "Brand book", "Księga znaku"),
        ("/words/", "Words explained", "Słowniczek"), ("/cacheparams/", "CACHEPARAMS", "CACHEPARAMS")]
OTHERS = [("https://slavekm.pl", "slavekm.pl"), ("https://oxiui.slavekm.pl", "OxiUI"), ("https://oxiscript.slavekm.pl", "OxiScript")]


def attr(text):
    """For an attribute; the texts are HTML already, so only the quotes are left."""
    return text.replace('"', "&quot;")


def cut(text, seed="naglowek"):
    """A headline of cut letters. Every word is a picture of its own, so that lines break and zoom like text; its height
    follows the size of the letters around it (1em = 100 units). The real words stay for reading aloud and searching."""
    out = []
    for i, one in enumerate(text.split(" ")):
        letters = K.word(one, 74, "currentColor", "%s%d" % (seed, i))
        width = round(K.bounds(letters)[2]) + 8
        out.append('<svg viewBox="-4 -108 %d 136" width="%d" height="54" aria-hidden="true">%s</svg>' % (width, round(width * .4), K.paths(letters, 0)))
    return '<span class="cut">%s</span><span class="sr">%s</span>' % (" ".join(out), text)


def menu(l, path, other):
    p, en = PREFIX[l], l == 0
    here = lambda a: ' aria-current="%s"' % ("page" if path == a else "true") if path == a or a != "/" and path.startswith(a) else ""
    links = "".join('<li><a href="%s%s"%s>%s</a></li>' % (p, a, here(a), n[l]) for a, *n in MENU)
    other_link = '<a href="%s" hreflang="%s" lang="%s">%s</a>' % (other, LANG[1 - l], LANG[1 - l], "Polski" if en else "English")
    return """<a class="skip" href="#main">%s</a>
<header>
  <a class="logo" href="%s/">%s</a>
  <a class="first" href="%s/start/"%s>%s</a>
  <details class="menu"><summary>Menu</summary></details>
  <nav aria-label="Menu"><ul>%s<li>%s</li></ul></nav>
</header>""" % ("Skip to the text" if en else "Przejdź do treści", p, LOGO, p, here("/start/"), MENU[0][1 + l], links, other_link)


# The logo files are never changed; the page only chooses the one for its ground.
LOGO = ('<picture><source media="(prefers-color-scheme: dark)" srcset="/logo/koval-dark.svg">'
        '<img src="/logo/koval-light.svg" alt="KOVAL" width="158" height="44"></picture>')


def footer(l):
    p, en = PREFIX[l], l == 0
    links = "".join('<li><a href="%s%s">%s</a></li>' % (p, a, n[l]) for a, *n in FOOT)
    others = "".join('<li><a href="%s%s/">%s</a></li>' % (a, p, n) for a, n in OTHERS)
    return """<footer>
<ul>%s<li><a href="%s">GitHub</a>%s</li></ul>
<p>%s</p><ul class="others">%s</ul>
<p>%s</p>
</footer>
</body>
</html>
""" % (links, REPO, "" if en else " (po angielsku)", "Other projects" if en else "Inne projekty", others,
       "KOVAL and SWARog, MIT licence. No cookies, no trackers." if en else "KOVAL i SWARog, licencja MIT. Bez ciasteczek i bez śledzenia.")


def explain(text, l):
    """{{?key:words}} -> the words and, the first time on a page, a "?" that opens their explanation (words.py). It is a
    <details>, which may not stand in a <p>: such a paragraph becomes a <div class="p">, which looks the same."""
    seen = set()

    def mark(m):
        key, said = m.groups()
        if key not in words.WORDS:
            raise SystemExit("words.py does not know: " + key)
        if key in seen:
            return said
        seen.add(key)
        question, short, _ = words.WORDS[key][l]
        first, _, last = said.rpartition(" ")  # the "?" stays on the line of the last word
        return ('%s<span class="k-word">%s<details class="q"><summary><span class="sr">%s</span><span aria-hidden="true">?</span></summary><div>%s <a href="%s/words/#%s">%s</a></div></details></span>'
                % (first + " " if first else "", last, question, short, PREFIX[l], key, ("More words", "Więcej słów")[l]))

    def paragraph(m):
        if "{{?" not in m.group(2):
            return m.group(0)
        body = PATTERN.sub(mark, m.group(2))
        if 'class="q"' not in body:
            return "<p%s>%s</p>" % (m.group(1) or "", body)
        own = re.search(r'class="([^"]*)"', m.group(1) or "")
        return '<div class="p%s">%s</div>' % (" " + own.group(1) if own else "", body)
    for tag in ("h[1-6]", "a", "summary", "small", "b"):
        for m in re.finditer(r"<(%s)\b[^>]*>(.*?)</\1>" % tag, text, re.S):
            if "{{?" in m.group(2):
                raise SystemExit("an explanation cannot stand in <%s>: %s" % (m.group(1), m.group(2)[:80]))
    # paragraphs and the places between them, in the order of the page, so that the first occurrence is the first one read
    out, at = [], 0
    for m in re.finditer(r"<p(\s[^>]*)?>(.*?)</p>", text, re.S):
        out += [PATTERN.sub(mark, text[at:m.start()]), paragraph(m)]
        at = m.end()
    return "".join(out) + PATTERN.sub(mark, text[at:])


PATTERN = re.compile(r"\{\{\?([\w-]+):([^{}]+)\}\}")


def released(text):
    """What was "in the development branch" is in the version once there is one."""
    if RELEASE:
        for old, new in (("n the development branch", "n version "), (" gałęzi roboczej", " wersji ")):
            text = text.replace(old, new + RELEASE)
    return text


@functools.lru_cache
def style():
    """The stylesheet of the site."""
    with open(os.path.join(BRAND, "tokens.css"), encoding="utf-8") as f:
        tokens = f.read()
    # without the fixed appearances, which only the brand book needs
    tokens = re.sub(r"^\.koval-(light|dark) \{.*?^\}\n", "", tokens, flags=re.S | re.M)
    with open(os.path.join(HERE, "src", "style.css"), encoding="utf-8") as f:
        own = f.read()
    own = re.sub(r"\{\{edge:([^}]+)\}\}", lambda m: edge(m.group(1)), own)
    return "/* Made by site/pages/pages.py from docs/brand/tokens.json and site/pages/src/style.css. */\n" + re.sub(r"/\*.*?\*/\n?", "", tokens, flags=re.S) + own


def style_link():
    """Its address changes with it: a browser that still has the old one must not put it on a new page."""
    return '<link rel="stylesheet" href="/style.css?v=%s">' % hashlib.sha256(style().encode()).hexdigest()[:12]


def page(l, path, title, desc, main, other=None, extra="", kind="website", style=None, index=True):
    """One whole page. path is its address without /pl; title is finished, with the name of the site in it."""
    style = style_link() if style is None else style
    here = ORIGIN + PREFIX[l] + path
    feed = ("KOVAL dev blog", "KOVAL: blog deweloperski")[l]
    links = ('<link rel="canonical" href="%s">\n' % here + "".join('<link rel="alternate" hreflang="%s" href="%s%s%s">\n' % (LANG[i], ORIGIN, PREFIX[i], path) for i in (0, 1))
             if index else '<meta name="robots" content="noindex">\n')
    return """<!doctype html>
<html lang="%s">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>%s</title>
<meta name="description" content="%s">
%s<link rel="alternate" type="application/atom+xml" title="%s" href="%s/blog/feed.xml">
<link rel="alternate" type="application/rss+xml" title="%s (RSS)" href="%s/blog/rss.xml">
<link rel="icon" type="image/svg+xml" href="/logo/favicon.svg">
<link rel="icon" sizes="32x32 16x16" href="/favicon.ico">
<link rel="apple-touch-icon" href="/logo/icon-180.png">
<meta property="og:type" content="%s">
<meta property="og:site_name" content="KOVAL">
<meta property="og:locale" content="%s">
<meta property="og:title" content="%s">
<meta property="og:description" content="%s">
<meta property="og:url" content="%s">
<meta property="og:image" content="%s/img/share-%s.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="%s">
<meta name="twitter:card" content="summary_large_image">
%s%s
</head>
<body>
%s
<main id="main">
%s
</main>
%s""" % (LANG[l], title, attr(desc), links, feed, PREFIX[l], feed, PREFIX[l], kind, ("en_GB", "pl_PL")[l], attr(title), attr(desc), here,
         ORIGIN, LANG[l], ("KOVAL: for the computer you have", "KOVAL: na komputer, który masz")[l], style, extra,
         menu(l, path, other or PREFIX[1 - l] + path), explain(released(main), l), footer(l))


def edge(seed, points=7, depth=11):
    """The lower edge of a wide sheet as the scissors leave it: a list of points for clip-path."""
    draw = K.rng(seed)
    out = ["100% calc(100% - 4px)"]
    for i in range(points - 1, 0, -1):
        out.append("%.1f%% calc(100%% - %dpx)" % ((i + (draw() - .5) * .5) * 100 / points, round(draw() * depth)))
    return "polygon(0 0,100% 0," + ",".join(out) + ",0 calc(100% - 6px))"


def fill(text, l):
    """The small language of src/: {{cut:words}}, {{version}}, {{?key:words}} (explain), {{before}}...{{/before}} for the time without a release and
    {{after}}...{{/after}} for the time with one."""
    keep, drop = ("after", "before") if RELEASE else ("before", "after")
    text = re.sub(r"\{\{%s\}\}.*?\{\{/%s\}\}\n?" % (drop, drop), "", text, flags=re.S)
    text = re.sub(r"\{\{/?%s\}\}\n?" % keep, "", text)
    text = re.sub(r"\{\{cut:([^}]+)\}\}", lambda m: cut(m.group(1)), text)
    text = text.replace("{{version}}", RELEASE).replace("{{repo}}", REPO).replace("{{p}}", PREFIX[l])
    left = re.search(r"\{\{(?!\?).{0,60}", text)
    if left:
        raise SystemExit("unknown placeholder: " + left.group(0))
    return text


def write(files, check, root=None):
    """Writes {path below the site: text or bytes}; with check only compares. Returns the paths that differ."""
    old = []
    for name, content in files.items():
        path = os.path.join(root or SITE, name)
        data = content.encode() if isinstance(content, str) else content
        try:
            with open(path, "rb") as f:
                same = f.read() == data
        except FileNotFoundError:
            same = False
        if same:
            continue
        old.append(name)
        if not check:
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)
    return old
