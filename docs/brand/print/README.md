# Print

Posters, stationery, slides, stickers and the mail template, in Polish and English. The look and its rules: the brand book,
`../koval-brand.en.html`, and `../parts/README.md`.

| Take | For |
|---|---|
| `pdf/poster-b2.*.pdf`, `pdf/poster-a3.*.pdf` | The poster, 500 × 707 mm and 297 × 420 mm |
| `pdf/letter.*.pdf` | Letter sheet A4, for uncoated paper. The left edge is a tape with true centimetres |
| `pdf/card.*.pdf` | Business card, 85 × 55 mm, front and back |
| `pdf/stickers.*.pdf` | Five stickers, a page each, with a cut line of its own ink (`CutContour`) |
| `svg/` | The same sheets in screen colours: the source for a change by hand, and for the screen |
| `svg/slides-1` to `-3` | Slides, 16:9: title, text, end. Plain texts are text; the cut headline is a picture |
| `mail/` | The template of KOVAL's letters by e-mail, see `mail/README.md` |

**Send `PRINTER.md` along with every PDF.** The files have 3 mm of bleed, crop marks, no fonts and no pictures.
`.pl` and `.en` are the languages; the front of the card is the same in both.

- Blue frames in the SVG of the letter and of the card mark places left empty on purpose. They are not in the PDF.
- A headline for your own slide: `python3 ../cut.py text "Two words" --size 80 --fill ink > headline.svg`.
- The poster has one figure, two or three words, the address and the logo. Add nothing to it: no date, no number, no second line.
  Its words and its figure are those of the home page; change both or neither.
- The sticker for the case is for a computer that runs programs KOVAL built for it.

## Change

Texts are in `src/words.json`, the drawing in `build.py`, inks and the PDF in `press.py`. Then `python3 -I build.py`, and
`build.py --check` before a commit. A new text in Noto Sans needs `python3 build.py --type` once (Pango and the font): it is
kept as an outline in `src/outlines.json`, so that nobody else needs the font. Never edit `svg/`, `pdf/` or the samples in `mail/`.
