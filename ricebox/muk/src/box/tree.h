/* The box's files, laid out once the root is the box's: every path here is looked up in it, with nothing of the host's
 * above it, so a link the root holds leads nowhere outside, however far up it says to go. */
#pragma once
#include "source.h"
#include "../linux/setup.h"

/* The root made the root. pivot_root leaves the host's under the same name, put on the box's, where `..` at the box's
 * root would step onto it: it is taken away before any path is looked up. */
static void turn_to(i64 root, const char *path) {
  ok(sys1(SYS_fchdir, root), "root.path: ", path);
  ok(sys2(SYS_pivot_root, (i64)".", (i64)"."), "pivot_root ", path);
  ok(sys2(SYS_umount2, (i64)".", MNT_DETACH), "umount: ", "the host's root");
}

/* The directories on the way to `path`, made where there are none; with `last`, `path` too. */
static void make_dirs(char *path, int last) {
  if (last) { /* itself first: those before it are mostly there */
    i64 r = mkdir(path);
    if (r >= 0 || r == -EEXIST) return;
    if (r != -ENOENT) die("mkdir ", path, r);
  }
  for (char *s = path + 1;; s++) {
    if (*s && *s != '/') continue;
    if (!*s && !last) return;
    char end = *s;
    *s = 0;
    i64 r = mkdir(path);
    *s = end;
    if (r < 0 && r != -EEXIST) die("mkdir ", path, r);
    if (!end) return;
  }
}
/* An empty file, where there is none (one made by another run on the same root meanwhile is as good). */
static void make_file(const char *path, u32 mode, const char *what) {
  i64 r = mknod(path, S_IFREG | mode, 0);
  if (r < 0 && r != -EEXIST) die(what, path, r);
}

/* ---- Mounts. */

/* What mount(2) calls a flag, as mount_setattr(2) calls it. */
static u64 attributes(u64 f) {
  return (f & (MS_RDONLY | MS_NOSUID | MS_NODEV | MS_NOEXEC)) | (f & MS_NOATIME ? 0x10 : 0) | (f & MS_STRICTATIME ? 0x20 : 0) |
         (f & MS_NODIRATIME ? 0x80 : 0) | (f & MS_NOSYMFOLLOW ? 0x200000 : 0);
}
/* What was taken of the host, given its options and put on what its destination leads to. */
static void place_taken(struct mount *m) {
  const u64 access_time = MS_NOATIME | MS_STRICTATIME;
  int timed = m->flags & access_time || m->clear & (access_time | MS_RELATIME);
  struct mount_attr a = {attributes(m->flags), attributes(m->clear) | (timed ? 0x70 /* MOUNT_ATTR__ATIME */ : 0), m->spread & MS_SPREAD, 0};
  if (a.set | a.clear | a.spread)
    ok(sys6(SYS_mount_setattr, m->tree, (i64)"", AT_EMPTY_PATH | (m->flags & MS_REC ? AT_RECURSIVE : 0), (i64)&a, sizeof a, 0), "mount: its options: ", m->to);
  enum { ONTO = 4 /* MOVE_MOUNT_F_EMPTY_PATH */ | 0x10 /* MOVE_MOUNT_T_SYMLINKS */ };
  i64 r = move_mount(m->tree, AT_FDCWD, m->to, ONTO);
  if (r == -ENOENT) { /* nothing is there: a directory is made for a directory, a file for anything else */
    __attribute__((uninitialized)) struct kstat st;
    ok(stat_at(m->tree, "", &st), "stat ", m->from);
    make_dirs(m->to, IS_DIR(st.mode));
    if (!IS_DIR(st.mode)) make_file(m->to, 0644, "mknod ");
    r = move_mount(m->tree, AT_FDCWD, m->to, ONTO);
  }
  ok(r, "mount ", m->to);
}
static void place_new(struct mount *m) {
  const char *from = m->from ? m->from : m->type;
  if (m->fresh) make_dirs(m->to, 1);
  i64 r = mount(from, m->to, m->type, m->flags, m->data);
  if (r == -ENOENT) make_dirs(m->to, 1), r = mount(from, m->to, m->type, m->flags, m->data);
  ok(r, "mount ", m->to);
  if (m->spread) ok(mount(0, m->to, 0, m->spread, 0), "mount: how it spreads: ", m->to);
}
static void place_mounts(void) {
  for (u32 i = 0; i < box.mounts.n; i++) {
    struct mount *m = &box.mounts.at[i];
    if (m->tree >= 0) place_taken(m);
    else place_new(m);
  }
}

/* ---- /dev, where it is the box's own: the devices, and the names a program looks for. */

static i64 make_device(int i) {
  const char *path = DEVICES[i].path;
  if (!box.user) return mknod(path, S_IFCHR | 0666, DEVICES[i].number);
  i64 r = mknod(path, S_IFREG | 0666, 0);
  return r >= 0 || r == -EEXIST ? move_mount(host_device[i], AT_FDCWD, path, MOVE_FROM_FD) : r;
}
static void make_devices(void) {
  for (int i = 0; i < NDEVICES; i++) {
    i64 r = make_device(i);
    if (r == -ENOENT) { /* a root with no /dev, and none mounted */
      if ((r = mkdir("/dev")) < 0 && r != -EEXIST) die("mkdir ", "/dev", r);
      r = make_device(i);
    }
    if (r < 0 && r != -EEXIST) die("a device: ", DEVICES[i].path, r);
  }
  ok(make_links(DEV_LINKS DEV_PTMX), "a link: ", "/dev");
}

/* ---- What is there and is not the box's to see, or to change. */

/* A mount there already given more flags, keeping those it may not lose (in a user namespace, those the host's had). */
static void restrict_mount(const char *path, u64 flags) {
  i64 r = mount(0, path, 0, MS_REMOUNT | MS_BIND | flags, 0);
  if (r == -EPERM) {
    struct statfs fs;
    ok(sys2(SYS_statfs, (i64)path, (i64)&fs), "statfs ", path);
    flags |= (fs.flags & (MS_NOSUID | MS_NODEV | MS_NOEXEC | MS_NOATIME | MS_NODIRATIME)) | (fs.flags & ST_RELATIME ? MS_RELATIME : 0);
    r = mount(0, path, 0, MS_REMOUNT | MS_BIND | flags, 0);
  }
  ok(r, "read-only: ", path);
}
/* A directory is hidden by an empty one (the same one for all), anything else by /dev/null. Which a path is, is asked
 * before anything is mounted there: a mount refused for being the wrong kind makes the kernel wait until no processor
 * can still be looking at it, which takes it longer than all the rest of hiding. */
static void hide_paths(void) {
  const char *empty = 0;
  __attribute__((uninitialized)) struct kstat st;
  /* (in a /dev not of muk's making, a /dev/null that is missing is said, not taken for a path with nothing to hide) */
  if (!box.own_dev && box.hidden.n) ok(stat_at(AT_FDCWD, "/dev/null", &st), "maskedPaths: ", "the box has no /dev/null to hide them by");
  for (u32 i = 0; i < box.hidden.n; i++) {
    const char *path = box.hidden.at[i];
    i64 r = stat_at(AT_FDCWD, path, &st);
    if (r == -ENOENT) continue;
    if (r >= 0) {
      if (!IS_DIR(st.mode)) r = mount("/dev/null", path, 0, MS_BIND, 0);
      else if (empty) r = mount(empty, path, 0, MS_BIND, 0);
      else r = mount("tmpfs", path, "tmpfs", MS_RDONLY, "size=0k"), empty = path;
    }
    ok(r, "maskedPaths: ", path);
  }
}
static void freeze_paths(void) {
  for (u32 i = 0; i < box.read_only_paths.n; i++) {
    const char *path = box.read_only_paths.at[i];
    i64 r = mount(path, path, 0, MS_BIND | MS_REC, 0);
    if (r == -ENOENT) continue;
    ok(r, "readonlyPaths: ", path);
    restrict_mount(path, MS_RDONLY | MS_REC);
  }
}
