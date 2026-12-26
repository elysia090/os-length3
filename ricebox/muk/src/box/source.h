/* What a box takes of the host: its root, what its binds bind, and what one in a user namespace is given only while it
 * sees the host's. All of it is opened while the host's paths still mean the host's, as copies held by descriptors, and
 * put where it goes once the root is the box's (tree.h). */
#pragma once
#include "lent.h"

/* The root is made ready to turn to: a copy of what is mounted at the directory that was opened (not at what its path
 * leads to by now), put on it. */
static i64 take_root(const char *path) {
  int named;
  ok(mount(0, "/", 0, MS_SLAVE | MS_REC, 0), "mount: ", "/ is not made the box's own");
  i64 dir = ok(taken(path, O_PATH, &named), "root.path: ", path);
  i64 root = ok(copy_tree(dir, "", AT_RECURSIVE), "root.path: ", path);
  ok(move_mount(root, dir, "", MOVE_FROM_FD | MOVE_TO_FD), "root.path: ", path);
  return root;
}

/* What a bind binds. A device is a box's where the one who lent it named that very device: no other file of a bind is
 * one. The host's own /proc or /sys, lent to one that can be the host's root, is read and not written. */
static void take_bind(struct mount *m) {
  int named;
  if (!m->from) bad("a bind has no source");
  i64 from = ok(taken(m->from, O_PATH, &named), "mount: its source: ", m->from);
  __attribute__((uninitialized)) struct kstat st;
  u64 must = MS_NODEV;
  if (named) {
    ok(stat_at(from, "", &st), "stat ", m->from);
    if ((st.mode & S_IFMT) == S_IFCHR || (st.mode & S_IFMT) == S_IFBLK) must = 0;
  }
  if (box.host_root) {
    struct statfs fs;
    ok(sys2(SYS_fstatfs, from, (i64)&fs), "statfs ", m->from);
    if (fs.type == PROC_MAGIC || fs.type == SYSFS_MAGIC) must |= MS_RDONLY;
  }
  m->flags |= must, m->clear &= ~must;
  m->tree = (int)ok(copy_tree(from, "", m->flags & MS_REC ? AT_RECURSIVE : 0), "mount: its source: ", m->from);
}
/* One in a user namespace is given a new /proc or /sys only where it sees one whole already: so made here, over the
 * host's, and carried in as a bind is. Its options are on it by then. */
static void take_kernel(struct mount *m) {
  const char *over = same(m->type, "proc") ? "/proc" : "/sys";
  ok(mount(m->from ? m->from : m->type, over, m->type, m->flags, m->data), "mount ", m->to);
  m->tree = (int)ok(copy_tree(AT_FDCWD, over, 0), "mount ", m->to);
  m->flags = m->clear = m->spread = 0;
}
/* A box's view of its cgroup: the one tree, mounted, where the host has one tree and the box may mount it (it has a
 * cgroup namespace, or is in no user namespace of its own); else what the host has there, bound. */
static void take_cgroups(struct mount *m) {
  struct statfs fs;
  int one = !sys2(SYS_statfs, (i64)"/sys/fs/cgroup", (i64)&fs) && fs.type == CGROUP2_MAGIC;
  if (one && (box.spaces & CLONE_NEWCGROUP || !(box.spaces & CLONE_NEWUSER))) { m->type = held("cgroup2"); return; }
  m->flags |= MS_BIND | MS_REC;
  m->tree = (int)ok(copy_tree(AT_FDCWD, "/sys/fs/cgroup", AT_RECURSIVE), "mount ", m->to);
}
static void take_mounts(void) {
  for (u32 i = 0; i < box.mounts.n; i++) {
    struct mount *m = &box.mounts.at[i];
    if (m->type && same(m->type, "cgroup")) take_cgroups(m);
    else if (m->flags & MS_BIND) take_bind(m);
    else if (box.user && (same(m->type, "proc") || same(m->type, "sysfs"))) take_kernel(m);
  }
}

/* The six devices every box has. One in a user namespace may make none, and is given the host's. */
static const struct { char path[16]; u16 number; } DEVICES[] = {
  {"/dev/null", 1 << 8 | 3}, {"/dev/zero", 1 << 8 | 5}, {"/dev/full", 1 << 8 | 7}, {"/dev/random", 1 << 8 | 8},
  {"/dev/urandom", 1 << 8 | 9}, {"/dev/tty", 5 << 8 | 0}};
enum { NDEVICES = sizeof DEVICES / sizeof DEVICES[0] };
static int host_device[NDEVICES];
static void take_devices(void) {
  for (int i = 0; i < NDEVICES; i++)
    host_device[i] = (int)ok(copy_tree(AT_FDCWD, DEVICES[i].path, 0), "a device: the host's: ", DEVICES[i].path);
}
