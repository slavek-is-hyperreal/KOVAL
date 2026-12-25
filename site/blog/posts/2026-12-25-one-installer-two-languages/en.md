---
title: A wizard, two languages and a disagreement with Intel's emulator
author: Sławek Majcher
date: 2026-12-25
time: 06:10
summary: Three days of KOVAL and SWARog: a guided installation, signatures checked on download, a real Xeon that disagrees with the emulator, and a rebuild around plugins.
tags: koval, swarog, status
---

There is no `v0.1.0` release yet. What the first two parts describe is in the `main` branch. The rebuild in the last part is still being made.

## What is new

- **An installation wizard.** It leads through setting up a server step by step and creates the first account with a second factor.
- **Polish and English.** The `koval` program, the installer and the program that examines a computer speak both languages. The `--json` output, which other programs read, has one form.
- **Signatures checked on download.** `koval` compares the checksum and the signature of the program it downloads. A signing key can also be revoked.
- **A scan of every x86 result.** The server checks whether the finished program contains instructions that the target CPU does not know. If something could not be checked, it says so.
- **Restarting the server.** Jobs waiting in the queue survive it, and interrupted ones end with a clear message.
- **More AVX-512 in SWARog.** New are reads and writes of scattered data (gather and scatter), fused multiply-add with different rounding modes, and the BF16 instructions.

## The emulator says one thing, the processor another

SWARog's replacements are compared with the Intel SDE emulator every night. As of today this comparison must also pass before the `main` branch moves.

For 16-bit floats (FP16), though, the emulator turned out to be the wrong reference. The case is zero times infinity plus a NaN, the value that means "not a number". A real Xeon returns the NaN that was being added. SDE 10.17 returns its default NaN. The report is on [Intel's forum](https://community.intel.com/t/xeon-avx512-fp16-0-infinity-nan-in-vfmadd-ph-sh-returns-the-addends-nan-but-intel-sde-10-17-returns-the-default-nan/147080/1), with no answer so far.

It is a rare case, but the lesson is general. Whenever it can, SDE hands instructions to the real processor, so the same test can give another result on another computer. When the emulator and the processor differ, the processor decides.

## In progress

KOVAL is being split into a small core that everybody has to trust, and plugins. Rust, C and C++, SWARog and the instruction check are meant to be plugins just like those written by somebody else. Each will be signed.

Signing in changes too. It is meant to work with any OpenID Connect provider, not only Keycloak. Roles will be set in one file. Dangerous administrator actions will be confirmed by a separate factor of KOVAL's own, independent of the provider.

Tests of whole builds in virtual machines on GitHub are coming as well. They ran for the first time today and are not green yet.

There is no release date. The plan is on the [roadmap](/roadmap/), and the code is in the [repository](https://github.com/slavek-is-hyperreal/KOVAL).
