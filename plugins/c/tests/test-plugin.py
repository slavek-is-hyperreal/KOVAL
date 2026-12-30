#!/usr/bin/env python3
"""The program of the plugin without a machine: a build.sh in place of the real one notes what it was given.

    python3 -I plugins/c/tests/test-plugin.py
"""
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

PLUGIN = Path(__file__).resolve().parent.parent / "plugin"
REQUEST = {"protocol": 0, "command": "build", "src": "/run/in/src", "detected": "configure", "out": "", "meta": "/run/in/meta",
           "mode": "normal", "programs": [], "options": {}, "env": {}}


class Program(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.dir)
        (self.dir / "out").mkdir()
        shutil.copy(PLUGIN, self.dir / "plugin")

    def run_with(self, status=0, script="", **change):
        (self.dir / "build.sh").write_text(f"{script}\nexit {status}\n")
        request = dict(REQUEST, out=str(self.dir / "out"), **change)
        (self.dir / "request.json").write_text(json.dumps(request))
        env = {"PATH": "/usr/bin:/bin", "KOVAL_CTL": str(self.dir / "ctl")}
        done = subprocess.run([sys.executable, "-I", self.dir / "plugin", "build", self.dir / "request.json"], env=env, capture_output=True, text=True)
        answer = self.dir / "out/.koval-answer.json"
        return done.returncode, json.loads(answer.read_text()) if answer.exists() else None

    def given(self, name):
        return (self.dir / "ctl" / name).read_text().split("\0")[:-1]

    def test_every_part_of_the_request_arrives(self):
        ended = self.run_with(source_dir="code", fetched="/run/in/fetched", programs=["a", "b"], env={"CFLAGS": "-O2 -mavx", "X": "a\nb"},
                              options={"configure_args": ["--x=$(id)"], "make_args": ["V=1", "all"]})
        self.assertEqual(ended, (0, {"protocol": 0, "status": "done"}))
        self.assertEqual(self.given("args"), ["autotools", "--x=$(id)", "--koval-make--", "V=1", "all"])
        self.assertEqual(self.given("collect"), ["single", "a,b", ""])
        self.assertEqual(self.given("env"), ["CFLAGS=-O2 -mavx", "KOVAL_FETCHED_DIR=/run/in/fetched", "KOVAL_SOURCE_DIR=code", "X=a\nb"])
        self.assertEqual(self.run_with(detected="CMakeLists.txt", options={"cmake_args": ["-DA=1"]})[0], 0)
        self.assertEqual((self.given("args"), self.given("collect")), (["cmake", "-DA=1"], ["multi", "", ""]))

    def test_how_a_build_ended(self):
        for status, words in ((1, "status {status}"), (3, "no program"), (4, "lacks a tool")):
            code, answer = self.run_with(status)
            self.assertEqual((code, answer["status"]), (1, "failed"))
            self.assertIn(words, answer["message"]["text"])

    def test_an_answer_of_the_project_is_not_kept(self):
        code, answer = self.run_with(1, script=f"ln -s /etc/passwd {self.dir}/out/.koval-answer.json")
        self.assertEqual((code, answer["status"]), (1, "failed"))

    def test_what_is_not_understood(self):
        for change in ({"protocol": 1}, {"command": "scan"}, {"detected": "Cargo.toml"}, {"src": "/etc"}, {"options": {"other": ["x"]}},
                       {"env": {"A": 1}}, {"env": {"A": "x\0y"}}, {"programs": "a"}, {"options": {"make_args": "x"}}):
            self.assertEqual(self.run_with(**change), (2, None), change)


if __name__ == "__main__":
    unittest.main()
