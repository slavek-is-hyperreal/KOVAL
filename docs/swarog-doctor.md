# `swarog doctor`

Finds every instruction a target CPU cannot run in a binary and in its whole
shared-library closure, says where it is (file, function, DWARF file:line),
classifies it with SWARog's rule files, says whether it sits behind a CPUID
guard, and gives the advice as data. Mechanical, no AI inside. Design and
background: [ideas/swarog-doctor.md](../ideas/swarog-doctor.md); roadmap:
"Binary insight for people and agents", item 1.

Status (MVP): binaries and their closure, static analysis only. Not yet: core
files, source or IR input, a confirming run under Intel SDE, `koval doctor`.

```
swarog doctor <binary> --target <cpu | native | profile.json> [--json]
              [--sysroot <dir>] [--library-path <dir>]... [--no-closure] [--verbose]
```

The tool is the `swarog` binary of the `swarog-doctor` crate
(`cargo build -p swarog-doctor`). Its library holds the ISA feature table
that the server's host scan uses too, so both agree on what a target lacks.

A CI check built on it: the GitHub Action [`action/doctor`](../action/doctor/README.md)
(release binaries against a minimum CPU, `fail-on` unguarded / unknown / never).

## Target

- A CPU name as LLVM's `-march` defines it: `x86-64`, `x86-64-v2`,
  `x86-64-v3`, `x86-64-v4`, `core2`, `nehalem`, `westmere`, `sandybridge`,
  `ivybridge`, `haswell`, `broadwell`, `skylake`, `skylake-avx512`. These are
  the CPUs a SWARog build targets (`SWAROG_TARGET_CPU`). LLVM leaves AES out
  of Westmere to Broadwell, so an AES instruction is outside `ivybridge`
  although most Ivy Bridge chips have AES; describe a real machine with its
  profile instead. `rdtscp` and `monitor`, which LLVM does not model, are
  added from `nehalem` and `core2` up. The older names `corei7` (`nehalem`),
  `corei7-avx` (`sandybridge`), `core-avx-i` (`ivybridge`) and `core-avx2`
  (`haswell`) are accepted too.
- `native`: the flags of `/proc/cpuinfo` on this machine.
- A KOVAL hardware profile (a path to an existing file, or a name ending in
  `.json`; [hardware-profile.md](hardware-profile.md)):
  its `cpu.flags`, as the server's scan uses them.

## Library closure

`DT_NEEDED` is followed recursively with glibc's search order: `DT_RPATH`
(only without `DT_RUNPATH`, inherited from the loading objects), then
`--library-path` (where `LD_LIBRARY_PATH` would be; the environment is not
read, so the result does not depend on the shell), then `DT_RUNPATH`, then
the directories of `/etc/ld.so.conf` with its `include` lines (the source of
`ld.so.cache`; the cache file is not read), then the default directories.
`glibc-hwcaps/` directories, `/etc/ld.so.preload` and `DT_AUXILIARY` /
`DT_FILTER` entries are not followed. `$ORIGIN` is expanded; entries with `$LIB` or `$PLATFORM` are skipped and
listed in `closure.skipped_entries`. A candidate of the wrong class or
machine is skipped. The program interpreter (`PT_INTERP`) is part of the
closure. With `--sysroot`, every absolute path is looked up under it,
absolute symbolic links inside it included.

A library that is not found is listed in `closure.unresolved` with the
directories searched; it is never guessed, and the exit code is 1. Libraries
loaded with `dlopen` are not visible to this walk. With `--no-closure` only the
given file is read, and the report says nothing about its libraries.

## What is read, and what is not analysed

The executable bytes are those the program headers load (`PT_LOAD` with the
execute flag), which is what the processor can run; the section headers
describe them. Executable sections are decoded linearly, and decoding starts
again at every known function, so data in code cannot hide the function after
it. A branch into the middle of a decoded instruction is decoded from there
too (those sites are `unknown`, `overlapping_instructions`).

A file is **not fully analysed** when something above cannot be trusted:

- no section headers (stripped with `sstrip` or `objcopy
  --strip-section-headers`, many packers);
- an executable section or segment past the end of the file, or an executable
  section without contents (a separate debug file);
- a section that is not where the program headers load it (the loaded bytes
  are read, not the ones the section shows);
- a direct branch or call from a known function into an executable segment at
  an address that is in no executable section;
- a function symbol or relocation at an impossible address;
- more than 512 loadable segments or 100,000 sections;
- bytes of an executable segment that belong to no section and are not padding;
- the entry point, a function symbol, an unwind entry or an init function in
  an executable segment but in no section marked executable;
- a dynamic table (symbols, relocations) that the section headers do not show;
- truncated or oversized tables (limits: 4 million symbols, 8 million
  relocations; a name longer than 4 KiB is only cut);
- more than 512 MiB (a needed library that large is instead listed as not
  found, exit code 1), a static library;
- bytes that control flow reaches and that do not decode (below).

Such a file is listed with its reasons (`files[].not_analysed` or
`files[].error`), what could be decoded is still reported, **nothing in it is
`guarded`**, and the exit code is 3. Finding nothing in it proves nothing.
Unknown instructions are the one exception to "nothing in it is `guarded`":
the other sites keep their state, and only the proof of the function that
holds such bytes is given up.

### Bytes that do not decode

Code sections often hold bytes that are no instruction: tables of hand-written
assembly (the AES tables in OpenSSL's libcrypto and in Node.js, libgcrypt's),
Go's marker functions. A newer instruction than the decoder knows looks the
same, so the doctor asks whether control flow gets there. It walks from every
known function, the entry point and the init functions, along fall-through and
direct branches; `ret`, `jmp`, `ud2`, `int3` and `hlt` end a path, and a call
falls through only inside the same known function. Where the walk meets an
indirect jump in a known function (a jump table), every such byte of that
function counts as reached.

- Reached: the file is not fully analysed (`files[].undecodable_reached`, the
  first addresses in `files[].not_analysed`), exit code 3.
- Not reached: data or padding as far as this shows. `files[].undecodable`
  counts them, the text output has a note, exit code unchanged.

The walk keeps at most 1048576 branch targets waiting, far more than a real
program needs. A file that exceeds this is not fully analysed, whatever it holds.

An object file (`.o`) is not linked and has nothing to walk from: any such
bytes in it make it not fully analysed.

Not caught, and only counted in `undecodable`: an unknown instruction in an
exception landing pad of a function without an indirect jump, in code reached
only through an indirect jump or call where no function is known (stripped
files without `.eh_frame`; Go programs without symbols are mostly so), after a
call outside every known function, or after another unknown instruction. There
the note means "not walked", not "shown to be data".

When the sections are missing, the segments are swept as they are, so data in
an executable segment can show up as sites that are not real.

An x32 ELF file, or one for another machine, is not read at all: exit code 2
when it is the file asked about.

An object file (`.o`) is read, but its branches are not relocated: its sites
are listed as `unknown` (`relocatable_object`), or as `unguarded` when the file
has no CPU feature test at all.

## Classification with the rule files

The rules (`plugins/swarog/rules/*.automagicon`, compiled into the tool) are written
per LLVM intrinsic; a binary shows instructions. The doctor therefore maps on
the feature level: for each instruction it takes the set of features the
target lacks (LLVM spelling) and looks at every rule with a `requires`
alternative containing that whole set.

| `swarog` | When |
|---|---|
| `lowerable` | every matching rule is `lower` (optionally with a faster opt-in variant, listed in `opt_in_keys`) |
| `opt_in` | every matching rule is `opt-in`: SWARog lowers only with the key, with a stated semantic change |
| `error` | every matching rule is `error`: no software equivalent (`reasons`) |
| `no_lowering` | every matching rule is `native`: SWARog keeps the instruction and has no lowering |
| `unknown` | no rule names the features (for example `lzcnt`, `popcnt`, `movbe`: LLVM has no intrinsics for them), or the rules disagree |

A binary cannot show whether an instruction came from an intrinsic, from the
compiler's own code generation (a build for the target does not emit it) or
from inline assembly (only blocks of one instruction from a list are replaced). `lowerable` therefore means "SWARog's
rules lower every intrinsic of this feature", not a promise for the exact
site.

`tzcnt` on a target without BMI1 is accepted: it is counted separately
(`tzcnt_on_non_bmi`, as in the server's scan), not in `outside`, and it does not
change the exit code. But it is always said, because the program does not stop
and can compute something else: such a processor ignores the F3 prefix and runs
`bsf`.

- For input 0, `tzcnt` gives the operand size (CF=1, ZF=0); `bsf` leaves the
  destination undefined (ZF=1).
- For other inputs the value is the same, the flags are not: `tzcnt` sets ZF
  when bit 0 of the input is set and clears CF; `bsf` clears ZF and leaves CF
  undefined.
- Why accept it: LLVM and GCC emit these bytes on purpose (`rep bsf`) where 0 is
  handled apart, and a binary cannot show whether somebody meant `tzcnt`.
- It is harmless when 0 never reaches the instruction or is handled apart,
  and ZF and CF are not read after it. Code built for a processor with BMI1
  (`-mbmi`, `-march=haswell`) may rely on either. What to do: check both, or
  choose a target with BMI1.

CPUID tests are not looked at here: a `tzcnt` that runs only after a test for
BMI1 is counted too, and is harmless.

The instructions are defined under TZCNT and BSF in volume 2 of the
[Intel 64 and IA-32 Architectures Software Developer's Manual](https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html).
The text output names the count and the first functions per file and explains
once at the end; `--json` has the same in `notes`. It is common: at
`--target x86-64-v2`, without libraries, 7 of 35 distribution programs and tools
looked at on one machine had it, the two Rust ones among them. With libraries
(the default) it is more common still: that machine's glibc has hundreds, so
even `ls` gets the note.

`prefetchw` in 64-bit code on a target without it is counted separately too
(`prefetchw_as_hint`): it is only a hint. AMD APM volume 3 lists it as supported
whenever long mode is; the Intel SDM (volume 3B, undefined opcodes) says that
`0F 0D` opcodes not otherwise defined behave as NOP, from which we infer the
same for Intel processors that predate the instruction. It is accepted only for a
target with SSSE3 (Core 2 or newer) or AMD's `3dnow`/`3dnowprefetch`. For a plain
x86-64 target, and in 32-bit code, it stays a violation.

## Guard detection

Every site (an instruction the target lacks) gets one state:

- **`guarded`**: proven by the data-flow analysis below: every path to it
  passes a CPUID test of the features it needs. For a function that is called
  through pointers a second proof is tried ("Where an address comes from"); it
  is reported, but it does not count yet, and its sites stay `unknown`.
- **`unguarded`**: the file has no guard mechanism at all: no ifunc symbol,
  no `IRELATIVE` relocation, no `cpuid`/`xgetbv`, no CPU-feature symbol
  (`__cpu_model`, `__cpu_indicator_init`, `std_detect`, glibc's
  `__x86_get_cpu_features`). A caller in another module, or a `dlopen` after
  a check in another module (ggml's CPU backend variants), can still guard
  it, so `unguarded` is a statement about this file only.
- **`unknown`**: everything else, with a `reason`.

A false `guarded` would hide a crash, so every doubt resolves to `unknown`.
The analysis is static; confirm with a run under Intel SDE emulating the
target.

### The proof (x86-64 only)

A site is `guarded` when every path to it, across calls, passes a test that
proves the features it needs. The proof is a data-flow analysis of the machine
code; it needs no symbols for the code and does not look for patterns. 32-bit
code is listed but never proven (`not_x86_64`, or `unguarded` when the file has
no CPU feature test at all).

1. **Facts.** A fact is "this CPU has feature F" or "the operating system
   saves this register state". `cpuid` with a known leaf (and subleaf) and
   `xgetbv` with ecx = 0 are the only sources; the table of bits is
   `plugins/doctor/src/cpu.rs` (Intel SDM vol. 2A, AMD APM vol. 3). Facts never become
   false while a program runs. A feature implies those it extends by
   definition (`avx2` implies `avx`); bits that only happen to come together
   (`avx2` and `fma`, `bmi2`, `lzcnt`) imply nothing.
2. **Values.** For each bit of a value the analysis knows which facts are
   proven when the bit is 1 and when it is 0; for a value that can be one of a
   few numbers, which facts each number proves. Masks, shifts, inversion,
   `setcc`, `cmov`, `sbb`, level numbers and returned values all keep this, in
   registers, stack slots and (for Rust's std) SSE registers.
3. **Paths.** Per function, basic blocks are followed in all directions. A
   branch on such a value adds the facts of the side taken; where paths meet,
   only facts proven on all of them remain (this covers dominance, and more:
   two different guards on two paths also count). Exception landing pads start
   with nothing proven. Small functions that return features, or fill a
   structure with them, are evaluated in the context of each call.
4. **Globals.** A flag in memory is followed only when every access to it is
   visible: it is not exported, no pointer to its object is stored or passed
   to code that is not followed, every function that touches the object can be
   analysed, and the bounds of the object are known (a symbol with a size; in
   a stripped file only when no address before the flag in its section is
   taken). Its value is the join of its initial value and every store in the
   file, so the order of execution does not matter: a flag that `argv`, the
   environment or a `set_flags()` can also set proves nothing. The run-time
   libraries' own objects, libgcc's `__cpu_model` and Rust's `std_detect`
   cache, are recognised without symbols by the layout of what their
   initialiser stores; the meaning of their bits is still derived from that
   code, not from a table.
5. **Calls.** What is proven at a function's entry is what every call and jump
   to it proves. A function that is exported, whose address is taken, or that
   unknown code reaches starts with nothing. Function pointers count when the
   analysis follows them completely: a private pointer that only
   feature-tested code sets (Rust's memchr) is a guard, a table is not. What
   this leaves `unknown` gets the second proof below.
6. **Every other way in.** The calls and jumps that are instructions are not
   all. The file is asked for everything else that could enter a function or
   write a flag, with the same means as in the second proof (its table below
   lists them): words in data at any place, also in the start values of
   thread-local data, in packed relocations, and in 32 bits; offsets, as in
   relative tables of virtual functions; slots of the GOT that are used in
   another way than by a plain load; dynamic symbols of any type and size; the
   code before a function, over padding or after a call that may return; a
   handler of exceptions in a part that the function jumps to; the personality
   routine; bytes that are not decoded for certain. An address counts as gone
   when it leaves what the analysis models: in a vector register, on the stack
   as an argument, as a return address, in a register for the compilers'
   thunks (`-mindirect-branch=thunk`, `-mretpoline`), or turned into another
   number (a marked pointer). Such a way to the start of a function means that
   nothing is proven there. One that leads behind the start can skip the
   function's own tests: then nothing in that function is proven, and a flag
   that it sets or reads is not followed.
7. **Second returns.** After `setjmp`, `vfork` and their like, and after any
   function that reads its own return address, nothing that was known of the
   stack and the registers is kept.

`evidence` names the facts, the branches that establish them, and the calls in
between. For AVX and AVX-512 code `os_support_checked` says whether the test
includes the operating system's support (XGETBV; AVX-512 needs five state
bits, AVX two).

A function is not analysed when an indirect jump cannot be bounded: a jump
table whose entries leave the function, or whose end is not certain. A jump
through a value the analysis lost is taken to go to every target of every jump
table the function refers to, or to another function.

### Other ways code is reached

| Way | What the analysis does |
|---|---|
| `.init_array`, `.fini_array`, constructors | a function named there is `address_taken`: a guarded call elsewhere does not count |
| entry point, `DT_INIT`, `DT_FINI` | entered with nothing proven |
| PLT, GOT, `IRELATIVE` | calls through a slot go to what it holds; a slot filled by a resolver is followed through the resolver |
| jump tables, tail calls, `.cold` parts | followed; a table that cannot be bounded makes the function `not_analysable` |
| AVX state without `XGETBV` | finding `missing_os_check` |
| a branch into the middle of an instruction | both decodings are listed; the hidden one is `overlapping_instructions` |
| static and static-pie, stripped files | as other files; stripped fixed-address files have the misses listed below |
| 32-bit code, object files | listed, never proven (a 32-bit C/C++ build then needs SWARog, or the project's run-time dispatch turned off) |
| static libraries | `not_analysed` |

### Ifunc resolvers

`ifunc` and `target_clones` implementations are called through a pointer that
a resolver returns at load time (`STT_GNU_IFUNC` symbols and `IRELATIVE`
relocations name the resolvers). The resolver is analysed like any function,
and each implementation it returns counts as a call made with **what is proven
on the paths that return it** (`evidence.kind = "ifunc"`). So:

- a resolver that tests SSE4.2 and returns AVX2 code proves nothing about
  AVX2 (`other_feature_tested`, finding `wrong_feature_test`);
- an implementation returned on two paths needs the test on both;
- one that is also called directly, exported, or stored in a pointer is
  `guarded` only if those ways prove the features too;
- if the resolver's result cannot be followed (read from a table, stored
  first), every function whose address it takes is `unknown`
  (`ifunc_not_followed`);
- a resolver that takes the CPU features from another module, as glibc's
  `libc` and `libm` do (`_rtld_global_ro`, filled by the dynamic loader),
  proves nothing here: `no_feature_test` or `unguarded_call`.

GCC and Clang `target_clones` use `__cpu_model`, filled by libgcc's or
compiler-rt's `__cpu_indicator_init` in the same file, and are proven,
stripped files included (except as noted below for stripped fixed-address
files). Clones for an `arch=` level that tests the CPU's model or type rather
than features are not.

### Where an address comes from

Many programs ask the processor once and write the addresses of functions into
a structure, often on the heap. No analysis of this kind can follow such a
pointer. The second proof does not try: it asks where the address can come
from (`evidence.kind = "address_origin"`). It is tried only for sites that the
first proof leaves `unknown` because of a pointer, and never changes a result
of the first.

**The argument.** Suppose that every direct way into a function (call, jump,
code that runs into it) happens after a test that proves feature F, and that
every place where an address in this function can come into being runs only
after such a test. Take the first moment at which an instruction of the
function runs. Either control came there directly, after the test; or through a
pointer, whose value was made earlier at one of those places, after the test.
What a processor can do does not change while a program runs, so F holds. Where
the pointer was kept, which thread read it and in which order memory was
written does not matter. Callers are judged in the same way; functions that are
reached only from each other prove nothing.

A place counts when it is an instruction in a known function that names the
address, or loads it from its slot in the GOT; what is proven there is what the
first analysis says. Everything else that could make the address refuses the
proof:

| Way | `origin_reason.code` |
|---|---|
| a place without a test of the feature, or after a test of another one | `named_untested` |
| a direct call or jump, or the code before (over padding, or after a call that may return), without it; an exception handler in another part of the function that throws | `called_untested` |
| a word in data: a variable, a constant table, `.init_array`, the start values of thread-local data, packed relocations, 32-bit words in a fixed-address file; a GOT slot that is used in another way than by a plain load | `address_in_data` |
| a dynamic symbol of any type in the function (`dlsym` finds it), the entry point, init and fini functions, ifunc resolvers, personality routines | `outside_entry` |
| code of no known function that reaches or names it | `unknown_code` |
| a 32-bit offset in the file that gives the address from the offset's own place, from an address that code takes at most 16 KiB before it, or from the start of the file, the GOT or a label that code adds something to; bytes that would be the operand of a `lea` or a branch with this address, where the decoding has another instruction; an address just beside the function; the address of a neighbour and a distance | `hidden_address` |
| a way in behind the function's start. What the function tests itself does not count then either | `inner_address` |
| the whole file: the program runs into bytes that do not decode, relocations of an unusual kind, exception tables that cannot be read, code that computes with the address of a function in a way whose result is not known, also with a part of the register, or that asks where it is (`call` to the next instruction); a followed flag that another module can find by name, whose address stands in data or in bytes that are not decoded, or that is set by code that can be entered behind its test | `not_complete` |

Numbers in data can look like an offset by chance. Then a proof is lost, and
nothing else.

Not covered, and `unknown`: constant tables (also when only tested code names
the table: in a file without symbols nothing says where a table ends), an
address that is taken before the test and chosen after it (`cmov`), flags that
are themselves in a heap object.

What it assumes, beside the assumptions of the first proof:

- A program does not get addresses of its own code from outside: by reading its
  file, its memory map or an input.
- It does not compute the address of one function from the address of another
  through memory, in vector registers or across a jump. Such arithmetic is
  followed in a straight line only.
- Some uses mean what compilers mean by them: `and` of two registers is "this
  address or 0"; `xor`, then `or` and a test, is a comparison, and what it
  leaves in a register is dead at a call; so is a register whose low byte was
  overwritten, at a call and at a `ret`. An address is not
  taken apart and put together again.
- Offsets lie at most 16 KiB behind their base, a table of them ends where code
  names the next address, and none leads to a flag or into the middle of an
  instruction.
- From the GOT's entries for thread-local data, whose address is given to the
  loader, code does not go on to another entry.
- Bytes that are not decoded do not hold a short jump (one byte of distance)
  into a function, or a way into its middle.
- The program is not moved to a lesser processor while it runs, and all cores
  can do the same.

**It does not count yet**, because nobody but its author has tried to break it.
Its sites stay `unknown`, with the reason of the first proof, in the totals, for
the exit code, in the GitHub Action and in the scan of KOVAL's server. The text
says how many they are and what was shown; in `--json` it is in
`sites[].origin_evidence`, and the numbers in `counts.unknown_but_origin` and
`summary.unknown_but_origin`. One list decides it for all of them: `PROOFS` in
`plugins/doctor/src/level2.rs`.

Known misses, all reported `unknown`: glibc, shared or statically linked
(the features are in `_dl_x86_cpu_features`, whose uses the analysis cannot
all see); libatomic's 16-byte atomics (the cached `cpuid` word is copied
before the test that bounds it); a `target_clones("avx512f", ...)` clone
that uses the 256-bit or scalar FMA instructions the resolver did not test
(`fma` does not follow from `avx512f`).

Reasons for `unknown` (`reason.code`): `ifunc_not_followed`,
`overlapping_instructions`, `relocatable_object`, `not_fully_analysed`,
`not_x86_64`, `exported`, `address_taken`,
`unguarded_call` (some caller proves nothing), `no_caller`,
`other_feature_tested`, `not_analysable`, `not_reached`, `never_true` (the
condition is never true in this file), `no_cpuid_bit`, `no_function` (code
outside every known function, such as assembly without symbols),
`no_feature_test` (no known function runs `cpuid`), `calling_convention` (Go,
Haskell), `too_complex` (more than 20,000 functions take part, or the
analysis of the file would evaluate more than 100 million instructions),
`not_complete` (something in the file could make the address of any function:
code that computes with the address of one in a way whose result is not known,
or that asks where it is, tables for exceptions that cannot be read,
relocations of an unusual kind).

Tests that are there but wrong are listed in `findings`, separately from the
states:

- `wrong_feature_test`: the tests on every path prove some feature, not the
  one the code uses (tests SSE4.2, runs AVX2; in the code or in an ifunc
  resolver). The site stays `unknown`.
  `target_passes` says whether the target passes those tests, so that the
  instruction can really run on it.
- `missing_os_check`: the CPU feature is tested, operating-system support is
  not. The site is `guarded` for a target without the feature, but the code is
  wrong on a system that does not save the registers. Does not change the
  exit code.

What the analysis does not see, or assumes:

- Flags passed as arguments, kept in heap or `this` objects; functions in
  constant dispatch tables; libraries that keep
  features in an exported or overridable variable (OpenSSL's
  `OPENSSL_ia32cap_P`, which the environment can set).
- `<cpuid.h>`'s `__get_cpuid()` at `-O0`, where the result is only valid
  together with the return value.
- That a leaf the code reads exists (`cpuid` leaf 0 says how many there are):
  an Intel CPU answers for a missing leaf with the data of its last one.
- Compiled code that follows the System V calling convention and does not
  write outside its objects. 
- What the second proof assumes about addresses ("Where an address comes from"),
  with one difference: a word of a relative jump table that is followed is not
  asked for what it would make with the address of another table.
- Small numbers in writable data are not taken for distances to a flag beside
  them.
- An address in a register that is no argument is followed through three
  functions that leave it there; what a function returns is in the registers of
  the convention.
- Functions of the C and C++ run time with reserved names (`exit`, `abort`,
  `__stack_chk_fail`, ...) do not return; one whose code ends with a call to
  another module does not either, because the compiler left nothing behind the
  call. Assembly that runs on there is not seen by its callers.
- The run-time libraries' own objects (`__cpu_model`, the cache of Rust's
  `std_detect`) are written by their initialiser alone, whoever holds their
  address. Without symbols they are recognised by their layout.
- Indirect branches to the middle of an instruction, self-modifying code and
  code made at run time (JIT, packers that keep their section headers) are not
  seen. An instruction the decoder does not know (newer than its tables)
  is not a site: what it needs is unknown ("Bytes that do not decode").
- A file crafted to hide code (executable bytes declared as data in an
  executable segment and reached only indirectly; relocations that differ
  between the section and the dynamic tables) can escape. The tool checks
  builds; it is not a malware scanner.
- Code reached after `cpuid` in a way the kernel or a debugger changes (a
  hypervisor that reports features it lacks) is as wrong as the CPU's answer.

- Stripped fixed-address files: the start-up code and libgcc's
  `__cpu_indicator_init` have no unwind entries there, so a flag next to them
  is used by "code outside every known function" and not followed.

Known misses of the fixtures (`unknown` where a guard exists; listed in
`plugins/doctor/tests/guards.rs`): a tristate flag at clang -O0, a feature level and a
function pointer chosen by `cmov` at gcc -O2, and RustCrypto-style atomics at -O0 and in stripped -O3 builds
(at -O0 they are read through calls that get the atomic's address).

`plugins/doctor/tests/mutations.sh` breaks these rules one at a time and checks that
the tests notice.

### The server's host scan

The scan (`[swarog]`, [koval-toml.md](koval-toml.md)) is the authority on
which instructions the target lacks. It uses this crate's reader and decoder,
so both count the same instructions. A file the scan cannot read in full (the
list above; more than 512 MiB) **fails the scan**, with the file and the
reason; static libraries are scanned member by member, and nothing in them can
be proven. A static library that cannot be read, or has instructions outside the
target, is instead left out of the result with a warning, unless it is asked for
by name or nothing else would be returned ([koval-toml.md](koval-toml.md)). For each file with instructions outside the target the server runs
the analysis in a child process (time, memory and output limits) and removes
from the findings only the instructions **proven** (`evidence.kind` of
`cpuid_branch` or `ifunc`; the second proof does not count). Everything else fails the build, as `unguarded` or
`unknown` with the reason. In particular:

- 32-bit files and static libraries: nothing is accepted.
- An analysis that fails, times out, crashes, or does not account for exactly
  the instructions the scan found accepts nothing (`analysis_failed`).
- `missing_os_check` sites are accepted (the target lacks the CPU feature, so
  the branch is not taken) and recorded as warnings, as are
  `wrong_feature_test` findings.

The scan treats bytes that do not decode as the doctor does (above), with the
same function: reached ones mean that the file was not fully checked. That fails
the job under `on_violation = "error"` and is a warning otherwise. One
difference: in object files and static libraries the scan only counts them,
because a library with tables in hand-written assembly would else be lost from
the result. Whether they are code is then not known; a returned program that
links them is checked on its own.

With `enable = "scan"` a scan that fails is a warning in the job's metadata
(`ISA scan failed: ...`), and no `scan` results are recorded: that build was
not checked, and `build_metadata.isa_scan` says `not_run`.

What was accepted is recorded per file in `build_metadata.swarog.guarded`
(instructions per feature set and the features the tests prove), the rest in
`build_metadata.swarog.unproven`.

`[[swarog.exception]]` is deprecated but still honoured for what cannot be
proven: dispatch tables, flags in heap objects, exported flags such as
OpenSSL's, ifunc resolvers that ask another module, 32-bit code. It will be removed when those are
covered or have another answer.

## Output

Human text by default (`--verbose` lists every function, guarded ones
included). With `--json`, one JSON document on stdout:

```json
{
  "schema": 2, "type": "doctor", "tool": "swarog doctor 0.1.0",
  "binary": "bin/llama-cli",
  "target": {"name": "ivybridge", "source": "cpu", "flags": ["avx", "..."]},
  "guard_detection": {"level": 2, "heuristic": true, "note": "..."},
  "closure": {"files": 13, "unresolved": [], "skipped_entries": [],
              "library_path": [], "sysroot": null, "search_order": "..."},
  "files": [{
    "path": "bin/libmtmd.so.0", "real_path": "...", "name": "libmtmd.so.0",
    "soname": "libmtmd.so.0", "role": "needed", "found_by": "runpath",
    "needed_by": ["bin/llama-cli"], "error": null, "not_analysed": [],
    "instructions": 196355, "outside": 23, "tzcnt_on_non_bmi": 0, "tzcnt_functions": [], "tzcnt_functions_total": 0,
    "undecodable": 0, "undecodable_reached": 0,
    "symbols": "symtab", "functions_known": 848, "debug_info": "none",
    "mechanisms": {"ifunc_symbols": 0, "irelative_relocations": 0, "cpuid_functions": 1,
                   "cpu_feature_symbols": [],
                   "feature_flags": [{"address": "0x115388",
                                      "symbol": "ma_dr_flac__gIsLZCNTSupported",
                                      "runtime": null, "features": ["lzcnt"],
                                      "not_followed": null}],
                   "functions_analysed": 4, "functions_not_analysable": 0},
    "counts": {"guarded": 23, "unguarded": 0, "unknown": 0, "unknown_but_origin": 0},
    "by_class": {"unknown": 23},
    "needs_action_by_features": {},
    "functions": [{
      "name": "_ZL54ma_dr_flac__decode_samples_with_residual__rice__scalar...",
      "demangled": "ma_dr_flac__decode_samples_with_residual__rice__scalar(...)",
      "address": "0x908c0", "guard": "guarded",
      "evidence": {"kind": "cpuid_branch", "resolver": null, "dispatched": null, "via": [],
                   "tests": ["lzcnt"], "branches": ["0x9099f in ma_dr_flac__decode...", "..."],
                   "callers": [], "named_at": [], "os_support_checked": null},
      "hints": ["reads 0x115388, which ma_dr_flac_open(...) writes after executing cpuid"],
      "outside": 20,
      "sites": [{"mnemonic": "lzcnt", "features": ["lzcnt"], "swarog": "unknown",
                 "count": 20, "guard": "guarded", "evidence": {"...": "..."}, "reason": null, "origin_reason": null, "origin_evidence": null,
                 "addresses": ["..."], "locations": []}]
    }],
    "findings": [{"code": "wrong_feature_test", "function": "main", "address": "0x1234",
                  "count": 3, "needs": ["avx2"], "tested": ["sse4_2"],
                  "target_passes": true, "text": "..."}]
  }],
  "classes": {"lzcnt": {"class": "unknown", "llvm_features": ["lzcnt"], "rules": [],
              "opt_in_keys": [], "reasons": [], "note": "no SWARog rule requires lzcnt: ..."}},
  "summary": {"files": 13, "files_with_findings": 5, "outside": 8643,
              "guarded": 8026, "unguarded": 0, "unknown": 617, "unknown_but_origin": 0, "needs_action": 617,
              "needs_action_by_class": {"lowerable": 21, "unknown": 268, "...": 0},
              "unresolved_libraries": 0, "not_analysed": 0},
  "advice": [{"action": "investigate", "file": "libmtmd.so.0", "sites": 23,
              "features": ["lzcnt"], "opt_in_keys": [], "reasons": [], "text": "..."},
             {"action": "needs_exception", "file": "libmtmd.so.0", "...": "..."}],
  "notes": []
}
```

(Shortened, from a bitnet.cpp build on an Ubuntu 24.04 host: the system's
glibc accounts for most of the counts.)

Field contract:

- `schema` is 2. New fields may be added within a version; a field that
  changes meaning or disappears bumps it. 2: `evidence.kind = "ifunc"` became
  a proof with the same fields as `cpuid_branch` (in 1 the resolver's test was
  not checked), `mechanisms.ignored_address_takers` is gone, and a file can be
  `not_analysed` (exit code 3).
- `files[].tzcnt_functions`: the first 8 functions with `tzcnt` that runs as
  `bsf`, by address, code outside known functions last: `name`, `demangled`,
  `address` (as in `files[].functions[]`) and `count`.
  `tzcnt_functions_total` is how many known functions have it.
- `notes`: accepted, but worth knowing (empty when there is nothing): `code`
  (`tzcnt_runs_as_bsf`), `count`, `text`, `url`.
- `files[].role`: `root`, `needed` or `interpreter`; `found_by`: `root`,
  `rpath`, `library_path`, `runpath`, `ld.so.conf`, `default`, `path`,
  `interp`. Addresses are file virtual addresses (as `objdump` prints them).
- `files[].functions[]`: per function (`name` and `address` are `null` for
  code outside every known function), sorted with not-guarded functions
  first. `guard` is `guarded` only when every site of the function is, and
  `evidence` is then that of one of them. `sites[]` groups instructions by
  mnemonic, missing feature set, state and reason; each group has its own
  `guard`, `evidence` (`null` unless guarded) and `reason` (`code` and `text`,
  `null` unless unknown). `origin_reason` (`code` and `text`) says why the
  second proof does not help either; `null` where it was not tried.
  `origin_evidence` (the fields of `evidence`, with the kind `address_origin`)
  is there when it does help: the group is `unknown` all the same, because that
  proof does not count yet. Such sites are never in one group with others. The counts are per instruction, so a function with
  one proven and one unproven site adds to both;
  `addresses` and `locations` list at most 8. `features` uses the server
  scan's names (`avx2`, `sse4_1`, `lzcnt`, `avx512_vnni`), the names
  `[[swarog.exception]]` takes.
- `counts.unknown_but_origin`, `summary.unknown_but_origin`: how many of
  `unknown` the second proof would call guarded.
- `evidence.kind`: `cpuid_branch` or `ifunc`, in `origin_evidence`
  `address_origin`. All have `tests`,
  `branches`, `callers` and `os_support_checked`; `ifunc` also `resolver`,
  `dispatched` and `via`, `address_origin` also `named_at`: places where the
  address is taken (otherwise `null` or empty).
- `files[].not_analysed`: why the file is not fully analysed (empty when it
  is); `files[].error`: why it was not analysed at all.
- `files[].undecodable`: places in code sections that are no instruction the
  decoder knows; `undecodable_reached`: those that control flow reaches.
- `mechanisms.feature_flags`: globals that hold CPU features, the features
  seen in them, and why a flag is not followed (`not_followed`). `runtime` is
  `std_detect`, `cpu_model` or `null`.
- `findings[]`: see "Guard detection". Stable codes.
- `debug_info`: `dwarf`, `none`, `separate (.gnu_debuglink, not read)`,
  `compressed (not read)` or `unreadable`. Without DWARF, `locations` is empty.
- `classes`: one entry per missing feature set (key as in `features`, joined
  with `+`).
- `advice[].action` (stable codes): `rebuild_with_swarog`,
  `rebuild_with_opt_in`, `no_fix`, `investigate`, `fix_guard` (a
  `wrong_feature_test`), `needs_exception`, `not_analysed`,
  `prebuilt_library`, `resolve_libraries`, `none`. A file from the system's
  library directories (found by `default` or `ld.so.conf`, or the
  interpreter) gets no `rebuild_*` and no `needs_exception`: Koval neither
  builds nor scans it.
- Errors: `{"schema": 2, "type": "error", "code": "KV-U0001" | "KV-U0005",
  "message": "..."}` (usage, local I/O), as in the `koval` CLI.

Exit codes: 0 nothing to do (no instruction outside the target, or all
guarded); 1 findings (`unknown` or `unguarded` sites) or an unresolved
library; 2 usage or local I/O error; 3 a file was not analysed, or only in
part (this wins over 1: the result is incomplete).
