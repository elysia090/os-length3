/* The numbers of the x86-64 Linux ABI muk's programs use beyond toolchain/sys.h. Nothing here calls the kernel. */
#pragma once
#include "../../../toolchain/word.h"

enum {
  SYS_stat = 4, SYS_poll = 7, SYS_rt_sigprocmask = 14, SYS_ioctl = 16, SYS_nanosleep = 35, SYS_getpid = 39,
  SYS_socket = 41, SYS_connect = 42, SYS_sendmsg = 46, SYS_recvmsg = 47, SYS_bind = 49, SYS_listen = 50,
  SYS_execve = 59, SYS_wait4 = 61, SYS_kill = 62, SYS_fcntl = 72, SYS_chdir = 80, SYS_fchdir = 81, SYS_symlink = 88,
  SYS_fchown = 93, SYS_umask = 95, SYS_geteuid = 107, SYS_setsid = 112, SYS_setgroups = 116, SYS_setresuid = 117,
  SYS_setresgid = 119, SYS_capset = 126, SYS_rt_sigtimedwait = 128, SYS_mknod = 133, SYS_statfs = 137, SYS_fstatfs = 138,
  SYS_sched_setscheduler = 144, SYS_pivot_root = 155, SYS_prctl = 157, SYS_chroot = 161, SYS_mount = 165,
  SYS_umount2 = 166, SYS_sethostname = 170, SYS_setdomainname = 171, SYS_clock_settime = 227, SYS_unshare = 272,
  SYS_accept4 = 288, SYS_signalfd4 = 289, SYS_prlimit64 = 302, SYS_setns = 308, SYS_seccomp = 317, SYS_open_tree = 428,
  SYS_move_mount = 429, SYS_clone3 = 435, SYS_close_range = 436, SYS_openat2 = 437, SYS_mount_setattr = 442,
};
enum { EPERM = 1, ENXIO = 6, EAGAIN = 11, EACCES = 13, ENOTDIR = 20, EPIPE = 32, EAFNOSUPPORT = 97 };
enum { O_NOCTTY = 0400, O_DIRECTORY = 0200000, O_PATH = 010000000 };
enum { SIGKILL = 9, SIGCHLD = 17, SIG_BLOCK = 0, SIG_SETMASK = 2, WNOHANG = 1, F_SETFL = 4 };

/* Files and mounts. */
enum { S_IFCHR = 0020000, S_IFBLK = 0060000, S_IFREG = 0100000, S_IFMT = 0170000 };
enum { AT_SYMLINK_NOFOLLOW = 0x100, AT_EMPTY_PATH = 0x1000, AT_RECURSIVE = 0x8000 };
enum { RESOLVE_BENEATH = 8, OPEN_TREE_CLONE = 1, MOVE_FROM_FD = 4 /* MOVE_MOUNT_F_EMPTY_PATH */,
       MOVE_TO_FD = 0x40 /* MOVE_MOUNT_T_EMPTY_PATH */, MNT_DETACH = 2 };
enum {
  MS_RDONLY = 1, MS_NOSUID = 2, MS_NODEV = 4, MS_NOEXEC = 8, MS_SYNCHRONOUS = 16, MS_REMOUNT = 32, MS_DIRSYNC = 128,
  MS_NOSYMFOLLOW = 256, MS_NOATIME = 1024, MS_NODIRATIME = 2048, MS_BIND = 4096, MS_MOVE = 8192, MS_REC = 16384,
  MS_UNBINDABLE = 1 << 17, MS_PRIVATE = 1 << 18, MS_SLAVE = 1 << 19, MS_SHARED = 1 << 20, MS_RELATIME = 1 << 21,
  MS_STRICTATIME = 1 << 24, MS_LAZYTIME = 1 << 25,
};
#define MS_SPREAD (MS_UNBINDABLE | MS_PRIVATE | MS_SLAVE | MS_SHARED)
struct mount_attr { u64 set, clear, spread, userns; };
struct statfs { u64 type, bsize, blocks, bfree, bavail, files, ffree, fsid, namelen, frsize, flags, spare[4]; };
enum { ST_RELATIME = 4096, PROC_MAGIC = 0x9fa0, SYSFS_MAGIC = 0x62656572, CGROUP2_MAGIC = 0x63677270 };

/* Processes. */
enum {
  CLONE_NEWTIME = 0x00000080, CLONE_NEWNS = 0x00020000, CLONE_NEWCGROUP = 0x02000000, CLONE_NEWUTS = 0x04000000,
  CLONE_NEWIPC = 0x08000000, CLONE_NEWUSER = 0x10000000, CLONE_NEWPID = 0x20000000, CLONE_NEWNET = 0x40000000,
};
#define CLONE_INTO_CGROUP 0x200000000ull
enum { PR_SET_PDEATHSIG = 1, PR_SET_DUMPABLE = 4, PR_SET_KEEPCAPS = 8, PR_CAPBSET_DROP = 24, PR_SET_NO_NEW_PRIVS = 38,
       PR_CAP_AMBIENT = 47, PR_CAP_AMBIENT_RAISE = 2, SECCOMP_SET_MODE_FILTER = 1, CLOSE_RANGE_CLOEXEC = 4 };

/* Terminals and sockets. */
enum { TCGETS = 0x5401, TCFLSH = 0x540b, TCIFLUSH = 0, TIOCSCTTY = 0x540e, TIOCGPGRP = 0x540f, TIOCSTI = 0x5412, TIOCSWINSZ = 0x5414,
       TIOCLINUX = 0x541c, TIOCGPTPEER = 0x5441, TIOCSPTLCK = 0x40045431, TIOCSIG = 0x40045436 };
#define TIOCGPTN 0x80045430u
enum { AF_UNIX = 1, AF_INET = 2, AF_VSOCK = 40, SOCK_STREAM = 1, SOCK_DGRAM = 2, SOL_SOCKET = 1, SCM_RIGHTS = 1,
       MSG_CMSG_CLOEXEC = 0x40000000, SIOCSIFFLAGS = 0x8914, IFF_UP = 1 };
struct sockaddr_un { u16 family; char path[108]; };
struct iovec1 { void *base; u64 len; };
struct msghdr { void *name; u32 name_len; struct iovec1 *said; u64 saids; void *control; u64 control_len; int flags; };
struct rights { u64 len; int level, type, fd, pad; }; /* a message's one descriptor (SCM_RIGHTS) */
/* CMSG_LEN(sizeof(int)) ends after the descriptor. The trailing alignment
 * pad belongs to the storage (CMSG_SPACE), not the transmitted length. */
enum { RIGHTS_LENGTH = __builtin_offsetof(struct rights, pad) };
_Static_assert(RIGHTS_LENGTH == 20 && sizeof(struct rights) == 24, "x86-64 SCM_RIGHTS layout");
/* The kernel defines these separately, even though they have equal size. */
enum { SIGINFO_BYTES = 128, SIGNALFD_BYTES = 128 };
