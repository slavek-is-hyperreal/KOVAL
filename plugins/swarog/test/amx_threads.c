// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Koval contributors
//
// Each thread has its own tiles: threads with different shapes work at the same time, then a forked process.
#include <pthread.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <unistd.h>
#include "amx_ops.h"

struct Job {
  int m, k, n, id;
  uint64_t hash;
};

static void *work(void *arg) {
  struct Job *j = arg;
  unsigned char cfg[64], a[1024], b[1024], c[1024];
  int rows[8] = {j->m, j->m, j->k, 0, 0, 0, 0, 0}, colsb[8] = {4 * j->n, 4 * j->k, 4 * j->n, 0, 0, 0, 0, 0};
  uint64_t h = 0, seed = 1234567u * (j->id + 1);
  for (int it = 0; it < 4000; it++) {
    for (int i = 0; i < 1024; i++) {
      seed = seed * 6364136223846793005ull + 1442695040888963407ull;
      a[i] = seed >> 56;
      b[i] = seed >> 40;
      c[i] = seed >> 24;
    }
    config(cfg, rows, colsb, 0);
    ldcfg(cfg);
    load(0, c, 64);
    load(1, a, 64);
    load(2, b, 64);
    for (int r = 0; r < 4; r++)
      dp((it + r) % 4, 0);
    memset(c, 0, sizeof c);
    store(0, c, 64);
    for (int i = 0; i < 1024; i++)
      h = fnv_byte(h, c[i]);
  }
  release();
  j->hash = h;
  return 0;
}

int main(void) {
  amx_permission();
  struct Job jobs[4] = {{16, 16, 16, 0, 0}, {3, 7, 11, 1, 0}, {9, 16, 2, 2, 0}, {13, 1, 16, 3, 0}};
  pthread_t t[4];
  for (int i = 0; i < 4; i++)
    pthread_create(&t[i], 0, work, &jobs[i]);
  for (int i = 0; i < 4; i++)
    pthread_join(t[i], 0);
  for (int i = 0; i < 4; i++)
    printf("thread%d %08x%08x\n", i, (unsigned)(jobs[i].hash >> 32), (unsigned)jobs[i].hash);
  fflush(stdout);
  // the child configures for itself (Linux does not copy tile data into it), the parent goes on
  pid_t p = fork();
  struct Job j = {16, 5, 8, p ? 4 : 5, 0};
  if (p)
    waitpid(p, 0, 0);
  work(&j);
  printf("%s %08x%08x\n", p ? "parent" : "child", (unsigned)(j.hash >> 32), (unsigned)j.hash);
  return 0;
}
