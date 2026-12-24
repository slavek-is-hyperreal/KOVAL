---
title: Mom, I want a computer for LLMs
author: Sławek Majcher
date: 2026-12-23
time: 15:55
summary: My mom's laptop from the attic, a 900 MHz processor without SSE3, and a language model. One word every few seconds, but exactly the same text as on a faster computer.
tags: swarog, bitnet, eee-pc
---

"Mom, I want a computer for LLMs!"

"We have a computer for LLMs at home."

The computer for LLMs at home:

![An Eee PC netbook with the program running. On the screen: a 900 MHz Celeron M processor, 989 MB of memory, the sentence "Once upon a time, a small computer" continued by the model, and the measurement: 20 tokens, 7.5 s per token, 2 minutes 51 seconds.](/img/blog/eee-pc-bitnet.jpg)

This computer is an Eee PC. My mom bought it as a light laptop to work on at school. It was weak even for the year it was made, and really only XP ran on it more or less. When web pages started to stutter, it went to a shelf and then into a box in the attic.

The battery died (a miracle that the Li-Ion did not follow the [old Apple ad](https://www.youtube.com/watch?v=lLJtqwNZO84): burn, baby, burn, disco inferno), but it was REPLACEABLE (wink, wink to today's manufacturers), so the computer works. I wanted to use it for something, even just as a Spotify player. I hit a wall: no support, and on top of that Chrome, which needs instructions it does not have to need.

That made me angry. I decided to show that I could run even an LLM on it.

To be fair: the laptop has a 900 MHz Celeron M and 1 GB of memory, and it knows only SSE and SSE2. The program on the screen is Microsoft's bitnet.cpp. Its fast code is written for AVX2, which this processor does not have.

I wrote the start of the sentence: "Once upon a time, a small computer". The model went on: "was given a new purpose".

## How it works

The same fast code built without SWARog stops here at once with an illegal instruction. [SWARog](https://github.com/slavek-is-hyperreal/KOVAL) works during compilation: it replaces each instruction the processor does not know with a sequence of ones it does. The program's source was not changed. The replacements went into 1794 places in the code.

What matters most is that the result stays the same. In two runs of 64 tokens the netbook wrote, byte for byte, what a computer with a Core i5 wrote.

## How fast

Slow. A token is a word or a piece of one.

| Model | File size | Time per token |
|---|---|---|
| Falcon-E 1B | 666 MB | about 7.5 s |
| Falcon-E 1B, faster mode | 666 MB | about 5.2 s |
| BitNet 2B | 1188 MB | about 35 s |

The faster mode rounds twice instead of once, so for some prompts the text comes out different. The last model is larger than the whole memory of this computer, so parts of it are read from the disk again and again. It works too, but only 6 tokens were tried. These are single measurements, not averages of many runs.

What you see in the photo, 20 tokens, took 2 minutes and 51 seconds. It is no good for a conversation.

## What it shows

Apart from the satisfaction, it is also a good test. If code written for new processors gives the same result on hardware without SSE3, the replacements really compute what they should. Each of them is compared with the real instruction, but a whole working program also shows whether all of them fit together.

What it does not prove: that the text will be identical for every prompt. Two were checked on the netbook.

This version was built by hand, not yet by the KOVAL server. The state of the rest is on the [roadmap](/roadmap/).
