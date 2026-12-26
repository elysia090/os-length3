/* PID 1 for a private Linux VM. The kernel installs stdio and a read-once
 * argv descriptor. No OCI bundle, inherited host environment or shell parser. */
#define UNIT "vm-init"
#define ARENA 8192
#define ARENA_SERIAL 1
#include "../../toolchain/arena.h"
#include "exec.h"

static void check(i64 r, const char *op) {
  if (r >= 0) return;
  sys3(SYS_write, 2, (i64)op, slen(op));
  sys3(SYS_write, 2, (i64)"\n", 1);
  leave(125);
}

static void mount_fs(const char *type, const char *dir, u64 flags, const char *data) {
  check(sys6(SYS_mount, (i64)type, (i64)dir, (i64)type, flags | MS_NOSUID, (i64)data, 0), dir);
}

static int main_(int argc, char **argv, char **envp) {
  (void)argc; (void)argv; (void)envp;
  if (sys1(SYS_getpid, 0) != 1) return 125;
  mount_fs("proc", "/proc", MS_NODEV | MS_NOEXEC, 0);
  mount_fs("sysfs", "/sys", MS_NODEV | MS_NOEXEC | MS_RDONLY, 0);
  mount_fs("devtmpfs", "/dev", MS_NOEXEC, 0);
  i64 r = sys2(SYS_mkdir, (i64)"/dev/shm", 01777);
  if (r != -EEXIST) check(r, "mkdir /dev/shm");
  mount_fs("tmpfs", "/dev/shm", MS_NODEV, "mode=1777");
  /* The device links every distribution makes; <(...) needs the first. */
  static const char links[] =
    "/proc/self/fd\0/dev/fd\0/proc/self/fd/0\0/dev/stdin\0/proc/self/fd/1\0/dev/stdout\0/proc/self/fd/2\0/dev/stderr\0";
  for (const char *to = links; *to;) {
    const char *at = to + slen(to) + 1;
    check(sys2(SYS_symlink, (i64)to, (i64)at), at);
    to = at + slen(at) + 1;
  }
  mount_fs("tmpfs", "/tmp", MS_NODEV, "mode=1777");
  mount_fs("tmpfs", "/var/tmp", MS_NODEV, "mode=1777");
  mount_fs("tmpfs", "/run", MS_NODEV, "mode=0755");
  mount_fs("tmpfs", "/home", MS_NODEV, "mode=0700,uid=1000,gid=1000");
  mount_fs("tmpfs", "/workspace", MS_NODEV, "mode=0755,uid=1000,gid=1000");

  /* The kernel gives the loopback device its address as it comes up. */
  struct { char name[16]; short flags; char rest[22]; } lo = {"lo", 1 /* IFF_UP */, {0}};
  i64 net = sys3(SYS_socket, 2 /* AF_INET */, 2 /* SOCK_DGRAM */, 0);
  if (net >= 0) {
    check(sys3(SYS_ioctl, net, 0x8914 /* SIOCSIFFLAGS */, (i64)&lo), "loopback");
    sys1(SYS_close, net);
  } else if (net != -EAFNOSUPPORT) check(net, "socket");

  /* The first read is the checkpoint boundary. */
  char packed[3840 + SLACK], *args[257];
  i64 n = sys3(SYS_read, 3, (i64)packed, 3840);
  sys1(SYS_close, 3);
  if (n < 2 || !packed[0] || packed[n-1]) return 125;
  int count = 0;
  for (i64 i = 0; i < n; i += slen(packed + i) + 1) {
    if (count == 256) return 125;
    args[count++] = packed + i;
  }
  args[count] = 0;

  i64 pid = sys1(SYS_fork, 0);
  check(pid, "fork");
  if (!pid) {
    char vars[] = "PATH=/usr/local/bin:/usr/bin:/bin\0HOME=/home\0LANG=C\0"
                  "USER=worker\0TMPDIR=/tmp\0PYTHONDONTWRITEBYTECODE=1\0";
    char *env[7];
    u32 nenv = 0;
    for (char *v = vars; *v; v += slen(v) + 1) env[nenv++] = v;
    env[nenv] = 0;
    check(sys2(SYS_setgroups, 0, 0), "setgroups");
    check(sys3(SYS_setresgid, 1000, 1000, 1000), "setresgid");
    check(sys3(SYS_setresuid, 1000, 1000, 1000), "setresuid");
    check(sys6(SYS_prctl, 38 /* PR_SET_NO_NEW_PRIVS */, 1, 0, 0, 0, 0), "no_new_privs");
    check(sys1(SYS_chdir, (i64)"/workspace"), "chdir");
    r = exec_path(args, env, nenv);
    sys3(SYS_write, 2, (i64)"exec failed\n", 12);
    return r == -ENOENT ? 127 : 126;
  }
  for (;;) {
    int status;
    i64 child = sys4(SYS_wait4, -1, (i64)&status, 0, 0);
    if (child == -EINTR) continue;
    check(child, "wait4");
    if (child == pid) return exit_status(status);
  }
}
