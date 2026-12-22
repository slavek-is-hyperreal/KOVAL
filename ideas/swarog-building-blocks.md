# Idea: building blocks of SWARog

Status: idea and a first measurement (owner, 2026-12-22). Not planned yet.

Most x86 operations seem to be composed of a small number of basic ones: move, select, compare, logic, add, shift, resize.
If every instruction is described in such blocks, one description can serve as the exact definition, as a source of tests and
as the left side of a proof that a replacement is equal for every input.

## Two levels, never mixed (owner's decision)

| Level | Says | Judged by |
|---|---|---|
| **Description** in blocks | what the instruction computes | simplicity, so that it can be proved |
| **Replacement** | how a given CPU computes it | speed; it may use any instruction the CPU has |

The blocks are for theoretical analysis and, possibly, for finding shorter replacements. They never replace a faster lowering
that exists. (Written in general operations, `pmaddwd` was once split by LLVM into slower pieces.)

## First measurement (2026-12-22)

3687 C functions that SWARog or LLVM replaces for any x86-64 CPU (LLVM 19, after `-O2`), counted in LLVM operations; loads,
stores and control flow are not counted:

| Share of the functions | Operations needed | In families |
|---|---|---|
| 50% | 11 | 5 |
| 75% | 31 | 22 |
| 90% | 48 | 36 |
| 100% | 104 | 92 |

The set was chosen greedily, so the numbers are upper bounds. It is not minimal: minimum, absolute value, saturation, rotation
and counting zeros are themselves composed of others.

## Open questions

1. How small does the set get when composed operations are taken apart, and how long do the descriptions become?
2. Can a solver prove today's replacements equal to such descriptions? First experiment: 20 integer lowerings, Z3, a time limit
   per proof.
3. Does a search over short instruction sequences, checked against the description, find anything shorter than what we have?
   The number of micro-operations that real CPUs need (uops.info) shows where there is room.

Earlier study: e-graphs are not the tool for discovering replacements; synthesis with proofs is the better candidate.
