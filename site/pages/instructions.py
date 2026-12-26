# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The map of all x86 instructions, /compat/instructions/ (called by compat.py).

One page with the groups in the order of history, one page per subgroup with a row per instruction, and an index from A to
Z. The states are those that x86count.py counts for the language pages, so the sums agree; coverage.py checks that on the
finished pages. Groups and years: x86hist.py, what an instruction does: x86idesc.py, assembly files: the rules of swarog-as.
"""
import collections
import json
import os
import re

import frame as F
import x86count
import x86hist
import x86idesc
import x86map
import x86reason

ASM = os.path.normpath(os.path.join(x86map.REPO_DATA, "..", "..", "rules", "asm.automagicon"))
LEVELS = x86count.LEVELS
N = len(x86map.RUNGS)

# why no function leads to an instruction that the processor lacks: key -> text
NO_CALL = {
    "announced": ("Only announced: no processor on sale has it, and none of the calls we measured becomes it.",
                  "Dopiero zapowiedziana: nie ma jej żaden procesor w sprzedaży i nie zamienia się w nią żadne ze zmierzonych wywołań."),
    "os": ("For the operating system. Ordinary programs do not call it, so there is nothing to replace.",
           "Dla systemu operacyjnego. Zwykłe programy jej nie wołają, więc nie ma czego zamieniać."),
    "amd": ("Only processors of AMD have or had it, and none of the calls we measured becomes it.", "Mają ją albo miały tylko procesory AMD i nie zamienia się w nią żadne ze zmierzonych wywołań."),
    "via": ("Only processors of VIA have it, and none of the calls we measured becomes it.", "Mają ją tylko procesory firmy VIA i nie zamienia się w nią żadne ze zmierzonych wywołań."),
    "phi": ("Only the Xeon Phi had it, and none of the calls we measured becomes it.", "Miał ją tylko Xeon Phi i nie zamienia się w nią żadne ze zmierzonych wywołań."),
    "compiler": ("None of the calls we measured becomes it. A compiler may choose it by itself, but only for a processor that has it; for others it chooses something else. Only assembly written by hand can ask for it.",
                 "Nie zamienia się w nią żadne ze zmierzonych wywołań. Kompilator może ją wybrać sam, ale tylko dla procesora, który ją ma; dla innych wybiera coś innego. Zażądać jej może tylko asembler pisany ręcznie."),
    "elsewhere": ("Calls of another language lead to it, but none that we measured in this one.", "Prowadzą do niej wywołania w innym języku, ale żadne ze zmierzonych w tym."),
    "unmeasured": ("A function leads to it, but we could not measure what happens to that function, so we say nothing.", "Prowadzi do niej funkcja, której nie dało się zmierzyć, więc nic nie twierdzimy."),
    "only64": ("Its function exists only in 64-bit programs.", "Jej funkcja istnieje tylko w programach 64-bitowych."),
}
OS = {"SYSTEM", "IO", "IOSTRINGOP", "INTERRUPT", "SYSCALL", "SYSRET", "VTX", "SMAP", "SGX", "TDX", "SEAM"}

# the marks: cell -> class, text in English and Polish. The first class is the level that is counted.
MARKS = {k: ("l-" + {"sure": "sure", "almost": "almost", "builds": "builds", "missing": "missing"}[x86count.LEVEL[k]], *x86map.STATES[k][1:]) for k in x86count.LEVEL}
NONE = ("l-missing l-none", "– no call", "– bez wywołań")
UNKNOWN = ("l-missing l-none", "? not measured", "? nie zmierzono")
ADDRESS = "/compat/instructions/"


def t(l, en, pl):
    return (en, pl)[l]


def count(n, l):
    if l == 0:
        return "%s instruction%s" % (x86map.number(n, l), "" if n == 1 else "s")
    return "%s %s" % (x86map.number(n, l), x86map.plural(n, "instrukcja", "instrukcje", "instrukcji"))


def assembly(catalogue):
    """The instructions that swarog-as replaces in assembly files. A mnemonic that the catalogue does not know stops the generator."""
    with open(ASM, encoding="utf-8") as f:
        rules = json.load(f)["rules"]
    out = {}
    for r in rules:
        if r["layer"] != "asm" or r["action"] != "lower":
            continue
        for m in r["match"]["mnemonics"]:
            found = [c for c in catalogue if c == m.upper() or re.fullmatch(re.escape(m.upper()) + r"_(SSE4|XMM)", c)]
            if not found:
                raise SystemExit("asm.automagicon: %s is not in the catalogue of instructions" % m)
            for c in found:
                out[c] = r["id"]
    return out


class Map:
    def __init__(self, counter, languages):
        self.counter, self.languages = counter, languages
        self.history = x86hist.History(counter.inventory)
        self.asm = assembly(counter.catalogue)
        self.anywhere = {c for x in languages for c in counter.users(x.functions)}
        self._cells = {}

    def cells(self, x, what):
        """((cell, reason) for each processor) in language x; cell is "none" or "unk" where nothing can be said to work."""
        key = x.slug, what
        if key not in self._cells:
            out = []
            for i in range(N):
                cell, why = self.counter.state(x.functions, i, what)
                if cell is None:
                    cell, why = "none", self.no_call(what[1] if isinstance(what, tuple) else what)
                elif cell == "na":
                    cell, why = "none", "only64"
                elif cell == "unk":
                    why = "unmeasured"
                out.append((cell, why))
            self._cells[key] = tuple(out)
        return self._cells[key]

    def no_call(self, name):
        h = self.history
        if h.announced(name):
            return "announced"
        if name in self.anywhere:
            return "elsewhere"
        return h.vendor(name) or ("os" if h.category(name) & OS else "compiler")

    def lines(self, what):
        """[(languages, cells)]: languages with the same cells share a line."""
        out = collections.OrderedDict()
        for x in self.languages:
            out.setdefault(self.cells(x, what), []).append(x)
        return [(v, k) for k, v in out.items()]

    def sums(self, x, names):
        """Per processor: how many of the names stand on each level."""
        out = []
        for i in range(N):
            got = collections.Counter(level(self.cells(x, c)[i][0]) for c in names)
            out.append(tuple(got[k] for k in LEVELS))
        return out

    def address(self, g, i):
        return ADDRESS + x86hist.GROUPS[g][3][i][0] + "/"

    def bucket(self, name):
        """Where the name stands in the overview, by all processors and languages together."""
        cells = {c for x in self.languages for c in self.cells(x, name)}
        levels = {level(c) for c, _ in cells}
        if levels == {"sure"}:
            return 0
        if "missing" not in levels:
            return 1
        real = [c for c, _ in cells if level(c) == "missing" and c not in ("none", "unk")]
        if levels == {"missing"}:
            return 4 if real else 5
        return 2 if real or levels - {"missing"} != {"sure"} or any(c not in ("own", "none", "unk") for c, _ in cells) else 3


BUCKETS = [("Sure on all five processors", "Pewne na wszystkich pięciu procesorach"),
           ("Work on all five, but not everywhere surely compared", "Działają na wszystkich pięciu, ale nie wszędzie są pewnie porównane"),
           ("Work on some of the five or in some languages", "Działają na niektórych z pięciu albo w niektórych językach"),
           ("Only where the processor has them; elsewhere no measured call leads to them", "Tylko tam, gdzie ma je procesor; gdzie indziej nie prowadzi do nich żadne zmierzone wywołanie"),
           ("Do not work yet, are refused, or only on request", "Jeszcze nie działają, są odrzucane albo tylko na życzenie"),
           ("No measured call of a program leads to them", "Nie prowadzi do nich żadne zmierzone wywołanie w programie")]


def level(cell):
    return x86count.LEVEL.get(cell, "missing")


def reason(key, l):
    return NO_CALL[key][l] if key in NO_CALL else x86reason.text(key, l)


def mark(cell, letter, l):
    cls, *text = MARKS.get(cell) or (UNKNOWN if cell == "unk" else NONE)
    sign, word = text[l].split(" ", 1)
    return '<b class="%s">%s <i>%s</i>%s</b>' % (cls, sign, word, "<sup>%s</sup>" % letter if letter else "")


def titles(xs, m, l):
    return ", ".join(x.title for x in xs)


def heads(l):
    return "".join("<span>%s</span>" % r[1][l] for r in x86map.RUNGS)


def signs(rows):
    """A letter for every reason that occurs in the rows, the most frequent first."""
    seen = collections.Counter(why for _, lines in rows for _, cells in lines for _, why in cells if why)
    order = sorted(seen, key=lambda k: (-seen[k], k))
    assert len(order) <= 26
    return {k: chr(97 + i) for i, k in enumerate(order)}


def why_list(sign, l):
    if not sign:
        return ""
    return "<h2>%s</h2><ul class=\"reasons\">%s</ul>" % (t(l, "Why not sure", "Dlaczego nie „pewne”"), "".join("<li><b>%s</b> %s</li>" % (a, reason(k, l)) for k, a in sign.items()))


def about(m, c, l, p):
    """What stands under a name: what it does, its functions, assembly files."""
    text = x86idesc.describe(c)
    out = [text[l] + "."] if text else []
    links = []
    for x in m.languages:
        names = m.counter.users(x.functions).get(c, ())
        if names:
            links.append('<a href="%s%s#%s">%s</a> %s' % (p, x.page_of[names[0]], names[0], x.title, x86map.number(len(names), l)))
    if links:
        out.append(t(l, "Functions: ", "Funkcje: ") + ", ".join(links) + ".")
    if c in m.asm:
        out.append("<em>%s</em>" % t(l, "Replaced in .S files too.", "Zamieniana też w plikach .S."))
    return " ".join(out)


def row(m, c, sign, l, p):
    lines = m.lines(c)
    marks = lambda cells: "".join(mark(cell, sign.get(why, ""), l) for cell, why in cells)
    head = '<span><code>%s</code><small>%s</small></span>' % (c, about(m, c, l, p))
    if len(lines) == 1:
        return '<div class="r" id="%s"><p>%s%s</p></div>' % (c, head, marks(lines[0][1]))
    return '<div class="r" id="%s"><p class="wide">%s</p>%s</div>' % (c, head, "".join("<p><span>%s</span>%s</p>" % (titles(xs, m, l), marks(cells)) for xs, cells in lines))


def forms(m, g, i, sign, l, p):
    """Older instructions in the form of this subgroup: names with the same states together."""
    found = m.history.forms(g, i)
    if not found:
        return ""
    by = collections.defaultdict(list)
    for c, sets in found.items():
        # the best of the widths
        lines = []
        for x in m.languages:
            best = min(((m.cells(x, (s, c))) for s in sets), key=lambda cells: [(LEVELS.index(level(k)), k == "none", k, w or "") for k, w in cells])
            lines.append(best)
        by[tuple(lines)].append(c)
    out = []
    for lines, names in sorted(by.items(), key=lambda q: (-len(q[1]), sorted(q[1]))):
        same = collections.OrderedDict()
        for x, cells in zip(m.languages, lines):
            same.setdefault(cells, []).append(x)
        links = " ".join('<a href="%s%s#%s">%s</a>' % (p, m.address(*m.history.home[c]), c, c) for c in sorted(names))
        out.append('<div class="r"><p class="wide"><span class="names">%s</span></p>%s</div>' % (links, "".join(
            "<p><span>%s</span>%s</p>" % (titles(xs, m, l), "".join(mark(cell, sign.get(why, ""), l) for cell, why in cells)) for cells, xs in same.items())))
    return '<h2 id="forms">%s</h2><p>%s</p><div class="x86map k-forms"><div class="list"><p class="cpus"><span></span>%s</p>%s</div></div>' % (
        t(l, "Older instructions in a new form", "Starsze instrukcje w nowej postaci"),
        t(l, "This set also gives %s a new form: wider, with a mask, or with more registers. The names are counted where they first appeared, so they are in none of the numbers here; the states below are those of the new form." % count(len(found), l),
          "Ten zestaw daje też nową postać starszym instrukcjom: szerszą, z maską albo z większą liczbą rejestrów. Jest ich %d. Nazwy liczymy tam, gdzie pojawiły się pierwszy raz, więc nie ma ich w żadnej liczbie na tej stronie; stany niżej dotyczą nowej postaci." % len(found)),
        heads(l), "".join(out))


def form_rows(m, g, i):
    """The states that forms() will show, for the letters."""
    return [(c, [((), m.cells(x, (s, c))) for x in m.languages for s in sets]) for c, sets in m.history.forms(g, i).items()]


def first(m, g, i, l):
    slug = x86hist.GROUPS[g][3][i][0]
    if x86hist.GROUPS[g][0] == "system":
        return ""
    got = m.history.first_of(slug, (g, i))
    return "%s, %d" % got if got else t(l, "not on sale yet", "jeszcze nie w sprzedaży")


def years(m, g, l):
    got = [x[1] for i in range(len(x86hist.GROUPS[g][3])) for x in [m.history.first_of(x86hist.GROUPS[g][3][i][0], (g, i))] if x]
    if x86hist.GROUPS[g][0] == "system":
        return ""
    return ("%d–%d" % (min(got), max(got)) if min(got) != max(got) else str(min(got))) if got else t(l, "not on sale yet", "jeszcze nie w sprzedaży")


def by_language(m, names):
    """[(languages, sums per processor)], languages with the same sums together."""
    out = collections.OrderedDict()
    for x in m.languages:
        out.setdefault(tuple(m.sums(x, names)), []).append(x)
    return [(xs, sums) for sums, xs in out.items()]


def works(sums):
    return sum(sums[:3])


def legend(l):
    rows = [(MARKS["own"], ("the processor has the instruction itself.", "procesor sam ma tę instrukcję.")),
            (MARKS["ok"], ("it is replaced, and the result was compared with the real one on this processor: the same.", "jest zamieniana, a wynik porównano dla tego procesora z prawdziwym: taki sam.")),
            (MARKS["okc"], ("compared in C, and Rust makes exactly the same calls.", "porównano w C, a Rust robi dokładnie te same wywołania.")),
            (MARKS["diff"], ("the same in ordinary use; the reason stands beside it.", "takie samo w zwykłym użyciu; powód stoi obok.")),
            (MARKS["unt"], ("the program builds, but nobody has compared the result surely yet.", "program się buduje, ale nikt jeszcze pewnie nie porównał wyniku.")),
            (MARKS["opt"], ("only when the project asks for it.", "tylko gdy projekt o to poprosi.")),
            (MARKS["no"], ("there is no replacement; the build stops and says so.", "nie ma zamiennika; budowanie zatrzymuje się i to mówi.")),
            (MARKS["never"], ("nothing else would behave the same; the build stops and says so.", "nic innego nie zachowa się tak samo; budowanie zatrzymuje się i to mówi.")),
            (MARKS["bad"], ("a test found another result, a fault to repair.", "test znalazł inny wynik, błąd do naprawienia.")),
            (NONE, ("the processor lacks it, but none of the calls we measured asks for it. That is no fault of a program: the reason stands beside it.", "procesor jej nie ma, ale nie prosi o nią żadne ze zmierzonych wywołań. To nie wada programu: powód stoi obok.")),
            (UNKNOWN, ("we could not measure it, so we say nothing.", "nie dało się tego zmierzyć, więc nic nie twierdzimy."))]
    return '<details class="legend"><summary>%s</summary><ul>%s</ul><p>%s</p></details>' % (
        t(l, "What the marks mean", "Co znaczą oznaczenia"), "".join('<li><b class="%s">%s</b>: %s</li>' % (x[0], x[1 + l], text[l]) for x, text in rows),
        t(l, "An instruction is as good as the best function that leads to it. The last two marks and the crosses are counted together as “does not work”, so that the sums agree with the other pages.",
          "Instrukcja jest tak dobra, jak najlepsza funkcja, która do niej prowadzi. Dwa ostatnie oznaczenia i krzyżyki liczą się razem jako „nie działa”, żeby sumy zgadzały się z innymi stronami."))


def sum_table(m, names, l, p, link):
    """How many work and how many are sure, for each language and processor."""
    total = len(names)
    rows = []
    for x in m.languages:
        cells = "".join('<td data-l="%s"><b>%s</b> <small>%s %s</small></td>' % (r[1][l], x86map.number(works(s), l), t(l, "sure", "pewne"), x86map.number(s[0], l))
                        for r, s in zip(x86map.RUNGS, m.sums(x, names)))
        rows.append('<tr><th scope="row">%s</th>%s</tr>' % ('<a href="%s/compat/%s/">%s</a>' % (p, x.slug, x.title) if link else x.title, cells))
    return '<table class="compat stack k-sums">\n<tr><th>%s</th>%s</tr>\n%s\n</table>' % (
        t(l, "Of %s", "Z %s") % x86map.number(total, l), "".join('<th scope="col">%s</th>' % r[1][l] for r in x86map.RUNGS), "\n".join(rows))


def overview(pages, m, dates, l, p):
    names_all = sorted(m.counter.catalogue)
    title = t(l, "All x86 instructions", "Wszystkie instrukcje x86")
    desc = t(l, "Every one of the %s x86 instructions since 1978, in the order of history, with its state on five processors." % x86map.number(len(names_all), l),
             "Każda z %s instrukcji x86 od 1978 roku, w kolejności historii, ze stanem na pięciu procesorach." % x86map.number(len(names_all), l))
    groups = []
    for g, (slug, name, what, subs) in enumerate(x86hist.GROUPS):
        members = [m.history.names(g, i) for i in range(len(subs))]
        together = [c for x in members for c in x]
        lines = "".join('<span class="k-line"><i>%s</i>%s</span>' % (titles(xs, m, l), "".join("<b><span class=\"sr\">%s: </span>%s</b>" % (r[1][l], x86map.number(works(s), l)) for r, s in zip(x86map.RUNGS, sums)))
                        for xs, sums in by_language(m, together))
        when = years(m, g, l)
        rows, lists = [], []
        for i, (sub, sname, _, brought) in enumerate(subs):
            for j, (xs, sums) in enumerate(by_language(m, members[i])):
                head = '<th scope="row" rowspan="%d"><a href="%s/">%s</a> <small>%s%s</small></th>' % (
                    len(by_language(m, members[i])), sub, sname[l], x86map.number(len(members[i]), l), " · " + first(m, g, i, l) if first(m, g, i, l) else "") if not j else ""
                rows.append("<tr>%s<td>%s</td>%s</tr>" % (head, titles(xs, m, l), "".join("<td>%s</td>" % x86map.number(works(s), l) for s in sums)))
            by = collections.defaultdict(list)
            for c in members[i]:
                by[m.bucket(c)].append(c)
            lists.append('<details class="k-every" id="%s"><summary>%s</summary><p>%s</p>%s</details>' % (
                sub, t(l, "%s: every instruction", "%s: każda instrukcja") % sname[l], brought[l], "".join(
                    "<p><b>%s: %s.</b> %s</p>" % (BUCKETS[b][l], x86map.number(len(by[b]), l), " ".join('<a href="%s/#%s">%s</a>' % (sub, c, c) for c in by[b])) for b in sorted(by))))
        groups.append("""<details class="k-group" id="%s"><summary><span class="k-name"><b>%s</b> <small>%s</small></span>%s</summary>
<p>%s</p>
<div class="table-scroll" tabindex="0" role="region" aria-label="%s"><table class="k-subs"><tr><th scope="col">%s</th><th scope="col">%s</th>%s</tr>%s</table></div>
%s</details>""" % (slug if slug not in [s[0] for s in subs] else slug + "-group", name[l], " · ".join(x for x in (count(len(together), l), when) if x), lines, what[l],
                   name[l], t(l, "Set", "Zestaw"), t(l, "Works in", "Działa w"), "".join('<th scope="col">%s</th>' % r[1][l] for r in x86map.RUNGS), "".join(rows), "\n".join(lists)))
    kinds = collections.Counter(m.no_call(c) for c in names_all if c not in m.anywhere)
    band = """<section class="k-band k-yellow k-title k-with">
<div>
<p class="crumbs"><a href="%s/compat/">%s</a></p>
<h1>%s</h1>
<p class="lead">%s</p>
<p class="k-go"><a class="k-main" href="#groups">%s</a> <a href="%s%sa-z/">%s</a></p>
</div>
<img src="/img/parts/four-blocks.svg" alt="" width="180" height="180">
</section>""" % (p, t(l, "Will it work?", "Czy zadziała?"), F.cut(title), t(
        l, "All %s {{?instruction:processor instructions}} of the PC, from 1978 to those that are only announced. Which of them can a program use on an old computer?" % x86map.number(len(names_all), l),
        "Wszystkie {{?instruction:instrukcje procesora}} w pecetach, razem %s, od 1978 roku po te dopiero zapowiedziane. Których z nich program może użyć na starym komputerze?" % x86map.number(len(names_all), l)),
        t(l, "Open the map", "Otwórz mapę"), p, ADDRESS, t(l, "Find one from A to Z", "Znajdź jedną od A do Z"))
    none = "".join("<li><b>%s</b> %s</li>" % (x86map.number(n, l), NO_CALL[k][l]) for k, n in kinds.most_common())
    pages.add(l, ADDRESS, title, desc, [
        dates, "<h2>%s</h2>" % t(l, "The sum", "Suma"),
        "<p>%s</p>" % t(l, "The large number says how many of the %s work: the processor has the instruction itself, or a {{?replacement:replacement}} takes its place. The small one says how many of them are {{?sure:sure}}. <a href=\"/compat/how/\">How we measure</a>" % x86map.number(len(names_all), l),
                        "Duża liczba mówi, ile z %s działa: procesor sam ma tę instrukcję albo jej miejsce zajmuje {{?replacement:zamiennik}}. Mała mówi, ile z nich jest {{?sure:pewnych}}. <a href=\"/pl/compat/how/\">Jak to mierzymy</a>" % x86map.number(len(names_all), l)),
        sum_table(m, names_all, l, p, True),
        "<p>%s</p>" % t(l, "The others are mostly no fault: for %s of the %s no program we measured ever asks." % (x86map.number(sum(kinds.values()), l), x86map.number(len(names_all), l)),
                        "Reszta to przeważnie nie braki: o %s z %s nie prosi żadne zmierzone wywołanie, w żadnym języku." % (x86map.number(sum(kinds.values()), l), x86map.number(len(names_all), l))),
        '<details class="legend"><summary>%s</summary><ul class="reasons">%s</ul></details>' % (t(l, "Why nobody asks for them", "Dlaczego nikt o nie nie prosi"), none),
        '<h2 id="groups">%s</h2>' % t(l, "The map", "Mapa"),
        "<p>%s</p>" % t(l, "In the order of history. Open a group to see its {{?extension:extensions}} and every instruction. The numbers say how many work on each processor.",
                        "W kolejności historii. Otwórz grupę, a zobaczysz jej {{?extension:rozszerzenia}} i każdą instrukcję. Liczby mówią, ile z nich działa na każdym procesorze."),
        '<div class="k-map"><p class="k-cols" aria-hidden="true"><span></span>%s</p>%s</div>' % (heads(l), "\n".join(groups)),
        '<p class="dim">%s</p>' % t(
            l, "The names are those of Intel XED %s, which also knows AMD and VIA. The years of the processors are from Wikipedia. An instruction that several sets have is counted once, in the oldest." % m.counter.source["tag"].lstrip("v"),
            "Nazwy pochodzą z Intel XED %s, który zna też AMD i VIA. Lata procesorów są z Wikipedii. Instrukcję, którą ma kilka zestawów, liczymy raz, w najstarszym." % m.counter.source["tag"].lstrip("v")),
    ], band=band)


def index(pages, m, l, p):
    names = sorted(m.counter.catalogue)
    title = t(l, "Instructions from A to Z", "Instrukcje od A do Z")
    letters = collections.OrderedDict()
    for c in names:
        letters.setdefault(c[0], []).append(c)
    pages.add(l, ADDRESS + "a-z/", title, t(l, "All %d x86 instructions by name, each with a link to its state on five processors." % len(names), "Wszystkie instrukcje x86 według nazwy, razem %d, każda z odnośnikiem do stanu na pięciu procesorach." % len(names)), [
        crumbs(l, p, []), "<h1>%s</h1>" % F.cut(title),
        "<p>%s</p>" % t(l, "Pick the first letter, or search the page with Ctrl+F. A name leads to its state on five processors.", "Wybierz pierwszą literę albo przeszukaj stronę przez Ctrl+F. Nazwa prowadzi do stanu na pięciu procesorach."),
        '<p class="k-jump k-letters">%s</p>' % " ".join('<a href="#%s">%s</a>' % (a, a) for a in letters),
        *('<h2 id="%s">%s</h2><p class="names">%s</p>' % (a, a, " ".join('<a href="../%s/#%s">%s</a>' % (x86hist.GROUPS[m.history.home[c][0]][3][m.history.home[c][1]][0], c, c) for c in cs)) for a, cs in letters.items())])


def crumbs(l, p, more):
    links = ['<a href="%s/compat/">%s</a>' % (p, t(l, "Will it work?", "Czy zadziała?")), *more]
    if more is not None:
        links.append('<a href="%s%s">%s</a>' % (p, ADDRESS, t(l, "All x86 instructions", "Wszystkie instrukcje x86")))
    return '<p class="crumbs">%s</p>' % " › ".join(links)


def sub_page(pages, m, g, i, dates, l, p):
    slug, name, _, brought = x86hist.GROUPS[g][3][i]
    names = m.history.names(g, i)
    lines = [(c, m.lines(c)) for c in names]
    sign = signs(lines + form_rows(m, g, i))
    since = first(m, g, i, l)
    title = t(l, "%s: every instruction", "%s: każda instrukcja") % name[l]
    order = [(a, x) for a, _, _, subs in x86hist.GROUPS for x in subs]
    at = [x[0] for _, x in order].index(slug)
    near = " · ".join('<a href="%s%s%s/">%s</a>' % (p, ADDRESS, order[j][1][0], ("‹ %s" if j < at else "%s ›") % order[j][1][1][l]) for j in (at - 1, at + 1) if 0 <= j < len(order))
    pages.add(l, m.address(g, i), title, t(l, "%s and the state of each on five processors, in Rust, C and C++." % count(len(names), 0), "%s i stan każdej na pięciu procesorach, w Ruście, C i C++." % count(len(names), 1)), [
        crumbs(l, p, []), "<h1>%s</h1>" % F.cut(name[l]),
        '<p class="lead">%s</p>' % brought[l],
        '<p>%s</p>' % (count(len(names), l) + "." + ((t(l, " First processor: %s.", " Pierwszy procesor: %s.") % since) if m.history.first_of(slug, (g, i)) and since else t(l, " No processor on sale has them.", " Nie ma ich żaden procesor w sprzedaży.") if since else "")),
        dates, sum_table(m, names, l, p, False), legend(l), why_list(sign, l),
        '<div class="x86map k-rows"><div class="list"><p class="cpus"><span></span>%s</p>%s</div></div>' % (heads(l), "\n".join(row(m, c, sign, l, p) for c in names)),
        forms(m, g, i, sign, l, p), '<p class="crumbs">%s</p>' % near])


def add(pages, m, dates, l, p):
    overview(pages, m, dates, l, p)
    index(pages, m, l, p)
    for g, group in enumerate(x86hist.GROUPS):
        for i in range(len(group[3])):
            sub_page(pages, m, g, i, dates, l, p)
