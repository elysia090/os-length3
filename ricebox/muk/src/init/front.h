/* What the program in front of the terminal waits for: asked by a host that would sooner stop the machine than run it
 * while it waits. */
#pragma once
#include "port.h"

/* Bytes `from` on of /proc/PID/NAME. */
static char *of_process(char *path, int pid, const char *name) {
  *append(append(decimal(append(path, "/proc/"), (u32)pid), "/"), name) = 0;
  return path;
}
static i64 read_process(int pid, const char *name, void *to, u64 n, u64 from) {
  char path[48];
  i64 fd = open(of_process(path, pid, name), O_RDONLY);
  if (fd < 0) return fd;
  i64 r = sys4(SYS_pread, fd, (i64)to, (i64)n, (i64)from);
  close(fd);
  return r;
}
/* The device that is open as `fd` in a process; 0: none is. */
static u64 device_of(int pid, u64 fd) {
  char path[48], name[24];
  struct kstat st;
  *decimal(append(name, "fd/"), fd) = 0;
  return stat_at(AT_FDCWD, of_process(path, pid, name), &st) < 0 ? 0 : st.rdev;
}
static u64 terminal_device; /* the one the host is at */
/* By what it is: a box has other names for its terminal, or none. */
static int is_terminal(int pid, u64 fd) {
  enum { DEV_TTY = 5 << 8 };
  u64 device = fd > 999999 ? 0 : device_of(pid, fd);
  return device && (device == terminal_device || device == DEV_TTY);
}

enum { SOMETHING = 0, TYPED = 1, TIME = 2 };
/* What a process sleeps for goes into `answer`, its kind and (of TIME) the milliseconds. 0: it does not sleep. */
static int waits(int pid, u8 answer[8]) {
  enum { READ = 0, POLL = 7, SELECT = 23, NANOSLEEP = 35, CLOCK_NANOSLEEP = 230, PSELECT = 270, PPOLL = 271 };
  char text[160];
  i64 n = read_process(pid, "syscall", text, sizeof text - 1, 0);
  if (n <= 0 || text[0] < '0' || text[0] > '9') return 0;
  text[n] = 0;
  u64 word[4] = {0}; /* the call's number and its first arguments */
  const char *s = text;
  for (int i = 0; i < 4 && *s; i++) {
    u64 base = 10;
    if (s[0] == '0' && s[1] == 'x') base = 16, s += 2;
    for (; *s && *s != ' ' && *s != '\n'; s++) word[i] = word[i] * base + (u64)(*s <= '9' ? *s - '0' : *s - 'a' + 10);
    if (*s) s++;
  }
  switch (word[0]) {
    case READ: answer[0] = is_terminal(pid, word[1]) ? TYPED : SOMETHING; break;
    case SELECT: case PSELECT: {
      u64 set = 0;
      if (read_process(pid, "mem", &set, 8, word[2]) != 8) break;
      for (u32 fd = 0; fd < 64 && fd < word[1]; fd++) if (set >> fd & 1 && is_terminal(pid, fd)) answer[0] = TYPED;
      break;
    }
    case POLL: case PPOLL: {
      struct pollfd list[8];
      u32 count = word[2] < 8 ? (u32)word[2] : 8;
      if (read_process(pid, "mem", list, count * sizeof *list, word[1]) != (i64)(count * sizeof *list)) break;
      for (u32 i = 0; i < count; i++)
        if (list[i].fd >= 0 && list[i].events & POLLIN && is_terminal(pid, (u64)list[i].fd)) answer[0] = TYPED;
      break;
    }
    case CLOCK_NANOSLEEP: if (word[2]) break; /* until a time: how long is not said here */
    /* fall through */
    case NANOSLEEP: {
      i64 time[2];
      if (read_process(pid, "mem", time, 16, word[word[0] == NANOSLEEP ? 1 : 3]) != 16 || time[0] < 0 || time[0] >= 2000000) break;
      answer[0] = TIME;
      st32(answer + 4, (u32)(time[0] * 1000 + time[1] / 1000000));
    }
  }
  return 1;
}
/* The youngest child of a process, or 0. */
static int child_of(int pid) {
  char name[32], text[4096];
  *append(decimal(append(name, "task/"), (u32)pid), "/children") = 0;
  i64 n = read_process(pid, name, text, sizeof text - 1, 0);
  int child = 0;
  text[n > 0 ? n : 0] = 0;
  for (char *s = text; *s; s++) { /* each with a space after it */
    i64 one = number(&s, 1 << 30);
    if (one <= 0 || *s != ' ') break;
    child = (int)one;
  }
  return child;
}
/* It is the leader of the terminal's foreground group; or, while that waits for one it started, the last of those. */
static void answer_front(int terminal) {
  u8 answer[8] = {0};
  int pid = 0;
  if (ioctl(terminal, TIOCGPGRP, (i64)&pid) < 0) pid = 0;
  for (int depth = 0; pid > 0 && depth < 16 && waits(pid, answer) && !answer[0]; depth++) pid = child_of(pid);
  send('A', answer, 8);
}
