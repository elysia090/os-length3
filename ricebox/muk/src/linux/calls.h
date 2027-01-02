/* The kernel's calls by name. Each returns what the kernel did: a result, or an errno below zero. */
#pragma once
#include "../../../toolchain/sys.h"
#include "abi.h"

static inline i64 open(const char *path, u64 flags) { return sys3(SYS_open, (i64)path, (i64)(flags | O_CLOEXEC), 0); }
static inline i64 close(i64 fd) { return sys1(SYS_close, fd); }
static inline i64 mkdir(const char *path) { return sys2(SYS_mkdir, (i64)path, 0755); }
static inline i64 mknod(const char *path, u32 mode, u32 device) { return sys3(SYS_mknod, (i64)path, mode, device); }
static inline i64 chdir(const char *path) { return sys1(SYS_chdir, (i64)path); }
static inline i64 ioctl(i64 fd, u64 what, i64 with) { return sys3(SYS_ioctl, fd, (i64)what, with); }
static inline i64 prctl(i64 what, i64 a, i64 b) { return sys6(SYS_prctl, what, a, b, 0, 0, 0); }
static inline i64 stat_at(i64 dir, const char *path, struct kstat *into) { /* an empty path: `dir` itself */
  return sys4(SYS_newfstatat, dir, (i64)path, (i64)into, *path ? 0 : AT_EMPTY_PATH);
}
static inline i64 mount(const char *what, const char *to, const char *type, u64 flags, const char *data) {
  return sys6(SYS_mount, (i64)what, (i64)to, (i64)type, (i64)flags, (i64)data, 0);
}
/* A copy of what is mounted at `path` (empty: at `dir` itself), held by a descriptor and mounted nowhere yet. */
static inline i64 copy_tree(i64 dir, const char *path, u64 more) {
  return sys3(SYS_open_tree, dir, (i64)path, (i64)(OPEN_TREE_CLONE | O_CLOEXEC | (*path ? 0 : AT_EMPTY_PATH) | more));
}
static inline i64 move_mount(i64 tree, i64 dir, const char *path, u64 how) {
  return sys6(SYS_move_mount, tree, (i64)"", dir, (i64)path, (i64)how, 0);
}
static inline i64 sigmask(int how, const u64 *set, u64 *old) { return sys4(SYS_rt_sigprocmask, how, (i64)set, (i64)old, sizeof *set); }
