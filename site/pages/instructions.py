# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""The map of all x86 instructions, /compat/instructions/ (called by compat.py).

An overview with the groups in the order of history, pages with a row per instruction, all of them on one page, and an index
from A to Z. Every way of reaching an instruction has its own states: a function of C, C++ or Rust, or an assembly file. The states
of the languages are those that x86count.py counts for the language pages; coverage.py checks the sums on the finished pages. Groups and years: x86hist.py, what an instruction does: x86idesc.py, assembly files: the rules of swarog-as.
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
    "announced": ("Only announced: no processor on sale has it yet.",
                  "Dopiero zapowiedziana: nie ma jej jeszcze żaden procesor w sprzedaży."),
    "os": ("For the operating system. Ordinary programs do not call it, so there is nothing to replace.",
           "Dla systemu operacyjnego. Zwykłe programy jej nie wołają, więc nie ma czego zamieniać."),
    "amd": ("Only processors of AMD have or had it, and none of the calls we measured becomes it.", "Mają ją albo miały tylko procesory AMD i nie zamienia się w nią żadne ze zmierzonych wywołań."),
    "via": ("Only processors of VIA have it, and none of the calls we measured becomes it.", "Mają ją tylko procesory firmy VIA i nie zamienia się w nią żadne ze zmierzonych wywołań."),
    "phi": ("Only the Xeon Phi had it, and none of the calls we measured becomes it.", "Miał ją tylko Xeon Phi i nie zamienia się w nią żadne ze zmierzonych wywołań."),
    "compiler": ("None of the calls we measured becomes it. A compiler may choose it by itself, but only for a processor that has it; for others it chooses something else. Only assembly written by hand can ask for it.",
                 "Nie zamienia się w nią żadne ze zmierzonych wywołań. Kompilator może ją wybrać sam, ale tylko dla procesora, który ją ma; dla innych wybiera coś innego. Zażądać jej może tylko asembler pisany ręcznie."),
    "elsewhere": ("Calls of another language lead to it, but none that we measured in this one.", "Prowadzą do niej wywołania w innym języku, ale żadne ze zmierzonych w tym."),
    "unmeasured": ("A function leads to it, but we could not measure what happens to that function, so we say nothing.", "Prowadzi do niej funkcja, której nie dało się zmierzyć, więc nic nie twierdzimy."),
    "stay": ("SWARog does not replace it in .S files yet. It stays, and the check of the finished program finds it.", "SWARog nie zamienia jej jeszcze w plikach .S. Zostaje, a kontrola gotowego programu ją znajdzie."),
    "only64": ("Exists only in 64-bit programs.", "Istnieje tylko w programach 64-bitowych."),
}
# a few of each, shown behind the reason; no_call() must say the same of them
EXAMPLES = {"compiler": ("DIV", "JMP", "PUSH", "FADD"), "announced": ("POP2", "VADDBF16"), "os": ("RDMSR", "HLT", "VMRESUME"),
            "amd": ("PFADD", "SKINIT"), "via": ("XSTORE", "REP_XSHA1"), "phi": ("V4FMADDPS", "VEXP2PS")}
OS = {"SYSTEM", "IO", "IOSTRINGOP", "INTERRUPT", "SYSCALL", "SYSRET", "VTX", "SMAP", "SGX", "TDX", "SEAM"}

# the marks: cell -> class, text in English and Polish. The first class is the level that is counted.
MARKS = {k: ("l-" + {"sure": "sure", "almost": "almost", "builds": "builds", "missing": "missing"}[x86count.LEVEL[k]], *x86map.STATES[k][1:]) for k in x86count.LEVEL}
MARKS["own"] = ("l-sure", "✓ built in", "✓ własna")   # shorter than in the lists: five columns on a phone
NONE = ("l-none", "– no call", "– bez wywołań")
UNKNOWN = ("l-none", "? not measured", "? nie zmierzono")
STAY = ("l-missing", "✗ stays", "✗ zostaje")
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
        for x in r["match"]["mnemonics"]:
            # pextrw: only the form that is new in SSE4.1, which the catalogue has under a name of its own
            found = [c for c in (x.upper() + "_SSE4", x.upper()) if c in catalogue][:1]
            if not found:
                raise SystemExit("asm.automagicon: %s is not in the catalogue of instructions" % x)
            out[found[0]] = r["id"]
    return out


class Files:
    """The fourth way beside the languages: a .S file of a C or C++ project."""
    slug = "s"

    def title(self, l):
        return t(l, ".S files", "pliki .S")


class Map:
    def __init__(self, counter, languages):
        self.counter, self.languages = counter, languages
        self.history = x86hist.History(counter.inventory)
        self.asm = assembly(counter.catalogue)
        self.anywhere = {c for x in languages for c in counter.users(x.functions)}
        by = {x.slug: x for x in languages}
        self.ways = [by.pop("c"), by.pop("cpp"), *by.values(), Files()]
        self._cells = {}
        self.page_of = {c: self.address(g, i) + path for g, group in enumerate(x86hist.GROUPS) for i in range(len(group[3])) for path, names in self.parts(g, i) for c in names}

    def parts(self, g, i):
        """[(address below the subgroup, names)]"""
        names = self.history.names(g, i)
        n = -(-len(names) // SPLIT)
        size = -(-len(names) // n)
        return [("part-%d/" % (j + 1) if j else "", names[j * size:(j + 1) * size]) for j in range(n)]

    def cells(self, x, what):
        """((cell, reason) for each processor) by the way x: of the STATES of x86map.py, or "none" where nothing measured asks for
        it, "unk" where it could not be measured, "stay" where an assembly file keeps it."""
        key = x.slug, what
        if key not in self._cells:
            name = what[1] if isinstance(what, tuple) else what
            self._cells[key] = tuple(self._cell(x, what, name, i) for i in range(N))
        return self._cells[key]

    def _cell(self, x, what, name, i):
        rung = x86map.RUNGS[i][0]
        if x.slug == "s":
            if what in (self.counter.has_forms if isinstance(what, tuple) else self.counter.has)[rung]:
                return "own", None
            if rung.endswith("m32") and self.only64(name):
                return "none", "only64"
            if name in self.asm and not isinstance(what, tuple):
                return "ok", None
            if self.history.announced(name) or not isinstance(what, tuple) and name not in self.anywhere and self.history.category(name) & OS:
                return "none", "announced" if self.history.announced(name) else "os"
            return "stay", "stay"
        cell, why = self.counter.state(x.functions, i, what)
        if cell == "unk":
            return "unk", "unmeasured"
        if cell == "na" or cell is None and rung.endswith("m32") and self.only64(name):
            return "none", "only64"
        return (cell, why) if cell else ("none", self.no_call(name))

    def only64(self, name):
        """Exists only in 64-bit programs: by the set, or by the size in the name."""
        sets = set(self.history.sets_of[name])
        return sets <= set(x86count.LONG_MODE) or all(s.startswith("APX") for s in sets) or bool(re.fullmatch(r"X(SAVE|RSTOR)\w*64|PCMP\wSTR\w64|PEXTRQ|PINSRQ", name))

    def no_call(self, name):
        h = self.history
        if h.announced(name):
            return "announced"
        if name in self.anywhere:
            return "elsewhere"
        return h.vendor(name) or ("os" if h.category(name) & OS else "compiler")

    def lines(self, what):
        """[(ways, cells)]: ways with the same cells share a line."""
        out = collections.OrderedDict()
        for x in self.ways:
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


SPLIT = 130  # instructions on a page; a page has at most 5,000 elements


def level(cell):
    return x86count.LEVEL.get(cell, "missing")


def reason(key, l):
    return NO_CALL[key][l] if key in NO_CALL else x86reason.text(key, l)


def mark(cell, letter, l, wide=False):
    """One cell; wide stands for all five."""
    cls, *text = {"unk": UNKNOWN, "none": NONE, "stay": STAY}.get(cell) or MARKS[cell]
    said = text[l]
    if not wide and max(map(len, said.split())) > 6:  # too long for a fifth of a phone: there only the sign is seen
        said = "%s <i>%s</i>" % tuple(said.split(" ", 1))
    return '<b class="%s%s">%s%s%s</b>' % (cls, " l-all" if wide else "", said, t(l, ", on all five", ", na wszystkich pięciu") if wide else "", "<sup>%s</sup>" % letter if letter else "")


def marks(cells, sign, l):
    if len(set(cells)) == 1:
        return mark(cells[0][0], sign.get(cells[0][1], ""), l, True)
    return "".join(mark(cell, sign.get(why, ""), l) for cell, why in cells)


def titles(xs, l):
    return ", ".join(x.title if isinstance(x.title, str) else x.title(l) for x in xs)


def heads(l):
    return "".join("<span>%s</span>" % r[1][l] for r in x86map.RUNGS)


def signs(rows):
    """A letter for every reason that occurs in the rows, the most frequent first."""
    seen = collections.Counter(why for _, lines in rows for _, cells in lines for _, why in cells if why)
    order = sorted(seen, key=lambda k: (-seen[k], k))
    assert len(order) <= 26
    return {k: chr(97 + i) for i, k in enumerate(order)}


def why_list(sign, l, h=2):
    if not sign:
        return ""
    return "<h%d>%s</h%d><ul class=\"reasons\">%s</ul>" % (h, t(l, "Why not sure", "Dlaczego nie „pewne”"), h, "".join("<li><b>%s</b> %s</li>" % (a, reason(k, l)) for k, a in sign.items()))


def about(m, c, l, p):
    """What stands under a name: what it does, and the functions that become it."""
    text = x86idesc.describe(c)
    out = [text[l] + "."] if text else []
    links = []
    for x in m.ways[:-1]:
        names = m.counter.users(x.functions).get(c, ())
        if names:
            links.append('<a href="%s%s#%s">%s</a> %s' % (p, x.page_of[names[0]], names[0], x.title, x86map.number(len(names), l)))
    if links:
        out.append(t(l, "Functions: ", "Funkcje: ") + ", ".join(links) + ".")
    return " ".join(out)


def row(m, c, sign, l, p, ids=True):
    return '<div class="r"%s><p class="wide"><code>%s</code> <small>%s</small></p>%s</div>' % (
        ' id="%s"' % c if ids else "", c, about(m, c, l, p), "".join("<p><span>%s</span>%s</p>" % (titles(xs, l), marks(cells, sign, l)) for xs, cells in m.lines(c)))


def table(m, names, l, p, ids=True, more=(), h=2):
    """(the reasons, the rows, the letters)"""
    sign = signs([(c, m.lines(c)) for c in names] + list(more))
    return why_list(sign, l, h) + '<div class="x86map k-rows"><div class="list"><p class="cpus"><span></span>%s</p>%s</div></div>' % (
        heads(l), "\n".join(row(m, c, sign, l, p, ids) for c in names)), sign


def best_form(m, x, c, sets):
    """The states of an older instruction in the form of some sets: those of the best width."""
    return min((m.cells(x, (s, c)) for s in sets), key=lambda cells: [(LEVELS.index(level(k)), k == "none", k, w or "") for k, w in cells])


def forms(m, g, i, sign, l, p):
    """Older instructions in the form of this subgroup: names with the same states together."""
    found = m.history.forms(g, i)
    if not found:
        return ""
    by = collections.defaultdict(list)
    for c, sets in found.items():
        by[tuple(best_form(m, x, c, sets) for x in m.ways)].append(c)
    out = []
    for lines, names in sorted(by.items(), key=lambda q: (-len(q[1]), sorted(q[1]))):
        same = collections.OrderedDict()
        for x, cells in zip(m.ways, lines):
            same.setdefault(cells, []).append(x)
        links = " ".join('<a href="%s%s#%s">%s</a>' % (p, m.page_of[c], c, c) for c in sorted(names))
        out.append('<div class="r"><p class="wide names">%s</p>%s</div>' % (links, "".join("<p><span>%s</span>%s</p>" % (titles(xs, l), marks(cells, sign, l)) for cells, xs in same.items())))
    return '<h2 id="forms">%s</h2><p>%s</p><div class="x86map k-forms"><div class="list"><p class="cpus"><span></span>%s</p>%s</div></div>' % (
        t(l, "Older instructions in a new form", "Starsze instrukcje w nowej postaci"),
        t(l, "This set also gives %s a new form: wider, with a mask, or with more registers. The names are counted where they first appeared, so they are in none of the numbers here; the states below are those of the new form." % count(len(found), l),
          "Ten zestaw daje też nową postać starszym instrukcjom: szerszą, z maską albo z większą liczbą rejestrów. Jest ich %d. Nazwy liczymy tam, gdzie pojawiły się pierwszy raz, więc nie ma ich w żadnej liczbie na tej stronie; stany niżej dotyczą nowej postaci." % len(found)),
        heads(l), "".join(out))


def form_rows(m, g, i):
    """The states that forms() will show, for the letters."""
    return [(c, [((), best_form(m, x, c, sets)) for x in m.ways]) for c, sets in m.history.forms(g, i).items()]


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


def by_way(m, names):
    """[(ways, sums per processor)], ways with the same sums together."""
    out = collections.OrderedDict()
    for x in m.ways:
        out.setdefault(tuple(m.sums(x, names)), []).append(x)
    return [(xs, sums) for sums, xs in out.items()]


def works(sums):
    return sum(sums[:3])


def legend(l):
    rows = [(MARKS["own"], ("the processor has the instruction itself.", "procesor sam ma tę instrukcję.")),
            (MARKS["ok"], ("it is replaced, and the result was the same as that of the real one. In .S files there is one replacement for all processors, compared in 64-bit and in 32-bit programs; forms on the old MMX registers are not among them.",
                           "jest zamieniana, a wynik był taki sam jak z prawdziwej. W plikach .S jest jeden zamiennik dla wszystkich procesorów, porównany w programach 64- i 32-bitowych; bez postaci na starych rejestrach MMX.")),
            (MARKS["okc"], ("compared in C, and Rust makes exactly the same calls.", "porównano w C, a Rust robi dokładnie te same wywołania.")),
            (MARKS["diff"], ("the same in ordinary use; the reason stands beside it.", "takie samo w zwykłym użyciu; powód stoi obok.")),
            (MARKS["unt"], ("the program builds, but nobody has compared the result surely yet.", "program się buduje, ale nikt jeszcze pewnie nie porównał wyniku.")),
            (MARKS["opt"], ("only when the project asks for it.", "tylko gdy projekt o to poprosi.")),
            (MARKS["no"], ("there is no replacement; the build stops and says so.", "nie ma zamiennika; budowanie zatrzymuje się i to mówi.")),
            (MARKS["never"], ("nothing else would behave the same; the build stops and says so.", "nic innego nie zachowa się tak samo; budowanie zatrzymuje się i to mówi.")),
            (MARKS["bad"], ("a test found another result, a fault to repair.", "test znalazł inny wynik, błąd do naprawienia.")),
            (STAY, ("SWARog does not replace it in .S files. It stays, and the check of the finished program finds it.", "SWARog nie zamienia jej w plikach .S. Zostaje, a kontrola gotowego programu ją znajdzie.")),
            (NONE, ("the processor lacks it, and programs like the ones we measured do not ask for it. That is no fault: the reason stands beside it.", "procesor jej nie ma, ale programy takie jak te, które mierzyliśmy, o nią nie proszą. To nie wada: powód stoi obok.")),
            (UNKNOWN, ("we could not measure it, so we say nothing.", "nie dało się tego zmierzyć, więc nic nie twierdzimy."))]
    return '<details class="legend"><summary>%s</summary><ul>%s</ul><p>%s</p></details>' % (
        t(l, "What the marks mean", "Co znaczą oznaczenia"), "".join('<li><b class="%s">%s</b>: %s</li>' % (x[0], x[1 + l], text[l]) for x, text in rows),
        t(l, "An instruction is as good as the best function that leads to it. Dashes, question marks and crosses are counted together as “does not work”, so that the sums agree with the other pages.",
          "Instrukcja jest tak dobra, jak najlepsza funkcja, która do niej prowadzi. Kreski, znaki zapytania i krzyżyki liczą się razem jako „nie działa”, żeby sumy zgadzały się z innymi stronami."))


def sum_table(m, names, l, p, link):
    """How many work and how many are sure, for each way and processor."""
    rows = []
    for xs, sums in [([x], m.sums(x, names)) for x in m.ways] if link else by_way(m, names):
        cells = "".join('<td data-l="%s"><b>%s</b> <small>%s %s</small></td>' % (r[1][l], x86map.number(works(s), l), t(l, "sure", "pewne"), x86map.number(s[0], l))
                        for r, s in zip(x86map.RUNGS, sums))
        title = titles(xs, l)
        rows.append('<tr><th scope="row">%s</th>%s</tr>' % ('<a href="%s/compat/%s/">%s</a>' % (p, xs[0].slug, title) if link and xs[0].slug != "s" else title, cells))
    return '<table class="compat stack k-sums">\n<tr><th>%s</th>%s</tr>\n%s\n</table>' % (
        t(l, "Of %s", "Z %s") % x86map.number(len(names), l), "".join('<th scope="col">%s</th>' % r[1][l] for r in x86map.RUNGS), "\n".join(rows))


def why_so_many(m, l):
    """What the number of the catalogue counts, and why the tables of the languages are longer. All numbers from the data."""
    n = lambda x: x86map.number(x, l)
    names, sets = m.counter.catalogue, m.history.sets
    entries = sum(len(v["iclasses"]) for v in sets.values())
    prefixed = sum(c.endswith("_LOCK") or bool(re.match(r"REP(N?E)?_", c)) for c in names)
    wide = len(m.history.sets_of["VADDPS"])
    c = next(x for x in m.languages if x.slug == "c")
    led = len(m.counter.users(c.functions))
    some = sum(m.counter.instructions_of(f) is not None for f in c.functions)
    return t(l, "<b>Why %s?</b> Intel’s catalogue gives every instruction a name, and we count every name once. <code>VADDPS</code>, for example, adds fractions in %d sets, from 128 to 512 bits wide, and is still one instruction here. Counted anew in each of the %s sets, there are %s entries. How many ways there are to write each of them in bytes, our data do not say. %s names are versions with a word in front (LOCK, REP), which the catalogue keeps apart. All of them are on this map, none is left out.",
             "<b>Dlaczego %s?</b> Katalog Intela daje każdej instrukcji nazwę, a my każdą nazwę liczymy raz. Na przykład <code>VADDPS</code> dodaje ułamki w %d zestawach, na szerokość od 128 do 512 bitów, a tutaj to nadal jedna instrukcja. Liczona od nowa w każdym z %s zestawów, lista ma %s pozycji. Na ile sposobów da się każdą zapisać w bajtach, tego nasze dane nie mówią. Wersji ze słowem z przodu (LOCK, REP), które katalog trzyma osobno, jest %s. Wszystkie są na tej mapie, żadnej nie pominięto.") % (
                 n(len(names)), wide, n(len(sets)), n(entries), n(prefixed)), t(
             l, "<b>Why are the tables of the languages longer?</b> Because several {{?function:functions}} lead to the same instruction: in C, %s functions become %s instructions. For the others no function exists that we know of.",
             "<b>Dlaczego tabele języków są dłuższe?</b> Bo do jednej instrukcji prowadzi kilka {{?function:funkcji}}: w C %s funkcji zamienia się w %s instrukcji. Do pozostałych nie znamy żadnej funkcji.") % (n(some), n(led))


def not_working(m, names, l, p):
    """Every name that does not work by a function on at least one of the five processors, under each of its reasons."""
    why = collections.defaultdict(lambda: collections.defaultdict(list))
    for c in names:
        for xs, cells in m.lines(c):
            for key in {w for k, w in cells if level(k) == "missing"}:
                why[key][c] += [x for x in xs if x.slug != "s" and x not in why[key][c]]
    groups = collections.defaultdict(list)
    for key, found in why.items():
        for c, xs in found.items():
            if xs:
                groups[key, titles(sorted(xs, key=m.ways.index), l)].append(c)
    if not groups:
        return ""
    every = titles(m.ways[:-1], l)
    return '<details class="legend k-not"><summary>%s</summary><p>%s</p>%s</details>' % (
        t(l, "What does not work, and why", "Co nie działa i dlaczego"),
        t(l, "On at least one of the five processors, when a program asks by a function. A name leads to its processors, one by one.", "Na co najmniej jednym z pięciu procesorów, gdy program prosi funkcją. Nazwa prowadzi do stanu na każdym procesorze."),
        "".join('<p><b>%s%s</b> %s</p><p class="names">%s</p>' % (count(len(found), l), "" if who == every else ", " + who, reason(key, l), " ".join('<a href="%s#%s">%s</a>' % (m.page_of[c][len(ADDRESS):], c, c) for c in found))
                for (key, who), found in sorted(groups.items(), key=lambda q: (-len(q[1]), q[0]))))


def overview(pages, m, dates, l, p):
    names_all = sorted(m.counter.catalogue)
    title = t(l, "All x86 instructions", "Wszystkie instrukcje x86")
    total = x86map.number(len(names_all), l)
    desc = t(l, "Every one of the %s x86 instructions since 1978, in the order of history, with its state on five processors." % total,
             "Wszystkie instrukcje x86 od 1978 roku (%s), w kolejności historii, ze stanem na pięciu procesorach." % total)
    groups = []
    for g, (slug, name, what, subs) in enumerate(x86hist.GROUPS):
        members = [m.history.names(g, i) for i in range(len(subs))]
        together = [c for x in members for c in x]
        lines = "".join('<span class="k-line"><i>%s</i>%s</span>' % (titles(xs, l), "".join("<b><span class=\"sr\">%s: </span>%s</b>" % (r[1][l], x86map.number(works(s), l)) for r, s in zip(x86map.RUNGS, sums)))
                        for xs, sums in by_way(m, together))
        when = years(m, g, l)
        rows = []
        for i, (sub, sname, _, brought) in enumerate(subs):
            split = by_way(m, members[i])
            since = first(m, g, i, l)
            for j, (xs, sums) in enumerate(split):
                head = '<th scope="row" rowspan="%d"><a href="%s/">%s</a> <small>%s<br>%s</small></th>' % (
                    len(split), sub, sname[l], count(len(members[i]), l) + (" · " + since if since else ""), brought[l]) if not j else ""
                rows.append("<tr>%s<td>%s</td>%s</tr>" % (head, titles(xs, l), "".join("<td>%s</td>" % x86map.number(works(s), l) for s in sums)))
        groups.append("""<details class="k-group" id="%s"><summary><span class="k-name"><b>%s</b> <small>%s</small></span>%s</summary>
<p>%s</p>
<div class="table-scroll" tabindex="0" role="region" aria-label="%s"><table class="k-subs"><tr><th scope="col">%s</th><th scope="col">%s</th>%s</tr>%s</table></div>
%s</details>""" % (
            slug, name[l], " · ".join(x for x in (count(len(together), l), when) if x), lines, what[l],
            name[l], t(l, "Set (opens every instruction)", "Zestaw (otwiera każdą instrukcję)"), t(l, "Asked for in", "Żądana w"), "".join('<th scope="col">%s</th>' % r[1][l] for r in x86map.RUNGS), "".join(rows), not_working(m, together, l, p)))
    kinds = collections.Counter(m.no_call(c) for c in names_all if c not in m.anywhere)
    band = """<section class="k-band k-yellow k-title k-with">
<div>
<p class="crumbs"><a href="%s/compat/">%s</a></p>
<h1>%s</h1>
<p class="lead">%s</p>
</div>
<img src="/img/parts/finger.svg" alt="" width="553" height="159">
</section>""" % (p, t(l, "Will it work?", "Czy zadziała?"), F.cut(title), t(
        l, "Every {{?instruction:processor instruction}} the PC ever got, from 1978 to those that are only announced: %s of them. Which can a program use on an old computer?" % total,
        "Każda {{?instruction:instrukcja procesora}}, jaką dostał pecet, od 1978 roku po te dopiero zapowiedziane. Razem: %s. Których program może użyć na starym komputerze?" % total))
    wrong = [c for k, cs in EXAMPLES.items() for c in cs if c in m.anywhere or m.no_call(c) != k]
    if wrong:
        raise SystemExit("EXAMPLES in instructions.py: another reason holds for " + " ".join(wrong))
    shown = lambda k: ", ".join('<a href="%s#%s"><code>%s</code></a>' % (m.page_of[c][len(ADDRESS):], c, c) for c in EXAMPLES.get(k, ()))
    none = "".join("<li><b>%s</b> %s%s</li>" % (x86map.number(n, l), NO_CALL[k][l], " %s: %s." % (t(l, "For example", "Na przykład"), shown(k)) if k in EXAMPLES else "") for k, n in kinds.most_common())
    many = why_so_many(m, l)
    pages.add(l, ADDRESS, title, desc, [
        x86map.four_tables(m.ways[:-1], m, "x86", l, p), dates, '<h2 id="sum">%s</h2>' % t(l, "The sum", "Suma"),
        "<p>%s</p>" % t(l, "A program can ask for an instruction in several ways: by a function of its language, or in an {{?assembly:assembly}} file (.S, only in projects in C and C++; replacing there works in the development branch). Each way has its own row. The large number says how many work: the processor has the instruction itself, or a {{?replacement:replacement}} takes its place. The small one says how many of them are {{?sure:sure}}. <a href=\"/compat/how/\">How we measure</a>",
                        "Program może zażądać instrukcji na kilka sposobów: funkcją swojego języka albo w pliku {{?assembly:asemblera}} (.S, tylko w projektach w C i C++; zamienianie w nich działa w gałęzi roboczej). Każdy sposób ma swój wiersz. Duża liczba mówi, ile działa: procesor sam ma tę instrukcję albo jej miejsce zajmuje {{?replacement:zamiennik}}. Mała mówi, ile z nich jest {{?sure:pewnych}}. <a href=\"/pl/compat/how/\">Jak to mierzymy</a>"),
        sum_table(m, names_all, l, p, True),
        '<div id="number"><p>%s</p><p>%s</p></div>' % many,
        "<p>%s</p>" % t(l, "The others are mostly no fault: for %s of the %s no call that we measured asks, in any language." % (x86map.number(sum(kinds.values()), l), total),
                        "Reszta to przeważnie nie braki: o %s z %s nie prosi żadne zmierzone wywołanie, w żadnym języku." % (x86map.number(sum(kinds.values()), l), total)),
        '<div id="why-not-all"><p>%s</p><p>%s</p></div>' % (
            t(l, "<b>So C and Rust do not use all of x86?</b> They use much more than they ask for. A programmer writes what to compute, and the compiler chooses the instructions: <code>a / b</code> with whole numbers becomes <code>DIV</code>, an <code>if</code> becomes a jump, a call of a function puts things on the stack with <code>PUSH</code>. Nobody asks for these by name, so there is no function for them. For an old processor the compiler chooses old ones by itself, and there is nothing to replace.",
                 "<b>Czyli C i Rust nie używają całego x86?</b> Używają znacznie więcej, niż o to proszą. Programista pisze, co policzyć, a instrukcje wybiera kompilator: z <code>a / b</code> na liczbach całkowitych robi się <code>DIV</code>, z <code>if</code> skok, a wywołanie funkcji odkłada dane na stos przez <code>PUSH</code>. O nie nikt nie prosi po nazwie, więc nie ma do nich funkcji. Dla starego procesora kompilator sam wybiera stare i nie ma czego zamieniać."),
            t(l, "Functions exist mostly for the newer instructions, those that compute many numbers at once. The rest is for the operating system, for one maker’s processors, or not on sale yet. By hand, in {{?assembly:assembly}}, a program can write any of them.",
                 "Funkcje są głównie do nowszych instrukcji, tych, które liczą wiele liczb naraz. Reszta jest dla systemu operacyjnego, dla procesorów jednej firmy albo jeszcze nie weszła do sprzedaży. Ręcznie, w {{?assembly:asemblerze}}, program może zapisać każdą.")),
        '<details class="legend"><summary>%s</summary><ul class="reasons">%s</ul></details>' % (t(l, "Why no call asks for them, with numbers and examples", "Dlaczego żadne wywołanie o nie nie prosi: liczby i przykłady"), none),
        '<h2 id="groups">%s</h2>' % t(l, "The map", "Mapa"),
        "<p>%s</p>" % t(l, "In the order of history. Open a group to see its {{?extension:extensions}}; the name of an extension leads to every instruction in it. The numbers say how many work. Or <a href=\"a-z/\">find one from A to Z</a>.",
                        "W kolejności historii. Otwórz grupę, a zobaczysz jej {{?extension:rozszerzenia}}; nazwa rozszerzenia prowadzi do każdej jego instrukcji. Liczby mówią, ile działa. Możesz też <a href=\"a-z/\">znaleźć jedną od A do Z</a>."),
        '<div class="k-map"><p class="k-cols" aria-hidden="true"><span></span>%s</p>%s</div>' % (heads(l), "\n".join(groups)),
        '<p class="dim">%s</p>' % t(
            l, "The names are those of Intel XED %s, which also knows AMD and VIA. The years of the processors are from Wikipedia. An instruction that several sets have is counted in the oldest." % m.counter.source["tag"].lstrip("v"),
            "Nazwy pochodzą z Intel XED %s, który zna też AMD i VIA. Lata procesorów są z Wikipedii. Instrukcję, którą ma kilka zestawów, liczymy w najstarszym." % m.counter.source["tag"].lstrip("v")),
    ], band=band)


def index(pages, m, l, p):
    names = sorted(m.counter.catalogue)
    title = t(l, "Instructions from A to Z", "Instrukcje od A do Z")
    letters = collections.OrderedDict()
    for c in names:
        letters.setdefault(c[0], []).append(c)
    pages.add(l, ADDRESS + "a-z/", title, t(l, "All %d x86 instructions by name, each with a link to its state on five processors." % len(names), "Wszystkie instrukcje x86 według nazwy, razem %d, każda z odnośnikiem do stanu na pięciu procesorach." % len(names)), [
        crumbs(l, p), "<h1>%s</h1>" % F.cut(title),
        "<p>%s</p>" % t(l, "Pick the first letter, or search the page with Ctrl+F. A name leads to its state on five processors.", "Wybierz pierwszą literę albo przeszukaj stronę przez Ctrl+F. Nazwa prowadzi do stanu na pięciu procesorach."),
        '<p class="k-jump k-letters">%s</p>' % " ".join('<a href="#%s">%s</a>' % (a, a) for a in letters),
        *('<h2 id="%s">%s</h2><p class="names">%s</p>' % (a, a, " ".join('<a href="../%s#%s">%s</a>' % (m.page_of[c][len(ADDRESS):], c, c) for c in cs)) for a, cs in letters.items())])


def crumbs(l, p, more=()):
    links = ['<a href="%s/compat/">%s</a>' % (p, t(l, "Will it work?", "Czy zadziała?")), '<a href="%s%s">%s</a>' % (p, ADDRESS, t(l, "All x86 instructions", "Wszystkie instrukcje x86")), *more]
    return '<p class="crumbs">%s</p>' % " › ".join(links)


def sub_page(pages, m, g, i, dates, l, p):
    slug, name, _, brought = x86hist.GROUPS[g][3][i]
    whole, parts = m.history.names(g, i), m.parts(g, i)
    since = first(m, g, i, l)
    order = [x for _, _, _, subs in x86hist.GROUPS for x in subs]
    at = [x[0] for x in order].index(slug)
    near = " · ".join('<a href="%s%s%s/">%s</a>' % (p, ADDRESS, order[j][0], ("‹ %s" if j < at else "%s ›") % order[j][1][l]) for j in (at - 1, at + 1) if 0 <= j < len(order))
    fact = t(l, " First processor: %s.", " Pierwszy procesor: %s.") % since if m.history.first_of(slug, (g, i)) and since else t(l, " No processor on sale has them.", " Nie ma ich żaden procesor w sprzedaży.") if since else ""
    for j, (path, names) in enumerate(parts):
        part = t(l, ", part %d of %d", ", część %d z %d") % (j + 1, len(parts)) if len(parts) > 1 else ""
        others = "<h2>%s</h2><ol>%s</ol>" % (t(l, "The parts of this list, by name", "Części tej listy, według nazw"), "".join("<li>%s</li>" % (
            ("<b>%s</b>" if k == j else '<a href="%s%s%s">%%s</a>' % (p, m.address(g, i), q[0])) % ("<code>%s</code> – <code>%s</code>" % (q[1][0], q[1][-1]))) for k, q in enumerate(parts))) if part else ""
        rows, sign = table(m, names, l, p, more=() if j else form_rows(m, g, i))
        pages.add(l, m.address(g, i) + path, t(l, "%s: every instruction", "%s: każda instrukcja") % name[l] + part, t(
            l, "%s and the state of each on five processors, in C, C++, Rust and assembly files.", "%s i stan każdej na pięciu procesorach, w C, C++, Ruście i plikach asemblera.") % (count(len(whole), l) + part), [
            crumbs(l, p), '<h1 class="k-head">%s%s</h1>' % (F.cut(name[l]), ' <span class="k-rest">%s</span>' % part.strip(", ") if part else ""),
            '<p class="lead">%s</p>' % brought[l], "<p>%s</p>" % (count(len(whole), l) + "." + fact),
            dates, sum_table(m, whole, l, p, False), others, legend(l), rows, forms(m, g, i, sign, l, p) if not j else "", '<p class="crumbs">%s</p>' % near])


def full_page(pages, m, dates, l, p):
    """Every instruction on one page: groups and sets, collapsed."""
    title = t(l, "All of x86 on one page", "Cały x86 na jednej stronie")
    out = []
    lines = lambda names: "".join('<span class="k-line"><i>%s</i>%s</span>' % (titles(xs, l), "".join("<b><span class=\"sr\">%s: </span>%s</b>" % (r[1][l], x86map.number(works(s), l)) for r, s in zip(x86map.RUNGS, sums)))
                                  for xs, sums in by_way(m, names))
    for g, (_, name, _, subs) in enumerate(x86hist.GROUPS):
        members = [m.history.names(g, i) for i in range(len(subs))]
        together = [c for x in members for c in x]
        out.append('<details class="k-group"><summary><span class="k-name"><b>%s</b> <small>%s</small></span>%s</summary>%s</details>' % (name[l], count(len(together), l), lines(together), "\n".join(
            '<details class="k-group k-inner" id="%s"><summary><span class="k-name"><b>%s</b> <small>%s</small></span>%s</summary>\n%s</details>' % (sub[0], sub[1][l], count(len(x), l), lines(x), table(m, x, l, p, False, h=3)[0])
            for sub, x in zip(subs, members))))
    pages.add(l, ADDRESS + "all/", title, t(l, "Every x86 instruction with its state on five processors, on one page.", "Każda instrukcja x86 ze stanem na pięciu procesorach, na jednej stronie."), [
        crumbs(l, p), "<h1>%s</h1>" % F.cut(title), x86map.four_tables(m.ways[:-1], m, "x86", l, p, True), x86map.heavy("x86", ADDRESS + "#groups", l, p),
        dates, "<p>%s</p>" % t(l, "Open a group, then a set. The numbers say how many instructions work on that processor.", "Otwórz grupę, potem zestaw. Liczby mówią, ile instrukcji działa na tym procesorze."),
        legend(l), '<div class="k-map"><p class="k-cols" aria-hidden="true"><span></span>%s</p>%s</div>' % (heads(l), "\n".join(out))])
    pages.weigh("x86", l, ADDRESS + "all/")


def add(pages, m, dates, l, p):
    overview(pages, m, dates, l, p)
    index(pages, m, l, p)
    full_page(pages, m, dates, l, p)
    for g, group in enumerate(x86hist.GROUPS):
        for i in range(len(group[3])):
            sub_page(pages, m, g, i, dates, l, p)
