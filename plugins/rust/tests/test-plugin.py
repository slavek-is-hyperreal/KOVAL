#!/usr/bin/env python3
"""The program of the plugin without a machine: a build.sh in place of the real one notes what it was given.

    python3 -I plugins/rust/tests/test-plugin.py
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
PLUGIN = HERE.parent / "plugin"
# Every kind of build: the request of the server, and what its own script would be given for it.
SAMPLES = json.loads((HERE.parents[2] / "formats/plugin/tests/samples/rust-requests.json").read_text(encoding="utf-8"))
REQUEST = {"protocol": 0, "command": "build", "src": "/run/in/src", "detected": "Cargo.toml", "out": "", "meta": "/run/in/meta",
           "fetched": "/run/in/vendor", "mode": "normal", "programs": [], "options": {}, "env": {}}


class Program(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.dir)
        (self.dir / "out").mkdir()
        shutil.copy(PLUGIN, self.dir / "plugin")

    def run_with(self, status=0, script="", request=REQUEST, **change):
        (self.dir / "build.sh").write_text(f"{script}\nexit {status}\n")
        (self.dir / "request.json").write_text(json.dumps(dict(request, out=str(self.dir / "out"), **change)))
        env = {"PATH": "/usr/bin:/bin", "KOVAL_CTL": str(self.dir / "ctl")}
        done = subprocess.run([sys.executable, "-I", self.dir / "plugin", "build", self.dir / "request.json"], env=env, capture_output=True, text=True)
        answer = self.dir / "out/.koval-answer.json"
        return done.returncode, json.loads(answer.read_text()) if answer.exists() else None

    def given(self, name):
        return (self.dir / "ctl" / name).read_text().split("\0")[:-1]

    def test_the_arguments_are_those_of_the_server(self):
        self.assertGreater(len(SAMPLES), 50)
        for sample in SAMPLES:
            self.assertEqual(self.run_with(request=sample["request"]), (0, {"protocol": 0, "status": "done"}))
            self.assertEqual((self.given("args"), self.given("collect")), (sample["args"], sample["collect"]))
            self.assertEqual(self.given("env"), [f"{k}={v}" for k, v in sorted(sample["request"]["env"].items())])

    def test_values_are_data(self):
        self.run_with(env={"X": "a\nb $(id)"}, package="$(id)", target="a b")
        self.assertEqual(self.given("env"), ["X=a\nb $(id)"])
        self.assertEqual(self.given("args")[2:6], ["-p", "$(id)", "--target", "a b"])

    def test_how_a_build_ended(self):
        for status, words in ((1, "status {status}"), (3, "no program"), (4, "lacks a tool"), (101, "cargo could not")):
            code, answer = self.run_with(status)
            self.assertEqual((code, answer["status"]), (1, "failed"))
            self.assertIn(words, answer["message"]["text"])

    def test_an_answer_of_the_project_is_not_kept(self):
        code, answer = self.run_with(1, script=f"ln -s /etc/passwd {self.dir}/out/.koval-answer.json")
        self.assertEqual((code, answer["status"]), (1, "failed"))

    def test_what_is_not_understood(self):
        for change in ({"protocol": 1}, {"command": "scan"}, {"detected": "Makefile"}, {"src": "/etc"}, {"source_dir": "code"},
                       {"options": {"other": ["x"]}}, {"env": {"A": 1}}, {"env": {"A": "x\0y"}}, {"programs": "a"}, {"features": "x"},
                       {"workspace": "yes"}, {"package": "a\0b"}, {"return_only": ["x"]}, {"return_only": "a\0b"}):
            self.assertEqual(self.run_with(**change), (2, None), change)


if __name__ == "__main__":
    unittest.main()
