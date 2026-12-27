/* Text, without a C library. */
#pragma once
#include "../../../toolchain/word.h"

enum { U32_DIGITS = sizeof "4294967295" - 1, U64_DIGITS = sizeof "18446744073709551615" - 1 };
/* `v` in decimal at `to`; where it ends (no NUL is put there). */
static inline char *decimal(char *to, u64 v) {
  char digits[U64_DIGITS];
  u32 n = 0;
  do digits[n++] = (char)('0' + v % 10); while (v /= 10);
  while (n) *to++ = digits[--n];
  return to;
}
static inline char *append(char *to, const char *s) {
  while (*s) *to++ = *s++;
  return to;
}
/* What follows `prefix` in `s`, or 0 where `s` does not begin with it. */
static inline char *after(const char *s, const char *prefix) {
  while (*prefix && *prefix == *s) prefix++, s++;
  return *prefix ? 0 : (char *)s;
}
/* A number of at most `most` read at *s, which is left after it; -1 where there is none, or a greater one. */
static inline i64 number(char **s, u64 most) {
  u64 v = 0;
  char *from = *s;
  for (; **s >= '0' && **s <= '9'; ++*s)
    if ((v = v * 10 + (u64)(**s - '0')) > most) return -1;
  return *s == from ? -1 : (i64)v;
}
