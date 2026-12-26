"""The press: sheets of flat colour as SVG (screen colours, the source) and as PDF (press colours, for the printer).

A sheet is a list of pieces in millimetres; both files are made from the same pieces, so they cannot differ. The PDF is
written here and not by a drawing program, because it needs numbers of ink, a trim and a bleed box and a cut line with a
name of its own. The PDF holds no font, no picture, no date and no compressed stream: the same input gives the same bytes.

Python standard library only. build.py uses it."""
import math
import re

MM = 72 / 25.4
BLEED, OUT = 3, 12        # mm: colour past the trim; paper around the trim for the crop marks

# Ink in percent (cyan, magenta, yellow, black) for every colour of the papers and the logos.
# Read from the profile, then rounded by hand; PRINTER.md says how, and that nobody has proofed them.
COATED = {"#f1f3f5": (0, 0, 0, 0), "#ffffff": (0, 0, 0, 0), "#fff3e0": (2, 5, 15, 0), "#e9a800": (0, 35, 100, 7), "#e26a12": (0, 65, 100, 7),
          "#c9281c": (0, 95, 98, 15), "#1f4e9c": (96, 71, 0, 6), "#141414": (0, 0, 0, 100), "#000000": (0, 0, 0, 100), "#d3d8de": (20, 13, 12, 0)}
UNCOATED = {**COATED, "#fff3e0": (0, 3, 11, 3), "#e9a800": (0, 27, 100, 8), "#e26a12": (0, 60, 100, 5), "#c9281c": (0, 92, 98, 8),
            "#1f4e9c": (98, 80, 0, 9), "#d3d8de": (7, 4, 1, 13)}
RICH = (50, 40, 40, 100)  # for large black figures only; letters and logos are black ink alone
PAPERS = {"coated": (COATED, "FOGRA39", "Coated paper, ISO 12647-2, FOGRA39"), "uncoated": (UNCOATED, "FOGRA47", "Uncoated white paper, ISO 12647-2, FOGRA47")}


def number(v, digits=3):
    text = ("%.*f" % (digits, v)).rstrip("0").rstrip(".") if digits else "%d" % round(v)
    return "0" if text in ("-0", "") else text


# ---- paths: only what the marks and the letters use; anything else stops the press

def arc_curves(x0, y0, rx, ry, turn, large, sweep, x1, y1):
    """An arc of a circle as cubic curves (SVG 1.1, F.6.5). Only circles are used in the marks."""
    if rx != ry or turn:
        raise ValueError("only arcs of circles")
    if (x0, y0) == (x1, y1):
        return []
    dx, dy = (x0 - x1) / 2, (y0 - y1) / 2
    d2 = dx * dx + dy * dy
    r = max(rx, math.sqrt(d2))
    k = math.sqrt(max(0, r * r / d2 - 1)) * (-1 if large == sweep else 1)
    cx, cy = k * dy + (x0 + x1) / 2, -k * dx + (y0 + y1) / 2
    a0, a1 = math.atan2(y0 - cy, x0 - cx), math.atan2(y1 - cy, x1 - cx)
    da = (a1 - a0) % (2 * math.pi)
    if not sweep:
        da -= 2 * math.pi
    n = max(1, math.ceil(abs(da) / (math.pi / 2) - 1e-9))
    h, out = 4 / 3 * math.tan(da / n / 4) * r, []
    for i in range(n):
        a, b = a0 + da * i / n, a0 + da * (i + 1) / n
        p, q = (cx + r * math.cos(a), cy + r * math.sin(a)), (cx + r * math.cos(b), cy + r * math.sin(b))
        if i == n - 1:
            q = (x1, y1)
        out.append(("C", p[0] - h * math.sin(a), p[1] + h * math.cos(a), q[0] + h * math.sin(b), q[1] - h * math.cos(b), *q))
    return out


COUNT = {"M": 2, "L": 2, "H": 1, "V": 1, "C": 6, "Q": 4, "A": 7, "Z": 0}


def parse(d):
    """A path as M, L, C and Z with absolute numbers. Knows the capital commands only."""
    tokens = re.findall(r"[A-Za-z]|-?(?:\d+\.?\d*|\.\d+)", d)
    if re.sub(r"[A-Za-z]|-?(?:\d+\.?\d*|\.\d+)|[\s,]", "", d):
        raise ValueError("cannot read the path " + d[:60])
    out, i, x, y, start, cmd = [], 0, 0.0, 0.0, (0.0, 0.0), None
    while i < len(tokens):
        if tokens[i].isalpha():
            cmd = tokens[i]
            i += 1
        elif cmd == "M":
            cmd = "L"
        if cmd not in COUNT:
            raise ValueError("unknown path command %r" % cmd)
        v = [float(t) for t in tokens[i:i + COUNT[cmd]]]
        i += COUNT[cmd]
        if cmd == "Z":
            out.append(("Z",))
            x, y = start
            continue
        if cmd == "A":
            out += arc_curves(x, y, *v[:3], bool(v[3]), bool(v[4]), *v[5:])
        elif cmd == "Q":
            out.append(("C", x + 2 / 3 * (v[0] - x), y + 2 / 3 * (v[1] - y), v[2] + 2 / 3 * (v[0] - v[2]), v[3] + 2 / 3 * (v[1] - v[3]), v[2], v[3]))
        elif cmd in "HV":
            out.append(("L", v[0], y) if cmd == "H" else ("L", x, v[0]))
        else:
            out.append((cmd, *v))
        x, y = out[-1][-2:] if len(out[-1]) > 1 else (x, y)
        if cmd == "M":
            start = (x, y)
    return out


def placed(commands, s, x, y):
    return [(c[0], *(v * s + (y if i % 2 else x) for i, v in enumerate(c[1:]))) for c in commands]


def data(commands, digits=2):
    return "".join(c[0] + " ".join(number(v, digits) for v in c[1:]) for c in commands)


def mark(text):
    """The pieces of a logo file: (box, [(path, colour, evenodd)]). An element that is not known stops the press."""
    box = [float(v) for v in re.search(r'viewBox="([^"]+)"', text).group(1).split()]
    body = re.search(r"</title>(.*)</svg>", text, re.S).group(1)
    out, moves = [], [(0.0, 0.0)]
    for close, tag, attributes in re.findall(r"<(/?)(\w+)([^>]*)>", body):
        if close:
            if tag == "g":
                moves.pop()
            continue
        a = dict(re.findall(r'([\w-]+)="([^"]*)"', attributes))
        shift = (0.0, 0.0)
        if "transform" in a:
            m = re.fullmatch(r"translate\((-?[\d.]+)[ ,]+(-?[\d.]+)\)", a.pop("transform"))
            if not m:
                raise ValueError("only translate is known in a mark")
            shift = float(m.group(1)), float(m.group(2))
        at = moves[-1][0] + shift[0], moves[-1][1] + shift[1]
        if tag == "g" and not a:
            moves.append(at)
        elif tag == "path" and set(a) <= {"d", "fill", "fill-rule"}:
            out.append((placed(parse(a["d"]), 1, *at), a["fill"], a.get("fill-rule") == "evenodd"))
        else:
            raise ValueError("unknown element in a mark: " + tag + " " + " ".join(a))
    return box, out


# ---- a sheet

class Sheet:
    """width and height are those after trimming. Layers: art is printed, cut is the knife, note is for the reader of the
    SVG only and never goes to the press."""

    def __init__(self, title, width, height, paper="coated", rich=False, bleed=BLEED):
        self.title, self.w, self.h, self.paper, self.rich, self.bleed = title, width, height, paper, rich, bleed
        self.pieces, self.layer = [], {"art": [], "cut": [], "note": []}

    def path(self, commands, colour, evenodd=False, layer="art", rich=False):
        self.layer[layer].append('<path fill="%s"%s d="%s"/>' % (colour, ' fill-rule="evenodd"' if evenodd else "", data(commands)))
        if layer == "art":
            self.pieces.append((commands, colour, evenodd, rich and self.rich))

    def shapes(self, shapes, K, rich=True, layer="art"):
        """Cut paper from cut.py, already moved and scaled to millimetres."""
        for rings, colour, holes in shapes:
            rings = rings if holes else [K.one_way(r) for r in rings]
            commands = [c for ring in rings for c in [("M", *ring[0]), *(("L", *p) for p in ring[1:]), ("Z",)]]
            self.path(commands, colour if colour.startswith("#") else K.PAPER[colour], holes, layer, rich and colour == "ink")

    def rect(self, x, y, w, h, colour, layer="art"):
        self.path([("M", x, y), ("L", x + w, y), ("L", x + w, y + h), ("L", x, y + h), ("Z",)], colour, layer=layer)

    def ground(self, colour):
        b = self.bleed
        self.rect(-b, -b, self.w + 2 * b, self.h + 2 * b, colour)

    def logo(self, text, x, y, width):
        """The logo file as it is, inside the SVG; its height comes from its box."""
        box, pieces = mark(text)
        s = width / box[2]
        inner = re.search(r"</title>(.*)</svg>", text, re.S).group(1)
        self.layer["art"].append('<svg x="%s" y="%s" width="%s" height="%s" viewBox="%s">%s</svg>' % (
            number(x), number(y), number(width), number(box[3] * s), " ".join(number(v) for v in box), inner))
        for commands, colour, evenodd in pieces:
            self.pieces.append((placed(commands, s, x - box[0] * s, y - box[1] * s), colour, evenodd, False))
        return box[3] * s

    def knife(self, ring):
        """The cut line of a sticker. Only one, closed."""
        self.contour = ring
        self.layer["cut"].append('<path fill="none" stroke="#ff00ff" stroke-width=".25" d="%s"/>' % data([("M", *ring[0]), *(("L", *p) for p in ring[1:]), ("Z",)]))

    contour = None

    def raw(self, text, layer="note"):
        self.layer[layer].append(text)

    def svg(self, lang):
        b = self.bleed
        layers = "\n".join('<g id="%s">%s</g>' % (name, "\n".join(rows)) for name, rows in self.layer.items() if rows)
        return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="%s %s %s %s" width="%smm" height="%smm" role="img" lang="%s"><title>%s</title>\n%s\n</svg>\n' % (
            *(number(v) for v in (-b, -b, self.w + 2 * b, self.h + 2 * b, self.w + 2 * b, self.h + 2 * b)), lang, self.title.replace("&", "&amp;"), layers))


# ---- the PDF

def content(sheet):
    inks = PAPERS[sheet.paper][0]
    b, w, h = sheet.bleed, sheet.w, sheet.h
    n = lambda v: number(v, 3)
    out = ["q %s 0 0 %s %s %s cm" % (n(MM), n(-MM), n(OUT * MM), n((OUT + h) * MM)), "q %s %s %s %s re W n" % (n(-b), n(-b), n(w + 2 * b), n(h + 2 * b))]
    last = None
    for commands, colour, evenodd, rich in sheet.pieces:
        ink = RICH if rich else inks[colour]
        if ink != last:
            out.append(" ".join(number(v / 100, 2) for v in ink) + " k")
            last = ink
        for c in commands:
            out.append(" ".join(n(v) for v in c[1:]) + {"M": " m", "L": " l", "C": " c", "Z": "h"}[c[0]])
        out.append("f*" if evenodd else "f")
    out.append("Q")
    if sheet.contour:
        ring = sheet.contour
        out += ["q /Over gs /Knife CS 1 SCN .1 w", " ".join(n(v) for v in ring[0]) + " m", *(" ".join(n(v) for v in p) + " l" for p in ring[1:]), "s Q"]
    out.append("/All CS 1 SCN .09 w")       # crop marks, 5 mm long, on every plate, outside the bleed
    a, z = b + 1, b + 6
    for x in (0, w):
        out += ["%s %s m %s %s l S" % (n(x), n(y0), n(x), n(y1)) for y0, y1 in ((-z, -a), (h + a, h + z))]
    for y in (0, h):
        out += ["%s %s m %s %s l S" % (n(x0), n(y), n(x1), n(y)) for x0, x1 in ((-z, -a), (w + a, w + z))]
    return "\n".join(out + ["Q", ""])


def pdf(sheets, title):
    """One PDF, a page for every sheet. All sheets of one file are for the same kind of paper."""
    objects = []

    def add(text):
        objects.append(text)
        return len(objects)

    string = lambda t: "<FEFF%s>" % t.encode("utf-16-be").hex().upper()
    (_, condition, info), = {(None, *PAPERS[s.paper][1:]) for s in sheets}
    catalog, pages = add(""), add("")
    spot = add("<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 1 0 0] /N 1 >>")
    every = add("<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [1 1 1 1] /N 1 >>")
    kids = []
    for s in sheets:
        text = content(s)
        stream = add("<< /Length %d >>\nstream\n%s\nendstream" % (len(text), text))
        box = lambda m: "[%s]" % " ".join(number(v * MM, 3) for v in (OUT - m, OUT - m, OUT + s.w + m, OUT + s.h + m))
        knife = "/Knife [/Separation /CutContour /DeviceCMYK %d 0 R]" % spot if s.contour else ""
        kids.append(add("<< /Type /Page /Parent %d 0 R /MediaBox %s /BleedBox %s /TrimBox %s /Contents %d 0 R /Resources << /ColorSpace << %s /All [/Separation /All /DeviceCMYK %d 0 R] >> "
                        "/ExtGState << /Over << /OP true /op true /OPM 1 >> >> >> >>" % (pages, box(OUT), box(s.bleed), box(0), stream, knife, every)))
    objects[pages - 1] = "<< /Type /Pages /Kids [%s] /Count %d >>" % (" ".join("%d 0 R" % k for k in kids), len(kids))
    intent = add("<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (%s) /RegistryName (http://www.color.org) /Info (%s) >>" % (condition, info))
    objects[catalog - 1] = "<< /Type /Catalog /Pages %d 0 R /OutputIntents [%d 0 R] >>" % (pages, intent)
    about = add("<< /Title %s /Creator (docs/brand/print/build.py) /Trapped /False >>" % string(title))
    # The second line has bytes over 127, as a PDF should; they are whole letters of UTF-8, so that grep can still search the file.
    out, places = "%PDF-1.6\n%" + "ążźć".encode().decode("latin-1") + "\n", []
    for i, text in enumerate(objects, 1):
        places.append(len(out))
        out += "%d 0 obj\n%s\nendobj\n" % (i, text)
    at = len(out)
    out += "xref\n0 %d\n0000000000 65535 f \n%s" % (len(objects) + 1, "".join("%010d 00000 n \n" % p for p in places))
    out += "trailer\n<< /Size %d /Root %d 0 R /Info %d 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, catalog, about, at)
    return out.encode("latin-1")
