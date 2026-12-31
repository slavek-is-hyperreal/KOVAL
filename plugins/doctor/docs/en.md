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
