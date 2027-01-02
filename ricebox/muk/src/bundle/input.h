/* The runner and the parser benchmark charge the same space for config.json.
 * Both limits are muk policy. The input buffer includes the terminating NUL.
 * The arena also pays for list growth, including the buffers it leaves behind. */
#pragma once
#define ARENA (4 << 20)
#define ARENA_SERIAL 1 /* clone gives the child a separate address space */
#include "../../../toolchain/arena.h"
#include "../linux/fail.h"

enum { CONFIG_BUFFER_BYTES = 1 << 20 };

/* A full read leaves no room for the terminator. Never parse a prefix. */
static u64 read_text(i64 fd, u8 *text) {
  u64 n = 0;
  while (n < CONFIG_BUFFER_BYTES) {
    i64 got = ok(sys3(SYS_read, fd, (i64)(text + n), (i64)(CONFIG_BUFFER_BYTES - n)), "read ", "config.json");
    if (!got) {
      text[n] = 0;
      return n;
    }
    n += (u64)got;
  }
  fail("config.json: ", "it is longer than is read");
}
