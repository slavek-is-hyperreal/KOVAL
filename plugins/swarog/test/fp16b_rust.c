// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Driver of fp16b_rust.ll: every half value against its neighbours; every 16-bit integer.
#include "fp16b_common.h"
int cmp128_0(const void *a, const void *b, int m);
int cmp128_1(const void *a, const void *b, int m);
int cmp128_2(const void *a, const void *b, int m);
int cmp128_3(const void *a, const void *b, int m);
int cmp128_4(const void *a, const void *b, int m);
int cmp128_5(const void *a, const void *b, int m);
int cmp128_6(const void *a, const void *b, int m);
int cmp128_7(const void *a, const void *b, int m);
int cmp128_8(const void *a, const void *b, int m);
int cmp128_9(const void *a, const void *b, int m);
int cmp128_10(const void *a, const void *b, int m);
int cmp128_11(const void *a, const void *b, int m);
int cmp128_12(const void *a, const void *b, int m);
int cmp128_13(const void *a, const void *b, int m);
int cmp128_14(const void *a, const void *b, int m);
int cmp128_15(const void *a, const void *b, int m);
int cmp128_16(const void *a, const void *b, int m);
int cmp128_17(const void *a, const void *b, int m);
int cmp128_18(const void *a, const void *b, int m);
int cmp128_19(const void *a, const void *b, int m);
int cmp128_20(const void *a, const void *b, int m);
int cmp128_21(const void *a, const void *b, int m);
int cmp128_22(const void *a, const void *b, int m);
int cmp128_23(const void *a, const void *b, int m);
int cmp128_24(const void *a, const void *b, int m);
int cmp128_25(const void *a, const void *b, int m);
int cmp128_26(const void *a, const void *b, int m);
int cmp128_27(const void *a, const void *b, int m);
int cmp128_28(const void *a, const void *b, int m);
int cmp128_29(const void *a, const void *b, int m);
int cmp128_30(const void *a, const void *b, int m);
int cmp128_31(const void *a, const void *b, int m);
int cmp256_0(const void *a, const void *b, int m);
int cmp256_1(const void *a, const void *b, int m);
int cmp256_2(const void *a, const void *b, int m);
int cmp256_3(const void *a, const void *b, int m);
int cmp256_4(const void *a, const void *b, int m);
int cmp256_5(const void *a, const void *b, int m);
int cmp256_6(const void *a, const void *b, int m);
int cmp256_7(const void *a, const void *b, int m);
int cmp256_8(const void *a, const void *b, int m);
int cmp256_9(const void *a, const void *b, int m);
int cmp256_10(const void *a, const void *b, int m);
int cmp256_11(const void *a, const void *b, int m);
int cmp256_12(const void *a, const void *b, int m);
int cmp256_13(const void *a, const void *b, int m);
int cmp256_14(const void *a, const void *b, int m);
int cmp256_15(const void *a, const void *b, int m);
int cmp256_16(const void *a, const void *b, int m);
int cmp256_17(const void *a, const void *b, int m);
int cmp256_18(const void *a, const void *b, int m);
int cmp256_19(const void *a, const void *b, int m);
int cmp256_20(const void *a, const void *b, int m);
int cmp256_21(const void *a, const void *b, int m);
int cmp256_22(const void *a, const void *b, int m);
int cmp256_23(const void *a, const void *b, int m);
int cmp256_24(const void *a, const void *b, int m);
int cmp256_25(const void *a, const void *b, int m);
int cmp256_26(const void *a, const void *b, int m);
int cmp256_27(const void *a, const void *b, int m);
int cmp256_28(const void *a, const void *b, int m);
int cmp256_29(const void *a, const void *b, int m);
int cmp256_30(const void *a, const void *b, int m);
int cmp256_31(const void *a, const void *b, int m);
int cmp512_0(const void *a, const void *b, int m);
int cmp512_1(const void *a, const void *b, int m);
int cmp512_2(const void *a, const void *b, int m);
int cmp512_3(const void *a, const void *b, int m);
int cmp512_4(const void *a, const void *b, int m);
int cmp512_5(const void *a, const void *b, int m);
int cmp512_6(const void *a, const void *b, int m);
int cmp512_7(const void *a, const void *b, int m);
int cmp512_8(const void *a, const void *b, int m);
int cmp512_9(const void *a, const void *b, int m);
int cmp512_10(const void *a, const void *b, int m);
int cmp512_11(const void *a, const void *b, int m);
int cmp512_12(const void *a, const void *b, int m);
int cmp512_13(const void *a, const void *b, int m);
int cmp512_14(const void *a, const void *b, int m);
int cmp512_15(const void *a, const void *b, int m);
int cmp512_16(const void *a, const void *b, int m);
int cmp512_17(const void *a, const void *b, int m);
int cmp512_18(const void *a, const void *b, int m);
int cmp512_19(const void *a, const void *b, int m);
int cmp512_20(const void *a, const void *b, int m);
int cmp512_21(const void *a, const void *b, int m);
int cmp512_22(const void *a, const void *b, int m);
int cmp512_23(const void *a, const void *b, int m);
int cmp512_24(const void *a, const void *b, int m);
int cmp512_25(const void *a, const void *b, int m);
int cmp512_26(const void *a, const void *b, int m);
int cmp512_27(const void *a, const void *b, int m);
int cmp512_28(const void *a, const void *b, int m);
int cmp512_29(const void *a, const void *b, int m);
int cmp512_30(const void *a, const void *b, int m);
int cmp512_31(const void *a, const void *b, int m);
void sitofp_v8i16_4(const void *a, void *o);
void sitofp_v16i16_4(const void *a, void *o);
void sitofp_v8i32_4(const void *a, void *o);
void uitofp_v8i16_4(const void *a, void *o);
void uitofp_v16i16_4(const void *a, void *o);
void uitofp_v8i32_4(const void *a, void *o);
static const struct { int (*f)(const void *, const void *, int); int lanes; } cmp[] = {{cmp128_0, 8}, {cmp128_1, 8}, {cmp128_2, 8}, {cmp128_3, 8}, {cmp128_4, 8}, {cmp128_5, 8}, {cmp128_6, 8}, {cmp128_7, 8}, {cmp128_8, 8}, {cmp128_9, 8}, {cmp128_10, 8}, {cmp128_11, 8}, {cmp128_12, 8}, {cmp128_13, 8}, {cmp128_14, 8}, {cmp128_15, 8}, {cmp128_16, 8}, {cmp128_17, 8}, {cmp128_18, 8}, {cmp128_19, 8}, {cmp128_20, 8}, {cmp128_21, 8}, {cmp128_22, 8}, {cmp128_23, 8}, {cmp128_24, 8}, {cmp128_25, 8}, {cmp128_26, 8}, {cmp128_27, 8}, {cmp128_28, 8}, {cmp128_29, 8}, {cmp128_30, 8}, {cmp128_31, 8}, {cmp256_0, 16}, {cmp256_1, 16}, {cmp256_2, 16}, {cmp256_3, 16}, {cmp256_4, 16}, {cmp256_5, 16}, {cmp256_6, 16}, {cmp256_7, 16}, {cmp256_8, 16}, {cmp256_9, 16}, {cmp256_10, 16}, {cmp256_11, 16}, {cmp256_12, 16}, {cmp256_13, 16}, {cmp256_14, 16}, {cmp256_15, 16}, {cmp256_16, 16}, {cmp256_17, 16}, {cmp256_18, 16}, {cmp256_19, 16}, {cmp256_20, 16}, {cmp256_21, 16}, {cmp256_22, 16}, {cmp256_23, 16}, {cmp256_24, 16}, {cmp256_25, 16}, {cmp256_26, 16}, {cmp256_27, 16}, {cmp256_28, 16}, {cmp256_29, 16}, {cmp256_30, 16}, {cmp256_31, 16}, {cmp512_0, 32}, {cmp512_1, 32}, {cmp512_2, 32}, {cmp512_3, 32}, {cmp512_4, 32}, {cmp512_5, 32}, {cmp512_6, 32}, {cmp512_7, 32}, {cmp512_8, 32}, {cmp512_9, 32}, {cmp512_10, 32}, {cmp512_11, 32}, {cmp512_12, 32}, {cmp512_13, 32}, {cmp512_14, 32}, {cmp512_15, 32}, {cmp512_16, 32}, {cmp512_17, 32}, {cmp512_18, 32}, {cmp512_19, 32}, {cmp512_20, 32}, {cmp512_21, 32}, {cmp512_22, 32}, {cmp512_23, 32}, {cmp512_24, 32}, {cmp512_25, 32}, {cmp512_26, 32}, {cmp512_27, 32}, {cmp512_28, 32}, {cmp512_29, 32}, {cmp512_30, 32}, {cmp512_31, 32}};
static const struct { const char *n; void (*f)(const void *, void *); int lanes, bits; } cvt[] = {{"sitofp_v8i16_4", sitofp_v8i16_4, 8, 16}, {"sitofp_v16i16_4", sitofp_v16i16_4, 16, 16}, {"sitofp_v8i32_4", sitofp_v8i32_4, 8, 32}, {"uitofp_v8i16_4", uitofp_v8i16_4, 8, 16}, {"uitofp_v16i16_4", uitofp_v16i16_4, 16, 16}, {"uitofp_v8i32_4", uitofp_v8i32_4, 8, 32}};
int main(void) {
  H a, b;
  for (unsigned k = 0; k < COUNTOF(cmp); k++)
    for (int m = 0; m < NCSR; m += 4) {
      uint64_t h = SEED;
      for (uint32_t x = k % 32, it = 0; x < 0x10000; x += 61, it++) {
        for (int i = 0; i < 32; i++) {
          a.h[i] = (uint16_t)(x + i);
          b.h[i] = i % 4 == 0 ? a.h[i] : i % 4 == 1 ? a.h[i] ^ 0x8000 : i % 4 == 2 ? (uint16_t)(a.h[i] + 1) : half_edge[(it + i) % COUNTOF(half_edge)];
        }
        _mm_setcsr(csr_of[m]);
        int r = cmp[k].f(&a, &b, (int)mask_of(it));
        _mm_setcsr(0x1F80);
        h = fnv_u64(h, (uint32_t)r);
      }
      printf("cmp%u-%s %016llx\n", k, csr_name[m], (unsigned long long)h);
    }
  for (unsigned k = 0; k < COUNTOF(cvt); k++)
    for (int m = 0; m < NCSR; m++) {
      uint64_t h = SEED;
      for (uint32_t x = 0; x < 0x10000; x += cvt[k].lanes) {
        H o;
        memset(&o, 0, sizeof o);
        for (int i = 0; i < cvt[k].lanes; i++)
          if (cvt[k].bits == 16) a.h[i] = (uint16_t)(x + i); else a.d[i] = (x + i) * 3 - 98304;
        _mm_setcsr(csr_of[m]);
        cvt[k].f(&a, &o);
        _mm_setcsr(0x1F80);
        h = hbytes(h, &o, sizeof o);
      }
      printf("%s-%s %016llx\n", cvt[k].n, csr_name[m], (unsigned long long)h);
    }
  return 0;
}
