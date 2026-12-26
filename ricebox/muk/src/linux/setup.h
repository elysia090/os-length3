/* What every Linux system has once it is up: the names under /dev a program looks for, and a loopback. */
#pragma once
#include "calls.h"

#define DEV_LINKS "/proc/self/fd\0/dev/fd\0/proc/self/fd/0\0/dev/stdin\0/proc/self/fd/1\0/dev/stdout\0/proc/self/fd/2\0/dev/stderr\0"
#define DEV_PTMX "pts/ptmx\0/dev/ptmx\0"
/* Pairs of names, the second made a link to the first. One that is there already is left as it is. */
static i64 make_links(const char *pairs) {
  for (const char *to = pairs; *to;) {
    const char *at = to + slen(to) + 1;
    i64 r = sys2(SYS_symlink, (i64)to, (i64)at);
    if (r < 0 && r != -EEXIST) return r;
    to = at + slen(at) + 1;
  }
  return 0;
}
/* The kernel gives the loopback its address as it comes up. A kernel without IPv4 has none to bring up. */
static i64 loopback_up(void) {
  struct { char name[16]; short flags; u8 rest[22]; } lo = {"lo", IFF_UP, {0}};
  i64 s = sys3(SYS_socket, AF_INET, SOCK_DGRAM | O_CLOEXEC, 0);
  if (s < 0) return s == -EAFNOSUPPORT ? 0 : s;
  i64 r = ioctl(s, SIOCSIFFLAGS, (i64)&lo);
  close(s);
  return r;
}
