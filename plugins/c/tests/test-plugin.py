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
import time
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

    def run_with(self, status=0, script="", before=(), **change):
        (self.dir / "build.sh").write_text(f"{script}\nexit {status}\n")
        request = dict(REQUEST, out=str(self.dir / "out"), **change)
        (self.dir / "request.json").write_text(json.dumps(request))
        env = {"PATH": "/usr/bin:/bin", "KOVAL_CTL": str(self.dir / "ctl")}
        done = subprocess.run([*before, sys.executable, "-I", self.dir / "plugin", "build", self.dir / "request.json"], env=env, capture_output=True, text=True)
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
        self.assertEqual(self.run_with(detected="meson.build", options={"meson_args": ["-Da=1"]})[0], 0)
        self.assertEqual(self.given("args"), ["meson", "-Da=1"])

    def test_how_a_build_ended(self):
        for status, words in ((1, "status {status}"), (3, "no program"), (4, "lacks a tool")):
            code, answer = self.run_with(status)
            self.assertEqual((code, answer["status"]), (1, "failed"))
            self.assertIn(words, answer["message"]["text"])

    def test_an_answer_of_the_project_is_not_kept(self):
        code, answer = self.run_with(1, script=f"ln -s /etc/passwd {self.dir}/out/.koval-answer.json")
        self.assertEqual((code, answer["status"]), (1, "failed"))

    def test_nothing_of_the_project_is_in_the_way_of_the_answer(self):
        out = self.dir / "out"
        for script in (f"mkdir -p {out}/.koval-answer.json/x", f"mkfifo {out}/.koval-answer.json", f"rm -r {out}", f"mv {out} {out}2; ln -s {out}2 {out}"):
            for status, ended in ((0, "done"), (1, "failed")):
                self.setUp()
                out2 = self.dir / "out"
                code, answer = self.run_with(status, script=script.replace(str(out), str(out2)))
                self.assertEqual((code, answer["status"]), (status, ended), script)
                self.assertFalse(out2.is_symlink())

    def test_nothing_of_the_build_goes_on_after_it(self):
        root = ["unshare", "--user", "--map-root-user"]
        if subprocess.run([*root, "unshare", "--pid", "--fork", "--mount-proc", "true"], capture_output=True).returncode:
            self.skipTest("no user namespaces here")
        mark = self.dir / "goes-on"
        script = f"(for i in $(seq 100); do echo {{}} > {self.dir}/out/.koval-answer.json; date +%s%N > {mark}; sleep 0.02; done) > /dev/null 2>&1 &\nsleep 0.3"
        self.assertEqual(self.run_with(1, script=script, before=root)[1]["status"], "failed")
        last = mark.read_text()
        time.sleep(0.3)
        self.assertEqual(mark.read_text(), last)

    def test_what_is_not_understood(self):
        for change in ({"protocol": 1}, {"command": "scan"}, {"detected": "Cargo.toml"}, {"src": "/etc"}, {"options": {"other": ["x"]}},
                       {"env": {"A": 1}}, {"env": {"A": "x\0y"}}, {"programs": "a"}, {"options": {"make_args": "x"}}):
            self.assertEqual(self.run_with(**change), (2, None), change)


if __name__ == "__main__":
    unittest.main()
