/* cacheparams.h - reference header for the Cache Parameters Convention, version 1 (CPC-1).
 * SPDX-License-Identifier: MIT OR Apache-2.0
 *
 * Input : optional macros CACHEPARAMS_<NAME>, plain decimal integers (bytes or counts),
 *         normally given as -D options. Unset or 0 = unknown. Empty or garbage = compile error.
 * Output: every macro below is always defined. CACHEPARAMS_MEASURED is 1 only if the
 *         provider gave L1D_BYTES. CACHEPARAMS_SUMMARY is a string for logs and --version.
 * Values change speed only. Never use them in a public ABI or an on-disk format.
 * C and C++ (C++ adds namespace cacheparams below). No standard header is included. */
#ifndef CACHEPARAMS_H
#define CACHEPARAMS_H

#define CACHEPARAMS_VERSION_SUPPORTED 1
#ifdef CACHEPARAMS_VERSION
extern char cacheparams_chk_version[1 + (CACHEPARAMS_VERSION) * 0];
#  if (CACHEPARAMS_VERSION) + 0 > CACHEPARAMS_VERSION_SUPPORTED
#    warning "cacheparams: newer convention version than this header knows; unknown meanings are ignored"
#  endif
#endif

/* Each name: reject negative, reject non-integers (extern array size), 0 = unknown -> default. */
#ifdef CACHEPARAMS_LINE_BYTES
#  if (CACHEPARAMS_LINE_BYTES) + 0 < 0
#    error "CACHEPARAMS_LINE_BYTES must not be negative"
#  endif
extern char cacheparams_chk_LINE_BYTES[1 + (CACHEPARAMS_LINE_BYTES) * 0];
#  if (CACHEPARAMS_LINE_BYTES) + 0 == 0
#    undef CACHEPARAMS_LINE_BYTES
#  endif
#endif
#ifndef CACHEPARAMS_LINE_BYTES
#  define CACHEPARAMS_LINE_BYTES 64
#endif

#ifdef CACHEPARAMS_PAD_BYTES
#  if (CACHEPARAMS_PAD_BYTES) + 0 < 0
#    error "CACHEPARAMS_PAD_BYTES must not be negative"
#  endif
extern char cacheparams_chk_PAD_BYTES[1 + (CACHEPARAMS_PAD_BYTES) * 0];
#  if (CACHEPARAMS_PAD_BYTES) + 0 == 0
#    undef CACHEPARAMS_PAD_BYTES
#  endif
#endif
#ifndef CACHEPARAMS_PAD_BYTES
#  define CACHEPARAMS_PAD_BYTES CACHEPARAMS_LINE_BYTES
#endif

#ifdef CACHEPARAMS_L1D_BYTES
#  if (CACHEPARAMS_L1D_BYTES) + 0 < 0
#    error "CACHEPARAMS_L1D_BYTES must not be negative"
#  endif
extern char cacheparams_chk_L1D_BYTES[1 + (CACHEPARAMS_L1D_BYTES) * 0];
#  if (CACHEPARAMS_L1D_BYTES) + 0 != 0
#    define CACHEPARAMS_MEASURED 1
#  endif
#  if (CACHEPARAMS_L1D_BYTES) + 0 == 0
#    undef CACHEPARAMS_L1D_BYTES
#  endif
#endif
#ifndef CACHEPARAMS_L1D_BYTES
#  define CACHEPARAMS_L1D_BYTES 32768
#endif

#ifdef CACHEPARAMS_L2_BYTES
#  if (CACHEPARAMS_L2_BYTES) + 0 < 0
#    error "CACHEPARAMS_L2_BYTES must not be negative"
#  endif
extern char cacheparams_chk_L2_BYTES[1 + (CACHEPARAMS_L2_BYTES) * 0];
#  if (CACHEPARAMS_L2_BYTES) + 0 == 0
#    undef CACHEPARAMS_L2_BYTES
#  endif
#endif
#ifndef CACHEPARAMS_L2_BYTES
#  define CACHEPARAMS_L2_BYTES 262144
#endif

#ifdef CACHEPARAMS_L3_BYTES
#  if (CACHEPARAMS_L3_BYTES) + 0 < 0
#    error "CACHEPARAMS_L3_BYTES must not be negative"
#  endif
extern char cacheparams_chk_L3_BYTES[1 + (CACHEPARAMS_L3_BYTES) * 0];
#  if (CACHEPARAMS_L3_BYTES) + 0 == 0
#    undef CACHEPARAMS_L3_BYTES
#  endif
#endif
#ifndef CACHEPARAMS_L3_BYTES
#  define CACHEPARAMS_L3_BYTES 2097152
#endif

#ifdef CACHEPARAMS_L1D_WAYS
#  if (CACHEPARAMS_L1D_WAYS) + 0 < 0
#    error "CACHEPARAMS_L1D_WAYS must not be negative"
#  endif
extern char cacheparams_chk_L1D_WAYS[1 + (CACHEPARAMS_L1D_WAYS) * 0];
#  if (CACHEPARAMS_L1D_WAYS) + 0 == 0
#    undef CACHEPARAMS_L1D_WAYS
#  endif
#endif
#ifndef CACHEPARAMS_L1D_WAYS
#  define CACHEPARAMS_L1D_WAYS 8
#endif

#ifdef CACHEPARAMS_L2_WAYS
#  if (CACHEPARAMS_L2_WAYS) + 0 < 0
#    error "CACHEPARAMS_L2_WAYS must not be negative"
#  endif
extern char cacheparams_chk_L2_WAYS[1 + (CACHEPARAMS_L2_WAYS) * 0];
#  if (CACHEPARAMS_L2_WAYS) + 0 == 0
#    undef CACHEPARAMS_L2_WAYS
#  endif
#endif
#ifndef CACHEPARAMS_L2_WAYS
#  define CACHEPARAMS_L2_WAYS 8
#endif

#ifdef CACHEPARAMS_L3_WAYS
#  if (CACHEPARAMS_L3_WAYS) + 0 < 0
#    error "CACHEPARAMS_L3_WAYS must not be negative"
#  endif
extern char cacheparams_chk_L3_WAYS[1 + (CACHEPARAMS_L3_WAYS) * 0];
#  if (CACHEPARAMS_L3_WAYS) + 0 == 0
#    undef CACHEPARAMS_L3_WAYS
#  endif
#endif
#ifndef CACHEPARAMS_L3_WAYS
#  define CACHEPARAMS_L3_WAYS 16
#endif

#ifdef CACHEPARAMS_L1D_SHARERS
#  if (CACHEPARAMS_L1D_SHARERS) + 0 < 0
#    error "CACHEPARAMS_L1D_SHARERS must not be negative"
#  endif
extern char cacheparams_chk_L1D_SHARERS[1 + (CACHEPARAMS_L1D_SHARERS) * 0];
#  if (CACHEPARAMS_L1D_SHARERS) + 0 == 0
#    undef CACHEPARAMS_L1D_SHARERS
#  endif
#endif
#ifndef CACHEPARAMS_L1D_SHARERS
#  define CACHEPARAMS_L1D_SHARERS 1
#endif

#ifdef CACHEPARAMS_L2_SHARERS
#  if (CACHEPARAMS_L2_SHARERS) + 0 < 0
#    error "CACHEPARAMS_L2_SHARERS must not be negative"
#  endif
extern char cacheparams_chk_L2_SHARERS[1 + (CACHEPARAMS_L2_SHARERS) * 0];
#  if (CACHEPARAMS_L2_SHARERS) + 0 == 0
#    undef CACHEPARAMS_L2_SHARERS
#  endif
#endif
#ifndef CACHEPARAMS_L2_SHARERS
#  define CACHEPARAMS_L2_SHARERS 1
#endif

#ifdef CACHEPARAMS_L3_SHARERS
#  if (CACHEPARAMS_L3_SHARERS) + 0 < 0
#    error "CACHEPARAMS_L3_SHARERS must not be negative"
#  endif
extern char cacheparams_chk_L3_SHARERS[1 + (CACHEPARAMS_L3_SHARERS) * 0];
#  if (CACHEPARAMS_L3_SHARERS) + 0 == 0
#    undef CACHEPARAMS_L3_SHARERS
#  endif
#endif
#ifndef CACHEPARAMS_L3_SHARERS
#  define CACHEPARAMS_L3_SHARERS 1
#endif

#ifndef CACHEPARAMS_MEASURED
#  define CACHEPARAMS_MEASURED 0
#endif

#if (CACHEPARAMS_LINE_BYTES & (CACHEPARAMS_LINE_BYTES - 1)) || CACHEPARAMS_LINE_BYTES < 16
#  error "CACHEPARAMS_LINE_BYTES must be a power of two >= 16"
#endif
#if CACHEPARAMS_PAD_BYTES < CACHEPARAMS_LINE_BYTES || CACHEPARAMS_PAD_BYTES % CACHEPARAMS_LINE_BYTES
#  error "CACHEPARAMS_PAD_BYTES must be a multiple of CACHEPARAMS_LINE_BYTES, not smaller"
#endif

#define CACHEPARAMS_STR_(x) #x
#define CACHEPARAMS_STR(x) CACHEPARAMS_STR_(x)
#define CACHEPARAMS_SUMMARY \
  "cacheparams/" CACHEPARAMS_STR(CACHEPARAMS_VERSION_SUPPORTED) \
  ";line=" CACHEPARAMS_STR(CACHEPARAMS_LINE_BYTES) ";pad=" CACHEPARAMS_STR(CACHEPARAMS_PAD_BYTES) \
  ";l1d=" CACHEPARAMS_STR(CACHEPARAMS_L1D_BYTES) ";l2=" CACHEPARAMS_STR(CACHEPARAMS_L2_BYTES) \
  ";l3=" CACHEPARAMS_STR(CACHEPARAMS_L3_BYTES) \
  ";l1d_ways=" CACHEPARAMS_STR(CACHEPARAMS_L1D_WAYS) ";l2_ways=" CACHEPARAMS_STR(CACHEPARAMS_L2_WAYS) \
  ";l3_ways=" CACHEPARAMS_STR(CACHEPARAMS_L3_WAYS) \
  ";l1d_sharers=" CACHEPARAMS_STR(CACHEPARAMS_L1D_SHARERS) ";l2_sharers=" CACHEPARAMS_STR(CACHEPARAMS_L2_SHARERS) \
  ";l3_sharers=" CACHEPARAMS_STR(CACHEPARAMS_L3_SHARERS) ";measured=" CACHEPARAMS_STR(CACHEPARAMS_MEASURED)

#ifdef __cplusplus
/* Apply the values to the whole build tree, never in installed headers (ODR). */
namespace cacheparams {
constexpr unsigned long long line = CACHEPARAMS_LINE_BYTES, pad = CACHEPARAMS_PAD_BYTES;
constexpr unsigned long long l1d = CACHEPARAMS_L1D_BYTES, l2 = CACHEPARAMS_L2_BYTES, l3 = CACHEPARAMS_L3_BYTES;
constexpr unsigned long long l1d_ways = CACHEPARAMS_L1D_WAYS, l2_ways = CACHEPARAMS_L2_WAYS, l3_ways = CACHEPARAMS_L3_WAYS;
constexpr unsigned long long l1d_sharers = CACHEPARAMS_L1D_SHARERS, l2_sharers = CACHEPARAMS_L2_SHARERS,
                             l3_sharers = CACHEPARAMS_L3_SHARERS;
constexpr bool measured = CACHEPARAMS_MEASURED != 0;
constexpr unsigned long long per_thread(unsigned long long bytes, unsigned long long sharers) { return bytes / sharers; }
constexpr unsigned long long l1d_per_thread = l1d / l1d_sharers, l2_per_thread = l2 / l2_sharers, l3_per_thread = l3 / l3_sharers;
/* A value alone on its own padded block: avoids false sharing. */
template <class T> struct alignas(CACHEPARAMS_PAD_BYTES) Padded { T value; };
}  // namespace cacheparams
#endif

#endif /* CACHEPARAMS_H */
