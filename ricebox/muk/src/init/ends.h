/* The program's input, output and errors, and this end of each: a terminal, or three pipes. */
#pragma once
#include "front.h"

enum { VEOF = 4 }; /* Linux termios control character index */
struct termios { u32 iflag, oflag, cflag, lflag; u8 line, cc[19]; };
struct ends {
  int input, output, errors; /* this end of each, or -1; a terminal is one thing for all three */
  int given[3];              /* the program's */
  int tty;                   /* the terminal's program end, kept open here; -1 at pipes */
  int handoff, connected;    /* the socket a program's own terminal is waited for at, or -1 */
};

/* A frame's size of a window: columns, then rows. */
static void set_size(int tty, const u8 *columns_rows) {
  u16 size[4] = {ld16(columns_rows + 2), ld16(columns_rows), 0, 0};
  ioctl(tty, TIOCSWINSZ, (i64)size);
}
static void take_terminal(struct ends *e, int host, int tty, const u8 *size) {
  terminal_device = device_of(1, (u32)tty);
  set_size(tty, size);
  e->input = e->output = host, e->tty = tty;
}
static void at_terminal(struct ends *e, const u8 *size) {
  static const char what[] = "a terminal";
  int unlocked = 0, number = 0;
  int host = (int)check(open("/dev/pts/ptmx", O_RDWR | O_NOCTTY | O_NONBLOCK), what);
  check(ioctl(host, TIOCSPTLCK, (i64)&unlocked), what);
  check(ioctl(host, TIOCGPTN, (i64)&number), what);
  if (number) fail("the first terminal", -EEXIST);
  take_terminal(e, host, (int)check(open("/dev/pts/0", O_RDWR | O_NOCTTY), what), size);
  e->errors = -1;
  for (int i = 0; i < 3; i++) e->given[i] = e->tty;
}
static void at_pipes(struct ends *e) {
  int *mine[3] = {&e->input, &e->output, &e->errors};
  for (int i = 0; i < 3; i++) {
    int pipe[2];
    check(sys2(SYS_pipe2, (i64)pipe, O_CLOEXEC), "a pipe");
    *mine[i] = pipe[!i], e->given[i] = pipe[!!i];
    sys3(SYS_fcntl, *mine[i], F_SETFL, O_NONBLOCK);
  }
  e->tty = -1;
}

/* A program that makes its own terminal (muk, for a box that asks for one) hands it over at a socket. */
static void wait_for_terminal(struct ends *e, const char *path) {
  static const char what[] = "the terminal's socket";
  struct sockaddr_un here = {AF_UNIX, {0}};
  u32 n = (u32)slen(path);
  if (n >= sizeof here.path) fail(what, -EINVAL);
  memcpy(here.path, path, n);
  sys1(SYS_unlink, (i64)path);
  e->handoff = (int)check(sys3(SYS_socket, AF_UNIX, SOCK_STREAM | O_CLOEXEC | O_NONBLOCK, 0), what);
  check(sys3(SYS_bind, e->handoff, (i64)&here, (i64)(sizeof here.family + n + 1)), what);
  check(sys2(SYS_listen, e->handoff, 1), what);
}
/* It connected, handed its terminal over, or went away without. The first terminal then only says what the program
 * itself does. */
static void take_handoff(struct ends *e, const u8 *size) {
  i64 next = -1;
  if (!e->connected) {
    if ((next = sys4(SYS_accept4, e->handoff, 0, 0, O_CLOEXEC | O_NONBLOCK)) == -EAGAIN) return;
    e->connected = 1;
  } else {
    char name[sizeof "/dev/pts/" + U32_DIGITS];
    struct rights rights = {0};
    struct iovec1 said = {name, sizeof name};
    struct msghdr message = {0, 0, &said, 1, &rights, sizeof rights, 0};
    i64 r = sys3(SYS_recvmsg, e->handoff, (i64)&message, MSG_CMSG_CLOEXEC);
    if (r == -EAGAIN) return;
    if (r > 0 && rights.len == RIGHTS_LENGTH) {
      sys3(SYS_fcntl, rights.fd, F_SETFL, O_RDWR | O_NONBLOCK);
      i64 tty = check(ioctl(rights.fd, TIOCGPTPEER, O_RDWR | O_NOCTTY | O_CLOEXEC), "the program's terminal");
      e->errors = e->output;
      take_terminal(e, rights.fd, (int)tty, size);
    }
  }
  close(e->handoff);
  e->handoff = next < 0 ? -1 : (int)next;
}

/* Pass on what one of them says. 0: nothing now. */
static int pass(int *from, char kind) {
  i64 r = *from < 0 ? -1 : sys3(SYS_read, *from, (i64)(out + FRAME), CHUNK);
  if (!r) close(*from), *from = -1; /* every other end of it is closed */
  if (r > 0) frame_out(kind, (u32)r);
  return r > 0;
}
/* Say how the terminal is set, where that changed, before the output that follows from it. */
static void say_modes(int tty, struct termios *said) {
  struct termios now = {0};
  ioctl(tty, TCGETS, (i64)&now);
  if (now.iflag == said->iflag && now.oflag == said->oflag && now.lflag == said->lflag) return;
  u8 modes[3 * sizeof(u32)];
  st32(modes, now.iflag), st32(modes + sizeof(u32), now.oflag), st32(modes + 2 * sizeof(u32), now.lflag);
  send('T', modes, sizeof modes);
  *said = now;
}
static void close_ends(struct ends *e) {
  if (e->tty >= 0 && e->given[0] != e->tty) close(e->given[0]); /* the first terminal, after another was handed over */
  int last[] = {e->output, e->errors, e->tty, e->tty < 0 ? e->input : -1, e->handoff};
  for (u32 i = 0; i < sizeof last / sizeof *last; i++) if (last[i] >= 0) close(last[i]);
}
