/* Time, and how it is said. */
#pragma once
#include "../src/linux/fail.h"

static u64 now(void) { /* nanoseconds, from no moment in particular */
  struct { i64 s, ns; } t;
  ok(sys2(SYS_clock_gettime, 1 /* CLOCK_MONOTONIC */, (i64)&t), "clock_gettime", "");
  return (u64)t.s * 1000000000 + (u64)t.ns;
}
static u64 count_of(char *s, const char *what) {
  i64 n = number(&s, 10000000);
  if (n <= 0 || *s) fail("a number of runs is wanted: ", what);
  return (u64)n;
}
static char *microseconds(char *to, u64 ns) {
  to = append(decimal(to, ns / 1000), ".");
  return append(decimal(to, ns / 100 % 10), " us");
}
static void print(const char *line, char *end) { *end++ = '\n', sys3(SYS_write, 1, (i64)line, end - line); }
