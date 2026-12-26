# Parts for designers

One page. The why, with pictures: the brand book, `../koval-brand.en.html` or `../koval-brand.pl.html`.

**The logos in `../logo/` are finished. Never cut, tilt, recolour or redraw them.** Everything else here is cut paper.

## Take

| You need | Take |
|---|---|
| The mascot in one of 11 states | `../mascot/<state>.svg` |
| The same on its own sheet, for a dark page | `../mascot/<state>-sheet.svg` |
| One colour that follows the text (`currentColor`), for print and stamps | `../mascot/<state>-one.svg` |
| One light colour, cut out of a sheet, for dark ground | `../mascot/<state>-reversed.svg` |
| Under 64 px | `../mascot/head.svg`; for exactly 32 and 16 px `head-32.svg`, `head-16.svg` |
| PNG, where SVG does not work (mail) | `../mascot/png/` |
| SWARog's bull | `../mascot/bull.svg`, `bull-asleep.svg` |
| Tools, seal, padlock, hand, code | this folder |
| Sheets, one with a torn edge; the paper grain (a tile of 640 x 640) | `sheet-*.svg`, `grain.svg` |
| Colours in CSS | `../tokens.css`: `var(--koval-paper-yellow)` and so on |
| The figure in characters | `../mascot/terminal.txt` |
| Poster, letter, card, stickers, slides, mail | `../print/README.md` |

## Which state on which paper

| Paper | States |
|---|---|
| yellow | `waiting`, `done` |
| orange | `measuring`, `building`, `notfound` |
| red (SWARog only) | `missing`, `replaced` |
| cream | `refused`, `error`, `guard` |
| pale | `asleep` |

The words of each state in both languages: `../src/states.en.json` and `states.pl.json`.
Text on paper: ink on light, white, cream, yellow, orange and pale; light on ink, steel and red. Nothing else.

## Set a headline

```
python3 cut.py text "Consider it|sorted" --size 120 --fill ink > headline.svg
python3 cut.py text "Załatwi się" --size 120 --fill light --seed b > naglowek.svg
python3 cut.py sheet 1200 800 --paper yellow --grain > sheet.svg
python3 cut.py list
```

Run them in `docs/brand`. `|` starts a new line, `--size` is the height of a capital, another `--seed` cuts the same words
again a little differently. Colours are names of papers, `#rrggbb` or `currentColor`. All Polish letters are there; an unknown
character stops the tool. KOVAL and SWARog alone are refused: that is the logo's place. In HTML give the picture
`aria-hidden="true"` and put the real words beside it.

In Python, `mascot.py` has the figure as shapes (`STATES`, `cut.move`, `cut.svg`), for a poster or a new prop.

## Never

- Gradients, shadows, glow, round corners, outlines, true curves, stock icons, flags, eagles, folk patterns.
- More than one mascot or one logo in a picture; the mascot in the logo's clear space (2M, a fifth of its height).
- A joke in an error, a refusal or a warning. Red paper for an error.
- Cut letters for text to read, buttons, tables or errors, or lower than 28 px in capitals.
- Black figures straight on steel or ink. Grain under text to read or a logo, or on real paper.

## Change

Edit `../cut.py`, `../mascot.py`, `../tokens.json` or `../src/`, never the made files. Then `python3 -I build.py`,
`build.py --export-mascot` for the PNG files, and `build.py --check`. Plain `--export` draws the logo files again: not needed here.

Licence: MIT, like the repository; all shapes and letters are made by this code. The name and the logos: see the brand book.
