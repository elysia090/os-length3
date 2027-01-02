/* Starting a program, and how it ended. */
#pragma once
#include "calls.h"
#include "text.h"

/* A wait status as a shell says it: the exit status, or 128 and the signal. */
static inline int exit_status(int status) { return status & 0x7f ? 128 + (status & 0x7f) : status >> 8 & 0xff; }

/* Become args[0]: where it holds a slash, that file; else the first of env's PATH (the last one given) that runs. An
 * empty directory in PATH is the current one. Returns only when nothing runs: ENOENT, or the last better reason. */
static i64 exec_path(char **args, char **env) {
  const char *name = args[0], *path = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
  for (const char *s = name; *s; s++)
    if (*s == '/') return sys3(SYS_execve, (i64)name, (i64)args, (i64)env);
  for (char **e = env; *e; e++) if (after(*e, "PATH=")) path = after(*e, "PATH=");
  char *file = (char *)grab(slen(path) + slen(name) + 2);
  i64 why = -ENOENT;
  while (*path) {
    char *at = file;
    while (*path && *path != ':') *at++ = *path++;
    if (*path) path++;
    if (at != file) *at++ = '/';
    *append(at, name) = 0;
    i64 r = sys3(SYS_execve, (i64)file, (i64)args, (i64)env);
    if (r != -ENOENT && r != -ENOTDIR) why = r;
  }
  return why;
}
