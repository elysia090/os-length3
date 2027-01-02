/* JSON read where it lies: a string is used in its place in the text, a NUL put over its closing quote, so nothing is
 * copied. The text ends with a NUL. What is not JSON ends the run, in words (`fail`, linux/fail.h). */
#pragma once
#include "../linux/fail.h"

static u8 *at; /* where the reader is */

__attribute__((noreturn, cold)) static void bad(const char *why) { fail("config.json: ", why); }
__attribute__((noreturn, cold)) static void malformed(void) { bad("it is not as JSON is written"); }

/* The next byte that is not white space; 0 at the text's end. */
static u8 peek(void) {
  while (*at == ' ' || *at == '\t' || *at == '\n' || *at == '\r') at++;
  if (*at && *at < ' ') malformed();
  return *at;
}
static void take(u8 c) {
  if (peek() != c) malformed();
  at++;
}
/* true, false or null, where the reader is. */
static int word(const char *w) {
  char *end = after((char *)at, w);
  if (end) at = (u8 *)end;
  return end != 0;
}

/* ---- Strings. */

static u32 hex4(void) {
  u32 v = 0;
  for (int i = 0; i < 4; i++) {
    u8 c = *at++;
    u32 digit = c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : 16;
    if (digit == 16) bad("a \\u is not four hex digits");
    v = v << 4 | digit;
  }
  return v;
}
/* The character a backslash and what follows it stand for; of a \u, its one UTF-16 unit. */
static u32 escape(void) {
  u32 c = *at++;
  if (c == 'n') c = '\n';
  else if (c == 't') c = '\t';
  else if (c == 'r') c = '\r';
  else if (c == 'b') c = '\b';
  else if (c == 'f') c = '\f';
  else if (c == 'u') c = hex4();
  else if (c != '"' && c != '\\' && c != '/') bad("a string escapes what is not escaped");
  return c;
}
static u8 *utf8(u8 *to, u32 c) {
  if (c < 0x80) return *to++ = (u8)c, to;
  if (c < 0x800) *to++ = (u8)(0xc0 | c >> 6);
  else {
    if (c < 0x10000) *to++ = (u8)(0xe0 | c >> 12);
    else *to++ = (u8)(0xf0 | c >> 18), *to++ = (u8)(0x80 | (c >> 12 & 63));
    *to++ = (u8)(0x80 | (c >> 6 & 63));
  }
  *to++ = (u8)(0x80 | (c & 63));
  return to;
}
/* A string, in its place. One with escapes gets shorter there, so it never reaches what is still to be read. */
static char *string(void) {
  take('"');
  u8 *s = at;
  while (*at != '"' && *at != '\\' && *at >= ' ') at++;
  u8 *to = at;
  for (;;) {
    u32 c = *at++;
    if (c == '"') break;
    if (c < ' ') bad("a string does not end");
    if (c != '\\') { *to++ = (u8)c; continue; }
    c = escape();
    if (c >= 0xd800 && c < 0xdc00 && at[0] == '\\' && at[1] == 'u')
      at += 2, c = 0x10000 + ((c - 0xd800) << 10) + ((hex4() - 0xdc00) & 0x3ff);
    if (!c) bad("a string holds a NUL");
    to = utf8(to, c);
  }
  *to = 0;
  return (char *)s;
}
/* A string no one reads: checked, and not made the kernel's kind, so it may hold a NUL. */
static void skip_string(void) {
  take('"');
  for (u8 c; (c = *at++) != '"';) {
    if (c < ' ') bad("a string does not end");
    if (c == '\\') escape();
  }
}

/* ---- Numbers and truth. */

static int digit(void) { return *at >= '0' && *at <= '9'; }
/* A whole number up to `most`: none below zero, none with a fraction, none cut to fit. */
static u64 natural(u64 most) {
  static const char wanted[] = "a whole number, zero or more, is wanted";
  peek();
  if (!digit()) bad(wanted);
  u64 v = 0;
  for (; digit(); at++) {
    u64 d = (u64)(*at - '0');
    if (d > most || v > (most - d) / 10) bad("a number is greater than what it sets can be");
    v = v * 10 + d;
  }
  if (*at == '.' || (*at | 32) == 'e') bad(wanted);
  return v;
}
static u8 boolean(void) {
  peek();
  if (word("true")) return 1;
  if (word("false")) return 0;
  bad("true or false is wanted");
}
static void skip_digits(void) {
  if (!digit()) malformed();
  while (digit()) at++;
}
static void skip_number(void) {
  if (*at == '-') at++;
  if (*at == '0') at++;
  else skip_digits();
  if (*at == '.') at++, skip_digits();
  if ((*at | 32) == 'e') {
    at++;
    if (*at == '+' || *at == '-') at++;
    skip_digits();
  }
}

/* ---- Objects and arrays. */

/* The next member's key, the reader at its value; 0 at the object's end. A member that is null is as if it were not
 * there, as runc reads it. */
static char *member(int *first) {
  for (;;) {
    if (peek() == '}') return at++, (char *)0;
    if (!*first) take(',');
    *first = 0;
    char *key = string();
    take(':');
    if (peek() != 'n') return key;
    if (!word("null")) malformed();
  }
}
/* Whether the array has another element, the reader at it. */
static int element(int *first) {
  if (peek() == ']') return at++, 0;
  if (!*first) take(',');
  *first = 0;
  return 1;
}
#define OBJECT(key) for (int first_ = (take('{'), 1); ((key) = member(&first_));)
#define ARRAY for (int first_ = (take('['), 1); element(&first_);)

/* Past one value, whatever it is. It is followed down the stack, so only so deep. */
static void skip_nested(u32 depth) {
  if (depth > 128) bad("a value is nested too deeply");
  u8 c = peek();
  if (c == '"') skip_string();
  else if (c == '[') { ARRAY skip_nested(depth + 1); }
  else if (c == '{') {
    int first = (at++, 1);
    for (; peek() != '}'; first = 0) {
      if (!first) take(',');
      skip_string(), take(':'), skip_nested(depth + 1);
    }
    at++;
  } else if (!word("true") && !word("false") && !word("null")) skip_number();
}
static void skip(void) { skip_nested(0); }
