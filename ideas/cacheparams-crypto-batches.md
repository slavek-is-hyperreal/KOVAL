# CACHEPARAMS for bulk encryption

Status: idea, nothing is implemented or measured. Origin: the owner's question whether the cache measurement can help the SM4 lowering of SWARog.

## Idea

A program that encrypts a large file works in batches. The best batch depends on the processor: the input, the output and the round keys should stay in the first or second cache level while a batch is processed, and with several threads each one needs its own share of the shared level. CACHEPARAMS already gives a program the cache sizes of the target processor, so the batch size can follow them instead of a constant.

## What it may use, and what it may not

- The batch size may depend on the processor and on the length of the message. Both are public.
- It must never depend on the key or on the data.
- It is not a protection. Measured cache times do not make a table in memory safe: another program can evict its lines, and a measurement says nothing about another processor or another load. The S-box stays in registers or is computed.

## Smallest test

1. One cipher whose blocks are independent (SM4 or AES in counter mode), one file of 1 GB, one thread.
2. Batches of 4 KiB, 16 KiB, half of L1, half of L2 and 1 MiB, on two processors with different caches.
3. Compare the best batch with the one that CACHEPARAMS would choose, and with a fixed 16 KiB.

Worth doing only if the chosen batch beats the fixed one by at least 5% on one of the processors. Encryption is often limited by computation rather than by memory, above all where an instruction is replaced by a longer sequence, so the expected gain is small.

## Order

After CP3 (loops) and the fast constant-time SM4. No dependency for other work.
