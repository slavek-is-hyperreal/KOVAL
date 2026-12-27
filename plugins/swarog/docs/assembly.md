# Assembly files

The compiler pass sees LLVM IR, so `.s` and `.S` files are out of its reach. `swarog-as` is
SWARog for them: an assembler with the command line of GNU `as` that replaces single x86
instructions the target CPU lacks. Every other instruction, every label and every byte of data
stays. The host's scan of the finished binary decides as before; nothing here relaxes it.

| Group | Instructions | State |
|---|---|---|
| BMI1 | `andn bextr blsi blsmsk blsr tzcnt` | replaced |
| BMI2 | `bzhi mulx pdep pext rorx sarx shlx shrx` | replaced |
| LZCNT, POPCNT, MOVBE | `lzcnt popcnt movbe` | replaced |
| ADX | `adcx adox` | replaced |
| SSE3 | `addsubpd addsubps haddpd haddps hsubpd hsubps lddqu movddup movshdup movsldup` | replaced, target with SSE2 |
| SSSE3 | all on xmm registers: `pshufb palignr phadd* phsub* pmaddubsw pmulhrsw psign* pabs*` | replaced, target with SSE2 |
| SSE4.1 | `blend* pblend* extractps insertps mpsadbw movntdqa packusdw pcmpeqq pextr* pinsr* phminposuw pmax* pmin* pmovsx* pmovzx* pmuldq pmulld ptest round*` | replaced, target with SSE2 |
| SSE4.2 | `crc32 pcmpgtq` | replaced, target with SSE2 |
| `dppd dpps`, `pcmpestr* pcmpistr*`, the forms on mmx registers, AES, PCLMUL, SHA, everything of AVX and AVX-512 | | stay, listed in the report with what they need |
| the same instructions in inline assembly (`asm` in C and C++, `asm!` in Rust) | | blocks of one instruction from a list: by the compiler pass ([below](#inline-assembly)) |

## Which files it reads

Builds with SWARog (`[swarog]` in `koval.toml`), of C and C++ projects and of Rust projects whose
build scripts compile assembly.

**C and C++.** The build image has
`/usr/lib/koval/swarog/as/as`, which is first on `PATH`, and a wrapper around clang
(`bin/swarog-cc`). So these all arrive at `swarog-as`: `.s` and `.S` through the compiler, CMake's
language `ASM`, `gcc` called by name, and `as` in a rule of a Makefile; for 64-bit and 32-bit
targets. Not reached: an assembler called by its full path, and `nasm` and `yasm` (`.asm` files).

**Rust crates.** A build script, usually through the `cc` crate, calls the image's gcc, and gcc calls
`as`. In the Rust image `/usr/lib/koval/swarog/as/as` is first on `PATH`. It is the wrapper of rustc
under another name: it takes the settings from the control disk, drops every `SWAROG_*` variable the
project set, and starts `swarog-as`. So the `.s` and `.S` files of crates are treated as above, for
`x86_64-*` and `i686-*` targets, and so is everything else gcc compiles there:

- C and C++ code of crates goes through `swarog-as` too, as with `gcc` by name below.
- Programs a build script compiles to run them during the build may get replacements too. They are slower, not
  different.
- Not reached: `.S` files compiled by clang (`CC=clang`; clang assembles them itself), an assembler called by
  its full path, and builds of a project that sets `PATH` for its build scripts in `.cargo/config.toml`. The
  scan of the result finds what is left.
- `asm!` and `global_asm!` are compiled by rustc and never come here (see [Inline assembly](#inline-assembly)).

Two calls send more than assembly files through `swarog-as`: `gcc` called by name, because gcc
always uses `as`, and a clang call that names a C file and an assembly file together. What the
compiler wrote for the C files, inline assembly included, is then treated like a file, and the
report names the line of the `asm` where the compiler marks it (gcc does). Nothing should rely on this.

With clang, a file goes through `swarog-as` first. If nothing was replaced, clang assembles the
file itself, so the object is what it was before. The wrapper also looks at the standard input
(`-x assembler -`), at files of arguments (`@file`) and after `--`; if a report cannot be written, the call fails.

## How it works

`swarog-as` is LLVM's own assembler with another end (`asm/Rewrite.h`, an `MCELFStreamer`). LLVM's
parser reads both syntaxes and expands macros, `.rept` and conditions; each finished instruction
then comes to the streamer, which writes it, or the sequence that replaces it. Labels, the size of
jumps, alignment, relocations and unwind information are computed afterwards, by LLVM, for the
longer code.

The file is read twice. The first pass replaces nothing: it finds the places and everything in
the file that depends on the length of the code. The second pass writes. The work is done in a
child process with a limit on time (120 seconds) and memory (4 GiB). If there is nothing to
replace, or the file or an option is not understood, or the child ends badly, the ordinary
assembler runs with the original arguments, and the report says why.

A replacement (`asm/Sequences.inc`) has this frame:

```text
lea   -(128 + slots)(%rsp), %rsp     over the red zone (32-bit code has none)
mov   scratch registers, slots
pushf
...   read the operands, compute, put the new flags into the saved ones, write the result
popf
mov   slots, scratch registers; every word used is then set to 0
lea   (128 + slots)(%rsp), %rsp
```

The replacements on xmm registers (`asm/Xmm.inc`) are made of SSE2. Many need no register of their own and
then no frame at all; the others save xmm registers in the same way, and the flags only where they change them.

What it promises:

- Only the destination changes, and those flags the SDM defines for the instruction. Flags it
  calls undefined keep their old value.
- A memory operand is read or written once, with the size and the segment it had, before any
  register it uses changes. Relative to the stack pointer it is corrected.
- The 128 bytes below the stack pointer survive (System V ABI for x86-64, section 3.2.2, "The
  Stack Frame"). What is below them is overwritten, as a signal handler may do at any time. Code
  that switches to a stack with no room below it cannot be told apart and would break.
- Where the function has `.cfi` directives, a debugger or an exception finds the caller after every step, and the
  values of the caller's registers: borrowed ones are described while they are on the stack, also when the
  file says that a borrowed register holds the value of another (`.cfi_register`).
- An operand of 16 bytes in memory must be aligned where the instruction asks for it: a wrong address
  faults as before.
- Floating point (`addsub*`, `hadd*`, `hsub*`, `round*`) gives the same bits, NaN included, in every rounding
  mode, with denormals as zero and flushed or not, and raises the same exception flags. This holds while
  exceptions are masked, as they are when a program starts. In a program that turned on traps (`SIGFPE`):
  - `round*` never traps;
  - `addsub*`, `hadd*` and `hsub*` trap when the instruction would, but they are several instructions: the
    handler can be told another exception first (inexact of one half before invalid of the other), and it sees the
    destination already changed and the stack pointer moved. A handler that repairs the operands and goes on
    computes something else. Nobody can see in the file whether traps are on, so this is not reported.
- It is slow: 1 to 60 instructions for one; `pdep`, `pext` and `crc32` are loops of one turn per bit, `pshufb`
  one of 16 turns.

## What is refused

One place stays, with file and line in the report, when

- the instruction writes the stack pointer, or a register the unwinder finds the frame by would be needed;
- raw bytes or a prefix before it may belong to it, or it is itself written as raw bytes;
- the unwind information is written as raw bytes (`.cfi_escape`);
- the section is writable, or holds no code, or the code is for another processor mode than the file;
- it uses memory and its own address is stored in a table: a handler of faults may look for it there;
- the displacement is near 2 GiB.

The whole file stays when its text may depend on the length of its code:

- a number added to a label in code (`jmp a+3`, `. - 5`), a jump to a number, or an address relative to
  `rip` that is not exactly one symbol;
- anything the file chooses by the size of its code (`.if b - a > 16`): both passes must read the same file;
- raw bytes the program runs or may run, when they hold a jump or an address out of themselves, or are no
  instructions. Bytes count as run when the code runs into them or jumps to them, when only labels stand
  between them and code that follows, and when their label is global or a function. A label with
  `.type name, @object` says that they are data;
- an address of code taken by an instruction, unless it is a function or has a name of its own;
- a jump or call through a register, or a `ret` to an address the caller did not put there, together with
  any known address of code: the distance between the entries may be counted by hand. A jump through a table
  in read-only memory (`jmp *table(,%rax,8)`) is accepted, a position-independent table with an addition is not;
- a return address that is changed, or used in any other way than with a distance from exactly the place
  behind its call that the assembler or the linker computes (`lea t-1b(%ebx)`,
  `add $_GLOBAL_OFFSET_TABLE_, %ebx` right after the call);
- `.reloc`, subsections, a short jump that cannot reach (`jrcxz`, `loop`), `.org` relative to code.

For the last two every path through the file is followed (`asm/Returns.inc`), with the stack pointer, the
registers that hold a place on the stack or a return address, and what the functions of the file and the
`__x86.get_pc_thunk.*` of compilers return. Where the stack pointer comes from a place that is not
followed (memory, an unknown alignment), a `ret` counts as unproven and refuses the file only when the
file also holds an address of code.

Not seen: a jump to an address computed in another file, and a return address reached through a pointer
to the stack that is not computed from the stack pointer by constants.

`rep bsr` is reported as `lzcnt`. `rep bsf` is listed under its own name and stays: compilers and authors write
it for processors with and without `tzcnt`; for a source of 0 the two give different results.

## Constant time

Every rule says `constant_time`, and it means: no branch and no address depends on the data. The
only jumps are those of the counted loops of `pdep`, `pext`, `crc32` and `pshufb` (which has no table). It is a weaker claim than the
constant-time checker's of the pass ([guarantees.md](guarantees.md#crypto)): the sequences use
`cmov`, shifts by `cl`, `mul`, `bsf` and `bsr`, whose time is taken not to depend on the data. On
some old processors it does. No timing was measured. `test/asm/check_code.py` checks the machine
code of every form.

**Keys on the stack.** The replaced instruction wrote nothing to memory, and a register that is
saved for a moment may hold a key. So every replacement overwrites each word it used before it
ends; the test looks for anything left. There is no option to turn it off. If a signal arrives in
the middle, the kernel saves all registers on the stack anyway, with or without a replacement.

## Report

One JSON file per assembly file, in the pass's format with the member `assembly`. The server puts
the places into `build_metadata.swarog.guest_report.assembly` (see [api.md](../../../docs/api.md)), into
`koval-swarog.json` beside the program, and into the signed provenance statement. A place is
`replaced` with the rule and the test that compares it with the real instruction, or `refused`
with a reason. The record covers every call of an assembler in the build, also for files that are
not part of the result, such as the probes of a `configure` script. When a build fails, the error names the places that stayed.

The scan accepts `tzcnt` on a CPU without BMI1, because compilers write it as `rep bsf` on purpose
([guarantees.md](guarantees.md#scalar-instructions)). In an assembly file it is known to be written by
hand: it is replaced, and one that could not be is a warning.

## Inline assembly

`asm` in C and C++ and `asm!` in Rust reach the compiler pass as a text with operands. The pass
(`lib/lower/inline.inc`) replaces a block when its whole text is **one instruction** of this list,
in AT&T or Intel syntax, for 64-bit and 32-bit targets:

- `lzcnt tzcnt popcnt blsi blsr blsmsk andn bextr bzhi sarx shlx shrx rorx pdep pext crc32 movbe`;
- on xmm registers (target with SSE2): `pabs* phminposuw pmovsx* pmovzx* pshufb phadd* phsub* pmaddubsw
  pmulhrsw psign* packusdw pcmpeqq pcmpgtq pmaxs* pmaxu* pmins* pminu* pmuldq pmulld palignr pblendw mpsadbw`.

It becomes an intrinsic that a tested rule lowers, or plain IR. The compiler then keeps flags, red zone
and unwind information right by itself, and the code is as fast as a lowered intrinsic.

LLVM's manual ("Inline Assembler Expressions") says that correctness must rest on the constraints of a
block and not on its text, because a program may change its code later. SWARog reads the text all the
same. So a block of more than the one instruction (a label for such a change is more) stays, and all the
constraints promise is kept: the operands and the result go through empty blocks with the same side effect,
memory clobber and memory effects. The optimizer knows no more about the value than before.

**What stays,** with the reason in the report:

- two instructions or more, a label, a comment, a register or an address with an offset written in the text;
- a flag as result (`=@ccc`), more than one result, constraints with alternatives, operands the text does not use;
- a width that is not certain. The text decides what the instruction reads: `{0}` of a `u32` in Rust is a
  64-bit register whose upper half is undefined, so it is refused; `{0:e}` is right;
- `mulx`, `adcx`, `adox` (a register or a flag the text does not name), `ptest` (only flags), floating point (rounding
  mode and exceptions are not visible there), an xmm operand in memory (its alignment check would be lost);
- everything of AVX and later, and `global_asm!` and `asm` outside functions.

Whether the target lacks an instruction is told by its name, the width of its operands and what only an
AVX-512 encoding has. Raw bytes (`.byte`, `.long`) and names that are not written out are listed as
`not read`, with a warning: hand-written `tzcnt` in such bytes gives a wrong result for 0 that the scan
cannot see. A name that SWARog's tables do not know is not listed; the scan sees it.

The compiler assembles what stays, as before, and the host's scan of the finished program decides.

**Constant time.** The report says `constant_time` for each replaced block: no branch and no address
depends on the data. Checked in the machine code of every form, alone and in a loop, as LLVM 18, 19 and 23
make it for the targets of the test; another surrounding was not looked at, and the compiler gives no
promise. It is **not** so for `pdep`, `pext` (a loop
over the bits of the mask) and `crc32` (a table). The sequences for assembly files are; a program
that needs that can put the instruction into a `.S` file.

**Place.** The line is known when the program is built with debug information (`-g1` is enough; the front end's own
mark, `!srcloc`, can be read by the front end only). Otherwise the report has file, function and text.

## Tests

`GROUPS_RUN=asm test/run-tests.sh`:

- Every rule in every size and operand form (44687 and 8710 forms in 64-bit code, 12715 and 6550 in 32-bit),
  8 inputs each, beside the real instruction: all registers, the flags, the memory, the red zone; for the second
  group also xmm registers and MXCSR, and operands that end where the mapped memory ends. The real one runs under
  Intel SDE, and on the processor itself when it has all of them. `test/asm/checksum.txt` holds the
  results, so that a machine without either still checks the replacements.
- Intel SDE 10.17 keeps the upper half of the destination of `adcx` and `adox` with 32-bit operands. The
  SDM clears it (volume 1, 3.4.1.1), and so does the replacement. The test accepts exactly this difference
  under SDE and counts it. On a real processor (AMD EPYC 9004, 25 December 2026) all forms are equal
  without any exception.
- `test_asm.py`: what is replaced, refused and reported, hostile files, the compiler wrapper.
- `unwind.c`: one instruction at a time, a signal handler looks for the caller.
- Mutations 220 to 326.

`GROUPS_RUN=inline test/run-tests.sh`, for inline assembly:

- 531 and 523 forms in 64-bit code (AT&T, Intel), 382 and 376 in 32-bit code: registers, memory, tied and named
  operands, wider variables, `volatile`; 200 inputs each beside the real instruction, for targets from
  x86-64 to Ivy Bridge, with and without optimization. `test/inline/checksum.txt` holds the results.
- `test_inline.py`: what is replaced, refused and reported, for blocks as clang and rustc write them.
- Mutations 330 to 341.
