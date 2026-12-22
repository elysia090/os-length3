/* Shared by the OCI runner and the VM's init. The caller sets its own policy. */
#pragma once
#include "../../toolchain/word.h"
#include "linux-abi.h"

static inline int exit_status(int status) {
  return status & 0x7f ? 128 + (status & 0x7f) : status >> 8 & 0xff;
}

static i64 exec_path(char **args, char **env, u32 nenv) {
  i64 r;
  /* The program: as it is named, or where PATH (the box's) has it. */
  char *name = args[0];
  const char *stop = name;
  while (*stop && *stop != '/') stop++;
  if (*stop) r = sys3(SYS_execve, (i64)name, (i64)args, (i64)env);
  else {
    const char *path = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
    for (u32 i = 0; i < nenv; i++)
      if (env[i][0] == 'P' && env[i][1] == 'A' && env[i][2] == 'T' && env[i][3] == 'H' && env[i][4] == '=') path = env[i] + 5;
    u64 n = (u64)(stop - name), room = slen(path);
    u8 *slash = grab(room + n + 2) + room; /* any directory ends at this one slash */
    int ready = 0;
    r = -ENOENT;
    while (*path) {
      const char *end = path;
      while (*end && *end != ':') end++;
      const char *file = name; /* an empty component already has its complete candidate */
      if (end != path) {
        if (!ready) {
          *slash = '/';
          for (u64 i = 0; i <= n; i++) slash[1 + i] = (u8)name[i];
          ready = 1;
        }
        u8 *p = slash - (end - path);
        file = (const char *)p;
        while (path < end) *p++ = (u8)*path++;
      }
      i64 e = sys3(SYS_execve, (i64)file, (i64)args, (i64)env);
      if (e != -ENOENT && e != -ENOTDIR) r = e; /* (the one worth saying: it is there, and is not run) */
      path = *end ? end + 1 : end;
    }
  }
  return r;
}
