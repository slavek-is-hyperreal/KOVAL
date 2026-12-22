// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
// SWARog Runtime, stage R2: RDRAND, RDSEED, RDTSCP and RDPID answered by the Linux kernel.
//   runtime_run            the values and flags
//   runtime_run aux        also compares with the RDTSCP instruction of this CPU
//   runtime_run blocked    getrandom fails (seccomp): the flag must be 0 and the value 0
#define _GNU_SOURCE
#include <errno.h>
#include <immintrin.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/syscall.h>
#include <x86intrin.h>

static int fails;
#define CHECK(c) do { if (!(c)) { printf("FAIL line %d: %s\n", __LINE__, #c); fails++; } } while (0)

static void block_getrandom(void) {
  struct sock_filter f[] = {
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, nr)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_getrandom, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EAGAIN),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW)};
  struct sock_fprog p = {sizeof f / sizeof *f, f};
  CHECK(prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0);
  CHECK(prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &p) == 0);
}

int main(int argc, char **argv) {
  const char *mode = argc > 1 ? argv[1] : "";
  int want = strcmp(mode, "blocked") != 0;
  if (!want) block_getrandom();
  unsigned short a16 = 0xAAAA, s16 = 0xAAAA;
  unsigned a32 = 0xAAAAAAAA, s32 = 0xAAAAAAAA;
  unsigned long long a = 1, b = 1, c = 1, s = 1;
  // two calls side by side: an optimizer that takes them for pure would keep one
  int ra = _rdrand64_step(&a), rb = _rdrand64_step(&b), rs = _rdseed64_step(&s);
  CHECK(ra == want && rb == want && rs == want);
  CHECK(_rdrand16_step(&a16) == want && _rdseed16_step(&s16) == want);
  CHECK(_rdrand32_step(&a32) == want && _rdseed32_step(&s32) == want);
  if (!want) {
    CHECK(!a && !b && !s && !a16 && !s16 && !a32 && !s32);
  } else {
    CHECK(a != b && a != s && b != s);
    unsigned long long ones = 0, any = 0, all = ~0ull;
    for (int i = 0; i < 4096; i++) {
      CHECK(_rdrand64_step(&c) == 1);
      ones += __builtin_popcountll(c); any |= c; all &= c;
    }
    // 262144 bits: mean 131072, standard deviation 256; 8 of them on each side
    CHECK(any == ~0ull && all == 0 && ones > 131072 - 2048 && ones < 131072 + 2048);
  }
  unsigned aux = 0xDEADBEEF, aux2 = 0xDEADBEEF;
  unsigned long long t = __rdtscp(&aux), t2 = __rdtscp(&aux2);
  CHECK(t2 > t);
  if (!strcmp(mode, "aux")) { // run under taskset, so the processor cannot change
    unsigned lo, hi, hw;
    __asm__ volatile("rdtscp" : "=a"(lo), "=d"(hi), "=c"(hw));
    CHECK(aux == hw && aux2 == hw && _rdpid_u32() == hw);
    CHECK((((unsigned long long)hi << 32) | lo) > t2);
    printf("aux %u\n", hw);
  }
  puts(fails ? "runtime FAILED" : "runtime ok");
  return fails != 0;
}
