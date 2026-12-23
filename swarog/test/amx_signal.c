// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// The pass warns about a signal handler that uses tiles (the software tiles are shared with the interrupted
// code): through signal(), through sigaction() and through a helper; not about other handlers.
#include <immintrin.h>
#include <signal.h>

static void helper(void) { _tile_zero(0); }
static void tiles_signal(int s) { _tile_release(); }
static void tiles_sigaction(int s) { helper(); }
static void quiet(int s) {}

void install(void) {
  signal(SIGINT, tiles_signal);
  signal(SIGHUP, quiet);
  struct sigaction sa = {0};
  sa.sa_handler = tiles_sigaction;
  sigaction(SIGTERM, &sa, 0);
}
