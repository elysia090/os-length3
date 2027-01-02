/* Who the box's process is, and what it may do. */
#pragma once
#include "parent.h"
#include "../bundle/config.h"

static void name_box(void) {
  if (box.hostname) ok(sys2(SYS_sethostname, (i64)box.hostname, (i64)slen(box.hostname)), "hostname: ", box.hostname);
  if (box.domainname) ok(sys2(SYS_setdomainname, (i64)box.domainname, (i64)slen(box.domainname)), "domainname: ", box.domainname);
}
/* A limit is at most the one muk itself runs under: the lender's, which no box raises. */
static void set_limits(void) {
  for (u32 i = 0; i < box.nlimits; i++) {
    const struct limit *l = &box.limits[i];
    u64 was[2];
    ok(sys4(SYS_prlimit64, 0, l->what, (i64)&l->now, (i64)was), "rlimits: ", "one is not set");
    if (l->most > was[1]) fail("config.json: process.rlimits: ", "one is more than the one who runs muk has, which is the most a box has");
  }
}
/* What it may never gain first, while that may still be given up; then who it is; then what it may do as that one. */
static void become(void) {
  for (i64 cap = 0; cap < 64; cap++) {
    if (box.caps[BOUNDING] >> cap & 1) continue;
    i64 r = prctl(PR_CAPBSET_DROP, cap, 0);
    if (r == -EINVAL) break; /* past the kernel's last */
    ok(r, "capabilities: ", "the bounding set is not dropped");
  }
  if (box.uid) prctl(PR_SET_KEEPCAPS, 1, 0);
  i64 r = sys2(SYS_setgroups, box.groups.n, (i64)box.groups.at);
  if (r < 0 && (box.groups.n || r != -EPERM)) die("user: ", "its groups are not set", r);
  ok(sys3(SYS_setresgid, box.gid, box.gid, box.gid), "user: ", "its gid is not set");
  ok(sys3(SYS_setresuid, box.uid, box.uid, box.uid), "user: ", "its uid is not set");
  struct { u32 version; int pid; } head = {0x20080522, 0};
  struct { u32 effective, permitted, inheritable; } sets[2];
  for (int half = 0; half < 2; half++)
    sets[half].effective = (u32)(box.caps[EFFECTIVE] >> 32 * half), sets[half].permitted = (u32)(box.caps[PERMITTED] >> 32 * half),
    sets[half].inheritable = (u32)(box.caps[INHERITABLE] >> 32 * half);
  ok(sys2(SYS_capset, (i64)&head, (i64)sets), "capabilities: ", "they are not set");
  for (i64 cap = 0; cap < 64; cap++)
    if (box.caps[AMBIENT] >> cap & 1) ok(prctl(PR_CAP_AMBIENT, PR_CAP_AMBIENT_RAISE, cap), "capabilities: ", "an ambient one is not raised");
  ok(prctl(PR_SET_NO_NEW_PRIVS, 1, 0), "no_new_privs", "");
}

/* HOME, where it is given none: what the box's own /etc/passwd has for the one it runs as (as runc does), or /. That file
 * is the box's, and so anything: a pipe is not waited on, nor a terminal taken for this one's. */
static void give_home(void) {
  enum { MOST = 64 << 10 };
  for (u32 i = 0; i < box.env.n; i++) if (after(box.env.at[i], "HOME=")) return;
  char *home = held("HOME=/"), *text = (char *)grab(MOST + 1);
  i64 fd = open("/etc/passwd", O_RDONLY | O_NONBLOCK | O_NOCTTY), n = fd < 0 ? 0 : sys3(SYS_read, fd, (i64)text, MOST);
  if (fd >= 0) close(fd);
  if (n < 0) n = 0;
  text[n] = '\n';
  for (char *line = text, *end; line < text + n; line = end + 1) { /* name:password:uid:gid:about:home:shell */
    char *field[7] = {line};
    u32 fields = 1;
    for (end = line; *end != '\n'; end++) if (*end == ':' && fields < 7) field[fields++] = end + 1;
    if (fields < 6) continue;
    char *uid = field[2], *past = fields > 6 ? field[6] - 1 : end;
    if (number(&uid, ID) != box.uid || uid != field[3] - 1 || past == field[5]) continue;
    home = (char *)grab((u64)(past - field[5]) + 6);
    char *to = append(home, "HOME=");
    memcpy(to, field[5], (u64)(past - field[5]));
    to[past - field[5]] = 0;
    break;
  }
  *PUSH(box.env) = home;
  END_WITH_0(box.env);
}
