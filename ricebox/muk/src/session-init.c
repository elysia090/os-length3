/* PID 1 of an interactive Linux machine. It mounts the root its host lends,
 * waits for the host to say what runs, runs it at a terminal, and carries
 * bytes, window size and signals between that terminal and the host. A program
 * may also run without a terminal, at three pipes.
 *
 * Once the program has ended it waits to be told again, so a machine can be
 * started, used and then copied.
 *
 * One virtio port carries frames both ways: a kind, a 32-bit little-endian
 * length, then the bytes.
 *   from the host  S start: columns u16, rows u16, wall time in ms u64, 32
 *                    bytes of entropy, then words, each ended by NUL: the
 *                    directory kept with the host (or empty), where the
 *                    program starts (or empty), the socket at which it hands
 *                    over a terminal it makes itself (or empty), NAME=VALUE for all of its
 *                    environment (or none for this one's), and the program
 *                    with its arguments. No columns: at pipes.
 *                  I typed bytes   E end of input   W columns u16, rows u16
 *                  K signal u8, drop unread output u8, epoch u32
 *                  Q what does the program in front wait for?
 *   from the guest R ready to start   O output   N output of the third pipe
 *                  X wait status u32
 *                  T terminal modes iflag, oflag, lflag, each u32
 *                  F epoch u32: later output was written after that signal
 *                  A the answer to Q: 0 something else, 1 typed input, 2 time;
 *                    then the milliseconds it sleeps, each u32
 *                  ! why it cannot go on, as text */
#define UNIT "session"
#define ARENA 8192
#define ARENA_SERIAL 1
#include "../../toolchain/arena.h"
#include "exec.h"

enum { SYS_poll = 7, SYS_lseek = 8, SYS_chroot = 161, SYS_clock_settime = 227, SYS_signalfd4 = 289, SYS_nanosleep = 35, SYS_stat = 4, SYS_bind = 49, SYS_listen = 50, SYS_accept4 = 288, SYS_recvmsg = 47, SYS_sched_setscheduler = 144 };
enum { POLLIN = 1, POLLOUT = 4, SIGPIPE = 13, SIGTTOU = 22, ENXIO = 6, EPIPE = 32 };
enum { TCGETS = 0x5401, TCFLSH = 0x540b, TIOCSCTTY = 0x540e, TIOCSWINSZ = 0x5414, TIOCSIG = 0x40045436,
       TIOCSPTLCK = 0x40045431, TIOCGPTN = 0x80045430, TIOCGPTPEER = 0x5441, TIOCGPGRP = 0x540f, RNDADDENTROPY = 0x40085203, RNDRESEEDCRNG = 0x5207 };
enum { FRAME = 5, CHUNK = 4096, INPUT = 65536, START = 16384 };

struct pollfd { int fd; short events, revents; };
struct termios { u32 iflag, oflag, cflag, lflag; u8 line, cc[19]; };
struct winsize { u16 rows, cols, x, y; };

static int port;
static u8 out[FRAME + CHUNK]; /* one frame the port has not taken yet */
static u32 out_size;
static u8 in[FRAME + START];
static u32 in_size;
static u8 typed[INPUT]; /* what the terminal has not taken yet */
static u32 typed_at, typed_end;

static void nap(void) { i64 t[2] = {0, 1000000}; sys2(SYS_nanosleep, (i64)t, 0); }

/* A frame outside the flow of output, such as the first and the last. */
static void send(char kind, const void *data, u32 n) {
  while (out_size) {
    if (sys3(SYS_write, port, (i64)out, out_size) > 0) out_size = 0;
    else nap();
  }
  out[0] = (u8)kind;
  st32(out + 1, n);
  memcpy(out + FRAME, data, n);
  out_size = FRAME + n;
  while (sys3(SYS_write, port, (i64)out, out_size) < 0) nap();
  out_size = 0;
}
__attribute__((noreturn)) static void fail(const char *what, i64 error) {
  char text[128];
  u32 n = 0;
  for (; what[n] && n < 100; n++) text[n] = what[n];
  text[n++] = ' ';
  text[n++] = (char)('0' + -error / 100 % 10);
  text[n++] = (char)('0' + -error / 10 % 10);
  text[n++] = (char)('0' + -error % 10);
  if (port > 0) send('!', text, n);
  text[n++] = '\n';
  sys3(SYS_write, 2, (i64)text, n);
  for (;;) sys4(SYS_poll, 0, 0, -1, 0);
}
static i64 check(i64 r, const char *what) {
  if (r < 0) fail(what, r);
  return r;
}
static void make(const char *dir) {
  i64 r = sys2(SYS_mkdir, (i64)dir, 0755);
  if (r != -EEXIST) check(r, dir);
}
static void mount_at(const char *what, const char *dir, const char *type, u64 flags, const char *data) {
  check(sys6(SYS_mount, (i64)what, (i64)dir, (i64)type, flags, (i64)data, 0), dir);
}

/* The host's files stay as they are: what is written goes to memory. */
static void build_root(void) {
  make("/dev"), make("/lower"), make("/memory"), make("/root");
  mount_at("devtmpfs", "/dev", "devtmpfs", MS_NOSUID | MS_NOEXEC, 0);
  for (int tries = 0;; tries++) {
    /* Named by the place of its device among the others. */
    char name[] = "/dev/vport0p1";
    name[10] = (char)('0' + tries % 10);
    i64 fd = sys3(SYS_open, (i64)name, O_RDWR | O_NONBLOCK | O_CLOEXEC, 0);
    if (fd >= 0) { port = (int)fd; break; }
    if (tries == 20000) fail("the host's port", fd);
    if (tries % 10 == 9) nap();
  }
  mount_at("root", "/lower", "9p", MS_RDONLY | MS_NODEV, "trans=virtio,version=9p2000.L,cache=loose,msize=512000,access=client");
  mount_at("tmpfs", "/memory", "tmpfs", 0, "mode=0755,size=75%");
  make("/memory/upper"), make("/memory/work");
  mount_at("root", "/root", "overlay", 0, "lowerdir=/lower,upperdir=/memory/upper,workdir=/memory/work,xino=off,metacopy=off");
  make("/root/dev"), make("/root/proc"), make("/root/sys"), make("/root/tmp"), make("/root/run");
  mount_at("/dev", "/root/dev", 0, 1 << 13 /* MS_MOVE */, 0);
  mount_at("proc", "/root/proc", "proc", MS_NOSUID | MS_NODEV | MS_NOEXEC, 0);
  mount_at("sysfs", "/root/sys", "sysfs", MS_NOSUID | MS_NODEV | MS_NOEXEC, 0);
  /* The first root cannot be left by pivot_root, so this one takes its place. */
  check(sys1(SYS_chdir, (i64)"/root"), "root");
  mount_at(".", "/", 0, 1 << 13 /* MS_MOVE */, 0);
  check(sys1(SYS_chroot, (i64)"."), "root");
  check(sys1(SYS_chdir, (i64)"/"), "root");
  make("/dev/pts"), make("/dev/shm");
  mount_at("devpts", "/dev/pts", "devpts", MS_NOSUID | MS_NOEXEC, "mode=0620,ptmxmode=0666,gid=5");
  mount_at("tmpfs", "/dev/shm", "tmpfs", MS_NOSUID | MS_NODEV, "mode=1777");
  static const char links[] =
    "/proc/self/fd\0/dev/fd\0/proc/self/fd/0\0/dev/stdin\0/proc/self/fd/1\0/dev/stdout\0/proc/self/fd/2\0/dev/stderr\0";
  for (const char *to = links; *to;) {
    const char *at = to + slen(to) + 1;
    sys2(SYS_symlink, (i64)to, (i64)at);
    to = at + slen(at) + 1;
  }
  /* The machine reaches itself. */
  struct { char name[16]; short flags; char rest[22]; } link = {"lo", 0x41 /* IFF_UP | IFF_RUNNING */, {0}};
  i64 network = check(sys3(SYS_socket, 2 /* AF_INET */, 2 | O_CLOEXEC, 0), "the loopback");
  check(sys3(SYS_ioctl, network, 0x8914 /* SIOCSIFFLAGS */, (i64)&link), "the loopback");
  sys1(SYS_close, network);
  sys2(SYS_unlink, (i64)"/dev/ptmx", 0);
  sys2(SYS_symlink, (i64)"pts/ptmx", (i64)"/dev/ptmx");
}

/* Fill `in` with at least one whole frame. 0: there is none yet. */
static u32 frame(void) {
  for (;;) {
    if (in_size >= FRAME) {
      u32 n = ld32(in + 1);
      if (n > START) fail("a frame from the host", -EINVAL);
      if (in_size >= FRAME + n) return FRAME + n;
    }
    i64 r = sys3(SYS_read, port, (i64)(in + in_size), sizeof in - in_size);
    if (r <= 0) return 0;
    in_size += (u32)r;
  }
}
static void consume(u32 n) {
  memmove(in, in + n, in_size - n);
  in_size -= n;
}

static void size_of(int tty, const u8 *at) {
  struct winsize size = {ld16(at + 2), ld16(at), 0, 0};
  sys3(SYS_ioctl, tty, TIOCSWINSZ, (i64)&size);
}

static char *decimal(char *at, u32 n) {
  char digits[10];
  int count = 0;
  do digits[count++] = (char)('0' + n % 10); while (n /= 10);
  while (count) *at++ = digits[--count];
  return at;
}
/* /proc/PID/NAME, with room for the name. */
static void of_process(char path[48], int pid, const char *name) {
  memcpy(path, "/proc/", 6);
  char *at = decimal(path + 6, (u32)pid);
  *at++ = '/';
  memcpy(at, name, slen(name) + 1);
}
static i64 read_process(int pid, const char *name, void *to, u64 n, u64 from) {
  char path[48];
  of_process(path, pid, name);
  i64 fd = sys3(SYS_open, (i64)path, O_RDONLY | O_CLOEXEC, 0);
  if (fd < 0) return fd;
  i64 r = sys4(SYS_pread, fd, (i64)to, (i64)n, (i64)from);
  sys1(SYS_close, fd);
  return r;
}
static u64 device_of(const char *path) {
  u64 about[18]; /* struct stat: its sixth word is the device a file stands for */
  return sys2(SYS_stat, (i64)path, (i64)about) < 0 ? 0 : about[5];
}
static u64 terminal_device;
static int is_terminal(int pid, u64 fd) {
  if (fd > 999999) return 0;
  char path[48], name[12] = "fd/";
  *decimal(name + 3, (u32)fd) = 0;
  of_process(path, pid, name);
  /* By what it is: a box has other names for its terminal, or none. */
  u64 device = device_of(path);
  return device && (device == terminal_device || device == 0x500 /* /dev/tty */);
}
/* What a process sleeps for, if that is the terminal or some time. 0: it runs. */
static int waits(int pid, u8 answer[8]) {
  enum { READ = 0, POLL = 7, SELECT = 23, NANOSLEEP = 35, CLOCK_NANOSLEEP = 230, PSELECT = 270, PPOLL = 271 };
  char text[160];
  i64 n = read_process(pid, "syscall", text, sizeof text - 1, 0);
  if (n <= 0 || text[0] < '0' || text[0] > '9') return 0;
  text[n] = 0;
  u64 word[4] = {0};
  const char *at = text;
  for (int i = 0; i < 4 && *at; i++) {
    u64 base = 10;
    if (at[0] == '0' && at[1] == 'x') base = 16, at += 2;
    for (; *at && *at != ' ' && *at != '\n'; at++)
      word[i] = word[i] * base + (u64)(*at <= '9' ? *at - '0' : *at - 'a' + 10);
    if (*at) at++;
  }
  switch (word[0]) {
    case READ: answer[0] = (u8)is_terminal(pid, word[1]); break;
    case SELECT: case PSELECT: {
      u64 set = 0;
      if (read_process(pid, "mem", &set, 8, word[2]) != 8) break;
      for (u32 fd = 0; fd < 64 && fd < word[1]; fd++)
        if (set >> fd & 1 && is_terminal(pid, fd)) answer[0] = 1;
      break;
    }
    case POLL: case PPOLL: {
      struct pollfd list[8];
      i64 size = (i64)(word[2] < 8 ? word[2] : 8) * (i64)sizeof *list;
      if (read_process(pid, "mem", list, (u64)size, word[1]) != size) break;
      for (i64 i = 0; i < size / (i64)sizeof *list; i++)
        if (list[i].fd >= 0 && list[i].events & POLLIN && is_terminal(pid, (u64)list[i].fd)) answer[0] = 1;
      break;
    }
    case CLOCK_NANOSLEEP: if (word[2]) break; /* until a time: how long is not said here */
    /* fall through */
    case NANOSLEEP: {
      i64 time[2];
      if (read_process(pid, "mem", time, 16, word[word[0] == NANOSLEEP ? 1 : 3]) != 16 || time[0] < 0 || time[0] >= 2000000) break;
      answer[0] = 2;
      st32(answer + 4, (u32)(time[0] * 1000 + time[1] / 1000000));
    }
  }
  return 1;
}
/* The youngest child of a process, or 0. */
static int child_of(int pid) {
  char name[32] = "task/", text[4096];
  char *at = decimal(name + 5, (u32)pid);
  memcpy(at, "/children", 10);
  i64 n = read_process(pid, name, text, sizeof text, 0);
  int child = 0;
  for (i64 i = 0, one = 0; i < n; i++) {
    if (text[i] >= '0' && text[i] <= '9') one = one * 10 + text[i] - '0';
    else if (one) child = (int)one, one = 0;
  }
  return child;
}
/* What the program in front waits for: the leader of the terminal's foreground group or, when that waits for one it
 * started, the last of those. */
static void front_waits(int host) {
  u8 answer[8] = {0};
  int pid = 0;
  if (sys3(SYS_ioctl, host, TIOCGPGRP, (i64)&pid) < 0) pid = 0;
  for (int depth = 0; pid > 0 && depth < 16 && waits(pid, answer) && !answer[0]; depth++) pid = child_of(pid);
  send('A', answer, 8);
}

static int has(const char *word, char c) {
  for (; *word; word++) if (*word == c) return 1;
  return 0;
}
/* What the program is given as its input, output and errors, and this end of
 * each. A terminal is one thing: `tty` is its other end, or -1. `handoff` is
 * the socket where the program's own terminal is waited for, or -1. */
struct ends { int input, output, errors, tty, given[3], handoff, connected; };
static void take_terminal(struct ends *e, int host, int tty, const u8 *size) {
  char path[48], name[12] = "fd/";
  *decimal(name + 3, (u32)tty) = 0;
  of_process(path, 1, name);
  terminal_device = device_of(path);
  size_of(tty, size);
  e->input = e->output = host, e->tty = tty;
}
static void at_terminal(struct ends *e, const u8 *size) {
  i64 host = check(sys3(SYS_open, (i64)"/dev/pts/ptmx", O_RDWR | O_NOCTTY | O_NONBLOCK | O_CLOEXEC, 0), "a terminal");
  int unlocked = 0, number = 0;
  check(sys3(SYS_ioctl, host, TIOCSPTLCK, (i64)&unlocked), "a terminal");
  check(sys3(SYS_ioctl, host, TIOCGPTN, (i64)&number), "a terminal");
  if (number) fail("the first terminal", -EEXIST);
  take_terminal(e, (int)host, (int)check(sys3(SYS_open, (i64)"/dev/pts/0", O_RDWR | O_NOCTTY | O_CLOEXEC, 0), "a terminal"), size);
  e->errors = -1;
  for (int i = 0; i < 3; i++) e->given[i] = e->tty;
}
static void wait_for_terminal(struct ends *e, const char *path) {
  struct { u16 family; char path[108]; } at = {1 /* AF_UNIX */, {0}};
  u32 n = slen(path);
  if (n >= sizeof at.path) fail("the terminal's socket", -EINVAL);
  memcpy(at.path, path, n);
  sys2(SYS_unlink, (i64)path, 0);
  e->handoff = (int)check(sys3(SYS_socket, 1, 1 /* SOCK_STREAM */ | O_CLOEXEC | O_NONBLOCK, 0), "the terminal's socket");
  check(sys3(SYS_bind, e->handoff, (i64)&at, 2 + n + 1), "the terminal's socket");
  check(sys2(SYS_listen, e->handoff, 1), "the terminal's socket");
}
/* The program connected, handed its terminal over, or went away without. The
 * first terminal then only says what the program itself does. */
static void hand_over(struct ends *e, const u8 *size) {
  i64 r;
  if (!e->connected) {
    if ((r = sys4(SYS_accept4, e->handoff, 0, 0, O_CLOEXEC | O_NONBLOCK)) == -EAGAIN) return;
    e->connected = 1;
  } else {
    struct { u64 len; int level, type, fd; } rights = {0};
    u8 name[32];
    struct { void *base; u64 len; } said = {name, sizeof name};
    struct { void *name; u32 name_len; void *said; u64 saids; void *control; u64 control_len; int flags; } message = {0, 0, &said, 1, &rights, 24, 0};
    if ((r = sys3(SYS_recvmsg, e->handoff, (i64)&message, 0x40000000 /* MSG_CMSG_CLOEXEC */)) == -EAGAIN) return;
    if (r > 0 && rights.len == 20) {
      sys3(SYS_fcntl, rights.fd, 4 /* F_SETFL */, O_RDWR | O_NONBLOCK);
      i64 tty = check(sys3(SYS_ioctl, rights.fd, TIOCGPTPEER, O_RDWR | O_NOCTTY | O_CLOEXEC), "the program's terminal");
      e->errors = e->output;
      take_terminal(e, rights.fd, (int)tty, size);
    }
    r = -1;
  }
  sys1(SYS_close, e->handoff);
  e->handoff = r < 0 ? -1 : (int)r;
}
static void at_pipes(struct ends *e) {
  int *mine[3] = {&e->input, &e->output, &e->errors};
  for (int i = 0; i < 3; i++) {
    int pair[2];
    check(sys2(SYS_pipe2, (i64)pair, O_CLOEXEC), "a pipe");
    *mine[i] = pair[!i], e->given[i] = pair[!!i];
    sys3(SYS_fcntl, *mine[i], 4 /* F_SETFL */, O_NONBLOCK);
  }
  e->tty = -1;
}
/* Pass on what one of them says. 0: nothing now. */
static int pass(int *from, char kind) {
  i64 r = sys3(SYS_read, *from, (i64)(out + FRAME), CHUNK);
  if (!r) sys1(SYS_close, *from), *from = -1; /* every other end is closed */
  if (r <= 0) return 0;
  out[0] = (u8)kind;
  st32(out + 1, (u32)r);
  out_size = FRAME + (u32)r;
  if (sys3(SYS_write, port, (i64)out, out_size) > 0) out_size = 0;
  return 1;
}
/* Say how the terminal is set, if that changed, before the output that follows from it. */
static void say_modes(int tty, struct termios *seen) {
  struct termios modes = {0};
  sys3(SYS_ioctl, tty, TCGETS, (i64)&modes);
  if (modes.iflag == seen->iflag && modes.oflag == seen->oflag && modes.lflag == seen->lflag) return;
  u8 now[12];
  st32(now, modes.iflag), st32(now + 4, modes.oflag), st32(now + 8, modes.lflag);
  send('T', now, 12);
  *seen = modes;
}

static void session(char **envp) {
  send('R', "", 0);
  struct pollfd ready = {0, POLLIN, 0};
  ready.fd = port;
  u32 n;
  while (!(n = frame())) sys3(SYS_poll, (i64)&ready, 1, -1);
  if (in[0] != 'S' || n < FRAME + 44 + 4 || in[n - 1]) fail("the host's start", -EINVAL);
  const u8 *start = in + FRAME;

  /* A machine may be a copy: its time and its randomness begin here. */
  u64 ms = ld64(start + 4);
  i64 now[2] = {(i64)(ms / 1000), (i64)(ms % 1000 * 1000000)};
  sys2(SYS_clock_settime, 0, (i64)now);
  struct { int bits, size; u8 seed[32]; } entropy = {256, 32, {0}};
  memcpy(entropy.seed, start + 12, 32);
  i64 random = sys3(SYS_open, (i64)"/dev/urandom", O_WRONLY | O_CLOEXEC, 0);
  sys3(SYS_ioctl, random, RNDADDENTROPY, (i64)&entropy);
  sys3(SYS_ioctl, random, RNDRESEEDCRNG, 0);
  sys1(SYS_close, random);

  char *kept = (char *)start + 44, *where = kept + slen(kept) + 1, *socket = where + slen(where) + 1, *words[513];
  char *end = (char *)in + n, **args = words;
  u32 count = 0;
  for (char *word = socket + slen(socket) + 1; word < end; word += slen(word) + 1) {
    if (count == 512) fail("arguments", -EINVAL);
    words[count++] = word;
  }
  words[count] = 0;
  while (*args && **args != '/' && has(*args, '=')) args++;
  if (!*args) fail("the program to run", -EINVAL);
  char *environment[257];
  u32 nenv = (u32)(args - words);
  if (nenv > 256) fail("the environment", -EINVAL);
  if (nenv) {
    for (u32 i = 0; i < nenv; i++) environment[i] = words[i];
    environment[nenv] = 0, envp = environment;
  } else while (envp[nenv]) nenv++;
  char directory[4096] = "";
  if (slen(kept) >= sizeof directory) fail("the directory kept with the host", -EINVAL);
  memcpy(directory, kept, slen(kept) + 1);
  if (*kept) mount_at("work", kept, "9p", MS_NODEV | MS_NOSUID, "trans=virtio,version=9p2000.L,cache=mmap,msize=512000,access=client");

  struct ends e = {0};
  u8 size[4];
  memcpy(size, start, 4);
  e.handoff = -1;
  if (start[0] | start[1]) at_terminal(&e, start);
  else at_pipes(&e);
  if (*socket) wait_for_terminal(&e, socket);
  u64 children = 1ull << (SIGCHLD - 1), none = 0;
  sys4(SYS_rt_sigprocmask, 0, (i64)&children, 0, 8);
  i64 ended = check(sys4(SYS_signalfd4, -1, (i64)&children, 8, O_CLOEXEC | O_NONBLOCK), "signals");
  i64 pid = check(sys1(SYS_fork, 0), "fork");
  if (!pid) {
    sys1(SYS_setsid, 0);
    if (e.tty >= 0) sys3(SYS_ioctl, e.tty, TIOCSCTTY, 0);
    for (int fd = 0; fd < 3; fd++) sys2(SYS_dup2, e.given[fd], fd);
    sys4(SYS_rt_sigprocmask, 2, (i64)&none, 0, 8);
    i64 r = *where ? sys1(SYS_chdir, (i64)where) : 0;
    if (r >= 0) r = exec_path(args, envp, nenv);
    static const char missing[] = "session: the program cannot be run\n";
    sys3(SYS_write, 2, (i64)missing, sizeof missing - 1);
    leave(r == -ENOENT ? 127 : 126);
  }
  consume(n);
  typed_at = typed_end = 0;
  if (e.tty < 0) for (int i = 0; i < 3; i++) sys1(SYS_close, e.given[i]);

  struct termios seen = {0};
  int done = 0, status = 0, no_more = 0;
  for (;;) {
    struct pollfd wait[6] = {{port, 0, 0}, {e.output, 0, 0}, {e.errors, 0, 0}, {-1, POLLOUT, 0}, {(int)ended, POLLIN, 0}, {e.handoff, POLLIN, 0}};
    u32 pending = typed_end - typed_at;
    if (sizeof typed - pending >= START) wait[0].events = POLLIN;
    if (out_size) wait[0].events |= POLLOUT;
    else wait[1].events = wait[2].events = POLLIN;
    if (pending && e.handoff < 0) wait[3].fd = e.input;
    sys3(SYS_poll, (i64)wait, 6, done ? 0 : -1);
    if (wait[5].revents) hand_over(&e, size), seen = (struct termios){0};

    if (out_size && sys3(SYS_write, port, (i64)out, out_size) > 0) out_size = 0;
    while (sizeof typed - (typed_end - typed_at) >= START && (n = frame())) {
      const u8 *data = in + FRAME;
      u32 bytes = n - FRAME;
      if (in[0] == 'I') {
        if (typed_at) memmove(typed, typed + typed_at, typed_end - typed_at), typed_end -= typed_at, typed_at = 0;
        memcpy(typed + typed_end, data, bytes);
        typed_end += bytes;
      } else if (e.tty < 0) {
        if (in[0] == 'E') no_more = 1;
        else if (in[0] == 'K' && bytes == 6 && !done) sys2(SYS_kill, -pid, data[0]);
      } else if (in[0] == 'E') {
        struct termios t;
        sys3(SYS_ioctl, e.tty, TCGETS, (i64)&t);
        if (typed_at) memmove(typed, typed + typed_at, typed_end - typed_at), typed_end -= typed_at, typed_at = 0;
        typed[typed_end++] = t.cc[4];
      } else if (in[0] == 'W' && bytes == 4) {
        memcpy(size, data, 4);
        size_of(e.tty, data);
      } else if (in[0] == 'K' && bytes == 6) {
        typed_at = typed_end = 0;
        sys3(SYS_ioctl, e.tty, TCFLSH, 0);
        if (data[1]) {
          u8 epoch[4];
          memcpy(epoch, data + 2, 4);
          /* A frame the port refused is output the page no longer wants. */
          out_size = 0;
          while (sys3(SYS_read, e.output, (i64)(out + FRAME), CHUNK) > 0) {}
          send('F', epoch, 4);
        }
        sys3(SYS_ioctl, e.output, TIOCSIG, data[0]);
      } else if (in[0] == 'Q') {
        front_waits(e.output);
      }
      consume(n);
    }
    if (typed_end > typed_at && e.handoff < 0) {
      i64 r = sys3(SYS_write, e.input, (i64)(typed + typed_at), typed_end - typed_at);
      if (r > 0) typed_at += (u32)r;
      if (r == -EPIPE || typed_at == typed_end) typed_at = typed_end = 0;
    }
    if (no_more && typed_at == typed_end && e.input >= 0) sys1(SYS_close, e.input), e.input = -1;
    if (!out_size) {
      if (e.tty >= 0) say_modes(e.tty, &seen);
      int said = e.output >= 0 && pass(&e.output, 'O');
      if (!out_size && e.errors >= 0) said |= pass(&e.errors, e.tty < 0 ? 'N' : 'O');
      if (done && !said) {
        u8 code[4];
        st32(code, (u32)status);
        int first = e.tty >= 0 && e.given[0] != e.tty ? e.given[0] : -1;
        int mine[] = {e.output, e.errors, e.tty, (int)ended, e.tty < 0 ? e.input : -1, e.handoff, first};
        for (u32 i = 0; i < sizeof mine / sizeof *mine; i++) if (mine[i] >= 0) sys1(SYS_close, mine[i]);
        if (*directory) check(sys2(SYS_umount2, (i64)directory, MNT_DETACH), directory);
        send('X', code, 4);
        return;
      }
    }
    if (wait[4].revents) {
      u8 info[128];
      sys3(SYS_read, ended, (i64)info, sizeof info);
      int code;
      for (i64 child; (child = sys4(SYS_wait4, -1, (i64)&code, 1 /* WNOHANG */, 0)) > 0;)
        if (child == pid) done = 1, status = code;
    }
  }
}

static int main_(int argc, char **argv, char **envp) {
  (void)argc; (void)argv;
  if (sys1(SYS_getpid, 0) != 1) return 125;
  build_root();
  /* A program that writes line by line goes on until it waits or its turn
   * ends, not only until this process, woken by each line, takes it. */
  enum { BATCH = 3, RESET_ON_FORK = 0x40000000 };
  int priority = 0;
  check(sys3(SYS_sched_setscheduler, 0, BATCH | RESET_ON_FORK, (i64)&priority), "the scheduler");
  for (;;) session(envp);
}
