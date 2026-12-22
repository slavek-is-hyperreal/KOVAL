---
title: Packed data as a bigger cache: what the measurement said
author: Sławek Majcher
date: 2026-12-22
time: 11:00
summary: Storing numbers in fewer bits lets more of them fit in the cache. It helps in some cases, and ordinary loop tiling gives much of the same effect.
tags: performance, cache, research
---

Many programs keep small numbers in 32-bit integers. Stored in 8, 10 or 16 bits, plus a common base for each block of 1024 values, two to four times as many of them fit in the same cache. The question was whether this makes computation faster. This is an experiment: KOVAL and SWARog contain no code for it. The idea itself is old; database research described it in 2006, and projects such as FastLanes have measured it since.

## Setup

One Intel i5-3450 (32 KB L1, 256 KB L2, 6 MB L3), sums and dot products on generated data that always fits its width. Every result was compared with the result on unpacked data, and none differed.

## What helped

Computing directly on the narrow values, in one pass over data in L3 or in RAM, was 1.55 to 4.3 times faster than the faster unpacked version. The multi-thread figures in RAM look better than they are, because the unpacked code slows down with four threads.

The other variant, unpacking to 32 bits and keeping the old arithmetic, would be easier to use. In L3 it was mostly slower than the faster unpacked version: 0.3 to 0.84 times its speed. Against the same 32-bit arithmetic on unpacked data it reached 1.07 at best. In RAM it was 1.88 to 3.4 times faster with four threads, and mixed with one thread: 0.76 to 1.86.

## Loop tiling

Tiling means working on one piece that fits the cache, for several passes, before moving on. It needs no packing. The table shows the first variant, computing directly on narrow values, with 12 MB of raw data, 16 passes, 3 threads, AVX.

| Width | Loop cannot be tiled | Against tiled unpacked data |
|---|---|---|
| 8 bit | 8.9 times faster | 3.3 times faster |
| 10 bit | 3.6 times faster | 1.17 times faster |
| 16 bit | 4.4 times faster | 2.05 times faster |

So the large numbers apply to loops that cannot be tiled, for example when each pass needs the previous one. Against tiled data, much of the advantage disappears. What remains for 8 and 16 bits comes from narrower arithmetic and fewer bytes to move.

## The threshold

Before the measurement, the bar for "worth doing" was set at 1.3 times. After seeing the results, it was lowered to 1.1 times. That change should be known when reading the verdict. For 10 bits against tiled data the range was 1.06 to 1.23 times with three threads and 1.02 to 1.08 with one, so part of it stays below even the lower bar.

## Where packing loses

- 10-bit packed data already in L1: 0.78 times the speed for sums and 0.87 for dot products.
- A calculation limited by arithmetic, a degree-8 polynomial in L1: 0.90, 0.77 and 0.70 times for 8, 10 and 16 bits.
- Packing costs time: about 1 to 2 ns per value. Data read only once should not be packed while the program runs.

This is one machine and two kernels that suit the method well. A real program still has to show the same.
