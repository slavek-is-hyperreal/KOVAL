#!/usr/bin/env python3
"""Makes everything in docs/brand that follows from tokens.json, the original marks (logo/) and the texts (src/):
the CSS variables here and in the login theme, the derived marks, the mascot (mascot.py), the parts for designers (cut.py),
and the brand book in two languages.

  build.py          write the files
  build.py --version 0.1.0 DIRECTORY   write only the marks with this version number on the anvil, into DIRECTORY
  build.py --export-mascot  draw only the PNG files of the mascot (needs Inkscape and Pillow); the logo files are not touched
  build.py --export also draw the PDF, PNG and ICO files from the SVG files (needs Inkscape, Poppler and Pillow)
  build.py --check  write nothing; fail when a file is not up to date, a contrast is below its floor, or a mark is
                    not a pure vector file (every run checks the last two)

The SVG files in logo/ are the masters. PDF, PNG and ICO are only ever made from them.

Python standard library only (except --export)."""
import html
import importlib.util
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


spec = importlib.util.spec_from_file_location("mascot", os.path.join(HERE, "mascot.py"))    # CI runs python -I: no import path
M = importlib.util.module_from_spec(spec)
spec.loader.exec_module(M)
K = M.cut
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


for fg, ground, floor in T["paper-contrast"]:
    if contrast(T["paper"][fg], T["paper"][ground]) < floor:
        problems.append("contrast %s on %s paper is below %s" % (fg, ground, floor))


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
PAPERS = ("/* Cut paper: the same in light and dark. frame: one drawing, twelve a second. */\n:root {\n" + "".join("  --koval-paper-%s: %s;\n" % p for p in T["paper"].items())
          + "".join("  --koval-%s: %s;\n" % m for m in T["motion"].items()) + "}\n")
write("tokens.css", HEAD + "/* Follows the system; class koval-dark or koval-light on an element fixes one appearance. */\n" + AUTO + FORCED + PAPERS)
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


# ---- the mascot and the parts for designers

recoloured = lambda shapes, colour: [(rings, colour, holes) for rings, _, holes in shapes]
STATE_WORDS = {lang: json.loads(read("src", "states.%s.json" % lang)) for lang in ("en", "pl")}


def pure_one(shapes, title):
    return K.svg(recoloured(shapes, "currentColor"), title, margin=8).replace(" role=", ' color="#141414" role=')


def mascot_files():
    for name, draw in M.STATES.items():
        title = "KOVAL mascot: " + STATE_WORDS["en"][name]["name"].lower()
        write("mascot/%s.svg" % name, K.svg(draw(), title, margin=8))
        write("mascot/%s-sheet.svg" % name, K.svg(M.on_sheet(draw(), T["state-paper"][name]), title, margin=8))
        write("mascot/%s-one.svg" % name, pure_one(M.one_colour(name), title))
        write("mascot/%s-reversed.svg" % name, K.svg(recoloured(M.knocked_out(name), "light"), title, margin=8))
    head = M.head()
    write("mascot/head.svg", K.svg(head, "KOVAL mascot", margin=8))
    write("mascot/head-one.svg", pure_one(M.one_colour(head), "KOVAL mascot"))
    write("mascot/head-sheet.svg", K.svg(M.on_sheet(head, "yellow", 70), "KOVAL mascot", margin=8))
    for px in (32, 16):
        write("mascot/head-%d.svg" % px, K.svg(M.tiny(px), "KOVAL mascot", (0, 0, px, px), digits=0))
        write("mascot/head-%d-sheet.svg" % px, K.svg(K.shape([K.rect(0, 0, px, px)], "yellow") + M.tiny(px), "KOVAL mascot", (0, 0, px, px), digits=0))
    write("mascot/bull.svg", K.svg(K.bull(4), "SWARog's anvil-bull", margin=8))
    write("mascot/bull-asleep.svg", K.svg(K.bull(4, lid=.86), "SWARog's anvil-bull, resting", margin=8))
    write("mascot/terminal.txt", "\n\n".join(M.terminal(n, STATE_WORDS["en"][n]["name"].lower()) for n in M.TERMINAL) + "\n")


def part_files():
    for name, draw in K.PARTS.items():
        write("parts/%s.svg" % name, K.svg(draw(), name, margin=4))
    write("parts/grain.svg", '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 640" width="640" height="640" role="img"><title>Paper grain, one tile</title>%s</svg>\n' % K.grain())
    for name in ("yellow", "orange", "red", "steel", "ink", "light", "cream"):
        write("parts/sheet-%s.svg" % name, K.svg(K.sheet(1200, 800, name), "Sheet of %s paper" % name, (0, 0, 1200, 800)))
    write("parts/sheet-torn.svg", K.svg(K.sheet(1200, 800, "cream", tear="bottom"), "Sheet with a torn edge", (0, 0, 1200, 800)))
    write("parts/alphabet.svg", K.svg(K.lines(ALPHABET, 90), "The cut alphabet", margin=8))


ALPHABET = "ABCDEFGHIJKLMNOPQ|RSTUVWXYZ|ĄĆĘŁŃÓŚŹŻ|abcdefghijklmnopqr|stuvwxyz ąćęłńóśźż|0123456789 +-–=/%&|.,:;!?()'\"„”“"
mascot_files()
part_files()


# ---- the brand book

def inline(text, title=None, extra=""):
    """An SVG file inside a page: without its size, with a title in the language of the page, or hidden when there is none."""
    text = re.sub(r' (width|height)="[^"]*"', "", text.strip(), count=2)
    if title is None:
        return re.sub(r"<title>.*?</title>", "", text, count=1).replace(' role="img"', ' aria-hidden="true"' + extra, 1)
    return re.sub(r"<title>.*?</title>", lambda _: "<title>%s</title>" % html.escape(title, quote=False), text, count=1).replace(' role="img"', ' role="img"' + extra, 1)


def headline(text):
    """A cut headline: every word is a picture of its own, so that a line breaks on a phone; the real words stay for reading aloud and searching."""
    out = []
    for i, one in enumerate(text.split(" ")):
        letters = K.word(one, 74, "currentColor", "naglowek%d" % i)
        _, _, right, _ = K.bounds(letters)
        out.append('<svg viewBox="-4 -108 %d 136" aria-hidden="true">%s</svg>' % (right + 8, K.paths(letters)))
    return '<span class="cut">%s</span><span class="sr">%s</span>' % (" ".join(out), html.escape(text, quote=False))


def sheet_behind(colour, with_grain=False):
    picture = K.paths(K.sheet(1000, 600, colour, "strona-" + colour, .8))
    if with_grain:
        picture = ('<svg class="sheet" viewBox="0 0 1000 600" preserveAspectRatio="none" aria-hidden="true">%s</svg><svg class="sheet grain" aria-hidden="true"><defs>'
                   '<pattern id="grain-%s" width="640" height="640" patternUnits="userSpaceOnUse">%s</pattern></defs><rect width="100%%" height="100%%" fill="url(#grain-%s)"/></svg>') % (picture, colour, K.grain(), colour)
        return picture
    return '<svg class="sheet" viewBox="0 0 1000 600" preserveAspectRatio="none" aria-hidden="true">%s</svg>' % picture


def state_cards(lang):
    out = []
    for name in M.STATES:
        w, paper = STATE_WORDS[lang][name], T["state-paper"][name]
        out.append('<figure><div class="paper">%s%s</div><figcaption><b>%s</b> %s <q>%s</q> <code>%s</code></figcaption></figure>'
                   % (sheet_behind(paper), inline(read("mascot", name + ".svg"), w["name"]), w["name"], w["use"], w["say"], name))
    return "\n".join(out)


def state_rows(lang):
    """All states in one colour, on light and on dark."""
    row = lambda kind: "".join("<li>%s<small>%s</small></li>" % (inline(read("mascot", "%s-%s.svg" % (n, kind))), STATE_WORDS[lang][n]["name"]) for n in M.STATES)
    return '<ul class="row p-light">%s</ul>\n<ul class="row p-night">%s</ul>' % (row("one"), row("reversed"))


def every_paper(lang):
    """The same figure on all nine papers; on the two dark ones it brings its own sheet."""
    use = json.loads(read("src", "uses.%s.json" % lang))
    return '<ul class="row every">%s</ul>' % "".join('<li><div class="paper">%s%s</div><small>%s</small></li>' % (
        sheet_behind(p), inline(read("mascot", "missing%s.svg" % ("-sheet" if p in ("steel", "ink") else ""))), use["paper-name-" + p]) for p in T["paper"])


def paper_cards(lang):
    use = json.loads(read("src", "uses.%s.json" % lang))
    out = []
    for name, value in T["paper"].items():
        best = []
        for fg in ("ink", "light"):
            c = contrast(T["paper"][fg], value)
            word_ = label(lang, *(("yes", "tak") if c >= 4.5 else ("large only", "tylko duże") if c >= 3 else ("no", "nie")))
            if fg != name:
                best.append("<li><b>%s</b> %s: %s</li>" % (label(lang, *{"ink": ("ink", "tusz"), "light": ("light", "jasny")}[fg]), ratio(lang, c), word_))
        out.append('<figure><div class="chip">%s</div><figcaption><b>%s</b> <code>%s</code> %s<ul class="plain">%s</ul></figcaption></figure>'
                   % (sheet_behind(name), use["paper-name-" + name], value, use["paper-" + name], "".join(best)))
    return "\n".join(out)


LOGO_ON = {"light": "koval-light", "white": "koval-light", "cream": "koval-light", "pale": "koval-light", "yellow": "koval-black", "orange": "koval-black",
           "red": "koval-white", "steel": "koval-white", "ink": "koval-dark"}


def logo_cards(lang):
    use = json.loads(read("src", "uses.%s.json" % lang))
    return "\n".join('<figure><div class="paper logo-on p-%s">%s</div><figcaption>%s: <code>%s</code></figcaption></figure>'
                     % (paper, inline(read("logo", mark + ".svg"), "KOVAL"), use["paper-name-" + paper], mark) for paper, mark in LOGO_ON.items())


def scissor_cards(lang):
    square = K.P(20, 30, 330, 14, 344, 210, 30, 226)
    straight = '<rect x="24" y="24" width="312" height="196" rx="18" fill="%s"/>' % T["paper"]["ink"]
    ragged = K.shape([K.torn(square + square[:1], "zle", 14, 34)[:-1]], "ink")
    right = K.cut(square, "ink", "dobrze", 1.4)
    texts = label(lang, ("No: a ruler and round corners.", "Yes: one run of scissors. A corner misses by 1 %, a long edge bows a little.", "No: chewed. The hand is tired, not careless."),
                  ("Nie: linijka i zaokrąglone rogi.", "Tak: jedno cięcie nożyczek. Róg chybia o 1%, długi brzeg lekko się wygina.", "Nie: pogryzione. Ręka jest zmęczona, a nie niedbała."))
    return "\n".join('<figure class="%s"><div class="paper p-yellow"><svg viewBox="0 0 364 244" aria-hidden="true">%s</svg></div><figcaption>%s</figcaption></figure>' % (c, s, w)
                     for c, s, w in zip(("no", "yes", "no"), (straight, K.paths(right), K.paths(ragged)), texts))


def poster(lang, crowded=False):
    """A sample: one idea, two things in one shape, a lot of nothing."""
    w, h = 700, 1000
    if crowded:
        shapes = K.sheet(w, h, "yellow", "zly") + K.move(M.done(), 180, 640, 0, .3) + K.move(K.bull(1.2), 430, 560) + K.move(K.padlock(), 560, 250, 0, .25) + K.move(M.waiting(), 520, 860, 0, .22)
        shapes += K.move(K.scissors(), 90, 380, 20, .4) + K.move(K.seal(), 330, 420, 0, .7) + K.move(K.hammer(1), 250, 830)
        shapes += K.lines(label(lang, "Fast! Safe!|Modern! Yours!", "Szybko! Pewnie!|Nowocześnie!"), 58, "red", x=40, y=110)
        return '<svg viewBox="0 0 %d %d" aria-hidden="true">%s</svg>' % (w, h, K.paths(shapes))
    shapes = K.move(M.replaced(), 486, 158, -3, .56)
    words = K.lines(label(lang, "Consider|it sorted", "Załatwi|się"), label(lang, 80, 92), "light", x=52, y=label(lang, 720, 706), gap=1.42)
    mark = read("logo", "koval-white.svg").strip().replace('width="888" height="248"', 'x="490" y="900" width="152" height="42.5"')
    return ('<svg viewBox="0 0 %d %d" role="img"><title>%s</title><defs><clipPath id="sheet"><path d="M0 0H%dV%dH0Z"/></clipPath></defs><path fill="%s" d="M0 0H%dV%dH0Z"/><g clip-path="url(#sheet)">%s</g>%s</svg>'
            % (w, h, label(lang, "Sample poster: Consider it sorted", "Przykładowy plakat: Załatwi się"), w, h, T["paper"]["red"], w, h, K.paths(shapes + words), mark))


def motion():
    """Three drawings of the smile: before, a little too much, at rest."""
    return "".join('<div class="paper p-red"><svg viewBox="-560 40 1120 420" aria-hidden="true">%s</svg></div>' % K.paths(M.BODY() + M.mouth(q, new)) for q, new in ((0, True), (1.15, True), (1, True)))


def label(lang, en, pl):
    return pl if lang == "pl" else en


BOOK = {
    "cut": lambda lang, a: headline(a), "sheet": lambda lang, a: sheet_behind(a), "grain": lambda lang, a: sheet_behind(a, True),
    "states": lambda lang, a: state_cards(lang), "state-rows": lambda lang, a: state_rows(lang), "every-paper": lambda lang, a: every_paper(lang), "papers": lambda lang, a: paper_cards(lang),
    "logo-on": lambda lang, a: logo_cards(lang), "scissors": lambda lang, a: scissor_cards(lang), "poster": lambda lang, a: poster(lang),
    "crowded": lambda lang, a: poster(lang, True), "motion": lambda lang, a: motion(), "alphabet": lambda lang, a: inline(read("parts", "alphabet.svg")),
    "pic": lambda lang, a: inline(read("mascot", a + ".svg")), "part": lambda lang, a: inline(read("parts", a + ".svg")),
    "real": lambda lang, a: re.sub(r"<title>.*?</title>", "", re.sub(r' width="[^"]*" height="[^"]*"', ' style="height:%spx;width:auto"' % a.split(",")[1],
                                   read("mascot", a.split(",")[0] + ".svg").strip(), count=1)).replace(' role="img"', ' aria-hidden="true"'),
    "terminal": lambda lang, a: html.escape(M.terminal(a, STATE_WORDS[lang][a]["name"].lower()), quote=False)}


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
            return AUTO + FORCED + PAPERS + read("src", "book.css")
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
        if kind in BOOK:
            return BOOK[kind](lang, arg)
        if kind == "xterm":
            return str(xterm(COLOUR[arg]["dark"]))
        if kind == "type":
            return html.escape(T["type"][arg], quote=False)
        if kind == "other":
            return other
        raise SystemExit("unknown placeholder " + m.group(0))

    text = re.sub(r"\{\{([^}]+)\}\}", fill, text)
    write("koval-brand.%s.html" % lang, text)
    return site_page(lang, text)


# Loaded after the site's own style: what the brand book needs beside it.
SITE_CSS = """body { max-width: none; padding: 0; }
header .logo svg { display: block; width: 143px; height: auto; }
main nav ol { display: grid; grid-template-columns: repeat(auto-fill, minmax(13rem, 1fr)); gap: .1rem 1.5rem; max-width: none; padding: 1rem 0; margin: 1.5rem 0 0; list-style: none; border-block: 1px solid var(--line); }
main nav a { display: block; padding: .35rem 0; }
header summary { color: var(--text); font-weight: 400; }
.k-flow h2 { margin: 5.5rem 0 1.5rem; }
.k-flow > h1 { margin-bottom: 1.5rem; }
.cover { margin: 0 0 2rem; }
.demo, .tile { min-width: 0; }
.say p, .blank p, .cover p { margin: 0; }
pre.term { max-width: none; margin: 0; font-size: .8rem; }
@media (prefers-color-scheme: dark) { .logo .only-light { display: none; } .logo .only-dark { display: inline; } }
@media (max-width: 34rem) { main nav ol { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
"""


def drawings():
    """Every drawing of this folder that brings its own colours: shapes -> (file name, text)."""
    out = {}
    for folder in ("mascot", "parts", "logo", os.path.join("logo", "proposal")):
        for name in sorted(os.listdir(os.path.join(HERE, folder))):
            if name.endswith(".svg"):
                text = read(folder, name)
                if "currentColor" not in text or folder == "mascot":
                    out.setdefault(re.sub(r"^.*?</title>", "", text.strip(), flags=re.S), ("%s-%s" % (folder.replace(os.sep, "-"), name), text))
    return out


def as_files(page_):
    """The page with its drawings as files of the site instead of shapes in the text: it weighs half as much."""
    known, used = drawings(), {}

    def one(m):
        found = known.get(m.group(3))
        inside_another = page_.count("<svg", 0, m.start()) > page_.count("</svg>", 0, m.start())    # the logo in a poster stays a part of it
        if not found or inside_another:
            return m.group(0)
        used[found[0]] = found[1]
        w, h = re.search(r'viewBox="\S+ \S+ (\S+) (\S+)"', m.group(1)).groups()
        style = re.search(r' style="[^"]*"', m.group(1))
        title = m.group(2) if m.group(2) is not None and 'aria-hidden="true"' not in m.group(1) else ""
        return '<img src="/img/brand/%s" alt="%s" width="%s" height="%s"%s loading="lazy">' % (found[0], title.replace('"', "&quot;"), round(float(w)), round(float(h)), style.group(0) if style else "")

    return re.sub(r"(<svg xmlns[^>]*>)(?:<title>(.*?)</title>)?(.*?</svg>)", one, page_, flags=re.S), used


def site_page(lang, book):
    """The brand book as an ordinary page of the site, in the frame of site/pages/frame.py, without the open decisions.
    The styles are inside (site/_headers allows that here); the grain of the paper stays out, it is too heavy for old computers."""
    sys.path.insert(0, os.path.join(ROOT, "site", "pages"))
    import frame as F
    own = read(ROOT, "site", "style.css")
    style = "<style>\n%s</style>" % (AUTO + FORCED + PAPERS + read("src", "book.css") + own[own.index(":root {\n  --line"):] + SITE_CSS)
    name = label(lang, "Brand book", "Księga znaku")
    lead = label(lang, "How KOVAL and SWARog look and speak: the marks, colours, type, and what not to do with them.",
                 "Jak wyglądają i jak mówią KOVAL i SWARog: logo, kolory, pismo i to, czego z nimi nie robić.")
    about = re.search(r'<p class="lead">.*?</p>\n<p>(.*?)</p>', book, re.S)
    toc = re.search(r'<nav aria-label="([^"]*)">(<ol>.*?</ol>)</nav>', book, re.S)
    main = re.search(r"<main>(.*?)<h2 id=\"open\">", book, re.S)
    cover = re.search(r'<div class="cover">.*?</div>\n(?=<p class="lead">)', book, re.S)
    if not (about and toc and main and cover):
        problems.append("site page %s: the book changed its shape" % lang)
        return
    items = re.sub(r'<li><a href="#open">[^<]*</a>', "", toc.group(2))
    body = '<div class="k-flow">\n<h1>%s</h1>\n%s<p class="lead">%s</p>\n<p>%s</p>\n<nav aria-label="%s">%s</nav>\n%s</div>' % (
        headline(name), re.sub(r"<(/?)h1>", lambda m: "</p>" if m.group(1) else '<p class="slogan">', cover.group(0)), lead, about.group(1), toc.group(1), items, main.group(1))
    body = re.sub(r'<svg class="sheet grain".*?</svg>', "", body, flags=re.S)
    body, used = as_files(body)
    l = ("en", "pl").index(lang)
    text = F.page(l, "/brand/", "%s - KOVAL" % name, label(lang, "The marks, colours, type and tone of voice of KOVAL and SWARog.", "Znaki, kolory, pismo i sposób mówienia KOVAL‑a i SWARoga."), body, style=style)
    write(os.path.join(ROOT, "site", *(F.PREFIX[l] + "/brand/index.html").strip("/").split("/")), text)
    for file, drawing in used.items():
        write(os.path.join(ROOT, "site", "img", "brand", file), drawing)
    return set(used)


if os.path.exists(os.path.join(HERE, "src", "book.en.html")):
    wanted = (page("en") or set()) | (page("pl") or set())
    folder = os.path.join(ROOT, "site", "img", "brand")
    for file in sorted(set(os.listdir(folder) if os.path.isdir(folder) else ()) - wanted):
        problems.append("no page uses it, remove it: site/img/brand/" + file)

for name in ("koval-dark", "koval-light", "favicon"):
    write(os.path.join(THEME, "img", name + ".svg"), read("logo", name + ".svg"))


# ---- every mark is a pure vector file

SVG = "{http://www.w3.org/2000/svg}"
ALLOWED = {SVG + n for n in ("svg", "title", "desc", "style", "g", "path", "rect", "circle", "ellipse", "polygon", "polyline", "line")}


def mark_files():
    folders = (os.path.join(HERE, "logo"), os.path.join(HERE, "logo", "proposal"), os.path.join(HERE, "mascot"), os.path.join(HERE, "parts"), os.path.join(THEME, "img"), os.path.join(ROOT, "site", "logo"))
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

    for path in (p for p in MARKS if os.sep + "logo" in p or "docs/img" in p):      # nothing may be cut off by the viewBox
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


def export_mascot():
    from PIL import Image
    folder = os.path.join(HERE, "mascot", "png")
    os.makedirs(folder, exist_ok=True)
    jobs = [(n + "-sheet", 480) for n in M.STATES] + [("head-sheet", 180), ("head-32-sheet", 32), ("head-16-sheet", 16)]
    for name, width in jobs:
        target = os.path.join(folder, "%s-%d.png" % (name, width))
        subprocess.run(["inkscape", os.path.join(HERE, "mascot", name + ".svg"), "--export-type=png", "--export-filename=" + target, "-w", str(width)], check=True, capture_output=True)
        Image.open(target).convert("RGBA").quantize(64).save(target, optimize=True)


if "--export-mascot" in sys.argv:
    export_mascot()
if "--export" in sys.argv:
    export()
if problems:
    sys.exit("\n".join(problems))
print("brand: %s; %d marks are pure vector files" % ("up to date" if CHECK else "written", len(MARKS)))
