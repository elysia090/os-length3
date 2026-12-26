/* command: PID 1 of a private Linux machine that runs one program and ends as it ends. The kernel gives it standard
 * input, output and errors, and the program's words at a descriptor that is read once. There is no OCI bundle, no
 * environment of the host's, and no shell between. */
#define UNIT "command"
#define ARENA 8192 /* a path the program is looked for at */
#define ARENA_SERIAL 1
#include "../../../toolchain/arena.h"
#include "../linux/process.h"
#include "../linux/setup.h"

static i64 check(i64 r, const char *what) {
  if (r >= 0) return r;
  sys3(SYS_write, 2, (i64)what, (i64)slen(what));
  sys3(SYS_write, 2, (i64)"\n", 1);
  leave(125);
}
static void put(const char *type, const char *dir, u64 flags, const char *data) {
  check(mount(type, dir, type, flags | MS_NOSUID, data), dir);
}
static void build_root(void) {
  put("proc", "/proc", MS_NODEV | MS_NOEXEC, 0);
  put("sysfs", "/sys", MS_NODEV | MS_NOEXEC | MS_RDONLY, 0);
  put("devtmpfs", "/dev", MS_NOEXEC, 0);
  i64 r = mkdir("/dev/shm");
  if (r != -EEXIST) check(r, "mkdir /dev/shm");
  put("tmpfs", "/dev/shm", MS_NODEV, "mode=1777");
  check(make_links(DEV_LINKS), "/dev"); /* (a shell's <(...) needs the first) */
  put("tmpfs", "/tmp", MS_NODEV, "mode=1777");
  put("tmpfs", "/var/tmp", MS_NODEV, "mode=1777");
  put("tmpfs", "/run", MS_NODEV, "mode=0755");
  put("tmpfs", "/home", MS_NODEV, "mode=0700,uid=1000,gid=1000");
  put("tmpfs", "/workspace", MS_NODEV, "mode=0755,uid=1000,gid=1000");
  check(loopback_up(), "loopback");
}
static int run_as_worker(char **args) {
  char vars[] = "PATH=/usr/local/bin:/usr/bin:/bin\0HOME=/home\0LANG=C\0USER=worker\0TMPDIR=/tmp\0PYTHONDONTWRITEBYTECODE=1\0";
  char *env[7] = {0};
  u32 n = 0;
  for (char *v = vars; *v; v += slen(v) + 1) env[n++] = v;
  check(sys2(SYS_setgroups, 0, 0), "setgroups");
  check(sys3(SYS_setresgid, 1000, 1000, 1000), "setresgid");
  check(sys3(SYS_setresuid, 1000, 1000, 1000), "setresuid");
  check(prctl(PR_SET_NO_NEW_PRIVS, 1, 0), "no_new_privs");
  check(chdir("/workspace"), "chdir");
  i64 r = exec_path(args, env);
  sys3(SYS_write, 2, (i64)"exec failed\n", 12);
  return r == -ENOENT ? 127 : 126;
}

static int main_(int argc, char **argv, char **envp) {
  (void)argc; (void)argv; (void)envp;
  if (sys1(SYS_getpid, 0) != 1) return 125;
  build_root();

  /* This read is where a machine is copied: before it, nothing is any one program's. */
  enum { WORDS_FD = 3, BYTES = 3840, WORDS = 256 }; /* (as sods/linux/ARCHITECTURE.md has them) */
  char packed[BYTES + SLACK], *args[WORDS + 1];
  i64 n = sys3(SYS_read, WORDS_FD, (i64)packed, BYTES);
  close(WORDS_FD);
  if (n < 2 || !packed[0] || packed[n - 1]) return 125;
  int count = 0;
  for (i64 i = 0; i < n; i += (i64)slen(packed + i) + 1) {
    if (count == WORDS) return 125;
    args[count++] = packed + i;
  }
  args[count] = 0;

  i64 pid = check(sys1(SYS_fork, 0), "fork");
  if (!pid) return run_as_worker(args);
  for (;;) {
    int status;
    i64 child = sys4(SYS_wait4, -1, (i64)&status, 0, 0);
    if (child == -EINTR) continue;
    if (check(child, "wait4") == pid) return exit_status(status);
  }
}
