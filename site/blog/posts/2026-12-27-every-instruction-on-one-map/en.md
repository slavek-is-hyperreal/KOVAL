---
title: 2,046 instructions on one map
author: Sławek Majcher
date: 2026-12-27
time: 04:07
summary: KOVAL's new site shows every x86 instruction since 1978 and says whether an old computer can use it. Also when the answer is "no" or "nobody knows".
tags: koval, swarog, x86
---

"Will it work on my computer?" The question is simple, and the answer is usually "it depends". KOVAL's new site tries to say on what.

## From 1978 to tomorrow

PC processors have been learning new instructions since 1978. Intel's catalogue knows 2,046 of them today. The oldest ones are understood by every PC. 228 are only announced, and no processor on sale has them yet.

All of them are now on [one map](/compat/instructions/). Beside each one stands what happens to it on five kinds of processor, from the Pentium M of 2003 to the Haswell of 2013:

- the processor knows it itself,
- SWARog, KOVAL's plugin for the compiler, puts a few older ones in its place,
- it cannot be done, and why.

You can walk through the map in the order in which it grew, or [search from A to Z](/compat/instructions/a-z/).

## Why not 100%

On a Core 2 of 2006 a program in C can use 1,362 of these 2,046 instructions. That is two thirds, and it sounds poor.

But no call that we measured, in any language, asks for 857 of them. Some are for the operating system, some are only announced, some are chosen by the compiler itself. So there is a second number: of the functions that a program in C can call on this processor, 87% build. Both numbers are true. They answer different questions.

## "Works" and "surely works"

That a program builds does not mean yet that it calculates correctly. So the replacement and the real instruction get the same numbers: zeros, infinities, extreme values and random ones. Then we compare every bit.

"Sure" means that the processor knows the instruction itself, or that the result of the replacement was the same. Where nobody has compared it reliably yet, the site says so. It is a test, not a proof: not every number can be tried. [How we measure, step by step](/compat/how/).

## What else is new

- **A look made of paper cut-outs**, and Regi: a tired processor that got new teeth from SWARog.
- **Question marks** beside difficult words. You do not have to know what a compiler is to read on. All the explanations are also in the [list of words](/words/).
- **20 popular programs**: 12 build as they are, 3 need options and 5 do not build yet. Each has its [reason](/compat/#projects).

There is still no release. What works and what is being built is on the [roadmap](/roadmap/).
