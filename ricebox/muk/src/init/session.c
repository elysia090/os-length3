/* session: PID 1 of an interactive Linux machine. It mounts the root its host lends,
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
 *                  D before a start: forget the host's files, then R again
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
#define ARENA (1 << 15) /* a path the program is looked for at: no longer than the frame that names it */
#define ARENA_SERIAL 1
#include "../../../toolchain/arena.h"
#include "../linux/process.h"
#include "ends.h"
#include "root.h"

/* ---- What the host starts. */

struct start {
  u8 size[SIZE_BYTES];                  /* columns u16, rows u16; none: at pipes */
  char *work, *where, *socket; /* the directory kept with the host, where it starts, where its own terminal is awaited */
  char **args, **env;
};
/* A machine may be a copy of another: its time and its randomness begin here. */
static void set_time(u64 ms) {
  i64 now[2] = {(i64)(ms / MS_PER_SECOND), (i64)(ms % MS_PER_SECOND * NS_PER_MS)};
  sys2(SYS_clock_settime, 0, (i64)now);
}
static void add_entropy(const u8 *seed) {
  enum { RNDADDENTROPY = 0x40085203, RNDRESEEDCRNG = 0x5207 };
  struct { int bits, size; u8 seed[SEED_BYTES]; } entropy = {SEED_BYTES * __CHAR_BIT__, SEED_BYTES, {0}};
  memcpy(entropy.seed, seed, sizeof entropy.seed);
  i64 random = open("/dev/urandom", O_WRONLY);
  ioctl(random, RNDADDENTROPY, (i64)&entropy);
  ioctl(random, RNDRESEEDCRNG, 0);
  close(random);
}
/* What is known of the host's files. A copy of this machine may be lent others at the same names. */
static void forget_files(void) {
  i64 fd = check(open("/proc/sys/vm/drop_caches", O_WRONLY), "the files kept in memory");
  check(sys3(SYS_write, fd, (i64)"3", 1), "the files kept in memory");
  close(fd);
}
static char *past(char *word) { return word + slen(word) + 1; }
static int has(const char *word, char c) {
  while (*word && *word != c) word++;
  return *word != 0;
}
/* The frame at the head of `in`, whose words stay there. */
static struct start read_start(u32 n, char **env) {
  /* A directory, cwd, socket and at least one argument, each NUL-ended. */
  enum { SEED_AT = SIZE_BYTES + sizeof(u64), FIXED = SEED_AT + SEED_BYTES, MIN_WORDS = 4 };
  static char *words[MOST + 2]; /* as many as the frame could hold, and the end of each of the two lists */
  u8 *data = in + FRAME;
  if (in[0] != 'S' || n < FRAME + FIXED + MIN_WORDS || in[n - 1]) fail("the host's start", -EINVAL);
  set_time(ld64(data + SIZE_BYTES));
  add_entropy(data + SEED_AT);

  struct start s = {.work = (char *)data + FIXED};
  memcpy(s.size, data, sizeof s.size);
  s.where = past(s.work), s.socket = past(s.where);
  u32 count = 0;
  for (char *word = past(s.socket); word < (char *)in + n; word = past(word)) {
    if (!s.args && (word[0] == '/' || !has(word, '='))) words[count++] = 0, s.args = words + count; /* its environment is past */
    words[count++] = word;
  }
  words[count] = 0;
  if (!s.args) fail("the program to run", -EINVAL);
  s.env = words[0] ? words : env;
  return s;
}

__attribute__((noreturn)) static void run(const struct start *s, const struct ends *e) {
  static const char missing[] = "session: the program cannot be run\n";
  const u64 none = 0;
  sys1(SYS_setsid, 0);
  if (e->tty >= 0) ioctl(e->tty, TIOCSCTTY, 0);
  for (int fd = 0; fd < 3; fd++) sys2(SYS_dup2, e->given[fd], fd);
  sigmask(SIG_SETMASK, &none, 0);
  i64 r = *s->where ? chdir(s->where) : 0;
  if (r >= 0) r = exec_path(s->args, s->env);
  sys3(SYS_write, 2, (i64)missing, sizeof missing - 1);
  leave(r == -ENOENT ? 127 : 126);
}

/* ---- What is typed, until the program takes it. */

/* Reserve four full incoming frames. Apply backpressure while there
 * is less than one free frame, including when input is a pipe. */
static u8 typed[4 * MOST];
static u32 typed_at, typed_end;
static int typed_has_room(void) { return sizeof typed - (typed_end - typed_at) >= MOST; }
static void type(const u8 *data, u32 n) {
  memmove(typed, typed + typed_at, typed_end - typed_at), typed_end -= typed_at, typed_at = 0;
  memcpy(typed + typed_end, data, n), typed_end += n;
}
static void give_typed(int input) {
  if (typed_at == typed_end) return;
  i64 r = sys3(SYS_write, input, (i64)(typed + typed_at), typed_end - typed_at);
  if (r > 0) typed_at += (u32)r;
  if (r == -EPIPE || typed_at == typed_end) typed_at = typed_end = 0;
}

/* ---- One program's life. */

struct session { struct ends e; i64 pid; u8 size[SIZE_BYTES]; int done, status, no_more; };

/* How this process takes turns with the programs. Together: one that writes line by line goes on until it waits or its
 * turn ends, not only until this process, woken by each line, takes it. Alone: none has a turn until this one waits. */
enum turns { ALONE = 1 /* SCHED_FIFO */, TOGETHER = 3 /* SCHED_BATCH */ };
static i64 take_turns(enum turns how) {
  enum { SCHED_RESET_ON_FORK = 0x40000000 };
  int priority = how == ALONE;
  return sys3(SYS_sched_setscheduler, 0, how | SCHED_RESET_ON_FORK, (i64)&priority);
}

/* A signal by the terminal's own way. What was typed and not taken goes; so, where the host wants it, does the output not
 * read, with word (F) of where it ends. The program has no turn between the two, or it would fill again what was
 * emptied; the word may have to wait for room, so it is said after them. */
static void signal_at_terminal(struct ends *e, const u8 *data) {
  typed_at = typed_end = 0;
  ioctl(e->tty, TCFLSH, TCIFLUSH);
  if (!data[1]) { ioctl(e->output, TIOCSIG, data[0]); return; }
  take_turns(ALONE);
  ioctl(e->output, TCFLSH, TCIFLUSH); /* the program's output is what this end has to read */
  ioctl(e->output, TIOCSIG, data[0]);
  out_size = 0; /* a frame the port refused is output no one wants any more */
  take_turns(TOGETHER);
  send('F', data + EPOCH_OFFSET, sizeof(u32));
}
static void obey(struct session *s, char kind, const u8 *data, u32 n) {
  struct ends *e = &s->e;
  int pipes = e->tty < 0;
  if (kind == 'I') type(data, n);
  else if (kind == 'E' && pipes) s->no_more = 1;
  else if (kind == 'E') { /* the terminal's own end of input, as it is set now */
    struct termios t = {0};
    ioctl(e->tty, TCGETS, (i64)&t);
    type(&t.cc[VEOF], 1);
  } else if (kind == 'K' && n == SIGNAL_BYTES && pipes) { if (!s->done) sys2(SYS_kill, -s->pid, data[0]); }
  else if (kind == 'K' && n == SIGNAL_BYTES) signal_at_terminal(e, data);
  else if (kind == 'W' && n == sizeof s->size && !pipes) memcpy(s->size, data, sizeof s->size), set_size(e->tty, data);
  else if (kind == 'Q' && !pipes) answer_front(e->output);
}
/* Any process whose parent ended is this one's to reap. */
static void reap(struct session *s, i64 signals) {
  u8 info[SIGNALFD_BYTES];
  int status;
  sys3(SYS_read, signals, (i64)info, sizeof info);
  for (i64 child; (child = sys4(SYS_wait4, -1, (i64)&status, WNOHANG, 0)) > 0;)
    if (child == s->pid) s->done = 1, s->status = status;
}

static void session(char **env) {
  u32 n;
  struct pollfd ready = {port, POLLIN, 0};
  for (;;) {
    send('R', "", 0);
    while (!(n = frame_in())) sys3(SYS_poll, (i64)&ready, 1, -1);
    if (in[0] != 'D') break;
    forget_files();
    frame_done(n);
  }
  struct start start = read_start(n, env);
  struct session s = {.e.handoff = -1};
  struct ends *e = &s.e;
  char work[4096] = ""; /* (`start` lies in the frame, which goes) */
  if (slen(start.work) >= sizeof work) fail("the directory kept with the host", -EINVAL);
  memcpy(work, start.work, slen(start.work) + 1);
  memcpy(s.size, start.size, sizeof s.size);
  if (*work) put("work", work, "9p", MS_NODEV | MS_NOSUID, "trans=virtio,version=9p2000.L,cache=mmap,msize=512000,access=client");

  if (ld16(start.size)) at_terminal(e, start.size);
  else at_pipes(e);
  if (*start.socket) wait_for_terminal(e, start.socket);
  const u64 children = 1ull << (SIGCHLD - 1);
  sigmask(SIG_BLOCK, &children, 0);
  i64 signals = check(sys4(SYS_signalfd4, -1, (i64)&children, sizeof children, O_CLOEXEC | O_NONBLOCK), "signals");
  s.pid = check(sys1(SYS_fork, 0), "fork");
  if (!s.pid) run(&start, e);
  frame_done(n);
  typed_at = typed_end = 0;
  if (e->tty < 0) for (int i = 0; i < 3; i++) close(e->given[i]);

  struct termios said = {0};
  for (;;) {
    /* What is typed waits while the program's own terminal is awaited: it is typed there. */
    int typing = typed_end > typed_at && e->handoff < 0;
    struct pollfd wait[] = {{port, (short)((typed_has_room() ? POLLIN : 0) | (out_size ? POLLOUT : 0)), 0},
                            {e->output, out_size ? 0 : POLLIN, 0}, {e->errors, out_size ? 0 : POLLIN, 0},
                            {typing ? e->input : -1, POLLOUT, 0}, {(int)signals, POLLIN, 0}, {e->handoff, POLLIN, 0}};
    sys3(SYS_poll, (i64)wait, sizeof wait / sizeof *wait, s.done ? 0 : -1);
    if (wait[5].revents) take_handoff(e, s.size), said = (struct termios){0};
    flush();
    while (typed_has_room() && (n = frame_in())) obey(&s, (char)in[0], in + FRAME, n - FRAME), frame_done(n);
    if (e->handoff < 0) give_typed(e->input);
    if (s.no_more && typed_at == typed_end && e->input >= 0) close(e->input), e->input = -1;
    if (!out_size) {
      if (e->tty >= 0) say_modes(e->tty, &said);
      int more = pass(&e->output, 'O');
      if (!out_size) more |= pass(&e->errors, e->tty < 0 ? 'N' : 'O');
      if (s.done && !more) break;
    }
    if (wait[4].revents) reap(&s, signals);
  }
  close_ends(e), close(signals);
  if (*work) check(sys2(SYS_umount2, (i64)work, MNT_DETACH), work);
  u8 status[sizeof(u32)];
  st32(status, (u32)s.status);
  send('X', status, sizeof status);
}

static int main_(int argc, char **argv, char **env) {
  (void)argc; (void)argv;
  if (sys1(SYS_getpid, 0) != 1) return 125;
  build_root();
  check(take_turns(TOGETHER), "the scheduler");
  for (;;) session(env);
}
