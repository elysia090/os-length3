/* The box's terminal: made in the box's own /dev/pts, its name as a program looks for it (/dev/console), the box's
 * process the one it belongs to. Its other end is sent, with its name, over the socket the one who asked is listening
 * at, and closed here: muk keeps nothing of it. */
#pragma once
#include "tree.h"

static const char *console_path; /* --console-socket */
static i64 console = -1;         /* connected while the host's paths are the host's */

static void connect_console(void) {
  struct sockaddr_un to = {AF_UNIX, {0}};
  u64 n = slen(console_path);
  if (n >= sizeof to.path) fail("--console-socket: its path is longer than a socket's may be: ", console_path);
  memcpy(to.path, console_path, n);
  console = ok(sys3(SYS_socket, AF_UNIX, SOCK_STREAM | O_CLOEXEC, 0), "--console-socket: ", console_path);
  ok(sys3(SYS_connect, console, (i64)&to, (i64)(sizeof to.family + n + 1)), "--console-socket: no one is listening at ", console_path);
}
/* One message, as every runtime sends it: the terminal's name, and its other end. */
static void send_terminal(i64 other_end, char *name, u64 n) {
  struct rights rights = {RIGHTS_LENGTH, SOL_SOCKET, SCM_RIGHTS, (int)other_end, 0};
  struct iovec1 said = {name, n};
  struct msghdr message = {0, 0, &said, 1, &rights, sizeof rights, 0};
  ok(sys3(SYS_sendmsg, console, (i64)&message, 0), "--console-socket: ", "the terminal's other end is not taken");
  close(console), close(other_end);
}
static void make_terminal(void) {
  static const char what[] = "process.terminal: ";
  int unlocked = 0;
  u32 number = 0;
  i64 other_end = ok(open("/dev/pts/ptmx", O_RDWR | O_NOCTTY), what, "the box has no /dev/pts to make one in");
  ok(ioctl(other_end, TIOCSPTLCK, (i64)&unlocked), what, "it is not unlocked");
  ok(ioctl(other_end, TIOCGPTN, (i64)&number), what, "it has no number");
  i64 tty = ok(ioctl(other_end, TIOCGPTPEER, O_RDWR | O_NOCTTY), what, "it is not opened");
  if (box.rows | box.columns) {
    u16 size[4] = {box.rows, box.columns, 0, 0};
    ioctl(tty, TIOCSWINSZ, (i64)size);
  }
  char name[sizeof "/dev/pts/" + U32_DIGITS], *end = decimal(append(name, "/dev/pts/"), number);
  *end = 0;
  make_file("/dev/console", 0600, what);
  ok(mount(name, "/dev/console", 0, MS_BIND, 0), what, "/dev/console");
  send_terminal(other_end, name, (u64)(end - name));
  /* The process is its own session's first, the terminal that session's, and its three descriptors. */
  sys1(SYS_setsid, 0);
  for (i64 fd = 0; fd < 3; fd++) ok(sys2(SYS_dup2, tty, fd), what, "it is not the box's to read and write");
  ok(ioctl(0, TIOCSCTTY, 0), what, "it is not made the box's own");
  if (tty > 2) close(tty);
  if (box.uid) ok(sys3(SYS_fchown, 0, box.uid, -1), what, "it is not given to the one the box runs as");
}
