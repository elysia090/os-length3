/* How a runner ends when it cannot go on: `muk: WHAT ABOUT (errno N)` on standard error, and status 1. */
#pragma once
#include "calls.h"
#include "text.h"

__attribute__((noreturn, cold)) static void die(const char *what, const char *about, i64 error) {
  char line[600], *at = line, *last = line + sizeof line - 40;
  const char *parts[] = {UNIT ": ", what, about};
  for (int i = 0; i < 3; i++)
    for (const char *s = parts[i]; *s && at < last; s++) *at++ = *s;
  if (error < 0) at = append(decimal(append(at, " (errno "), (u64)-error), ")");
  *at++ = '\n';
  sys3(SYS_write, 2, (i64)line, at - line);
  leave(1);
}
__attribute__((noreturn, cold)) static void fail(const char *what, const char *about) { die(what, about, 0); }
/* What the kernel answered, where it is not a refusal. */
static inline i64 ok(i64 r, const char *what, const char *about) {
  if (r < 0) die(what, about, r);
  return r;
}
