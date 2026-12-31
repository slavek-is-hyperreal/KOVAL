#!/usr/bin/env python3
"""Deliberate errors for scripts/check-danger.py: a word that is missing in one language, a box nobody asks for, a page
that was changed by hand, and a second description must be found.

    python3 -I scripts/test-check-danger.py
"""
import copy, importlib.util, json, os, pathlib, tempfile, unittest

HERE = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_danger", HERE / "check-danger.py")
C = importlib.util.module_from_spec(spec)
spec.loader.exec_module(C)
GOOD = json.loads((HERE.parent / C.WORDS).read_text(encoding="utf-8"))


class Words(unittest.TestCase):
    def wrong(self, change):
        d = copy.deepcopy(GOOD)
        change(d)
        return C.words(d) + C.program(d)

    def test_the_file_itself_is_good(self):
        self.assertEqual(C.words(GOOD) + C.program(GOOD), [])

    def test_each_error_is_found(self):
        box = lambda d: d["boxes"][4]
        for name, change in {
            "no Polish risk": lambda d: box(d)["wrong"].update(pl=""),
            "a part left out": lambda d: box(d).pop("why"),
            "one language left out": lambda d: box(d)["undo"].pop("pl"),
            "not translated": lambda d: box(d)["head"].update(pl=box(d)["head"]["en"]),
            "another placeholder": lambda d: box(d)["undo"].update(pl=box(d)["undo"]["pl"].replace("{id}", "{name}")),
            "another command": lambda d: box(d)["undo"].update(pl="wyłącz ją: {id}"),
            "a protection that only one language names": lambda d: d["past"]["act"].update(pl=d["past"]["act"]["pl"].replace("dostawcę tożsamości", "coś")),
            "goes past nothing": lambda d: box(d).update(past="?"),
            "a box that nobody asks for": lambda d: d["boxes"].append({**copy.deepcopy(box(d)), "key": "plugin.frobnicate"}),
            "a box that is gone": lambda d: d["boxes"].pop(4),
        }.items():
            self.assertTrue(self.wrong(change), name)

    def test_the_page_has_every_box_whole(self):
        page = C.page(GOOD)
        for b in GOOD["boxes"]:
            self.assertEqual(page.count(f"### `{b['command']}`"), 2)
        for line in page.splitlines():
            if line.startswith("!!! "):
                self.assertEqual((len(line), line[-4:]), (88, " !!!"), line)


class Documents(unittest.TestCase):
    def found(self, files):
        with tempfile.TemporaryDirectory() as root:
            for name, text in files.items():
                os.makedirs(os.path.join(root, os.path.dirname(name)), exist_ok=True)
                pathlib.Path(root, name).write_text(text, encoding="utf-8")
            before, C.ROOT = C.ROOT, root
            try:
                return C.documents(GOOD)
            finally:
                C.ROOT = before

    def test_a_command_needs_the_link_and_no_second_description(self):
        risk = GOOD["boxes"][5]["wrong"]
        self.assertEqual(self.found({"docs/x.md": "Type `server admin\nbreak-glass`: [here](emergency.md)."}), [])
        self.assertEqual(len(self.found({"docs/x.md": "Type `koval-server admin\nbreak-glass`."})), 1)
        self.assertEqual(self.found({"docs/x.md": "`koval admin plugin authorize` only asks. `server admin roles check FILE`."}), [])
        for lang in C.LANGS:
            self.assertEqual(len(self.found({"docs/x.md": f"So: {risk[lang]} (emergency.md)"})), 1)
        self.assertEqual(self.found({"docs/emergency.md": risk["en"], "archive/x.md": "server admin break-glass"}), [])


if __name__ == "__main__":
    unittest.main()
