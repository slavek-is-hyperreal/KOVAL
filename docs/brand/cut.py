#!/usr/bin/env python3
"""The scissors of KOVAL: cut-paper shapes, the hand-cut alphabet and the paper, as plain vector paths.

The shapes, the small mistakes of the hand and the letters come from the 30-second film; the same seed always gives the
same cut. build.py makes the mascot and the brand book with it. For your own work:

  cut.py text "Załatwi się" --size 120 --fill ink > line.svg        a line of cut letters; "|" starts a new line
  cut.py sheet 1200 800 --paper yellow --grain > sheet.svg          a sheet of paper with a cut edge
  cut.py list                                                       the parts, the papers and the characters

Python standard library only. Nothing here reads the clock, a random source or the network."""
import json
import math
import os
import sys
from decimal import ROUND_HALF_UP, Decimal

HERE = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(HERE, "tokens.json"), encoding="utf-8") as _f:
    PAPER = json.load(_f)["paper"]


# ---- numbers

def fixed(v, digits=1):
    """Like JavaScript's toFixed: a tie goes away from zero, so that the pictures agree with those of the film."""
    text = "%.*f" % (digits, v)
    if abs(v) * 10 ** digits % 1 == .5:
        text = str(Decimal(v).quantize(Decimal(1).scaleb(-digits), ROUND_HALF_UP))
    return text


def rng(seed):
    """Numbers from 0 to 1 that follow from the seed alone."""
    m = 0xffffffff
    h = 2166136261
    for c in str(seed):
        h = (h ^ ord(c)) * 16777619 & m

    def draw():
        nonlocal h
        h = (h ^ h >> 15) * (h | 1) & m
        h ^= h + (h ^ h >> 7) * (h | 61) & m
        return (h ^ h >> 14) / 4294967296
    return draw


def lerp(a, b, p):
    return a + (b - a) * p


def P(*n):
    return list(zip(n[::2], n[1::2]))


def rect(x, y, w, h):
    return P(x, y, x + w, y, x + w, y + h, x, y + h)


# ---- the scissors: every function gives rings, lists of points

def cut_points(pts, seed, k=1.0):
    """A straight-edged outline as a hand cuts it: a corner misses its place by up to 3.5 units, a long edge bows a little.
    k is how careless the hand is: 0.3 small parts, 1 normal, 1.5 large and rough."""
    r, out = rng(seed), []
    q = [(x + (r() - .5) * 7 * k, y + (r() - .5) * 7 * k) for x, y in pts]
    for i, a in enumerate(q):
        b = q[(i + 1) % len(q)]
        dx, dy = b[0] - a[0], b[1] - a[1]
        length = math.hypot(dx, dy) or 1
        out.append(a)
        n = min(5, math.floor(length / 130))
        for j in range(1, n + 1):
            u, d = (j + (r() - .5) * .5) / (n + 1), (r() - .5) * min(13, length * .035) * k
            out.append((a[0] + dx * u - dy / length * d, a[1] + dy * u + dx / length * d))
    return out


def curve(pts, step=46):
    """A round shape, cut in short straight snips; there is no true curve anywhere."""
    out, n = [], len(pts)
    for i in range(n):
        a, b, c, d = pts[i - 1], pts[i], pts[(i + 1) % n], pts[(i + 2) % n]
        m = max(1, math.floor(math.hypot(c[0] - b[0], c[1] - b[1]) / step + .5))
        for j in range(m):
            u = j / m
            out.append(_spline(a, b, c, d, u))
    return out


def curve_open(p):
    out, n = [], len(p)
    for i in range(n - 1):
        a, b, c, d = p[max(0, i - 1)], p[i], p[i + 1], p[min(n - 1, i + 2)]
        out += [_spline(a, b, c, d, j / 5) for j in range(5)]
    return out + [p[-1]]


def _spline(a, b, c, d, u):
    u2 = u * u
    u3 = u2 * u
    return tuple(.5 * (2 * b[k] + (c[k] - a[k]) * u + (2 * a[k] - 5 * b[k] + 4 * c[k] - d[k]) * u2
                       + (3 * b[k] - a[k] - 3 * c[k] + d[k]) * u3) for k in (0, 1))


def strip(pts, w, seed, closed=False, wob=.16):
    """A narrow strip of paper laid along a line; upright pieces are wider than level ones, as in poster letters."""
    r, n, left, right = rng(seed), len(pts), [], []

    def nor(a, b):
        x, y = b[0] - a[0], b[1] - a[1]
        d = math.hypot(x, y) or 1
        return -y / d, x / d

    def wide(a, b):
        x, y = abs(b[0] - a[0]), abs(b[1] - a[1])
        return w * (.70 + .36 * y / (math.hypot(x, y) or 1))

    for i, p in enumerate(pts):
        a = pts[i - 1] if closed or i > 0 else None
        b = pts[(i + 1) % n] if closed or i < n - 1 else None
        if a and b:
            u, v = nor(a, p), nor(p, b)
            x, y = u[0] + v[0], u[1] + v[1]
            d = math.hypot(x, y) or 1
            x, y = x / d, y / d
            c = max(.45, x * u[0] + y * u[1])
            m, ww = (x / c, y / c), (wide(a, p) + wide(p, b)) / 2
        else:
            m, ww = (nor(a, p), wide(a, p)) if a else (nor(p, b), wide(p, b))
        h1 = ww / 2 * (1 + (r() - .5) * 2 * wob)
        h2 = ww / 2 * (1 + (r() - .5) * 2 * wob)
        left.append((p[0] + m[0] * h1, p[1] + m[1] * h1))
        right.append((p[0] - m[0] * h2, p[1] - m[1] * h2))
    return [left, right] if closed else [left + right[::-1]]


def torn(pts, seed, step=16, deep=9):
    """A torn edge: many small uneven bites along an open line. Only for the edge of a sheet, never for a figure."""
    r, out = rng(seed), []
    for a, b in zip(pts, pts[1:]):
        dx, dy = b[0] - a[0], b[1] - a[1]
        length = math.hypot(dx, dy) or 1
        n = max(1, int(length / step))
        for j in range(n):
            u, d = (j + (r() - .5) * .7) / n if j else 0, (r() - .5) * deep * (1.8 if r() < .15 else 1)
            out.append((a[0] + dx * u - dy / length * d, a[1] + dy * u + dx / length * d))
    return out + [pts[-1]]


def arc(cx, cy, r, a0, a1, n):
    return [(cx + r * math.cos(math.radians(a0 + (a1 - a0) * i / n)), cy + r * math.sin(math.radians(a0 + (a1 - a0) * i / n)))
            for i in range(n + 1)]


def below(ring, a, b):
    """The part of a ring on the lower side of the line a-b (a is left of b)."""
    side = lambda p: (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    out = []
    for i, p in enumerate(ring):
        o = ring[i - 1]
        s, t = side(o), side(p)
        if (s >= 0) != (t >= 0):
            u = s / (s - t)
            out.append((lerp(o[0], p[0], u), lerp(o[1], p[1], u)))
        if t >= 0:
            out.append(p)
    return out


def above(ring, a, b):
    turn = lambda q: [(-x, -y) for x, y in q]
    return turn(below(turn(ring), (-b[0], -b[1]), (-a[0], -a[1])))


# ---- shapes: (rings, colour, holes). A picture is a list of shapes, the first one lies lowest.

def shape(rings, colour, holes=False):
    return [(rings, colour, holes)]


def cut(pts, colour, seed, k=1.0, holes=()):
    """A piece of coloured paper; holes are cut out of it."""
    rings = [cut_points(pts, seed, k)] + [cut_points(h, "%sh%d" % (seed, i), k) for i, h in enumerate(holes)]
    return shape(rings, colour, bool(holes))


def line(pts, w, colour, seed, closed=False, wob=.16):
    return shape(strip(pts, w, seed, closed, wob), colour, closed)


def move(shapes, x=0, y=0, rot=0, s=1, mirror=False):
    c, d = math.cos(math.radians(rot)) * s, math.sin(math.radians(rot)) * s
    f = -1 if mirror else 1
    return [([[(x + f * px * c - py * d, y + f * px * d + py * c) for px, py in ring] for ring in rings], colour, holes)
            for rings, colour, holes in shapes]


def turn(shapes, a, x, y):
    return move(move(shapes, -x, -y), x, y, a)


def bounds(shapes):
    pts = [p for rings, _, _ in shapes for ring in rings for p in ring]
    xs, ys = [p[0] for p in pts], [p[1] for p in pts]
    return min(xs), min(ys), max(xs), max(ys)


def one_way(ring):
    """The ring in clockwise order: pieces that overlap in one path must turn the same way, or a hole appears."""
    area = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(ring, ring[1:] + ring[:1]))
    return ring if area >= 0 else ring[::-1]


def path_data(rings, digits=1):
    return "".join("M" + "L".join(fixed(x, digits) + " " + fixed(y, digits) for x, y in ring) + "Z" for ring in rings)


def paths(shapes, digits=1, colours=None):
    """Shapes as <path> elements. Neighbours of one colour without holes are joined into one path."""
    out, last = [], None
    for rings, colour, holes in shapes:
        fill = colour if colour.startswith("#") or colour == "currentColor" else (colours or PAPER)[colour]
        d = path_data(rings if holes else [one_way(ring) for ring in rings], digits)
        if last == (fill, False) and not holes:
            out[-1] = out[-1][:-3] + d + '"/>'
        else:
            out.append('<path fill="%s"%s d="%s"/>' % (fill, ' fill-rule="evenodd"' if holes else "", d))
        last = (fill, holes)
    return "".join(out)


def escape(text):
    return text.replace("&", "&amp;").replace("<", "&lt;").replace('"', "&quot;")


def svg(shapes, title, box=None, margin=0, digits=1, extra="", width=None):
    """A whole SVG file. Without a box the picture is as large as its shapes plus the margin."""
    if box is None:
        x0, y0, x1, y1 = bounds(shapes)
        x0, y0 = math.floor(x0 - margin), math.floor(y0 - margin)
        box = (x0, y0, math.ceil(x1 + margin) - x0, math.ceil(y1 + margin) - y0)
    w = width or box[2]
    size = 'width="%g" height="%g"' % (w, round(w * box[3] / box[2], 3))
    return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="%g %g %g %g" %s role="img"><title>%s</title>%s%s</svg>\n' % (
        *box, size, escape(title), paths(shapes, digits), extra)


# ---- the cut alphabet: lines to lay strips on. Baseline 0, small letters 50 high, capitals 75.

O_ = "21,-50 7,-43 1,-25 7,-7 21,0 36,-7 42,-26 35,-43z"
O__ = "30,-75 9,-64 1,-37 9,-10 29,0 50,-9 58,-38 50,-65z"
GLYPHS = {
    "a": (47, "20,-49 6,-41 1,-24 7,-6 20,0 33,-9 39,-26 33,-43z;40,-52 41,1"), "b": (46, "3,-77 4,1;24,-49 10,-41 4,-25 10,-6 24,0 37,-8 42,-26 37,-42z"),
    "c": (38, "37,-39 24,-49 8,-42 1,-24 8,-7 22,0 37,-10"), "d": (47, "20,-49 6,-41 1,-24 7,-6 20,0 33,-9 39,-26 33,-43z;40,-78 41,1"),
    "e": (42, "2,-24 39,-28 35,-43 22,-50 7,-42 1,-24 8,-6 23,0 38,-9"), "f": (29, "31,-72 20,-76 11,-68 10,2;-3,-44 27,-47"),
    "g": (46, "20,-49 6,-41 1,-24 7,-7 20,-1 33,-10 39,-26 33,-43z;40,-51 40,8 32,20 17,23 3,17"), "h": (44, "3,-77 4,1;4,-30 16,-48 30,-49 38,-37 39,1"),
    "i": (14, "5,-49 5,1;4,-71 6,-62"), "j": (17, "9,-50 9,9 3,20 -9,22;8,-71 10,-62"), "k": (42, "3,-77 4,1;35,-51 5,-20;16,-31 38,2"),
    "l": (17, "4,-78 4,-8 15,0"), "m": (66, "3,-51 4,1;4,-32 14,-48 25,-48 32,-36 32,1;32,-32 42,-48 53,-48 60,-36 61,1"),
    "n": (44, "3,-51 4,1;4,-30 16,-48 30,-49 38,-37 39,1"), "o": (43, O_), "p": (46, "3,-51 4,25;24,-49 10,-41 4,-25 10,-6 24,0 37,-8 42,-26 37,-42z"),
    "q": (46, "20,-49 6,-41 1,-24 7,-6 20,0 33,-9 39,-26 33,-43z;40,-52 41,25"), "r": (23, "3,-51 4,1;4,-29 14,-46 29,-49"),
    "s": (36, "33,-42 19,-50 6,-43 5,-31 18,-25 31,-18 31,-7 17,1 1,-7"), "t": (30, "11,-68 11,-10 18,0 29,-3;-3,-47 28,-50"),
    "u": (44, "3,-51 4,-13 12,-1 25,-1 38,-18;39,-51 40,1"), "v": (40, "0,-51 19,0;38,-52 19,0"), "w": (62, "0,-51 14,0;29,-49 14,0;29,-49 45,0;60,-52 45,0"),
    "x": (40, "1,-50 38,1;37,-51 0,1"), "y": (41, "1,-51 20,-3;39,-52 20,-3 9,22"), "z": (39, "2,-47 36,-49 3,-3 38,-4"),
    "A": (56, "0,1 26,-75;26,-75 54,2;10,-22 44,-25"), "B": (50, "4,-75 4,1;4,-72 28,-73 38,-58 28,-42 5,-40;28,-41 44,-24 36,-4 4,-1"),
    "C": (50, "48,-62 32,-75 11,-65 1,-38 10,-11 30,0 49,-13"), "D": (53, "4,-75 4,1;4,-72 24,-73 44,-57 48,-34 40,-12 22,-2 4,-2"),
    "E": (42, "4,-76 4,1;4,-73 39,-74;4,-39 34,-41;4,-3 40,-4"), "F": (40, "4,-76 4,1;4,-73 39,-74;4,-38 33,-40"),
    "G": (55, "50,-63 32,-75 11,-65 1,-38 10,-11 30,0 49,-10 50,-35;30,-35 52,-36"), "H": (53, "4,-76 4,1;46,-76 47,1;4,-37 46,-39"),
    "I": (14, "5,-75 5,1"), "J": (33, "24,-76 25,-14 16,0 0,-4"), "K": (51, "4,-76 4,1;45,-76 5,-30;18,-43 49,2"), "L": (43, "4,-76 5,-3;4,-3 42,-5"),
    "M": (66, "3,1 7,-75;7,-75 32,-20;32,-20 57,-76;57,-76 62,1"), "N": (56, "4,1 4,-75;4,-75 49,0;49,0 50,-76"), "O": (60, O__),
    "P": (47, "4,-75 4,1;4,-72 30,-72 43,-55 31,-36 5,-33"), "Q": (61, O__ + ";35,-21 58,8"),
    "R": (51, "4,-75 4,1;4,-72 30,-72 42,-56 30,-38 5,-36;24,-37 49,2"), "S": (48, "44,-63 26,-75 7,-65 6,-50 23,-40 43,-29 43,-11 24,1 1,-10"),
    "T": (50, "25,-74 26,1;-1,-71 51,-74"), "U": (52, "3,-76 4,-22 12,-4 26,0 40,-5 47,-23 48,-76"), "V": (52, "0,-76 25,0;51,-77 25,0"),
    "W": (80, "0,-76 18,0;38,-70 18,0;38,-70 58,0;78,-77 58,0"), "X": (49, "1,-76 46,1;45,-77 0,1"), "Y": (49, "0,-76 24,-34;49,-77 24,-34 24,1"),
    "Z": (50, "2,-71 46,-73 3,-3 49,-4"),
    "0": (45, "22,-75 8,-62 2,-37 8,-11 22,0 36,-11 41,-38 35,-63z"), "1": (30, "3,-60 20,-75;20,-75 21,1"), "2": (45, "3,-60 18,-75 35,-69 39,-54 25,-32 3,-3;3,-3 43,-5"),
    "3": (42, "3,-66 18,-75 34,-67 34,-50 16,-41;16,-41 36,-32 38,-12 20,1 1,-9"), "4": (47, "29,-76 2,-23;2,-23 44,-26;31,-49 32,2"),
    "5": (43, "37,-74 8,-72 5,-42;5,-42 24,-48 38,-35 37,-13 21,0 1,-8"), "6": (44, "33,-74 14,-57 3,-28 8,-6 21,0 36,-8 39,-25 29,-40 13,-38 4,-27"),
    "7": (42, "0,-71 40,-74;40,-74 14,1"), "8": (45, "21,-75 8,-67 8,-50 21,-42 35,-50 35,-67z;21,-41 5,-32 2,-13 20,0 39,-12 37,-31z"),
    "9": (44, "9,0 29,-18 40,-47 35,-69 21,-75 7,-67 3,-50 13,-35 29,-37 39,-47"),
    ".": (15, "2,-6 11,-5"), ",": (16, "8,-8 2,13"), ":": (15, "5,-46 6,-35;5,-11 6,1"), ";": (16, "7,-46 8,-35;8,-8 2,13"), "!": (16, "6,-76 6,-25;5,-11 6,1"),
    "?": (42, "3,-60 17,-75 35,-68 36,-50 20,-38 19,-21;17,-11 19,1"), "(": (22, "20,-82 6,-58 5,-14 18,12"), ")": (22, "2,-82 15,-58 15,-14 1,12"),
    "-": (28, "2,-29 25,-31"), "–": (46, "2,-29 43,-31"), "/": (32, "1,9 28,-81"), "+": (42, "2,-32 39,-34;20,-52 21,-13"), "=": (42, "2,-43 38,-45;3,-22 39,-23"),
    "%": (62, "14,-75 3,-63 4,-50 15,-43 25,-52 25,-66z;48,-77 14,2;47,-33 37,-23 37,-9 48,0 59,-9 58,-24z"),
    "&": (56, "50,2 13,-46 13,-66 25,-75 36,-66 34,-51 6,-26 6,-8 20,0 36,-6 50,-30"), "'": (14, "7,-77 4,-56"), "’": (14, "8,-77 3,-57"),
    '"': (26, "6,-77 5,-56;19,-77 18,-56"), "„": (30, "8,-9 2,12;21,-9 15,12"), "”": (30, "8,-78 2,-57;21,-78 15,-57"), "“": (30, "2,-78 8,-57;15,-78 21,-57"), " ": (23, "")}
# A Polish letter is its plain letter and one more snip.
MARKS = {
    "ą": ("a", "40,0 33,12 43,19"), "ę": ("e", "28,0 22,12 32,19"), "ć": ("c", "18,-61 31,-76"), "ń": ("n", "18,-61 31,-76"), "ó": ("o", "18,-62 32,-77"),
    "ś": ("s", "15,-61 28,-76"), "ź": ("z", "16,-61 29,-76"), "ż": ("z", "17,-70 25,-68"), "ł": ("l", "-6,-32 17,-46"), "Ł": ("L", "-8,-26 24,-46"),
    "Ę": ("E", "33,-2 26,12 37,19"), "Ą": ("A", "52,0 45,13 56,20"), "Ć": ("C", "24,-87 38,-102"), "Ń": ("N", "20,-87 35,-102"), "Ó": ("O", "24,-87 39,-102"),
    "Ś": ("S", "18,-87 33,-102"), "Ź": ("Z", "18,-85 33,-100"), "Ż": ("Z", "20,-94 29,-92")}
CHARACTERS = "".join(sorted([*GLYPHS, *MARKS]))
STRIP = 15


def _plain(v):
    return str(int(v)) if v == int(v) else repr(v)


def word(text, size, colour="ink", seed="", x=0, y=0, anchor="start", weight=1, rot=0):
    """One line of cut letters. size is the height of a capital; x, y is where the baseline starts."""
    if text.replace("|", " ").strip() in ("KOVAL", "SWARog"):
        raise SystemExit("the names are written with the logo files, or inside a longer line, never cut alone")
    s, r, cx, out = size / 74, rng(seed + text), 0, []
    for ch in text:
        base, more = MARKS.get(ch, (ch, ""))
        if base not in GLYPHS:
            raise SystemExit("the cut alphabet has no letter " + repr(ch))
        width, lines = GLYPHS[base]
        strokes = [t for t in (lines + (";" + more if more else "")).split(";") if t]
        rings, closed_ones = [], []
        for i, st in enumerate(strokes):
            closed = st.endswith("z")
            pts = [tuple(float(v) + (r() - .5) * 2.6 for v in p.split(",")) for p in st.replace("z", "").split(" ")]
            w = STRIP * (1.1 if ch in "ij" or base in ".:;!" else 1)
            if i and more and i == len(strokes) - 1:
                w *= .85
            one = strip(pts, weight * w, seed + _plain(cx) + str(i), closed)
            (closed_ones if closed else rings).append(one)
        turned, k, dy = (r() - .5) * 7, 1 + (r() - .5) * .11, (r() - .5) * 5
        letter = [s_ for one in closed_ones for s_ in shape(one, colour, True)] + [s_ for one in rings for s_ in shape(one, colour)]
        out += move(letter, cx + 5, dy, turned, k)
        cx += (width + 11 + 2.5) * (.8 if base == " " else 1)
    dx = {"start": 0, "middle": -cx * s / 2, "end": -cx * s}[anchor]
    return move(out, x + dx, y, rot, s)


def lines(text, size, colour="ink", seed="", gap=1.62, x=0, y=0, **more):
    """Several lines, divided by "|"; the first baseline is at x, y."""
    return [s for i, t in enumerate(text.split("|")) for s in word(t, size, colour, seed + (str(i) if i else ""), x=x, y=y + i * size * gap, **more)]


# ---- paper

def grain(size=640, seed="papier", specks=900, fibres=110):
    """One tile of paper: specks and fibres. Only for large areas of colour in pictures and print; never under text to read."""
    r, dark, light = rng(seed), [], []
    for _ in range(specks):
        kind = dark if r() < .5 else light
        x, y = int(r() * size), int(r() * size)
        kind.append("M%d %dh%dv%dh-%dz" % (x, y, *(lambda w, h: (w, h, w))(1 + int(r() * 3), 1 + int(r() * 2))))
    hairs = ([], [])
    for _ in range(fibres):
        kind = hairs[0] if r() < .6 else hairs[1]
        a, b, g, n = r() * size, r() * size, r() * 6.3, 8 + r() * 22
        kind.append("M%.0f %.0fl%.0f %.0f" % (a, b, math.cos(g) * n, math.sin(g) * n))
    return ('<path fill="#141414" fill-opacity=".07" d="%s"/><path fill="#ffffff" fill-opacity=".1" d="%s"/>'
            '<path fill="none" stroke="#141414" stroke-opacity=".07" d="%s"/><path fill="none" stroke="#ffffff" stroke-opacity=".12" d="%s"/>'
            % tuple("".join(k) for k in (dark, light, *hairs)))


def sheet(w, h, colour, seed="arkusz", k=1.4, tear=None):
    """A sheet of w by h that stays inside its frame; tear is None or "bottom"."""
    m = 7 * k
    pts = cut_points(rect(m, m, w - 2 * m, h - 2 * m), seed, k)
    if tear == "bottom":
        y = h - 4 * m
        pts = above(pts, (0, y), (w, y))
        at = max(range(len(pts)), key=lambda i: pts[i][1] * 1000 + pts[i][0])      # the lower right corner
        pts = pts[at + 1:] + pts[:at + 1]
        pts += torn([pts[-1], pts[0]], seed)[1:-1]
    return shape([pts], colour)


# ---- the cast and the parts of the film

HOLE = P(-140, -56, -112, -56, -112, -100, -14, -100, -14, -50, 140, -50, 140, 54, 112, 54, 112, 100, -22, 100, -22, 48, -140, 48)
SLAB = P(-190, -95, -190, -135, -90, -135, 90, -135, 186, -135, 186, -80, 190, 60, 186, 100, 120, 100, -90, 100, -190, 100, -190, 70)


def scaled(pts, k, dx=0, dy=0):
    return [(x * k + dx, y * k + dy) for x, y in pts]


def eye(x, y, w, h, look=(0, 0), white="light", black="ink", seed="oko2", lid=0.0):
    """The one eye. lid 0 open, 1 shut: the lid is not drawn, the white simply ends there."""
    ball = cut_points(curve(P(-w / 2, 4, -w * .22, -h * .5, w * .2, -h * .46, w / 2, -2, w * .2, h * .45, -w * .2, h * .5), w * .2), seed, .8)
    a, b = look
    pupil = cut_points(curve(P(a - h * .27, b, a, b - h * .3, a + h * .28, b + 2, a + 2, b + h * .3), h * .24), seed + "z", .6)
    if lid > 0:
        y1 = -h * .62 + h * 1.15 * lid
        edge = (-w * .6, y1 - 5), (w * .6, y1 + 4)
        ball, pupil = below(ball, *edge), below(pupil, *edge)
    return move([([ring], c, False) for ring, c in ((ball, white), (pupil, black)) if len(ring) > 2], x, y)


BODY = [*P(248, 152, 248, 200), *arc(224, 224, 24, -90, -180, 4), *P(224, 224, 224, 248, 104, 248, 104, 224), *arc(104, 224, 24, 0, -90, 4), (80, 200)]
BEAST = P(58, 195, 42, 197, 28, 210, 8, 236, -14, 245, -32, 236, -33, 216, -18, 188, -14, 168, -38, 152, -94, 102, -46, 130, -10, 141, 2, 141, 17, 127, 27, 147)


def bull(u=1.0, look=(0, 0), lid=.1, colour="ink", white="light"):
    """The anvil that is a bull. It has its own outline: it is a figure, not the mark."""
    body = cut(scaled([*BODY, *BEAST, (32, 152)], u), colour, "byk", 1)
    return (body + move(eye(0, 0, 34 * u, 20 * u, (look[0] * u * .4, look[1] * u * .4), white, colour, "okob", lid), 4 * u, 170 * u)
            + cut(scaled(P(-25, 218, -16, 214, -14, 221, -22, 225), u), white, "nozdrze", .4))


def hammer(u=1.0, angle=20, colour="steel"):
    """A hammer for scenes; 0,0 is the middle of its face. It is always lifted or put away: the blow at 30 degrees on an anvil is the mark."""
    one = P(128, 146, 169.57, 122, 151.57, 90.83, 245.1, 36.82, 233.1, 16.04, 139.57, 70.04, 121.57, 38.86, 80, 62.86)
    return turn(cut(scaled(one, u, -148.8 * u, -134 * u), colour, "glowa"), angle, 0, 0)


def spark(x, y, a, colour, seed="i0"):
    return cut(P(x, y, x - a, y, x, y - a), colour, seed, .5)


def crossing(ring, y):
    """Where a level line enters and leaves a ring."""
    out = []
    for i, p in enumerate(ring):
        o = ring[i - 1]
        if (o[1] > y) != (p[1] > y):
            out.append(lerp(o[0], p[0], (y - o[1]) / (p[1] - o[1])))
    return sorted(out)


CODE = ((-150, -104, 66), (-150, -76, 150), (-118, -48, 120), (-118, -20, 176), (-84, 8, 120), (-118, 36, 90), (-150, 64, 214))


def code(k=1.0, colour="steel", ink="light", done=True):
    """Source code as a piece of paper with lines: the raw slab, or the finished part."""
    pts = cut_points(scaled(HOLE if done else SLAB, k), "kod", .05 if done else .75)
    out = shape([pts], colour)
    for i, (x, y, w) in enumerate(CODE):
        a, b = x * k, (x + w) * k
        for x0, x1 in zip(*[iter(crossing(pts, y * k))] * 2):
            lo, hi = max(a, x0 + 9 * k), min(b, x1 - 9 * k)
            if hi - lo > 14 * k:
                out += line([(lo, (y + 4) * k), ((lo + hi) / 2, (y - 1) * k), (hi, (y + 3) * k)], 9 * k, ink, "ln%d" % i)
    return out


def tape(pts, w, step, colour="yellow", ink="ink"):
    """A tailor's tape along a line, with its marks."""
    out, walked, n = line(pts, w, colour, "miara", wob=.04), 0.0, 0
    for a, b in zip(pts, pts[1:]):
        length = math.hypot(b[0] - a[0], b[1] - a[1])
        ux, uy = (b[0] - a[0]) / length, (b[1] - a[1]) / length
        half = w * (.70 + .36 * abs(uy)) / 2
        d = (step - walked % step) % step
        while d < length - 4:
            n += 1
            tall, q = half * (.75 if n % 3 else 1.3), w * .05
            at = lambda u, v: (a[0] + ux * (d + u) - uy * v, a[1] + uy * (d + u) + ux * v)
            out += shape([[at(-q, -half + 1), at(q, -half + 1), at(q, -half + tall), at(-q, -half + tall)]], ink)
            d += step
        walked += length
    return out


SEAL = curve(P(0, -108, 72, -84, 110, -6, 84, 74, 4, 108, -76, 80, -108, 2, -80, -78), 52)


def seal():
    """The seal of a signature. Only on things that really are signed."""
    name = P(-78, -2, -58, -46, -40, -30, -58, 20, -34, 14, -14, -26, -10, 16, 14, -20, 20, 12, 44, -14, 80, -4)
    return move(cut(SEAL, "red", "piecz", 1.6) + line(curve_open(name), 11, "light", "podpis", wob=.1) + line(P(-52, 46, 0, 40, 58, 32), 9, "light", "podkr"), rot=-8)


def padlock(shackle="ink"):
    body = P(-276, -226, 280, -222, 250, 130, 214, 246, -206, 250, -246, 120)
    horn = P(-244, -214, -292, -322, -262, -432, -160, -498, -2, -516, 158, -500, 262, -430, 290, -322, 242, -214, 118, -214, 176, -300, 172, -376, 116, -434, -4, -470,
             -116, -434, -172, -376, -176, -300, -116, -214)
    hole = [*arc(0, -30, 84, 130, 410, 9), (46, 150), (-50, 146)]
    return cut(horn, shackle, "rog1") + cut(body, "red", "l", 1.3) + cut(hole, "ink", "dziurka", .8) + move(eye(0, 0, 150, 96, (0, 2), seed="okos", lid=.12), 0, -32)


def scissors(a=14, colour="ink"):
    out = []
    for i, m in enumerate((False, True)):
        s = "no%d" % (i + 1)
        blade = cut(P(-26, 30, -24, -40, -10, -250, 6, -306, 24, -250, 30, -30, 26, 40), colour, s)
        loop = shape([cut_points(curve(P(0, 40, -60, 70, -120, 160, -110, 280, -40, 320, 20, 250, 30, 130), 70), s + "o"),
                      cut_points(curve(P(-14, 110, -62, 150, -78, 220, -60, 264, -20, 250, -6, 180), 60), s + "i")], colour, True)
        out += move(move(blade + loop, rot=a), mirror=m)
    return out


def magnifier(look=0, white="light", colour="ink"):
    rim = curve(P(0, -214, 150, -150, 212, 0, 150, 152, 0, 212, -152, 150, -212, 0, -148, -152), 80)
    glass = cut_points(curve(P(0, -172, 120, -122, 170, 0, 122, 122, 0, 172, -122, 120, -172, 0, -120, -122), 70), "szk2")
    glass = below(glass, (-216, -88), (216, -52))
    pupil = below(cut_points(curve(P(look - 84, 2, look, -86, look + 86, 0, look, 84), 44), "zrenica"), (-216, -88), (216, -52))
    return cut(P(150, 140, 206, 112, 470, 430, 410, 480), colour, "racz") + cut(rim, colour, "szk") + shape([glass], white) + shape([pupil], colour)


HAND = P(1100, -190, 640, -196, 350, -160, 238, -210, 130, -330, 10, -452, -52, -470, -86, -424, -58, -356, 40, -226, 30, -176, -160, -196, -360, -226, -548, -250,
         -600, -222, -606, -176, -566, -148, -370, -122, -206, -92, -206, -84, -420, -96, -650, -106, -700, -72, -702, -26, -660, 4, -430, 8, -208, 20, -210, 30,
         -420, 46, -612, 58, -650, 92, -642, 132, -600, 150, -420, 136, -196, 122, -190, 132, -340, 166, -480, 186, -508, 220, -492, 256, -450, 264, -300, 250,
         -130, 250, 40, 286, 220, 262, 400, 206, 650, 214, 1100, 196)


def hand(colour="steel"):
    return cut(HAND, colour, "dlon", 1.3)


def finger(colour="steel", white="light"):
    return cut(P(6, 10, 60, -46, 190, -72, 420, -96, 760, -150, 1100, -190, 1100, 118, 900, 120, 430, 96, 170, 74, 46, 52), colour, "palec") + line(P(44, -20, 84, -26, 112, -6), 9, white, "pzn")


def stamp():
    """A fist with a stamp; the rubber is at 0,0."""
    out = cut(P(-52, -330, 54, -330, 46, -120, 132, -88, 142, 2, -140, 4, -134, -84, -44, -116), "ink", "stempel") + cut(P(-104, -560, 110, -580, 150, -900, -150, -900), "steel", "ramie")
    out += cut(P(-196, -560, -60, -610, 120, -600, 214, -540, 206, -330, 150, -262, 40, -250, -150, -258, -214, -300, -226, -470), "steel", "piesc", 1.4)
    for i, (x, y, n) in enumerate(((-226, -492, 60), (-226, -424, 72), (-222, -352, 62))):
        out += cut(P(x - 10, y, x + n * 2.2, y + 4, x + n * 2.7, y + 14, x - 10, y + 17), "yellow", "kn%d" % i, .6)
    return (out + cut(P(60, -598, 150, -470, 96, -392, -20, -372, -34, -400, 50, -436, 72, -480, 26, -560), "yellow", "kc", .6)
            + cut(P(74, -604, 178, -476, 110, -380, -12, -356, -30, -384, 66, -418, 92, -476, 40, -566), "steel", "kc2", .6))


PARTS = {
    "hammer": lambda: hammer(3), "sparks": lambda: spark(300, 200, 150, "yellow") + spark(140, 120, 100, "orange", "i1") + spark(20, 60, 50, "red", "i2"),
    "code-raw": lambda: code(2, "white", "ink", False), "code-done": lambda: code(2), "tape": lambda: tape([(0, 0), (420, -20), (430, 260), (800, 250)], 64, 40),
    "seal": lambda: move(seal(), s=2), "padlock": padlock, "scissors": scissors, "magnifier": magnifier, "hand": hand, "finger": finger, "stamp": stamp,
    "bar": lambda: cut(rect(0, 0, 480, 190), "yellow", "szer"),
    "four-blocks": lambda: [s for i in range(4) for s in cut(rect(i * 130, 0, 96, 132), "yellow", "zab%d" % i, .6)]}


def main(args):
    if args[:1] == ["list"]:
        return print("papers: %s\nparts: %s\ncharacters: %s" % (" ".join(PAPER), " ".join(PARTS), CHARACTERS))

    def option(name, default):
        if name not in args:
            return default
        i = args.index(name)
        value = args[i + 1]
        del args[i:i + 2]
        return value

    size, fill, seed, title = float(option("--size", "100")), option("--fill", "ink"), option("--seed", ""), option("--title", None)
    paper, tear, with_grain = option("--paper", "yellow"), option("--tear", None), "--grain" in args
    if not fill.startswith("#") and fill != "currentColor" and fill not in PAPER or paper not in PAPER:
        raise SystemExit("no such paper; there are: " + " ".join(PAPER))
    args = [a for a in args if a != "--grain"]
    if args[:1] == ["text"] and len(args) == 2:
        return print(svg(lines(args[1], size, fill, seed), title or args[1].replace("|", " "), margin=2), end="")
    if args[:1] == ["sheet"] and len(args) == 3:
        w, h = float(args[1]), float(args[2])
        extra = ('<defs><pattern id="grain" width="640" height="640" patternUnits="userSpaceOnUse">%s</pattern></defs>' % grain()
                 + paths(sheet(w, h, paper, seed or "arkusz", tear=tear)).replace(PAPER[paper], "url(#grain)")) if with_grain else ""
        return print(svg(sheet(w, h, paper, seed or "arkusz", tear=tear), title or "", (0, 0, w, h), extra=extra), end="")
    raise SystemExit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
