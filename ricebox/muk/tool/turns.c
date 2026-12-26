/* Several programs with the same arguments, run in turns, and how long one run of each takes from its start to its end.
 *   turns RUNS N PROGRAM... (N of them) ARGUMENT... */
#define UNIT "turns"
#define ARENA (64 << 20)
#define ARENA_SERIAL 1
#include "../../toolchain/arena.h"
#include "../src/linux/fail.h"
#include "clock.h"

static void sort(u64 *a, u64 n) { /* by insertion, from ever smaller distances */
  for (u64 gap = n / 2; gap; gap /= 2)
    for (u64 i = gap; i < n; i++)
      for (u64 k = i; k >= gap && a[k - gap] > a[k]; k -= gap) { u64 v = a[k]; a[k] = a[k - gap], a[k - gap] = v; }
}
static int main_(int argc, char **argv, char **envp) {
  if (argc < 4) fail("usage: ", "turns RUNS N PROGRAM... ARGUMENT...");
  u64 runs = count_of(argv[1], argv[1]), programs = count_of(argv[2], argv[2]);
  if ((u64)argc < 3 + programs) fail("usage: ", "turns RUNS N PROGRAM... ARGUMENT...");
  char **program = argv + 3, **arguments = program + programs - 1; /* (its own name goes before them) */
  u64 *took = (u64 *)grab(runs * programs * sizeof *took);
  for (u64 run = 0; run < runs; run++)
    for (u64 turn = 0; turn < programs; turn++) {
      u64 p = run & 1 ? programs - 1 - turn : turn, began = now();
      i64 pid = ok(sys1(SYS_fork, 0), "fork", "");
      if (!pid) sys3(SYS_execve, (i64)program[p], (i64)arguments, (i64)envp), leave(127);
      int status = 0;
      ok(sys4(SYS_wait4, pid, (i64)&status, 0, 0), "wait4", "");
      took[p * runs + run] = now() - began;
      if (status) fail("it did not end well: ", program[p]);
    }
  for (u64 p = 0; p < programs; p++) {
    char line[200];
    u64 *of = took + p * runs;
    sort(of, runs);
    char *to = append(microseconds(append(line, "run a box          "), of[runs / 2]), " each (median)   ");
    print(line, append(append(microseconds(to, of[runs / 10]), " (fastest tenth)   "), slen(program[p]) < 80 ? program[p] : ""));
  }
  return 0;
}
