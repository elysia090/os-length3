/* What of the host's the one who runs muk lends (--lend, --ids), and the one way config.json comes by a path of it. */
#pragma once
#include "../bundle/config.h"

struct lent { const char *path; u32 n; i64 fd; }; /* n: its length, without a slash at its end; fd: -1 until opened */
static LIST(struct lent) lent;
static u64 ids_first = 1, ids_last; /* users and groups: none, until said */

static void lend(const char *path) {
  if (path[0] != '/') fail("--lend: a path from the root: ", path);
  u32 n = (u32)slen(path);
  while (n && path[n - 1] == '/') n--;
  *PUSH(lent) = (struct lent){path, n, -1};
}
static void lend_ids(char *range) {
  char *s = range;
  i64 first = number(&s, ID), last = *s == '-' ? (s++, number(&s, ID)) : -1;
  if (first < 0 || last < 0 || *s) fail("--ids: the first and the last of the host's users and groups lent, as FIRST-LAST: ", range);
  ids_first = (u64)first, ids_last = (u64)last;
}
/* Opened by the one who lent it: the box's process, while it is still that one to the host's files. It is in the box's
 * mount namespace by then (what is mounted where muk itself runs is not a box's to take a copy of). */
static void open_lent(void) {
  for (u32 i = 0; i < lent.n; i++) lent.at[i].fd = ok(open(lent.at[i].path, O_PATH), "--lend: ", lent.at[i].path);
}

/* `path` at or under `dir`, by the kernel's rule that nothing leads out of it: not a link, not `..`. */
static i64 open_under(i64 dir, const char *path, u64 how) {
  struct { u64 flags, mode, resolve; } beneath = {how | O_CLOEXEC, 0, RESOLVE_BENEATH};
  return sys4(SYS_openat2, dir, (i64)path, (i64)&beneath, sizeof beneath);
}
/* A path config.json names, opened. One not from the root is the bundle's own. One from the root is what was lent by
 * that very name (*named is then set), or lies under what was lent. Any other is the host's, and no box's to name. */
static i64 taken(const char *path, u64 how, int *named) {
  *named = 0;
  if (path[0] != '/') return open_under(AT_FDCWD, path, how);
  for (u32 i = 0; i < lent.n; i++) {
    const struct lent *l = &lent.at[i];
    if (!eq((const u8 *)path, (const u8 *)l->path, l->n) || (path[l->n] && path[l->n] != '/')) continue;
    const char *rest = path + l->n;
    while (*rest == '/') rest++;
    if (!*rest) return *named = 1, how == O_PATH ? l->fd : open(l->path, how);
    if (l->fd >= 0) return open_under(l->fd, rest, how);
    /* (before there is a box, for a namespace: nothing lent is open yet) */
    i64 dir = ok(open(l->path, O_PATH | O_DIRECTORY), "--lend: ", l->path), r = open_under(dir, rest, how);
    close(dir);
    return r;
  }
  fail("config.json: it names what is the host's and was not lent (--lend): ", path);
}
