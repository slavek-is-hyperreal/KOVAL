---
title: koval plan, cache sizes and a test in the year 2038
author: Sławek Majcher
date: 2026-12-22
time: 10:00
summary: See what a build would do before running it, pass the target's cache sizes to your code, and run your program with the clock set to 2038.
tags: koval, cli, testing
---

Three additions to KOVAL answer three questions: what will the server do, what does the target's cache look like, and will the program still work later. There is no release yet, and you need your own KOVAL server. Cache sizes and time travel are in the `main` branch; `koval plan` is so far only in `dev`.

## koval plan

`koval plan` is a dry run of a build. It prints what would happen and builds nothing.

```
koval plan https://github.com/you/project \
    --profile hardware.json
```

`hardware.json` is the description that the probe writes on the target machine. The answer shows the exact commit, how the project will be built, every compiler flag with the rule that produced it, whether SWARog may be used, and whether the result is already in the cache. The server fetches the source but runs no code from the project. It warns when the source already shows that the build would fail. Other errors appear only in a real build. Add `--json` to get the same as data for scripts.

## Cache sizes as constants

Code that processes data in blocks has to pick a block size. With this in `koval.toml`, KOVAL passes the target's cache sizes to the build:

```
[cache]
defines = true
```

C and C++ get macros such as `CACHEPARAMS_L2_BYTES`, Rust gets environment variables with the same names. A value that the probe does not know is left out, so the code needs its own default. It is off unless you turn it on, a Makefile that overwrites `CFLAGS` loses the macros, and on processors with mixed core types only the first core is read. The names follow [CACHEPARAMS](/cacheparams/), a draft convention that other build tools can use too. How much a program gains depends on the program; no figure is claimed here.

## Time travel

A signed 32-bit time counter overflows on 19 January 2038. KOVAL can run a program built by it with the virtual machine's clock set to that moment:

```
[time_travel]
run = ["mytool", "--self-test"]
at = ["y2038", "y2038-after"]
```

The program runs once at the real time and once for each chosen instant. `y2038` starts 7 seconds before the overflow and `y2038-after` starts after it. If it passes today and fails then, the build fails with the code `KV-B0007`, or only warns if you set `on_failure = "warn"`.

The important condition: passing means exit status 0. The program has to check something that depends on the time. A program that only prints its version passes in every year. Other presets cover 2036 (the NTP time format) and 2106 (unsigned 32-bit seconds).

Details are in the documentation of [the command line](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/docs/cli.md) and of [koval.toml](https://github.com/slavek-is-hyperreal/KOVAL/blob/4faacba/docs/koval-toml.md).
