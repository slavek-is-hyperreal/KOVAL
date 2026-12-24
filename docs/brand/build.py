#!/usr/bin/env python3
"""Makes everything in docs/brand that follows from tokens.json, the original marks (logo/) and the texts (src/):
the CSS variables here and in the login theme, the derived marks, and the brand book in two languages.

  build.py          write the files
  build.py --version 0.1.0 DIRECTORY   write only the marks with this version number on the anvil, into DIRECTORY
  build.py --export also draw the PDF, PNG and ICO files from the SVG files (needs Inkscape, Poppler and Pillow)
  build.py --check  write nothing; fail when a file is not up to date, a contrast is below its floor, or a mark is
                    not a pure vector file (every run checks the last two)

The SVG files in logo/ are the masters. PDF, PNG and ICO are only ever made from them.

Python standard library only (except --export)."""
import html
import json
import os
import re
import subprocess
import sys
from xml.etree import ElementTree

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
THEME = os.path.join(ROOT, "deploy", "keycloak", "themes", "koval", "login", "resources")
CHECK = "--check" in sys.argv
problems = []


def read(*path):
    with open(os.path.join(HERE, *path), encoding="utf-8") as f:
        return f.read()


def write(path, text):
    path = os.path.join(HERE, path)
    old = open(path, encoding="utf-8").read() if os.path.exists(path) else None
    if old == text:
        return
    if CHECK:
        problems.append("not up to date: " + os.path.relpath(path, ROOT))
        return
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


T = json.loads(read("tokens.json"))
COLOUR, MARK = T["colour"], T["mark"]


# ---- colours

def rgb(h):
    return [int(h[i:i + 2], 16) for i in (1, 3, 5)]


def linear(h):
    return [v / 12.92 if v <= .04045 else ((v + .055) / 1.055) ** 2.4 for v in (c / 255 for c in rgb(h))]


def contrast(a, b):
    """WCAG 2 contrast ratio, rounded down so that a table never shows more than there is."""
    lum = sorted(sum(k * v for k, v in zip((.2126, .7152, .0722), linear(h))) for h in (a, b))
    return int((lum[1] + .05) / (lum[0] + .05) * 100) / 100


def lab(h):
    r, g, b = linear(h)
    xyz = ((.4124 * r + .3576 * g + .1805 * b) / .95047, .2126 * r + .7152 * g + .0722 * b, (.0193 * r + .1192 * g + .9505 * b) / 1.08883)
    f = [v ** (1 / 3) if v > .008856 else 7.787 * v + 16 / 116 for v in xyz]
    return 116 * f[1] - 16, 500 * (f[0] - f[1]), 200 * (f[1] - f[2])


STEPS = (0, 95, 135, 175, 215, 255)
XTERM = {16 + 36 * r + 6 * g + b: "#%02x%02x%02x" % (STEPS[r], STEPS[g], STEPS[b]) for r in range(6) for g in range(6) for b in range(6)}
XTERM.update({232 + i: "#%02x%02x%02x" % ((8 + 10 * i,) * 3) for i in range(24)})


def xterm(h):
    """The nearest of the 240 fixed colours of a 256-colour terminal (distance in CIELAB)."""
    return min(XTERM, key=lambda n: sum((x - y) ** 2 for x, y in zip(lab(h), lab(XTERM[n]))))


for fg, ground, floor in T["contrast"]:
    for mode in ("dark", "light"):
        got = contrast(COLOUR[fg][mode], COLOUR[ground][mode])
        if got < floor:
            problems.append("contrast %s on %s (%s): %.2f, floor %s" % (fg, ground, mode, got, floor))


# ---- CSS variables

def variables(mode, indent):
    rows = ["%s: %s;" % ("--koval-" + k, v[mode]) for k, v in COLOUR.items()]
    rows += ["%s: %s;" % ("--koval-mark-" + k, v[mode]) for k, v in MARK.items()]
    return "".join("%s%s\n" % (indent, r) for r in rows)


FIXED = "".join("  --koval-%s: %s;\n" % (k, v) for k, v in [*T["type"].items(), *T["shape"].items()])
HEAD = "/* Made by docs/brand/build.py from docs/brand/tokens.json; change it there. */\n"
AUTO = (":root {\n  color-scheme: light dark;\n" + FIXED + variables("light", "  ") + "}\n@media (prefers-color-scheme: dark) {\n  :root {\n"
        + variables("dark", "    ") + "  }\n}\n")
FORCED = (".koval-light {\n  color-scheme: light;\n" + variables("light", "  ") + "}\n.koval-dark {\n  color-scheme: dark;\n" + variables("dark", "  ") + "}\n")
write("tokens.css", HEAD + "/* Follows the system; class koval-dark or koval-light on an element fixes one appearance. */\n" + AUTO + FORCED)
write(os.path.join(THEME, "css", "koval-tokens.css"), HEAD + AUTO)


# ---- marks: the originals are never written, only read

def svg(box, body, title, size=None):
    w, h = size or box.split()[2:]
    return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="%s" width="%s" height="%s" role="img"><title>%s</title>%s</svg>\n' % (box, w, h, title, body)


def inside(name):
    return re.search(r"</title>(.*)</svg>", read("logo", name + ".svg"), re.S).group(1)


INK, BONE, AMBER, TILE = MARK["body"]["light"], MARK["body"]["dark"], MARK["spark-1"]["dark"], COLOUR["bg"]["dark"]
one_colour = lambda text, colour: re.sub(r'(fill|stroke)="(#[0-9a-f]{6}|currentColor)"', r'\1="%s"' % colour, text)
KOVAL_BOX, SWAROG_BOX = "6 8 888 248", "0 0 984 256"
for colour, name in (("#000000", "black"), ("#ffffff", "white")):
    write("logo/koval-%s.svg" % name, svg(KOVAL_BOX, one_colour(inside("koval-mono"), colour), "KOVAL"))
    write("logo/symbol-%s.svg" % name, svg("0 0 256 256", one_colour(inside("symbol-mono"), colour), "KOVAL"))
    write("logo/swarog-%s.svg" % name, svg(SWAROG_BOX, one_colour(inside("swarog-dark"), colour), "SWARog"))
write("logo/swarog-mono.svg", svg(SWAROG_BOX, one_colour(inside("swarog-dark"), "currentColor"), "SWARog").replace(" role=", ' color="#000000" role='))
tile = lambda size: '<path fill="%s" d="M0 0h%dv%dH0z"/>' % (TILE, size, size)
WORD = re.search(r'<g transform="translate\(304 56\)">(.*)</g>', inside("koval-dark"), re.S).group(1)
SMALL = {n: inside("favicon" + ("-16" if n == 16 else "")).replace(tile(n), "") for n in (16, 32)}


def app_icon(scale):
    # the bounding box of the symbol is 14..248 x 16..248
    return tile(512) + '<g transform="translate(%.2f %.2f) scale(%s)">%s</g>' % (256 - 131 * scale, 256 - 132 * scale, scale, inside("symbol-dark"))


write("logo/app-icon.svg", svg("0 0 512 512", app_icon(1.6), "KOVAL"))
write("logo/app-icon-maskable.svg", svg("0 0 512 512", app_icon(1.2), "KOVAL"))


def badge(ground, body, spark, line):
    edge = ' stroke="%s"' % line if line else ""
    small = SMALL[32].replace(BONE, body).replace(AMBER, spark)
    return svg("0 0 164 32", '<rect x=".5" y=".5" width="163" height="31" rx="5" fill="%s"%s/><g transform="translate(9 5) scale(.6875)">%s</g>'
               '<path fill="%s" transform="translate(38 21.4) translate(0 -20)" d="%s"/><g transform="translate(108.5 7.1) scale(.0744)">%s</g>'
               % (ground, edge, small, body, read("src", "built-with.path").strip(), one_colour(WORD, body)), "Built with KOVAL")


write("logo/badge-dark.svg", badge(TILE, BONE, AMBER, COLOUR["control"]["dark"]))
write("logo/badge-light.svg", badge("#ffffff", INK, MARK["spark-2"]["light"], COLOUR["control"]["light"]))
write("logo/badge-mono.svg", badge("none", "#000000", "#000000", "#000000"))

# ---- a version number on the anvil, for large sizes: struck through, so that the ground shows in every colour

DIGITS = json.loads(read("src", "digits.json"))     # outlines of our own; a digit is 26 high, baseline at 23.5
ANVIL = "M32 152 H248 V200 H224 A24 24 0 0 0 200 224 H224 V248 H104 V224 H128 A24 24 0 0 0 104 200 H80 A48 48 0 0 1 32 152 Z"
FIELD = (84, 236)                                   # the free length on the body of the anvil


def extent(d):
    """The least and the greatest x of an outline; curves are followed, not their control points."""
    xs, at = [], 0.0
    for kind, numbers in re.findall(r"([MLCH])([^MLCZHV]+)", d):
        v = [float(t) for t in numbers.split()]
        if kind == "C":
            a, b, c, e = at, v[0], v[2], v[4]
            xs += [(1 - t) ** 3 * a + 3 * (1 - t) ** 2 * t * b + 3 * (1 - t) * t * t * c + t ** 3 * e for t in (i / 16 for i in range(17))]
            at = e
        else:
            at = v[0]
            xs.append(at)
    return min(xs), max(xs)


def with_version(name, version):
    """The mark logo/<name>.svg with the number, such as 0.1.0, in the middle of the anvil's body (152 to 200)."""
    if not re.fullmatch(r"\d{1,3}(\.\d{1,3}){1,2}", version):
        raise SystemExit("a version is two or three numbers with dots, such as 0.1.0: " + version)
    shapes, x = [], 0.0
    for c in version:
        d = "M0 18.5H5V23.5H0Z" if c == "." else DIGITS[c]
        left, right = extent(d)
        shapes.append((d, x - left))
        x += right - left + 5
    width = x - 5
    if width > FIELD[1] - FIELD[0]:
        raise SystemExit("too long for the anvil: " + version)
    dx, dy = sum(FIELD) / 2 - width / 2, 176 - 10.5

    def moved(d, ox):
        def one(m):
            v = [float(t) for t in m.group(2).split()]
            if m.group(1) in "HV":
                v = [v[0] + (ox if m.group(1) == "H" else dy)]
            else:
                v = [t + (ox if i % 2 == 0 else dy) for i, t in enumerate(v)]
            return m.group(1) + " ".join(("%.2f" % t).rstrip("0").rstrip(".") for t in v)
        return re.sub(r"([MLCHV])([^MLCHVZ]+)", one, d)

    text = read("logo", name + ".svg")
    if text.count(ANVIL) != 1:
        raise SystemExit("logo/%s.svg has no anvil" % name)
    text = text.replace('d="%s"' % ANVIL, 'fill-rule="evenodd" d="%s %s"' % (ANVIL, " ".join(moved(d, dx + o) for d, o in shapes)))
    return text.replace("<title>KOVAL</title>", "<title>KOVAL %s</title>" % version)


if "--version" in sys.argv:     # build.py --version 0.1.0 DIRECTORY: marks of one release, written there only
    number, target = sys.argv[sys.argv.index("--version") + 1:][:2]
    for name in ("koval-light", "koval-dark", "koval-black", "koval-white", "symbol-light", "symbol-dark"):
        with open(os.path.join(target, "%s-%s.svg" % (name, number)), "w", encoding="utf-8") as f:
            f.write(with_version(name, number))
    raise SystemExit(0)

# ---- proposals: next to the originals, used nowhere until the owner decides
write("logo/proposal/favicon.svg", svg("0 0 32 32", "<style>.s{display:none}@media(max-width:20px){.s{display:inline}.l{display:none}}</style>"
      + tile(32) + '<g class="l">%s</g><g class="s" transform="scale(2)">%s</g>' % (SMALL[32], SMALL[16]), "KOVAL"))
box = lambda x, y, w, h, c: '<path fill="%s" d="M%s %sh%sv%sh-%sz"/>' % (c, x, y, w, h, w)
write("logo/proposal/swarog-favicon-16.svg", svg("0 0 16 16", tile(16) + box(5, 1, 4, 5, BONE) + box(9, 2, 6, 2, BONE) + box(1, 7, 14, 3, BONE)
      + "".join(box(x, 12, 2, 2, AMBER) for x in (1, 5, 9, 13)), "SWARog"))


# ---- the brand book

def label(lang, en, pl):
    return pl if lang == "pl" else en


def ratio(lang, value):
    return ("%.2f" % value).rstrip("0").rstrip(".").replace(".", "," if lang == "pl" else ".") + ":1"


def colour_rows(lang, groups):
    use = json.loads(read("src", "uses.%s.json" % lang))
    out = []
    for name, c in COLOUR.items():
        if c["group"] not in groups:
            continue
        cells = "".join('<td><span class="sw koval-%s" style="background:%s"></span><code>%s</code><small>%s %d</small></td>'
                        % (m, c[m], c[m], label(lang, "256:", "256:"), xterm(c[m])) for m in ("dark", "light"))
        ansi = T["terminal16"].get(name, "")
        out.append("<tr><th scope=row><code>%s</code></th>%s<td><code>%s</code></td><td>%s</td></tr>" % (name, cells, ansi or "–", use[name]))
    return "\n".join(out)


def contrast_rows(lang):
    out = []
    for fg, ground, floor in T["contrast"]:
        cells = "".join('<td><span class="try" style="color:%s;background:%s">Aa 12</span> <b>%s</b></td>'
                        % (COLOUR[fg][m], COLOUR[ground][m], ratio(lang, contrast(COLOUR[fg][m], COLOUR[ground][m]))) for m in ("dark", "light"))
        out.append("<tr><td><code>%s</code> / <code>%s</code></td>%s<td>%s</td></tr>" % (fg, ground, cells, ratio(lang, floor)))
    return "\n".join(out)


def mark_rows(lang):
    use = json.loads(read("src", "uses.%s.json" % lang))
    return "\n".join("<tr><th scope=row><code>mark-%s</code></th>%s<td>%s</td></tr>" % (k, "".join(
        '<td><span class="sw" style="background:%s"></span><code>%s</code></td>' % (v[m], v[m]) for m in ("dark", "light")), use["mark-" + k]) for k, v in MARK.items())


def construction():
    """The original drawing on its own grid: 10 x 10 modules of 24 units, from (8,8)."""
    grid = "".join('<path d="M%d 8V248M8 %dH248"/>' % (8 + 24 * i, 8 + 24 * i) for i in range(11))
    return ('<svg viewBox="-44 -44 344 344" role="img" aria-label="%s"><path class="space" d="M-40 -40H296V296H-40Z M8 8V248H248V8Z" fill-rule="evenodd"/>'
            '<g class="ghost">%s</g><g class="grid">%s</g><g class="guide"><circle cx="80" cy="152" r="48"/><circle cx="104" cy="224" r="24"/><circle cx="224" cy="224" r="24"/>'
            '<path d="M128 152L248 82.7M128 152L8 92"/></g><path class="dim-line" d="M-40 128H8M-40 122v12M8 122v12"/><text x="-16" y="118" text-anchor="middle">2M</text>'
            '<path class="dim-line" d="M8 264H32M8 258v12M32 258v12"/><text x="20" y="284" text-anchor="middle">M</text></svg>') % (
                "%s", one_colour(inside("symbol-mono"), "currentColor"), grid)


ICONS = {
    "done": '<path d="M2.5 8.5 6 12l7.5-8"/>', "failed": '<path d="m3.5 3.5 9 9m0-9-9 9"/>', "cancelled": '<path d="M3 8h10"/>',
    "building": '<path class="f" d="M7 13.5H1.5L7 8ZM10.5 9H7.5l3-3ZM14.5 4.5h-2.5L14.5 2Z"/>', "queued": '<path class="f" d="M2 7h2.5v2.5H2zM6.75 7h2.5v2.5h-2.5zM11.5 7H14v2.5h-2.5z"/>'}
icon = lambda name: '<svg class="ico" viewBox="0 0 16 16" aria-hidden="true">%s</svg>' % ICONS[name]


def page(lang):
    text = read("src", "book.%s.html" % lang)
    other = label(lang, "pl", "en")

    def fill(m):
        kind, _, arg = m.group(1).partition(":")
        if kind == "css":
            return AUTO + FORCED + read("src", "book.css")
        if kind == "svg":        # a mark, inline; the title inside is its name for screen readers
            return re.sub(r' (width|height)="[^"]*"', "", read("logo", arg + ".svg").strip(), count=2)
        if kind == "version":    # a mark with a version number, inline
            return re.sub(r' (width|height)="[^"]*"', "", with_version(*arg.split(",")).strip(), count=2)
        if kind == "mark":       # a mark that follows light and dark
            return "".join('<span class="only-%s">%s</span>' % (m_, re.sub(r' (width|height)="[^"]*"', "", read("logo", "%s-%s.svg" % (arg, m_)).strip(), count=2)) for m_ in ("dark", "light"))
        if kind == "sized":      # name, pixels: real size
            name, px = arg.split(",")
            return re.sub(r' width="[^"]*" height="[^"]*"', ' style="height:%spx;width:auto"' % px, read("logo", name + ".svg").strip(), count=1)
        if kind == "icon":
            return icon(arg)
        if kind == "construction":
            return construction() % label(lang, "The symbol on its grid with the clear space", "Znak na siatce, z polem ochronnym")
        if kind == "colours":
            return colour_rows(lang, arg.split(","))
        if kind == "contrast":
            return contrast_rows(lang)
        if kind == "marks":
            return mark_rows(lang)
        if kind == "xterm":
            return str(xterm(COLOUR[arg]["dark"]))
        if kind == "type":
            return html.escape(T["type"][arg], quote=False)
        if kind == "other":
            return other
        raise SystemExit("unknown placeholder " + m.group(0))

    text = re.sub(r"\{\{([^}]+)\}\}", fill, text)
    write("koval-brand.%s.html" % lang, text)
    site_page(lang, text)


# Loaded after the site's own style: what the brand book needs beside it. The site is dark only.
SITE_CSS = """.only-dark { display: inline; } .only-light { display: none; }
h2::before, h3::before { content: none; }
.projects a, header nav a { display: inline; padding: 0; }
p, ul, ol { margin: 1em 0; }
.say p, .say b { margin-top: 0; }
.say p { margin: 0; }
.toc ol { display: grid; grid-template-columns: repeat(auto-fill, minmax(13rem, 1fr)); gap: .1rem 1.5rem; max-width: none; padding: 1rem 0; margin: 1.5rem 0 0; list-style: none; border-block: 1px solid var(--line); }
.toc a { display: block; margin: 0; padding: .35rem 0; color: var(--link); }
.brand svg { display: block; width: 158px; height: 44px; }
.demo, .tile { min-width: 0; }
"""


def site_page(lang, book):
    """The brand book as an ordinary page of the site: its header, menu, colours and footer, taken from the roadmap page,
    without the open decisions. One file: the styles and marks are inside (site/_headers allows that here)."""
    here, there = label(lang, ("/brand/", "/pl/brand/"), ("/pl/brand/", "/brand/"))
    frame = read(ROOT, "site", *label(lang, (), ("pl",)), "roadmap", "index.html")
    style = (":root { color-scheme: dark; %s }\n" % " ".join((FIXED + variables("dark", "")).split("\n"))
             + FORCED + read("src", "book.css") + read(ROOT, "site", "style.css") + SITE_CSS)
    name = label(lang, "Brand book", "Księga znaku")
    lead = label(lang, "How KOVAL and SWARog look and speak: the marks, colours, type, and what not to do with them.",
                 "Jak wyglądają i jak mówią KOVAL i SWARog: logo, kolory, pismo i to, czego z nimi nie robić.")
    about = re.search(r'<p class="lead">.*?</p>\n<p>(.*?)</p>', book, re.S)
    toc = re.search(r'<nav aria-label="([^"]*)">(<ol>.*?</ol>)</nav>', book, re.S)
    main = re.search(r"<main>(.*?)<h2 id=\"open\">", book, re.S)
    menu = re.search(r"<body>\n(.*?<main>)", frame, re.S)
    foot = re.search(r"</main>.*", frame, re.S)
    if not (about and toc and main and menu and foot):
        problems.append("site page %s: the book or the roadmap page changed its shape" % lang)
        return
    logo = re.sub(r' (width|height)="[^"]*"', "", read("logo", "koval-dark.svg").strip(), count=2)
    top, swaps = re.subn(r'<img src="/logo/koval-dark.svg"[^>]*>', lambda _: logo, menu.group(1))
    top = top.replace(' aria-current="page"', "").replace('href="%s"' % label(lang, "/pl/roadmap/", "/roadmap/"), 'href="%s"' % there)
    # The link to the other language is the second one to a roadmap; the menu entry of this language stays.
    if swaps != 1 or there not in top:
        problems.append("site page %s: the menu of the roadmap page changed its shape" % lang)
    items = re.sub(r'<li><a href="#open">[^<]*</a>', "", toc.group(2))
    head = """<!doctype html>
<html lang="%s">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>%s - KOVAL</title>
<meta name="description" content="%s">
<link rel="canonical" href="https://koval.slavekm.pl%s">
<link rel="alternate" hreflang="%s" href="https://koval.slavekm.pl%s">
<link rel="icon" type="image/svg+xml" href="/logo/favicon.svg">
<link rel="icon" sizes="32x32 16x16" href="/favicon.ico">
<link rel="apple-touch-icon" href="/logo/icon-180.png">
<meta property="og:image" content="https://koval.slavekm.pl/logo/share.png">
<meta name="twitter:card" content="summary_large_image">
<style>
%s</style>
</head>
<body>
""" % (lang, name, label(lang, "The marks, colours, type and tone of voice of KOVAL and SWARog.", "Znaki, kolory, pismo i sposób mówienia KOVALa i SWARoga."),
       here, label(lang, "pl", "en"), there, style)
    write(os.path.join(ROOT, "site", *here.strip("/").split("/"), "index.html"),
          head + top + '\n\n<h1>%s</h1>\n<p class="lead">%s</p>\n<p>%s</p>\n<nav class="toc" aria-label="%s">%s</nav>\n%s' % (
              name, lead, about.group(1), toc.group(1), items, main.group(1)) + foot.group(0))


if os.path.exists(os.path.join(HERE, "src", "book.en.html")):
    page("en")
    page("pl")

for name in ("koval-dark", "koval-light", "favicon"):
    write(os.path.join(THEME, "img", name + ".svg"), read("logo", name + ".svg"))


# ---- every mark is a pure vector file

SVG = "{http://www.w3.org/2000/svg}"
ALLOWED = {SVG + n for n in ("svg", "title", "desc", "style", "g", "path", "rect", "circle", "ellipse", "polygon", "polyline", "line")}


def mark_files():
    folders = (os.path.join(HERE, "logo"), os.path.join(HERE, "logo", "proposal"), os.path.join(THEME, "img"), os.path.join(ROOT, "site", "logo"))
    files = [os.path.join(d, f) for d in folders if os.path.isdir(d) for f in sorted(os.listdir(d)) if f.endswith(".svg")]
    img = os.path.join(ROOT, "docs", "img")
    return files + [os.path.join(img, f) for f in sorted(os.listdir(img)) if re.match(r"(logo|swarog).*[.]svg$", f)]


def not_vector(text):
    """What makes this SVG more than plain shapes: pictures, live text, fonts, scripts, anything loaded from elsewhere."""
    try:
        root = ElementTree.fromstring(text)
    except ElementTree.ParseError as e:
        return ["not well-formed: %s" % e]
    found = ["<%s>" % e.tag.replace(SVG, "") for e in root.iter() if e.tag not in ALLOWED]
    found += [word for word in ("data:", "@import", "@font-face", "font-family", "<!ENTITY") if word in text]
    found += ["reference %s" % v for e in root.iter() for k, v in e.attrib.items() if k.endswith("href") or re.search(r"url\((?!#)", v) or k.startswith("on")]
    box = [float(v) for v in root.get("viewBox", "0").split()]
    if len(box) != 4 or box[2] <= 0 or box[3] <= 0:
        found.append("bad viewBox")
    elif not root.get("width") or abs(float(root.get("width")) / float(root.get("height")) - box[2] / box[3]) > .001:
        found.append("width and height do not match the viewBox")
    if not any(e.tag == SVG + "path" for e in root.iter()):
        found.append("no path")
    return found


MARKS = mark_files()
for path in MARKS:
    problems += ["not a pure vector mark: %s: %s" % (os.path.relpath(path, ROOT), what) for what in not_vector(open(path, encoding="utf-8").read())]


# ---- PDF, PNG and ICO, from the SVG files only

def export():
    from PIL import Image

    def inkscape(source, *more):
        return subprocess.run(["inkscape", source, *more], check=True, capture_output=True, text=True).stdout

    for path in MARKS:      # nothing may be cut off by the viewBox
        x, y, w, h = [float(v) for v in inkscape(path, "--query-all").splitlines()[0].split(",")[1:]]
        root = ElementTree.parse(path).getroot()
        if (x < -.1 or y < -.1 or x + w > float(root.get("width")) + .1 or y + h > float(root.get("height")) + .1):
            problems.append("cut off by its viewBox: " + os.path.relpath(path, ROOT))

    def pdf(name):
        target = os.path.join(HERE, "pdf", name + ".pdf")
        inkscape(os.path.join(HERE, "logo", name + ".svg"), "--export-type=pdf", "--export-filename=" + target)
        pictures = subprocess.run(["pdfimages", "-list", target], check=True, capture_output=True, text=True).stdout.splitlines()[2:]
        fonts = subprocess.run(["pdffonts", target], check=True, capture_output=True, text=True).stdout.splitlines()[2:]
        if pictures or fonts:
            problems.append("not a pure vector PDF: " + name)

    def draw(source, target, width):
        target = os.path.join(HERE, "png", target)
        inkscape(os.path.join(HERE, "logo", source + ".svg"), "--export-type=png", "--export-filename=" + target, "-w", str(width))
        picture = Image.open(target).convert("RGBA")
        if picture.getextrema()[3][0] == 255:
            picture = picture.convert("RGB")
        picture.save(target, optimize=True)  # drops Inkscape's metadata
        return picture

    for folder in ("png", "pdf"):
        os.makedirs(os.path.join(HERE, folder), exist_ok=True)
    for name in ("light", "dark", "black", "white"):
        for mark in ("koval-", "symbol-", "swarog-"):
            pdf(mark + name)
    for name in ("badge-dark", "badge-light", "badge-mono", "app-icon"):
        pdf(name)
    for name in ("dark", "light", "black", "white"):
        for size in (64, 128, 256, 512, 1024):
            draw("symbol-" + name, "symbol-%s-%d.png" % (name, size), size)
        for width in (320, 640, 1280):
            draw("koval-" + name, "koval-%s-%d.png" % (name, width), width)
            draw("swarog-" + name, "swarog-%s-%d.png" % (name, width), width)
    for name in ("dark", "light"):
        draw("badge-" + name, "badge-%s-328.png" % name, 328)
    for size in (180, 192, 512):
        draw("app-icon", "app-icon-%d.png" % size, size)
    draw("app-icon-maskable", "app-icon-maskable-512.png", 512)
    small, large = draw("favicon-16", "favicon-16.png", 16), draw("favicon", "favicon-32.png", 32)
    for path in (os.path.join(HERE, "favicon.ico"), os.path.join(THEME, "img", "favicon.ico")):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        large.convert("RGBA").save(path, sizes=[(16, 16), (32, 32)], append_images=[small.convert("RGBA")])


if "--export" in sys.argv:
    export()
if problems:
    sys.exit("\n".join(problems))
print("brand: %s; %d marks are pure vector files" % ("up to date" if CHECK else "written", len(MARKS)))
