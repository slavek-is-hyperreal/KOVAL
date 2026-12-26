#!/usr/bin/env python3
"""Makes everything in docs/brand/print: posters, stationery, slides, stickers and the mail template, in Polish and English.

  build.py          write the files
  build.py --type   first outline the texts that are new (needs Pango and Noto Sans), then write
  build.py --check  write nothing; fail when a file is not up to date or a text has no outline

svg/ holds the sources in screen colours, pdf/ the same sheets for the printer in inks (press.py), mail/ the letter.
The figure and the cut letters come from ../mascot.py and ../cut.py, the logos from ../logo, unchanged.

Python standard library only (except --type)."""
import html
import importlib.util
import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
BRAND = os.path.dirname(HERE)
ROOT = os.path.dirname(os.path.dirname(BRAND))
CHECK, TYPE = "--check" in sys.argv, "--type" in sys.argv
problems, made = [], set()


def load(name, *path):                  # CI runs python -I: no import path
    spec = importlib.util.spec_from_file_location(name, os.path.join(*path))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


M, press = load("mascot", BRAND, "mascot.py"), load("press", HERE, "press.py")
K, Sheet = M.cut, press.Sheet
PAPER = K.PAPER


def read(*path):
    with open(os.path.join(HERE, *path), encoding="utf-8") as f:
        return f.read()


def write(path, text):
    made.add(path)
    data = text if isinstance(text, bytes) else text.encode("utf-8")
    full = os.path.join(HERE, path)
    if os.path.exists(full) and open(full, "rb").read() == data:
        return
    if CHECK:
        problems.append("not up to date: " + os.path.relpath(full, ROOT))
        return
    os.makedirs(os.path.dirname(full), exist_ok=True)
    with open(full, "wb") as f:
        f.write(data)


WORDS = json.loads(read("src", "words.json"))
ADDRESS, OWNER = "koval.slavekm.pl", "Sławek Majcher"
logo = lambda name: read(BRAND, "logo", name + ".svg")


# ---- type: Noto Sans as outlines, made once by Pango and kept, so that nothing here needs the font

OUTLINES = os.path.join(HERE, "src", "outlines.json")
outlines = json.loads(read("src", "outlines.json")) if os.path.exists(OUTLINES) else {}
used = {}


def outline(text, weight):
    """(width, path) at 1000 units to the em, baseline 0."""
    key = weight + "|" + text
    if key not in outlines and TYPE:
        import cairo
        import gi
        gi.require_version("Pango", "1.0")
        gi.require_version("PangoCairo", "1.0")
        from gi.repository import Pango, PangoCairo
        context = cairo.Context(cairo.RecordingSurface(cairo.CONTENT_ALPHA, None))
        layout = PangoCairo.create_layout(context)
        font = Pango.FontDescription.from_string("Noto Sans " + weight)
        font.set_absolute_size(1000 * Pango.SCALE)
        layout.set_font_description(font)
        got = layout.get_context().load_font(font).describe().get_family()
        if got != "Noto Sans":
            raise SystemExit("Noto Sans is not installed, Pango offers " + got)
        layout.set_text(text, -1)
        context.move_to(0, -layout.get_baseline() / Pango.SCALE)
        PangoCairo.layout_path(context, layout)
        letters = {cairo.PATH_MOVE_TO: "M", cairo.PATH_LINE_TO: "L", cairo.PATH_CURVE_TO: "C", cairo.PATH_CLOSE_PATH: "Z"}
        d = "".join(letters[kind] + " ".join("%d" % round(v) for v in points) for kind, points in context.copy_path())
        outlines[key] = [round(layout.get_size()[0] / Pango.SCALE), re.sub(r"(M-?\d+ -?\d+)(?=M|$)", "", d)]
    if key not in outlines:
        problems.append("no outline for %r: run build.py --type" % key)
        return 0, "M0 0Z"
    used[key] = outlines[key]
    return outlines[key]


def say(sheet, text, x, y, size, weight="Regular", colour="ink", anchor="start"):
    """A line of Noto Sans; size is the em in millimetres (a point is 0.353 mm), y the baseline."""
    width, d = outline(text, weight)
    s = size / 1000
    x -= {"start": 0, "middle": width * s / 2, "end": width * s}[anchor]
    sheet.path(press.placed(press.parse(d), s, x, y), PAPER[colour])
    return width * s


def note(sheet, x, y, w, h, *lines, size=2.6):
    """A place left empty on purpose. Seen in the SVG, never on the press."""
    rows = "".join('<text x="%s" y="%s">%s</text>' % (press.number(x + 1.5), press.number(y + size * 1.4 * (i + 1)), t) for i, t in enumerate(lines))
    sheet.raw('<g fill="#1f4e9c" font-family="Noto Sans, sans-serif" font-size="%s"><path fill="none" stroke="#1f4e9c" stroke-width=".25" stroke-dasharray="1.2 .8" d="M%s %sh%sv%sh-%sz"/>%s</g>' % (
        size, x, y, w, h, w, rows))


def fit(shapes, x, y, width=None, height=None):
    """Shapes scaled to a width or a height, their upper left corner at x, y."""
    x0, y0, x1, y1 = K.bounds(shapes)
    s = width / (x1 - x0) if width else height / (y1 - y0)
    return K.move(shapes, x - x0 * s, y - y0 * s, 0, s)


def cut_line(text, size, colour, seed, x=0, y=0):
    """Cut letters with full stops and commas that can be seen from far away: in an address they matter, and those of the
    alphabet are made for headlines. Drawn at 74 units to a capital, then scaled."""
    out, at, s = [], 0, size / 74
    for i, piece in enumerate(re.split(r"([.,])", text)):
        if piece in (".", ","):
            ring = K.P(0, -17, 18, -19, 19, 1, 1, 0) if piece == "." else K.P(1, -18, 20, -19, 12, 22, -4, 20)
            out += K.move(K.cut(ring, colour, seed + "znak%d" % i, .4), at + 1, 0)
            at += 30
        elif piece:
            letters = K.word(piece, 74, colour, seed)
            out += K.move(letters, at)
            at += K.bounds(letters)[2] + 6
    return K.move(out, x, y, 0, s)


def headline(s, text, size, seed, x, y, gap):
    for i, one in enumerate(text.split("|")):
        s.shapes(cut_line(one, size, "ink", seed + str(i), x, y + i * size * gap), K, rich=False)


# ---- the poster: the figure and the words of the site, the logo, and the address on a slip pasted across the bottom

def poster(lang, width, height):
    w = WORDS[lang]
    s = Sheet(w["poster"], width, height, rich=True)
    k = width / 500                     # drawn at B2; A3 has the same proportions within a tenth of a millimetre
    big = lambda shapes: K.move(shapes, 0, height - 707 * k, 0, k)
    s.ground(PAPER["red"])
    s.shapes(K.move(M.replaced(), 340 * k, 106 * k, -3, .395 * k), K)
    s.shapes(big(K.lines(w["sorted"], w["sorted-size"], "light", x=33, y=w["sorted-y"], gap=1.27)), K)
    slip = K.cut_points(K.P(-60, 5900, 4770, 5800, 4800, 6555, -60, 6645), "pasek", 1.4)
    s.shapes(big([([[(x / 10, y / 10) for x, y in slip]], "yellow", False)]), K)
    s.shapes(big(K.move(fit(cut_line(ADDRESS, 74, "ink", "adres"), 0, 0, 425), 34, 597, -1.1)), K, rich=False)
    s.logo(logo("koval-white"), 372 * k, height - 40.5 * k, 96 * k)
    return s


# ---- stationery

def tape_edge(s):
    """The left edge is a tailor's tape with true centimetres. The longer marks show where to fold for a long envelope (a third
    of the sheet) and where to punch (the middle)."""
    edge = K.cut_points(K.P(-40, -40, 62, -40, 66, 3010, -40, 3010), "miara-papier", .6)
    s.shapes([([[(x / 10, y / 10) for x, y in edge]], "yellow", False)], K)
    for cm in range(1, 30):
        s.shapes([([K.P(6.6 - (3.4 if cm % 5 == 0 else 2), cm * 10 - .2, 6.6, cm * 10 - .25, 6.6, cm * 10 + .2, 6.6 - (3.4 if cm % 5 == 0 else 2), cm * 10 + .25)], "ink", False)], K)
    for y in (99, 148.5, 198):
        s.rect(8.4, y - .1, 3, .2, PAPER["ink"])


def letter(lang):
    w = WORDS[lang]
    s = Sheet(w["letter"], 210, 297, "uncoated")
    s.raw('<path fill="#ffffff" d="M-3 -3H213V300H-3Z"/>', "art")     # the paper itself, for the screen only
    tape_edge(s)
    s.logo(logo("koval-light"), 25, 15, 46)
    note(s, 128, 15, 62, 17, *w["empty"])
    note(s, 25, 50, 165, 215, w["letter-area"])
    say(s, ADDRESS, 25, 283, 3.5, "Bold")
    say(s, w["slogan"], 190, 283, 3.5, anchor="end")
    return s


def card_front(lang):
    w = WORDS[lang]
    s = Sheet(w["card-front"], 85, 55)
    s.ground(PAPER["cream"])
    s.logo(logo("koval-light"), 7, 8, 36)
    say(s, OWNER, 7, 40.6, 4.6, "Bold")
    say(s, ADDRESS, 7, 46.6, 3.5)
    note(s, 50, 8, 28, 13, *w["empty-card"], size=2.2)
    return s


def card_back(lang):
    w = WORDS[lang]
    s = Sheet(w["card-back"], 85, 55)
    s.ground(PAPER["yellow"])
    s.shapes(K.move(M.done(), 67.5, 36.5, -4, .023), K)
    headline(s, w["headline"], 6.6, "wizytowka", 6.5, 15, 1.55)
    return s


# ---- slides: 16:9, texts that are typed into stay text; the cut headlines are pictures

def typed(s, x, y, size, text, bold=False, colour="ink", anchor="start"):
    s.raw('<text x="%s" y="%s" font-family="Noto Sans, sans-serif" font-size="%s" fill="%s"%s%s>%s</text>' % (
        x, y, size, PAPER[colour], ' font-weight="700"' if bold else "", ' text-anchor="%s"' % anchor if anchor != "start" else "", html.escape(text, quote=False)), "art")


def slide_title(lang):
    w = WORDS[lang]
    s = Sheet(w["slide-1"], 320, 180, bleed=0)
    s.ground(PAPER["yellow"])
    s.shapes(K.move(M.done(), 257, 121, -4, .108), K)
    headline(s, w["headline"], w["slide-size"], "slajd", 17, w["slide-y"], 1.5)
    typed(s, 19, 116, 9.5, w["slide-subtitle"], True)
    typed(s, 19, 128, 7.5, w["slide-who"])
    s.logo(logo("koval-black"), 18, 151, 56)
    return s


def slide_text(lang):
    w = WORDS[lang]
    s = Sheet(w["slide-2"], 320, 180, bleed=0)
    s.ground(PAPER["light"])
    typed(s, 19, 34, 14, w["slide-heading"], True)
    y = 63
    for line in w["slide-lines"]:
        s.rect(19, y - 5.2, 4.4, 4.4, PAPER["orange"])
        for part in line.split("|"):
            typed(s, 29, y, 8.5, part)
            y += 11
        y += 6
    s.shapes(fit(K.cut(K.P(0, 0, 1060, 0, 1060, 1060, 0, 1060), "orange", "slajd2", 1.2), 194, 22, 108), K)
    s.shapes(K.move(M.measuring(), 248, 75, 0, .078), K)
    typed(s, 196, 141, 5.5, w["slide-caption"])
    s.logo(logo("koval-light"), 18, 155, 44)
    return s


def slide_end(lang):
    w = WORDS[lang]
    s = Sheet(w["slide-3"], 320, 180, bleed=0)
    s.ground(PAPER["red"])
    s.shapes(K.move(M.replaced(), 254, 71, -3, .13), K)
    s.shapes(K.lines(w["sorted"], w["sorted-size"] * .34, "light", x=17, y=58, gap=1.4), K)
    say(s, ADDRESS, 19, 134, 11, "Bold", "light")
    s.logo(logo("koval-white"), 18, 151, 56)
    return s


# ---- stickers: the knife goes round the sheet of paper, 3 mm of colour past it, 3 mm of calm inside it

def sticker(title, w, h, colour, seed):
    s = Sheet(title, w, h, rich=True)
    s.ground(PAPER[colour])
    ((ring,), _, _), = K.sheet(w * 10, h * 10, colour, seed, .9)
    s.knife([(x / 10, y / 10) for x, y in ring])
    return s


def sticker_figure(lang):
    s = sticker(WORDS[lang]["sticker-1"], 62, 62, "yellow", "n1")
    s.shapes(fit(M.done(), 7.5, 6.6, 47), K)
    return s


def sticker_sorted(lang):
    """The words and the mouth: the lower half is the face, so close that nothing else fits."""
    w = WORDS[lang]
    s = sticker(w["sticker-2"], 100, 66, "red", "n2")
    face = K.cut_points(K.P(-60, 258, 400, 246, 1060, 262, 1060, 720, -60, 720), "twarz", 1.2)
    s.shapes([([[(x / 10, y / 10) for x, y in face]], "ink", False)], K)
    s.shapes(fit(M.mouth(1, True), 13, 31, 74), K)
    one = K.word(w["sorted"].replace("|", " "), 20, "light", "nakl")
    s.shapes(fit(one, 7.5, w["sticker-2-y"], 84), K)
    return s


def sticker_case(lang):
    w = WORDS[lang]
    s = sticker(w["sticker-3"], 80, 54, "cream", "n3")
    s.shapes(K.move(K.tape([(-75, 0), (900, 12)], 96, 50), 0, 8.6, 0, .1), K, rich=False)
    s.shapes(fit(K.word(w["made"], 20, "ink", "miara"), 6.5, w["made-y"], 66), K, rich=False)
    say(s, w["made-small"], 6.8, 34.6, 3.1, "Bold")
    s.logo(logo("koval-light"), 6.8, 39.2, 32)
    return s


def sticker_old(lang):
    """A processor whose face is what it has to say."""
    w = WORDS[lang]
    s = sticker(w["sticker-4"], 62, 62, "orange", "n4")
    s.shapes(fit(M.BODY(), 7.5, 6.6, 47), K)
    for i, line in enumerate(w["old"].split("|")):
        letters = cut_line(line, w["old-size"], "light", "stary%d" % i)
        x0, _, x1, _ = K.bounds(letters)
        s.shapes(K.move(letters, 30.8 - (x0 + x1) / 2, w["old-y"] + i * w["old-size"] * 1.38), K)
    return s


def sticker_hot(lang):
    w = WORDS[lang]
    s = sticker(w["sticker-5"], 92, 56, "yellow", "n5")
    s.shapes(K.move(K.hammer(1, -34), 24, 31.5, 0, .172), K)
    s.shapes(K.move(K.cut(K.P(66, 412, 366, 404, 370, 480, 62, 486), "red", "sztaba", .8), s=.1), K)
    headline(s, w["hot"], 9.6, "gorace", 45, 16.8, 1.52)
    return s


STICKERS = (sticker_figure, sticker_sorted, sticker_case, sticker_old, sticker_hot)
SHEETS = {}                             # file name -> the pages of its PDF, or a single SVG without a PDF
for lang in ("pl", "en"):
    w = WORDS[lang]
    SHEETS["poster-b2." + lang] = [poster(lang, 500, 707)]
    SHEETS["poster-a3." + lang] = [poster(lang, 297, 420)]
    SHEETS["letter." + lang] = [letter(lang)]
    SHEETS["card." + lang] = [card_front(lang), card_back(lang)]
    SHEETS["stickers." + lang] = [draw(lang) for draw in STICKERS]
    SHEETS["slides." + lang] = [slide_title(lang), slide_text(lang), slide_end(lang)]
for name, pages in SHEETS.items():
    base, lang = name.rsplit(".", 1)
    for i, page in enumerate(pages, 1):
        write("svg/%s%s.%s.svg" % (base, "-%d" % i if len(pages) > 1 else "", lang), page.svg(lang))
    if base != "slides":
        write("pdf/%s.pdf" % name, press.pdf(pages, "KOVAL: " + pages[0].title))


# ---- the letter by e-mail (mail.py)

load("mail", HERE, "mail.py").make(ROOT, read, write, problems)

if TYPE:
    write("src/outlines.json", json.dumps(dict(sorted(used.items())), ensure_ascii=False, indent=0) + "\n")
elif set(outlines) - set(used):
    problems.append("outlines that nothing uses: run build.py --type")
for folder in ("svg", "pdf"):
    for name in sorted(os.listdir(os.path.join(HERE, folder))) if os.path.isdir(os.path.join(HERE, folder)) else ():
        if folder + "/" + name not in made:
            problems.append("not made by build.py: docs/brand/print/%s/%s" % (folder, name))
for problem in problems:
    print(problem, file=sys.stderr)
raise SystemExit(1 if problems else 0)
