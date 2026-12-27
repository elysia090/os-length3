/* What the program in front of the terminal waits for: asked by a host that would sooner stop the machine than run it
 * while it waits. */
#pragma once
#include "port.h"

/* task/PID/children is the longest relative name below. Both PIDs and
 * file descriptors must fit the nonnegative range of a Linux int. */
enum { PROC_NAME = sizeof "task//children" + U32_DIGITS, PROC_PATH = sizeof "/proc//" - 1 + U32_DIGITS + PROC_NAME };
/* Bytes `from` on of /proc/PID/NAME. */
static char *of_process(char *path, int pid, const char *name) {
  *append(append(decimal(append(path, "/proc/"), (u32)pid), "/"), name) = 0;
  return path;
}
static i64 read_process(int pid, const char *name, void *to, u64 n, u64 from) {
  char path[PROC_PATH];
  i64 fd = open(of_process(path, pid, name), O_RDONLY);
  if (fd < 0) return fd;
  i64 r = sys4(SYS_pread, fd, (i64)to, (i64)n, (i64)from);
  close(fd);
  return r;
}
/* The device that is open as `fd` in a process; 0: none is. */
static u64 device_of(int pid, u32 fd) {
  char path[PROC_PATH], name[sizeof "fd/" + U32_DIGITS];
  struct kstat st;
  *decimal(append(name, "fd/"), fd) = 0;
  return stat_at(AT_FDCWD, of_process(path, pid, name), &st) < 0 ? 0 : st.rdev;
}
static u64 terminal_device; /* the one the host is at */
/* By what it is: a box has other names for its terminal, or none. */
static int is_terminal(int pid, u64 fd) {
  enum { DEV_TTY = 5 << 8 };
  u64 device = fd > __INT_MAX__ ? 0 : device_of(pid, (u32)fd);
  return device && (device == terminal_device || device == DEV_TTY);
}

enum { SOMETHING = 0, TYPED = 1, TIME = 2, ANSWER_BYTES = 2 * sizeof(u32) };
/* A time reply has exactly one u32 of milliseconds. Reject invalid
 * timespec fields and durations which would wrap in the host frame. */
static int sleep_ms(i64 seconds, i64 ns, u32 *ms) {
  const u32 max = ~(u32)0;
  if (seconds < 0 || seconds > max / MS_PER_SECOND || ns < 0 || ns >= MS_PER_SECOND * NS_PER_MS) return 0;
  i64 total = seconds * MS_PER_SECOND + ns / NS_PER_MS;
  if (total > max) return 0;
  *ms = (u32)total;
  return 1;
}
/* What a process sleeps for goes into `answer`, its kind and (of TIME) the milliseconds. 0: it does not sleep. */
static int waits(int pid, u8 answer[ANSWER_BYTES]) {
  enum { READ = 0, POLL = 7, SELECT = 23, NANOSLEEP = 35, CLOCK_NANOSLEEP = 230, PSELECT = 270, PPOLL = 271 };
  /* The call number and three arguments. Allow a separator after each
   * word. Even a 0x-prefixed 64-bit address fits the decimal bound. */
  enum { WORDS = 1 + 3 };
  char text[WORDS * (U64_DIGITS + 1) + 1];
  i64 n = read_process(pid, "syscall", text, sizeof text - 1, 0);
  if (n <= 0 || text[0] < '0' || text[0] > '9') return 0;
  text[n] = 0;
  u64 word[WORDS] = {0}; /* the call's number and its first arguments */
  const char *s = text;
  for (int i = 0; i < WORDS && *s; i++) {
    u64 base = 10;
    if (s[0] == '0' && s[1] == 'x') base = 16, s += 2;
    for (; *s && *s != ' ' && *s != '\n'; s++) word[i] = word[i] * base + (u64)(*s <= '9' ? *s - '0' : *s - 'a' + 10);
    if (*s) s++;
  }
  switch (word[0]) {
    case READ: answer[0] = is_terminal(pid, word[1]) ? TYPED : SOMETHING; break;
    case SELECT: case PSELECT: {
      u64 set = 0;
      if (read_process(pid, "mem", &set, sizeof set, word[2]) != sizeof set) break;
      for (u32 fd = 0; fd < sizeof set * __CHAR_BIT__ && fd < word[1]; fd++) if (set >> fd & 1 && is_terminal(pid, fd)) answer[0] = TYPED;
      break;
    }
    case POLL: case PPOLL: {
      /* A foreground probe is advisory. Bound the memory read and
       * number of descriptor lookups even when poll has a long list. */
      enum { POLL_LIMIT = 8 };
      struct pollfd list[POLL_LIMIT];
      u32 count = word[2] < POLL_LIMIT ? (u32)word[2] : POLL_LIMIT;
      if (read_process(pid, "mem", list, count * sizeof *list, word[1]) != (i64)(count * sizeof *list)) break;
      for (u32 i = 0; i < count; i++)
        if (list[i].fd >= 0 && list[i].events & POLLIN && is_terminal(pid, (u64)list[i].fd)) answer[0] = TYPED;
      break;
    }
    case CLOCK_NANOSLEEP: if (word[2]) break; /* until a time: how long is not said here */
    /* fall through */
    case NANOSLEEP: {
      i64 time[2];
      u32 ms;
      if (read_process(pid, "mem", time, sizeof time, word[word[0] == NANOSLEEP ? 1 : 3]) != sizeof time ||
          !sleep_ms(time[0], time[1], &ms)) break;
      answer[0] = TIME;
      st32(answer + sizeof(u32), ms);
    }
  }
  return 1;
}
/* The youngest child of a process, or 0. */
static int child_of(int pid) {
  char name[PROC_NAME], text[4096]; /* read at most one page of child PIDs */
  *append(decimal(append(name, "task/"), (u32)pid), "/children") = 0;
  i64 n = read_process(pid, name, text, sizeof text - 1, 0);
  int child = 0;
  text[n > 0 ? n : 0] = 0;
  for (char *s = text; *s; s++) { /* each with a space after it */
    i64 one = number(&s, __INT_MAX__);
    if (one <= 0 || *s != ' ') break;
    child = (int)one;
  }
  return child;
}
/* It is the leader of the terminal's foreground group; or, while that waits for one it started, the last of those. */
static void answer_front(int terminal) {
  u8 answer[ANSWER_BYTES] = {0};
  int pid = 0;
  if (ioctl(terminal, TIOCGPGRP, (i64)&pid) < 0) pid = 0;
  enum { MAX_DEPTH = 16 }; /* bound child lookups per host query */
  for (int depth = 0; pid > 0 && depth < MAX_DEPTH && waits(pid, answer) && !answer[0]; depth++) pid = child_of(pid);
  send('A', answer, sizeof answer);
}
