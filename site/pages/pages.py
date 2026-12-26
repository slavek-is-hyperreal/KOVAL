#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# Copyright (c) 2026 Koval contributors
"""Writes the hand-written pages of the site (home, start, trust, help, 404, CACHEPARAMS) from src/, the style, the
pictures taken from docs/brand, and frame.json, the head and foot that site/blog/blog.mjs uses.

  python3 -I site/pages/pages.py           write
  python3 -I site/pages/pages.py --check   fail when something is not current
  python3 -I site/pages/pages.py --share   draw also the two pictures for sharing (needs Inkscape and Pillow)

build.py runs this and all other generators. The number of the release is in frame.py, one place for all texts.
"""
import json
import os
import re
import subprocess
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import frame as F  # noqa: E402
import projects  # noqa: E402
import words  # noqa: E402

PAGES = {  # source -> address, (title, description) in English and Polish
    "home": ("/", ("KOVAL: programs for the computer you have", "KOVAL measures your Linux computer and builds a program from source for exactly that processor. Where instructions are missing, it puts others in their place."),
             ("KOVAL: programy na komputer, który masz", "KOVAL mierzy komputer z Linuksem i buduje program ze źródeł dokładnie pod jego procesor. Gdy brakuje instrukcji, wstawia w ich miejsce inne.")),
    "start": ("/start/", ("Start - KOVAL", "How to get a program built for your Linux computer, and how to set up a KOVAL server of your own."),
              ("Zacznij - KOVAL", "Jak dostać program zbudowany pod Twój komputer z Linuksem i jak postawić własny serwer KOVAL‑a.")),
    "trust": ("/trust/", ("Safety: what we check, and what we do not - KOVAL", "What KOVAL checks in a program it builds, what a signature proves, and what it does not."),
              ("Bezpieczeństwo: co sprawdzamy, a czego nie - KOVAL", "Co KOVAL sprawdza w programie, który buduje, czego dowodzi podpis, a czego nie.")),
    "help": ("/help/", ("Help and reporting - KOVAL", "Where to report a problem or a security weakness, what to attach, and how to help."),
             ("Pomoc i zgłoszenia - KOVAL", "Gdzie zgłosić problem albo lukę w bezpieczeństwie, co dołączyć i jak pomóc.")),
    "cacheparams": ("/cacheparams/", ("CACHEPARAMS: a convention for cache-aware builds (draft 2)", "A small convention that lets one source tree build with sensible defaults everywhere, and with the measured cache sizes of the target when a build tool provides them."),
                    ("CACHEPARAMS: konwencja buildów dopasowanych do pamięci podręcznej (szkic 2)", "Mała konwencja: ten sam kod buduje się wszędzie z rozsądnymi wartościami domyślnymi, a ze zmierzonymi rozmiarami pamięci podręcznej docelowej maszyny, gdy poda je narzędzie budujące.")),
    "404": (None, ("Nothing here - KOVAL", "There is nothing at this address."), ("Nic tu nie ma - KOVAL", "Pod tym adresem nic nie ma.")),
}
PICTURES = ["mascot/%s" % n for n in ("replaced", "measuring", "notfound")] + ["parts/%s" % n for n in (
    "tape", "hammer", "seal", "magnifier", "stamp", "code-raw", "code-done", "four-blocks", "scissors")]
SHARE = ("For the|computer|you have", "Na komputer,|który masz")


def brand(name):
    with open(os.path.join(F.BRAND, name + ".svg"), encoding="utf-8") as f:
        return f.read()


def picture(m):
    """A picture of docs/brand as a file of the site. It is decoration: the words beside it say the same."""
    w, h = re.search(r'viewBox="\S+ \S+ (\S+) (\S+)"', brand(m.group(1))).groups()
    return '<img src="/img/%s.svg" alt="" width="%d" height="%d">' % (m.group(1), float(w) / 2, float(h) / 2)


def source(name, l):
    with open(os.path.join(F.HERE, "src", "%s.%s.html" % (name, F.LANG[l])), encoding="utf-8") as f:
        text = f.read().rstrip()
    text = re.sub(r"\{\{(?:pic|part):([^}]+)\}\}", picture, text)
    for key, rows in (("as_is", projects.AS_IS), ("asked", projects.WITH_OPTIONS), ("no", projects.NOT_YET)):
        text = text.replace("{{%s}}" % key, str(projects.many(rows)))
    return F.fill(text, l)


def dictionary(l):
    """/words/: every hard word of the site, with the picture from daily life."""
    t = lambda en, pl: (en, pl)[l]
    one = "".join('<div id="%s"><h2>%s</h2><p>%s</p><p>%s</p></div>' % (key, *w[l]) for key, w in words.WORDS.items())
    return """<section class="k-band k-yellow k-title">
<h1>%s</h1>
<p class="lead">%s</p>
</section>
<section class="k-words">
%s
</section>""" % (F.cut(t("Words explained", "Słowniczek")), t(
        "Nobody has to know these words. Here they are in plain language, the same as behind every question mark on this site.",
        "Nikt nie musi znać tych słów. Tu stoją po ludzku, tak samo jak pod każdym znakiem zapytania na tej stronie."), one)


def style():
    with open(os.path.join(F.BRAND, "tokens.css"), encoding="utf-8") as f:
        tokens = f.read()
    # without the fixed appearances, which only the brand book needs
    tokens = re.sub(r"^\.koval-(light|dark) \{.*?^\}\n", "", tokens, flags=re.S | re.M)
    with open(os.path.join(F.HERE, "src", "style.css"), encoding="utf-8") as f:
        own = f.read()
    own = re.sub(r"\{\{edge:([^}]+)\}\}", lambda m: F.edge(m.group(1)), own)
    return "/* Made by site/pages/pages.py from docs/brand/tokens.json and site/pages/src/style.css. */\n" + re.sub(r"/\*.*?\*/\n?", "", tokens, flags=re.S) + own


def share(l):
    """1200 x 630: one sheet, the same words as the home page, the logo small and straight."""
    K = F.K
    size = (112, 122)[l]
    words = K.lines(SHARE[l], size, "ink", "naglowek", x=70, y=(165, 215)[l], gap=1.36)
    mark = re.sub(r' width="[^"]*" height="[^"]*"', ' x="944" y="540" width="190" height="53"', brand("logo/koval-black").strip(), count=1)
    return ('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1200 630" width="1200" height="630"><path fill="%s" d="M0 0H1200V630H0Z"/>%s%s</svg>\n'
            % (K.PAPER["yellow"], K.paths(words), mark))


def files():
    out = {"style.css": style()}
    for name in PICTURES:
        out["img/%s.svg" % name] = brand(name)
    for l in (0, 1):
        p = F.PREFIX[l].strip("/")
        for name, (path, *words) in PAGES.items():
            title, desc = words[l]
            if path:
                out[os.path.join(p, path.strip("/"), "index.html")] = F.page(l, path, title, desc, source(name, l))
            else:
                out[os.path.join(p, "404.html")] = F.page(l, "/404.html", title, desc, source(name, l), other=F.PREFIX[1 - l] + "/", index=False)
        title = ("Words explained - KOVAL", "Słowniczek - KOVAL")[l]
        desc = ("What is a processor instruction, an emulator, source code? The hard words of this site in plain language.",
                "Co to jest instrukcja procesora, emulator, kod źródłowy? Trudne słowa z tej strony po ludzku.")[l]
        out[os.path.join(p, "words/index.html")] = F.page(l, "/words/", title, desc, dictionary(l))
        out["pages/share.%s.svg" % F.LANG[l]] = share(l)
    # {{...}} is filled in by blog.mjs
    blog = {F.LANG[l]: F.page(l, "/blog/{{slug}}", "{{title}}", "{{desc}}", "{{main}}", kind="{{kind}}") for l in (0, 1)}
    blog["headline"] = {F.LANG[l]: F.cut(("Dev blog", "Blog")[l]) for l in (0, 1)}
    out["pages/frame.json"] = json.dumps(blog, ensure_ascii=False, indent=1) + "\n"
    return out


def draw_share():
    from PIL import Image
    for lang in F.LANG:
        target = os.path.join(F.SITE, "img", "share-%s.png" % lang)
        subprocess.run(["inkscape", os.path.join(F.SITE, "pages", "share.%s.svg" % lang), "--export-type=png", "--export-filename=" + target], check=True, capture_output=True)
        Image.open(target).convert("RGB").quantize(32).save(target, optimize=True)


if __name__ == "__main__":
    check = "--check" in sys.argv
    old = F.write(files(), check)
    if "--share" in sys.argv:
        draw_share()
    if check:
        old += [n for n in ("img/share-en.png", "img/share-pl.png") if not os.path.exists(os.path.join(F.SITE, n))]
    if check and old:
        sys.exit("not current: %s; run python3 -I site/pages/build.py" % ", ".join(old))
