# Doctor

Reads the finished programs and libraries of a build and says which
instructions the target processor cannot run. An instruction that runs only
after the program has asked the processor for it counts as guarded, when that
can be proven.

It runs in a machine of its own after the build, without a network. It gets the
finished files and the features of the target processor, and nothing of the
source. It reads x86 programs, shared libraries and static libraries. Scripts,
archives and programs for other processors are not read; KOVAL names them in
the record of the job.

The doctor reports. What follows from it, KOVAL decides by the settings of the
project. When the doctor does not come to its end, or gives no right answer, the
build fails.

What it found can be read later, by whoever has the right `doctor.report.read`:

    koval plugin call doctor report JOB
    koval plugin call doctor findings JOB --filter needs=avx2

`report` has one line for each file. Its result is `fits` (everything that the
processor lacks is behind a proven test), `needs_action` (something is not),
`incomplete` (not read in full), `not_read` or `left_out` (KOVAL took the library
out of the result). `findings` lists the first 20 instructions of each file.
