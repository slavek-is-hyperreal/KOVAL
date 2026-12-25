"""The mascot: the processor with one eye, from the last scenes of the film, now with its whole body.

One rule makes every state: the face itself becomes the sign. The eye becomes a clock, the mouth a tape measure, the face
an exclamation mark. So a state is seen in one colour and without a caption, and the caption still always stands beside it.
Used by build.py; the shapes come from cut.py."""
import importlib.util
import math
import os

_spec = importlib.util.spec_from_file_location("cut", os.path.join(os.path.dirname(os.path.abspath(__file__)), "cut.py"))
cut = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(cut)
P, shape, move, rect, line = cut.P, cut.shape, cut.move, cut.rect, cut.line

# ---- the body: the outline of the film, closed at the bottom, cut together with its pins from one sheet
CORNERS = [(-430, -420), (424, -452), (452, 480), (-448, 486)]
OLD = P(-430, -420, -150, -446, 190, -430, 424, -452, 440, -150, 420, 150, 452, 480, 160, 466, -150, 492, -448, 486, -424, 300, -446, -60)
# side: (place along the side, lean of the tip, length); four above and three at the side are those of the film
PINS = {"top": [(-330, -10, 110), (-150, 14, 136), (40, -22, 110), (300, 8, 136)], "right": [(-240, 18, 112), (-20, -18, 112), (260, 18, 112)],
        "bottom": [(290, 6, 104), (90, -10, 118), (-110, 12, 100), (-310, -6, 116)], "left": [(250, 14, 104), (20, -16, 116), (-230, 12, 106)]}


def silhouette(limp=0.0, pins=PINS, k=1.0, half=31):
    """The whole figure as one ring. limp 1: the pins hang down."""
    ring = cut.cut_points(OLD, "stary", 1.4)
    at = [min(range(len(ring)), key=lambda i: math.dist(ring[i], c)) for c in CORNERS]
    r, out = cut.rng("piny"), []
    for n, side in enumerate(("top", "right", "bottom", "left")):
        a, b = at[n], at[(n + 1) % 4]
        chain = ring[a:b + 1] if a < b else ring[a:] + ring[:b + 1]
        level = side in ("top", "bottom")
        main = 0 if level else 1
        way = 1 if side in ("top", "right") else -1
        new, i = [chain[0]], 1

        def edge(v):        # the point of the side at this place
            for p, q in zip(chain, chain[1:]):
                if (p[main] - v) * (q[main] - v) <= 0 and p[main] != q[main]:
                    u = (v - p[main]) / (q[main] - p[main])
                    return cut.lerp(p[0], q[0], u), cut.lerp(p[1], q[1], u)
            raise ValueError(side, v)
        for place, lean, long in pins[side]:
            w = half + (r() - .5) * 7
            p, q = edge(place - way * w), edge(place + way * w)
            while i < len(chain) - 1 and (chain[i][main] - p[main]) * way < 0:
                new.append(chain[i])
                i += 1
            while i < len(chain) - 1 and (chain[i][main] - q[main]) * way < 0:
                i += 1
            long *= k
            e, f = (r() - .5) * 14, (r() - .5) * 8
            if side == "top":
                fall = limp * (95 if place > 0 else -95)
                tips = [(p[0] + lean + fall, p[1] - long * (1 - .55 * limp) + e), (q[0] + lean * 1.8 + fall * .9, q[1] - long * (1 - .35 * limp) + f)]
            elif side == "bottom":
                tips = [(p[0] + lean + f, p[1] + long * (1 - .5 * limp)), (q[0] + lean, q[1] + long * (1 - .5 * limp) + e * .4)]
            else:
                out_ = 1 if side == "right" else -1
                drop = limp * 86
                tips = [(p[0] + out_ * long * (1 - .3 * limp) + e, p[1] + lean + drop), (q[0] + out_ * long * (1 - .3 * limp) + f, q[1] + lean + drop)]
            new += [p, *tips, q]
        out += new + chain[i:-1]
    return out


# ---- the face, from the film
GRIN = P(-352, 172, -190, 108, -20, 88, 170, 110, 356, 178, 366, 372, 240, 300, 60, 262, -90, 262, -250, 300, -366, 366)
TEETH = [P(-336, 164, -284, 144, -278, 268, -326, 292), P(-178, 102, -122, 90, -116, 222, -164, 232), P(-22, 80, 36, 84, 28, 176, -12, 168),
         P(128, 96, 180, 108, 174, 250, 136, 238), P(280, 138, 338, 164, 328, 248, 288, 234)]
GAPS = ((-225, 34, -9), (-72, 0, -4), (80, 4, 4), (228, 40, 10))      # where one is missing, and how its replacement leans
EYE = (-60, -150, 250, 112)


def bend(x, q):
    """q 0 the sad mouth of the film, 1 its smile."""
    return q * (70 - 190 * (x / 350) ** 2)


def mouth(q, new=False):
    bent = lambda pts: [(x, y + bend(x, q)) for x, y in pts]
    ring = bent(GRIN)
    out = shape([cut.cut_points(ring, "staryh0", 1.4)], "red")
    for i, t in enumerate(TEETH):
        out += cut.cut(bent(t), "light", "zeb%d" % i)
    if new:
        for i, (x, y, rot) in enumerate(GAPS):
            out += move(cut.cut(rect(-48, -66, 96, 132), "yellow", "zab%d" % i, .6), x, 182 + y + bend(x, q), rot * (1 - 1.5 * q))
    return out


def brow(dy=0, rot=0, dx=0):
    ring = P(-250, -282, -120, -338, 60, -326, 150, -270, 168, -226, 40, -258, -110, -266, -236, -224)
    return move(move(cut.cut(ring, "pale", "brew", 1.6), 40, 280), -40 + dx, -280 + dy, rot)


def tired():
    return line(P(-214, -60, -120, -34, -10, -36, 70, -64), 12, "red", "w1") + line(P(-180, -14, -90, 6, 10, 2), 10, "red", "w2")


def look(at=(0, 4), lid=.42):
    return cut.eye(*EYE, at, lid=lid)


BODY = lambda **o: shape([silhouette(**o)], "ink")


# ---- the states. Every one gives the shapes in colour; one_colour() makes the rest from them.

def missing():
    """The figure of the film: there are gaps where its processor lacks instructions."""
    return BODY() + mouth(0) + look((10, 30), .38) + brow() + tired()


def replaced():
    return BODY() + mouth(1, new=True) + look((0, -2), .5) + brow(-8) + tired()


def waiting():
    dial = cut.cut_points(cut.curve(P(-60, -330, 70, -276, 122, -150, 66, -24, -60, 30, -188, -26, -242, -150, -190, -278), 62), "tarcza", .8)
    out = BODY() + shape([dial], "light")
    out += shape([cut.cut_points(P(-72, -138, -72, -296, -48, -296, -46, -164, 34, -110, 20, -88, -58, -126), "wskaz", .5)], "ink")
    return out + line(P(-190, 214, -60, 222, 120, 208), 34, "light", "usta-czeka")


def measuring():
    out = BODY() + look((30, 16), .2) + brow(-6, -4)
    return out + cut.tape([(-476, 176), (-150, 196), (180, 180), (478, 196)], 176, 62, "yellow")


def building():
    out = BODY() + look((40, -34), .22) + brow(-14, 4) + tired()
    out += line(P(-230, 214, -60, 200, 130, 216), 40, "light", "usta-buduje")
    out += cut.cut(P(-300, -690, 70, -702, 76, -588, -296, -584), "yellow", "sztaba", .8)
    out += move(cut.hammer(2.1, 26), 40, -760)
    return out + cut.spark(-150, -730, 84, "yellow", "i0") + cut.spark(-250, -790, 58, "orange", "i1") + cut.spark(-330, -842, 34, "red", "i2")


def done():
    """The mouth is a tick. One thing at a time: no seal, no confetti."""
    tick = P(-262, 170, -196, 122, -92, 250, 236, 20, 284, 84, -84, 366)
    return BODY() + look((6, 0), .46) + brow(-14) + shape([cut.cut_points(tick, "ptaszek", 1)], "light")


def refused():
    """No entry: the face is a bar. It looks straight at you and says no without shouting."""
    bar = cut.cut_points(P(-330, -92, 330, -100, 336, 96, -326, 104), "zakaz", 1.2)
    out = BODY() + shape([bar], "light")
    return out + shape([cut.cut_points(cut.curve(P(-78, 0, -2, -84, 78, 2, 0, 84), 42), "zakaz-z", .7)], "ink")


CRACK = P(96, -700, 150, -330, 40, -190, 176, -60, 96, 60, 250, 150, 214, 262, 700, 330)


def error():
    """Something broke. A corner is off and it looks at it. Not a joke in it."""
    whole = silhouette()
    main, piece = split(whole, CRACK)
    out = shape([main], "ink") + move(shape([piece], "ink"), 62, -34, 9)
    return out + move(look((44, 0), .26), -128, 40) + move(brow(8, -10), -148, 40, s=.94) + line(P(-250, 250, -120, 226, 30, 256), 30, "light", "usta-blad")


def guard():
    """KOVAL Guard: the face is an exclamation mark. Mouth shut; the calm words beside it do the talking."""
    tall = cut.cut_points(P(-96, -356, 92, -362, 58, 130, -62, 132), "straz", 1)
    dot = cut.cut_points(P(-66, 206, 64, 202, 68, 334, -64, 338), "straz2", .9)
    pupil = cut.cut_points(cut.curve(P(-62, -196, -2, -262, 60, -194, 0, -128), 36), "straz-z", .5)
    return BODY() + shape([tall], "light") + shape([pupil], "ink") + shape([dot], "light")


def asleep():
    body = [(x, y * .8 + 96) for x, y in silhouette(limp=1)]
    out = shape([body], "ink") + line(P(-190, -30, -110, 6, 0, 8, 88, -26), 30, "light", "spi")
    return out + move(line(P(-60, 250, 10, 240, 84, 256), 30, "light", "spi-usta"), -30, 0)


def notfound():
    """Teeth that say 404. Only for that number; for other things that are not there: asleep."""
    out = BODY() + look((74, 0), .3) + brow(-10, 4)
    field = cut.cut_points(P(-372, 70, -20, 50, 364, 78, 372, 384, 10, 396, -366, 380), "pole404", 1.2)
    out += shape([field], "red")
    four = P(122, 0, 186, 0, 186, 150, 216, 150, 216, 200, 186, 200, 186, 262, 122, 262, 122, 200, 0, 200, 0, 146), P(122, 80, 122, 150, 66, 150)
    zero = P(56, 0, 148, 0, 200, 56, 200, 206, 146, 262, 56, 262, 0, 206, 0, 56), P(78, 62, 126, 62, 134, 200, 72, 200)
    for i, ((ring, hole), x, y) in enumerate(((four, -338, 92), (zero, -96, 78), (four, 126, 96))):
        out += move(cut.cut(ring, "light", "zeby%d" % i, 1, [hole]), x, y)
    return out


STATES = {"waiting": waiting, "measuring": measuring, "building": building, "done": done, "missing": missing, "replaced": replaced,
          "refused": refused, "error": error, "guard": guard, "asleep": asleep, "notfound": notfound}


def split(ring, crack):
    """A ring cut in two along a crack that enters and leaves it once."""
    def meet(a, b, c, d):
        den = (b[0] - a[0]) * (d[1] - c[1]) - (b[1] - a[1]) * (d[0] - c[0])
        if not den:
            return None
        u = ((c[0] - a[0]) * (d[1] - c[1]) - (c[1] - a[1]) * (d[0] - c[0])) / den
        v = ((c[0] - a[0]) * (b[1] - a[1]) - (c[1] - a[1]) * (b[0] - a[0])) / den
        return (u, v) if 0 <= u < 1 and 0 <= v < 1 else None
    found = []
    for j in range(len(crack) - 1):
        hits = [(m[1], i, m[0]) for i in range(len(ring)) if (m := meet(ring[i], ring[(i + 1) % len(ring)], crack[j], crack[j + 1]))]
        found += [(j, *h) for h in sorted(hits)]
    (j0, v0, i0, _), (j1, v1, i1, _) = found[0], found[-1]
    point = lambda j, v: tuple(cut.lerp(crack[j][k], crack[j + 1][k], v) for k in (0, 1))
    way = [point(j0, v0), *crack[j0 + 1:j1 + 1], point(j1, v1)]
    n = len(ring)
    walk = lambda a, b: [ring[(a + 1 + t) % n] for t in range((b - a) % n)]
    piece, rest = walk(i0, i1) + way[::-1], walk(i1, i0) + way
    return rest, piece


# ---- the head, for small sizes: larger eye, fewer pins, no brow, three teeth

def head(new=False):
    """From 24 to 64 pixels."""
    pins = {"top": [(-250, 0, 150), (30, 0, 150), (300, 0, 150)], "right": [(-200, 0, 140), (190, 0, 140)], "bottom": [(280, 0, 130), (0, 0, 130), (-280, 0, 130)],
            "left": [(190, 0, 140), (-200, 0, 140)]}
    out = shape([silhouette(pins=pins, half=58)], "ink") + cut.eye(-10, -150, 560, 330, (24, 24), seed="oko2", lid=.34)
    for i, t in enumerate((P(-340, 190, -200, 160, -196, 400, -320, 420), P(-60, 150, 80, 152, 70, 372, -48, 366), P(220, 166, 350, 200, 330, 424, 232, 396))):
        out += cut.cut(t, "light", "glowka%d" % i, 1)
    return out


def tiny(px):
    """16 and 32 pixels: every edge on a whole pixel. The gap in the teeth stays, because it is the character."""
    r = lambda x, y, w, h: rect(x, y, w, h)
    if px == 16:
        body = [r(2, 2, 12, 12), *[r(x, 0, 2, 2) for x in (3, 7, 11)], *[r(x, 14, 2, 2) for x in (3, 7, 11)], *[r(x, y, 2, 2) for x in (0, 14) for y in (4, 9)]]
        return shape(body, "ink") + shape([r(4, 5, 8, 3)], "light") + shape([r(8, 5, 2, 3)], "ink") + shape([r(4, 10, 2, 2), r(10, 10, 2, 2)], "light")
    body = [P(4, 5, 28, 4, 28, 28, 4, 28), *[r(x, 0, 3, 5) for x in (7, 14, 22)], *[r(x, 27, 3, 5) for x in (7, 14, 22)], *[r(x, y, 5, 3) for x in (0, 27) for y in (8, 19)]]
    return (shape(body, "ink") + shape([P(7, 13, 12, 11, 20, 11, 25, 13, 21, 17, 11, 17)], "light") + shape([r(15, 11, 4, 5)], "ink")
            + shape([P(7, 21, 11, 20, 11, 25, 8, 25), P(14, 20, 18, 20, 18, 24, 15, 24), P(22, 20, 25, 21, 25, 26, 22, 25)], "light"))


# ---- one colour

def one_colour(state):
    """The state as shapes of one colour: dark stays, light becomes a hole, the coloured mouth and the lines under the eye go.
    Outside the body every colour becomes the one colour; on the body it becomes a hole."""
    shapes = STATES[state]() if isinstance(state, str) else state
    bodies = 2 if state == "error" else 1
    body, rest = shapes[:bodies], shapes[bodies:]
    out = [([*rings], "ink", True) for rings, _, _ in body]
    if state == "measuring":        # the tape goes past the body: the body is cut in two, the tape is the gap between
        (ring,), tape, marks = body[0][0], None, []
        face = [s for s in rest if s[1] in ("light", "pale")] + [s for s in rest[1:2]]
        band = next(s for s in rest if s[1] == "yellow")[0][0]
        half = len(band) // 2
        top, low = band[:half], band[half:][::-1]
        top, low = (top, low) if top[0][1] < low[0][1] else (low, top)
        upper, _ = split_level(ring, top)
        _, lower = split_level(ring, low)
        i = next(i for i, s in enumerate(rest) if s[1] == "yellow")
        out = shape([upper] + [r for s in rest[:i] if s[1] != "red" for r in s[0]], "ink", True) + shape([lower], "ink", True)
        return out + [s for s in rest[i + 1:]]
    for rings, colour, _ in rest:
        x0, y0, x1, y1 = cut.bounds([(rings, colour, False)])
        outside = y1 < -575
        if outside:
            out.append((rings, "ink", False))
        elif colour != "red":
            home = out[0]
            home[0].extend(rings)
    return out


def knocked_out(state):
    """The one-colour state for dark ground: it brings its own sheet of paper and is cut out of it, so its eye stays light."""
    figure = one_colour(state)
    x0, y0, x1, y1 = cut.bounds(figure)
    m = 90
    ring = cut.cut_points(P(x0 - m, y0 - m, x1 + m, y0 - m, x1 + m, y1 + m, x0 - m, y1 + m), "arkusz", 1.6)
    return shape([ring] + [r for rings, _, _ in figure for r in rings], "ink", True)


def on_sheet(shapes, colour, m=90):
    """A state on its own sheet of coloured paper, for dark pages."""
    x0, y0, x1, y1 = cut.bounds(shapes)
    return cut.cut(P(x0 - m, y0 - m, x1 + m, y0 - m, x1 + m, y1 + m, x0 - m, y1 + m), colour, "arkusz", 1.6) + shapes


def split_level(ring, edge):
    """Cut a ring by a line that crosses it from left to right: (above, below)."""
    long = [(edge[0][0] - 400, edge[0][1]), *edge, (edge[-1][0] + 400, edge[-1][1])]
    a, b = split(ring, long)
    return (a, b) if cut.bounds(shape([a], ""))[1] < cut.bounds(shape([b], ""))[1] else (b, a)


# ---- the terminal: plain ASCII, no colour needed, 6 lines of 13 characters. Not for errors, refusals and warnings: words only.

TERMINAL = {
    "waiting": ("(  L  )", " _____ "), "measuring": ("( o   )", "|'|'|'|"), "building": ("(  ^  )", " ===== "), "done": ("(  o  )", " \\___/ "),
    "missing": ("(  o  )", " v  v v"), "replaced": ("(  o  )", "v#v#v#v"), "asleep": ("  ---  ", "   ~   ")}


def terminal(state, words=""):
    """The mascot in characters with its words beside it. The words are the message; the figure may be left out."""
    eye_, mouth_ = TERMINAL[state]
    pins = "   | | | |" if state != "building" else "   |[##]| .*'"
    return "\n".join((pins, "  .-------.", " -|%s|-  %s" % (eye_, words), " -|%s|-" % mouth_, "  '-------'", "   | | | |"))
