/* The machine's root: the host's files, which stay as they are, under a memory that takes what is written. */
#pragma once
#include "../linux/setup.h"
#include "port.h"

static void make(const char *dir) {
  i64 r = mkdir(dir);
  if (r != -EEXIST) check(r, dir);
}
static void put(const char *what, const char *dir, const char *type, u64 flags, const char *data) {
  check(mount(what, dir, type, flags, data), dir);
}
/* The host's port is named by the place of its device among the others, and comes up when it does. */
static void open_port(void) {
  for (int tries = 0;; tries++) {
    char name[] = "/dev/vport0p1";
    name[10] = (char)('0' + tries % 10);
    i64 fd = open(name, O_RDWR | O_NONBLOCK);
    if (fd >= 0) { port = (int)fd; return; }
    if (tries == 20000) fail("the host's port", fd);
    if (tries % 10 == 9) nap();
  }
}
static void build_root(void) {
  make("/dev"), make("/lower"), make("/memory"), make("/root");
  put("devtmpfs", "/dev", "devtmpfs", MS_NOSUID | MS_NOEXEC, 0);
  open_port();
  put("root", "/lower", "9p", MS_RDONLY | MS_NODEV, "trans=virtio,version=9p2000.L,cache=loose,msize=512000,access=client");
  put("tmpfs", "/memory", "tmpfs", 0, "mode=0755,size=75%");
  make("/memory/upper"), make("/memory/work");
  put("root", "/root", "overlay", 0, "lowerdir=/lower,upperdir=/memory/upper,workdir=/memory/work,xino=off,metacopy=off");
  make("/root/dev"), make("/root/proc"), make("/root/sys"), make("/root/tmp"), make("/root/run");
  put("/dev", "/root/dev", 0, MS_MOVE, 0);
  put("proc", "/root/proc", "proc", MS_NOSUID | MS_NODEV | MS_NOEXEC, 0);
  put("sysfs", "/root/sys", "sysfs", MS_NOSUID | MS_NODEV | MS_NOEXEC, 0);
  /* The kernel's first root cannot be left by pivot_root, so this one takes its place. */
  check(chdir("/root"), "root");
  put(".", "/", 0, MS_MOVE, 0);
  check(sys1(SYS_chroot, (i64)"."), "root");
  check(chdir("/"), "root");
  make("/dev/pts"), make("/dev/shm");
  put("devpts", "/dev/pts", "devpts", MS_NOSUID | MS_NOEXEC, "mode=0620,ptmxmode=0666,gid=5");
  put("tmpfs", "/dev/shm", "tmpfs", MS_NOSUID | MS_NODEV, "mode=1777");
  sys1(SYS_unlink, (i64)"/dev/ptmx"); /* the kernel's own, of no use beside a devpts */
  check(make_links(DEV_LINKS DEV_PTMX), "/dev");
  check(loopback_up(), "the loopback"); /* the machine reaches itself */
}
