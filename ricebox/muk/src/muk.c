/* muk: one OCI bundle's process, started in a box of its own and waited for. The host's kernel is the machine, and a box
 * is its namespaces. How a run goes, and what is held where, is in ../ARCHITECTURE.md.
 *
 *   muk run [-b BUNDLE] [--console-socket PATH] [--lend PATH]... [--ids FIRST-LAST] [--cgroup DIR] [ID] */
#define UNIT "muk"
#define ARENA (4 << 20) /* config.json and all that is made of it */
#define ARENA_SERIAL 1  /* one thread; clone makes a process with a memory of its own */
#include "../../toolchain/arena.h"
#include "bundle/floor.h"
#include "box/enter.h"

static const char *cgroup; /* --cgroup */

/* ---- What was asked. */

/* config.json, whole, with a NUL after it. */
static u8 *load(u64 *size) {
  enum { MOST = 1 << 20 };
  i64 fd = ok(open("config.json", O_RDONLY), "open ", "config.json");
  if (fd < 3) {
    /* It was started with standard input, output or error closed, and what it opens would take their places, the box's
     * too: /dev/null is put there, and this opened again past them. */
    close(fd);
    do fd = ok(sys3(SYS_open, (i64)"/dev/null", O_RDWR, 0), "open ", "/dev/null"); while (fd < 3);
    close(fd);
    fd = ok(open("config.json", O_RDONLY), "open ", "config.json");
  }
  u8 *text = grab(MOST + 1);
  u64 n = 0;
  for (i64 got; (got = ok(sys3(SYS_read, fd, (i64)(text + n), (i64)(MOST - n)), "read ", "config.json")) > 0;) n += (u64)got;
  if (n == MOST) bad("it is longer than is read");
  close(fd);
  text[n] = 0, *size = n;
  return text;
}
__attribute__((noreturn, cold)) static void usage(void) {
  fail("usage: ", "muk run [-b BUNDLE] [--console-socket PATH] [--lend PATH]... [--ids FIRST-LAST] [--cgroup DIR] [ID]");
}
static void read_command(int argc, char **argv) {
  const char *bundle = 0;
  int i = 2;
  if (argc < 2 || !same(argv[1], "run")) usage();
  for (; i + 1 < argc && argv[i][0] == '-'; i += 2) {
    const char *option = argv[i];
    char *value = argv[i + 1];
    if (same(option, "-b") || same(option, "--bundle")) bundle = value;
    else if (same(option, "--console-socket")) console_path = value;
    else if (same(option, "--cgroup")) cgroup = value;
    else if (same(option, "--lend")) lend(value);
    else if (same(option, "--ids")) lend_ids(value);
    else usage();
  }
  /* What is left is the box's name, one word and no option: nothing given is passed over unread. */
  if (i < argc && (argv[i][0] == '-' || i + 1 < argc)) usage();
  if (bundle) ok(chdir(bundle), "the bundle: ", bundle);
}

/* ---- The namespaces it is in, and the box. */

/* Whether an open namespace is the one muk itself is in, the host's. */
static int is_hosts(i64 fd, const char *file, const char *path) {
  char own[32];
  __attribute__((uninitialized)) struct kstat its, mine;
  *append(append(own, "/proc/self/ns/"), file) = 0;
  ok(stat_at(fd, "", &its), "stat ", path);
  ok(stat_at(AT_FDCWD, own, &mine), "stat ", own);
  return its.dev == mine.dev && its.ino == mine.ino;
}
static void join_namespace(u32 flag, const char *path) {
  static int hidden;
  int named, kind = 0;
  i64 fd = ok(taken(path, O_RDONLY, &named), "linux.namespaces: its path: ", path);
  while (SPACES[kind].flag != flag) kind++;
  if (is_hosts(fd, SPACES[kind].file, path)) {
    if (flag != CLONE_NEWNET) fail("config.json: linux.namespaces: the host's own is no box's to join: ", path);
    /* The host's network, lent: the box is in it by being made here. (One who is not root may join none, not even its
     * own: the kernel asks a privilege over it for the asking.) */
    close(fd);
    return;
  }
  /* What is in a namespace joined can see the box's process from the moment it is made, while it is still this program
   * and holds the host's root: it is made as one not to be traced, or read through /proc, until it is the box's program. */
  if (!hidden) ok(prctl(PR_SET_DUMPABLE, 0, 0), "dumpable: ", "not cleared before joining"), hidden = 1;
  ok(sys2(SYS_setns, fd, flag), "setns ", path);
  close(fd);
}
/* The user's first: it says what one may do in the others. */
static void join_namespaces(void) {
  for (int user = 1; user >= 0; user--)
    for (u32 i = 0; i < box.njoined; i++)
      if ((box.joined[i].flag == CLONE_NEWUSER) == user) join_namespace(box.joined[i].flag, box.joined[i].path);
}

/* The box's process, made in its namespaces; and, where a cgroup was lent it, in that, which it is then never out of:
 * what it may use of the machine is what the one who made the cgroup set. (Its cgroup namespace begins where it is, so
 * it makes that one itself.) */
static i64 make_process(void) {
  if (!cgroup) return ok(sys6(SYS_clone, (i64)(box.spaces | SIGCHLD), 0, 0, 0, 0, 0), "clone: ", "the box's namespaces are not made");
  i64 into = ok(open(cgroup, O_RDONLY | O_DIRECTORY), "--cgroup: ", cgroup);
  struct { u64 flags, pidfd, child_tid, parent_tid, exit_signal, stack, stack_size, tls, set_tid, set_tid_size, cgroup; } how = {
    .flags = (box.spaces & ~(u64)CLONE_NEWCGROUP) | CLONE_INTO_CGROUP, .exit_signal = SIGCHLD, .cgroup = (u64)into};
  i64 pid = ok(sys2(SYS_clone3, (i64)&how, sizeof how), "--cgroup: the box is not made in it: ", cgroup);
  if (pid) close(into);
  return pid;
}

static void write_to(const char *path, const char *text, u64 n) {
  i64 fd = ok(open(path, O_WRONLY), "open ", path);
  ok(sys3(SYS_write, fd, (i64)text, (i64)n), "write ", path);
  close(fd);
}
/* Who is who in the box's user namespace, said from outside by the one that made it. */
static void map_users(i64 pid) {
  char path[48], *file = decimal(append(path, "/proc/"), (u64)pid);
  for (int which = UIDS; which <= GIDS; which++) {
    char *text = (char *)grab(box.map[which].n * 63ull), *to = text;
    for (u32 i = 0; i < box.map[which].n; i++) {
      const struct mapped *m = &box.map[which].at[i];
      to = append(decimal(append(decimal(append(decimal(to, m->in), " "), m->out), " "), m->n), "\n");
    }
    if (which == GIDS && sys1(SYS_geteuid, 0)) { /* one who is not root may map only itself, once its box may not set groups */
      *append(file, "/setgroups") = 0;
      write_to(path, "deny", 4);
    }
    *append(file, which == GIDS ? "/gid_map" : "/uid_map") = 0;
    write_to(path, text, (u64)(to - text));
  }
}

/* Every signal is waited for and none taken: one sent to muk is passed on, and the box's end is one of them. */
static int wait_for(i64 pid, const u64 *all) {
  for (;;) {
    struct { int signo, error, code; u8 rest[116]; } info;
    int status = 0;
    i64 signal = sys4(SYS_rt_sigtimedwait, (i64)all, (i64)&info, 0, 8);
    if (signal == -EINTR) continue;
    ok(signal, "signals: ", "not waited for");
    if (signal == SIGCHLD) {
      if (sys4(SYS_wait4, pid, (i64)&status, WNOHANG, 0) == pid) return exit_status(status);
    } else if (info.code <= 0) sys2(SYS_kill, pid, signal); /* one a process sent: what the terminal sends, the box has had */
  }
}

static int main_(int argc, char **argv, char **envp) {
  u64 *aux = (u64 *)envp;
  while (*aux++) {}
  /* One who is not root is lent, by the kernel, the user it is and no other: there is nothing left to hold it to. */
  for (; aux[0]; aux += 2) if (aux[0] == 12 /* AT_EUID */ && aux[1]) ids_first = 0, ids_last = ~0ull;
  read_command(argc, argv);

  u64 n;
  u8 *text = load(&n);
  read_config(text, n);
  hold_floor(ids_first, ids_last);
  /* A terminal's other end is someone's, or there is no terminal: muk keeps none. */
  if (box.terminal && !console_path) bad("process.terminal: its other end goes to the one who asks for it, and no one has (--console-socket)");
  if (!box.terminal && console_path) fail("--console-socket: ", "config.json asks for no terminal (process.terminal)");

  join_namespaces();
  u64 all = ~0ull, mask = 0;
  int pipe[2];
  ok(sigmask(SIG_BLOCK, &all, &mask), "signals: ", "not blocked");
  ok(sys2(SYS_pipe2, (i64)pipe, O_CLOEXEC), "pipe", "");
  i64 pid = make_process();
  if (!pid) enter(&mask, pipe, cgroup != 0);
  if (box.spaces & CLONE_NEWUSER) map_users(pid);
  /* The reading end is kept through this, so that a box that refused to start is reaped for its own status. */
  let_child_go(pipe[1]);
  close(pipe[0]);
  return wait_for(pid, &all);
}
