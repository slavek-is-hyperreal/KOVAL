#!/usr/bin/env python3
"""Test of guard-own-lock.py: made-up reports, no network, no build."""
import importlib.util, os, sys

spec = importlib.util.spec_from_file_location("own", os.path.join(os.path.dirname(os.path.abspath(__file__)), "guard-own-lock.py"))
own = importlib.util.module_from_spec(spec)
spec.loader.exec_module(own)

LINES = '''not json
{"type":"diagnostic","fields":{"advisory":{"id":"RUSTSEC-2026-0560","package":"lettre"},"code":"vulnerability"}}
{"type":"diagnostic","fields":{"code":"duplicate"}}
{"type":"summary","fields":{"advisories":{"errors":1}}}'''
deny, finished = own.of_deny(LINES)
assert (deny, finished) == ({"RUSTSEC-2026-0560": "lettre"}, True)
assert own.of_deny(LINES.rsplit("\n", 1)[0])[1] is False


def report(*ids):
    return {"findings": [{"id": i, "aliases": a} for i, *a in ids]}


assert own.compare(deny, report(("GHSA-x", "RUSTSEC-2026-0560"))) == ({}, [])
missed, only = own.compare(deny, report(("GHSA-y",)))
assert missed == deny and [f["id"] for f in only] == ["GHSA-y"]
print("ok")
sys.exit(0)
