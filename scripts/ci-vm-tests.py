#!/usr/bin/env python3
"""The server's tests that need a microVM, in groups for separate runners. A skip is a failure.

    python3 -I scripts/ci-vm-tests.py check          every test gated by KOVAL_TEST_FC is in exactly one group
    python3 -I scripts/ci-vm-tests.py run GROUP      run one group; fails on a skip or a wrong number of tests

The environment (KOVAL_FC_KERNEL, KOVAL_FC_ROOTFS, KOVAL_FC_ROOTFS_C, KOVAL_FC_BIN; for swarog-plugin also
KOVAL_TEST_PLAIN_ROOTFS and KOVAL_TEST_PLAIN_ROOTFS_C, images without SWARog) is set by the caller.
"""
import argparse
import hashlib
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

SOURCES = "core/server/src"
WORKFLOW = ".github/workflows/vm-tests.yml"
GROUPS = {
    "sandbox": ["test_direct_vm_builds_hello_world", "test_direct_vm_live_log_and_cancel"],
    "rust": ["test_build_in_vm_with_vendored_dependency", "test_default_hardware_rules_emit_avx_not_avx2_in_vm",
             "test_build_rust_swarog_in_vm"],
    "rust-plugin": ["a_real_vm_builds_rust_with_a_plugin", "the_plugin_builds_the_same_programs_as_the_server_in_vm",
                    "test_build_rust_assembly_in_vm"],
    "c": ["test_build_c_fixtures_in_vm", "a_real_vm_builds_with_the_image_of_a_plugin", "a_real_vm_builds_a_language_that_the_server_does_not_know", "a_real_vm_ends_what_the_project_left_running", "test_build_c_i686_in_vm", "test_cache_defines_reach_c_build_in_vm"],
    "c-more": ["test_time_travel_c_in_vm", "a_project_in_a_directory_with_its_own_run_path_in_vm", "test_ext_link_c_in_vm", "test_build_c_swarog_in_vm", "test_build_fp16_and_amx_in_vm",
               "every_build_system_finds_a_fetched_source_in_vm"],
    "swarog-plugin": ["a_real_vm_gives_the_same_with_the_plugin_as_with_the_image"],
    "blocks": ["a_real_vm_builds_with_a_block", "a_real_vm_builds_rust_with_a_block", "a_real_vm_keeps_a_block_as_it_is"],
    "scanner": ["a_real_scanner_finds_the_same_as_the_server", "a_real_vm_has_the_disk_of_the_pass"],
}
# Not in the matrix: it needs images of its own.
OWN_JOB = {"swarog-plugin"}
# Here the program of the plugins builds, not the server's own scripts: so both ways are tried.
BY_THE_PLUGIN = {"c-more", "rust-plugin"}


def gated(root):
    """Names of the test functions whose body reads KOVAL_TEST_FC."""
    found = set()
    for path in sorted((root / SOURCES).rglob("*.rs")):
        name = None
        is_test = False
        for line in path.read_text(encoding="utf-8").splitlines():
            if re.match(r"\s*#\[(tokio::)?test\b", line):
                is_test = True
            m = re.match(r"\s*(?:async )?fn (\w+)", line)
            if m:
                name, is_test = (m[1] if is_test else None), False
            if name and 'var("KOVAL_TEST_FC")' in line:
                found.add(name)
    return found


def check(root):
    listed = [t for g in GROUPS.values() for t in g]
    have = gated(root)
    bad = []
    if not have:
        bad.append("no gated test found at all: the sources moved or the gate changed")
    bad += [f"not in any group: {t}" for t in sorted(have - set(listed))]
    bad += [f"in a group but not a gated test: {t}" for t in sorted(set(listed) - have)]
    bad += [f"in two groups: {t}" for t in sorted({t for t in listed if listed.count(t) > 1})]
    m = re.search(r"^\s+group: \[([^\]]*)\]", (root / WORKFLOW).read_text(), re.M)
    matrix = [x.strip() for x in m[1].split(",")] if m else []
    if sorted(matrix) != sorted(GROUPS.keys() - OWN_JOB):
        bad.append(f"the matrix of {WORKFLOW} is {matrix}, the groups are {sorted(GROUPS.keys() - OWN_JOB)}")
    bad += [f"no job of {WORKFLOW} runs {g}" for g in OWN_JOB if f"ci-vm-tests.py run {g}" not in (root / WORKFLOW).read_text()]
    print("\n".join(bad) or f"{len(have)} gated tests in {len(GROUPS)} groups")
    return 1 if bad else 0


def package(root, env, plugin, images):
    """The plugin as its build.sh makes it out of these images, signed with keys made here; its place goes into env."""
    work = Path(tempfile.mkdtemp(prefix=f"koval-{plugin}-"))
    keys = work / "keys"
    koval = Path(env.get("CARGO_TARGET_DIR") or root / "target") / "debug/koval"
    given = []
    for option, digest_option, image in images:
        with open(image, "rb") as f:
            given += [option, image, digest_option, hashlib.file_digest(f, "sha256").hexdigest()]
    steps = [
        ["cargo", "build", "--locked", "-p", "koval-cli"],
        [koval, "plugin", "keygen", "--publisher", "ci", "--name", "CI", "--keys", keys],
        [root / "plugins" / plugin / "build.sh", *given, "--publisher", keys / "publisher.json", "--koval", koval, "--output", work],
    ]
    for step in steps:
        subprocess.run(step, cwd=root, check=True)
    made, = work.glob(f"{plugin}-*.kovalplugin-unsigned")
    subprocess.run([koval, "plugin", "sign", made, "--keys", keys, "--output", work], cwd=root, check=True)
    env[f"KOVAL_TEST_{plugin.upper()}_PACKAGE"] = str(made).removesuffix("-unsigned")
    env[f"KOVAL_TEST_{plugin.upper()}_PUBLISHER"] = str(keys / "publisher.json")


def run(root, group):
    names = GROUPS[group]
    env = dict(os.environ, KOVAL_TEST_FC="1", KOVAL_TEST_NETWORK="1")
    if group in BY_THE_PLUGIN:
        env["KOVAL_TEST_C_ENTRY"] = env["KOVAL_TEST_RUST_ENTRY"] = "/koval/plugin"
    if group == "scanner":
        package(root, env, "doctor", [("--base", "--base-sha256", env["KOVAL_FC_ROOTFS_C"])])
    if group == "swarog-plugin":
        package(root, env, "swarog", [("--c-image", "--c-sha256", env["KOVAL_FC_ROOTFS_C"]), ("--rust-image", "--rust-sha256", env["KOVAL_FC_ROOTFS"])])
    cmd = ["cargo", "test", "--locked", "-p", "server", "--", "--test-threads=1", "--nocapture", *names]
    p = subprocess.Popen(cmd, cwd=root, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    skipped, passed = [], 0
    for line in p.stdout:
        sys.stdout.write(line)
        if "skipped:" in line:
            skipped.append(line.strip())
        m = re.match(r"test result: \w+\. (\d+) passed", line)
        passed += int(m[1]) if m else 0
    if p.wait() != 0:
        return p.returncode
    if skipped or passed != len(names):
        print(f"::error::{group}: {passed} passed, {len(names)} expected, {len(skipped)} skipped")
        return 1
    print(f"{group}: {passed} of {len(names)} tests ran in a microVM")
    return 0


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("--root", type=Path, default=Path(__file__).resolve().parent.parent)
    p.add_argument("what", choices=["check", "run"])
    p.add_argument("group", nargs="?", choices=sorted(GROUPS))
    a = p.parse_args()
    if a.what == "run" and not a.group:
        p.error("run needs a group")
    sys.exit(check(a.root) if a.what == "check" else run(a.root, a.group))


if __name__ == "__main__":
    main()
