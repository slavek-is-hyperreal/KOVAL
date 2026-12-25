#!/usr/bin/env python3
"""Deliberate errors for scripts/check-nightly-groups.py: each must be found, an empty input is never "fine"."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CHECK = Path(__file__).resolve().parent / "check-nightly-groups.py"
CMAKE = """foreach(g equiv mem512 matrix)
endforeach()
add_test(NAME swarog-${g}
add_test(NAME swarog-x86
add_test(NAME swarog-rules
add_test(NAME swarog-isa-tools
add_test(NAME swarog-mutation
add_test(NAME swarog-helpers-rust
"""
WORKFLOW = """        part: [a, b]
        include:
          - part: a
            groups: equiv
          - part: b
            groups: mem512
"""
TREE = {
    "plugins/swarog/CMakeLists.txt": CMAKE,
    "plugins/swarog/test/run-tests.sh": 'GROUPS_RUN=${GROUPS_RUN:-"equiv mem512 matrix"}\n',
    "plugins/swarog/test/groups/mem512.sh": "",
    "plugins/swarog/test/groups/mem512-mutation.sh": "",
    ".github/workflows/swarog-sde.yml": WORKFLOW,
}


class Check(unittest.TestCase):
    def run_check(self, **changed):
        files = dict(TREE, **{{"cmake": "plugins/swarog/CMakeLists.txt", "run": "plugins/swarog/test/run-tests.sh",
                               "workflow": ".github/workflows/swarog-sde.yml",
                               "group": "plugins/swarog/test/groups/new.sh"}[k]: v for k, v in changed.items()})
        with tempfile.TemporaryDirectory() as d:
            for path, text in files.items():
                (Path(d) / path).parent.mkdir(parents=True, exist_ok=True)
                (Path(d) / path).write_text(text)
            r = subprocess.run([sys.executable, "-I", str(CHECK), "--root", d], capture_output=True, text=True)
        return r.returncode, r.stdout + r.stderr

    def expect(self, status, text, **changed):
        code, out = self.run_check(**changed)
        self.assertEqual(code, status, out)
        self.assertIn(text, out)

    def test_fine(self):
        self.expect(0, "0 finding(s)")

    def test_group_removed_from_the_nightly(self):
        self.expect(1, "FINDING mem512 ", workflow=WORKFLOW.replace("groups: mem512", "groups: equiv"))

    def test_new_group_file(self):
        self.expect(1, "FINDING new (plugins/swarog/test/groups)", group="")

    def test_new_group_in_cmake_only(self):
        self.expect(1, "FINDING fresh (CMakeLists.txt)", cmake=CMAKE.replace("matrix)", "matrix fresh)"))

    def test_part_that_is_not_run(self):
        self.expect(1, "FINDING mem512 ", workflow=WORKFLOW.replace("[a, b]", "[a]"))

    def test_stale_exception(self):
        self.expect(1, "exception matrix is not needed", workflow=WORKFLOW.replace("groups: equiv", "groups: equiv matrix"))

    def test_unknown_group_in_the_nightly(self):
        self.expect(1, "gone is in swarog-sde.yml but is no test", workflow=WORKFLOW.replace("equiv", "equiv gone"))

    def test_part_without_groups(self):
        self.expect(2, "part b of swarog-sde.yml has no groups", workflow=WORKFLOW.replace("groups: mem512", "groups:"))

    def test_nothing_to_read(self):
        self.expect(2, "cannot find", workflow="")
        self.expect(2, "cannot find", run="")
        self.expect(2, "cannot find", cmake="")


if __name__ == "__main__":
    unittest.main()
