/* config.json read, and the floor put in, RUNS times, with no box made.   parse FILE RUNS */
#define UNIT "parse"
#define ARENA (4 << 20)
#define ARENA_SERIAL 1
#include "../../toolchain/arena.h"
#include "../src/bundle/floor.h"
#include "clock.h"

static int main_(int argc, char **argv, char **envp) {
  (void)envp;
  if (argc != 3) fail("usage: ", "parse FILE RUNS");
  u64 runs = count_of(argv[2], argv[2]);
  static u8 file[1 << 20];
  i64 fd = ok(open(argv[1], O_RDONLY), "open ", argv[1]), n = ok(sys3(SYS_read, fd, (i64)file, sizeof file), "read ", argv[1]);
  u64 began = now();
  for (u64 i = 0; i < runs; i++) {
    used = 0;
    memset(&box, 0, sizeof box);
    u8 *text = grab((u64)n + 1);
    memcpy(text, file, (u64)n), text[n] = 0;
    read_config(text, (u64)n);
    hold_floor(0, ID);
  }
  char line[80];
  print(line, append(microseconds(append(line, "read config.json   "), (now() - began) / runs), " each"));
  return 0;
}
