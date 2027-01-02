/* How a runner ends when it cannot go on: `muk: WHAT ABOUT (errno N)` on standard error, and status 1. */
#pragma once
#include "calls.h"
#include "text.h"

/* Preserve the runner's 560-byte diagnostic limit, including the unit
 * prefix. The optional errno and final newline always fit after it. */
enum { MESSAGE_BYTES = 560, SUFFIX_BYTES = sizeof " (errno )\n" - 1 + U64_DIGITS };
__attribute__((noreturn, cold)) static void die_parts(const char *what, const char *about, const char *name, i64 error) {
  char line[MESSAGE_BYTES + SUFFIX_BYTES], *at = line, *last = line + MESSAGE_BYTES;
  const char *parts[] = {UNIT ": ", what, about, name};
  for (u64 i = 0; i < sizeof parts / sizeof *parts; i++)
    for (const char *s = parts[i]; *s && at < last; s++) *at++ = *s;
  if (error < 0) at = append(decimal(append(at, " (errno "), 0 - (u64)error), ")");
  *at++ = '\n';
  sys3(SYS_write, 2, (i64)line, at - line);
  leave(1);
}
__attribute__((noreturn, cold)) static void die(const char *what, const char *about, i64 error) {
  die_parts(what, about, "", error);
}
__attribute__((noreturn, cold)) static void fail(const char *what, const char *about) { die(what, about, 0); }
/* What the kernel answered, where it is not a refusal. */
static inline i64 ok(i64 r, const char *what, const char *about) {
  if (r < 0) die(what, about, r);
  return r;
}
