/* Processes of one program: every line it prints is a fact that must be
 * the same on Linux. No line depends on time, addresses or process ids. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <sched.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/resource.h>
#include <sys/sendfile.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/uio.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

extern char **environ;
static char buffer[1 << 18];
static int global = 1;
static volatile sig_atomic_t seen, order[8];

#define SAY(...) do { printf(__VA_ARGS__); fflush(stdout); } while (0)
#define FACT(e) do { \
    errno = 0; \
    long value = (long)(e); \
    int error = errno; \
    SAY("%s: %ld errno %d\n", #e, value, error); \
  } while (0)

static int status_of(pid_t pid) {
  int status = -1;
  pid_t got = waitpid(pid, &status, 0);
  return got == pid ? status : -got - 1000;
}
static void note(int signal) { order[seen++ & 7] = signal; }
static void on(int signal, void (*handler)(int), int flags) {
  struct sigaction a = {.sa_handler = handler, .sa_flags = flags};
  sigaction(signal, &a, 0);
}
static void nap(long ms) { struct timespec t = {ms / 1000, ms % 1000 * 1000000}; nanosleep(&t, 0); }

static void memory(void) {
  char *heap = malloc(300000), *map = mmap(0, 65536, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  int stack = 5;
  memset(heap, 'p', 300000);
  strcpy(map, "parent");
  pid_t pid = fork();
  if (!pid) {
    global = stack = 7;
    memset(heap, 'c', 300000);
    strcpy(map, "child");
    heap = realloc(heap, 600000);
    munmap(map, 65536);
    _exit(heap[299999] == 'c' && global + stack == 14 ? 42 : 1);
  }
  int status = status_of(pid);
  SAY("child %d; parent keeps %d %d %c %s\n", WEXITSTATUS(status), global, stack, heap[299999], map);
  FACT(getppid() == 0 || getppid() > 0);
  pid = fork();
  if (!pid) _exit(getpid() != getppid() && getpid() == syscall(SYS_gettid) ? 0 : 1);
  FACT(status_of(pid));
  free(heap);
}

static void waits(void) {
  int status;
  FACT(waitpid(-1, 0, 0));
  FACT(waitpid(-1, 0, 0x10));
  /* waitid and waitpid see the same exit until one reaps it. */
  siginfo_t info;
  int gate[2];
  pipe(gate);
  pid_t child = fork();
  if (!child) { close(gate[1]); read(gate[0], buffer, 1); _exit(37); }
  close(gate[0]);
  memset(&info, 0x55, sizeof info);
  FACT(waitid(P_PID, child, &info, WEXITED | WNOHANG));
  FACT(info.si_pid == 0 && info.si_signo == 0);
  close(gate[1]);
  FACT(waitid(P_ALL, 0, &info, WEXITED | WNOWAIT));
  FACT(info.si_pid == child && info.si_uid == getuid() && info.si_signo == SIGCHLD);
  FACT(info.si_code == CLD_EXITED && info.si_status == 37);
  FACT(WEXITSTATUS(status_of(child)));
  FACT(waitid(P_PID, child, &info, WEXITED));
  FACT(waitid(P_PID, 0, &info, WEXITED));
  child = fork();
  if (!child) { raise(SIGTERM); _exit(1); }
  FACT(waitid(P_PGID, getpgrp(), &info, WEXITED | WNOWAIT));
  FACT(info.si_pid == child && info.si_code == CLD_KILLED && info.si_status == SIGTERM);
  FACT(syscall(SYS_waitid, P_PID, child, NULL, WEXITED, NULL));
  FACT(waitpid(child, 0, 0));
  pid_t quick = fork();
  if (!quick) exit(3);
  pid_t slow = fork();
  if (!slow) { nap(40); _exit(4); }
  FACT(waitpid(slow, 0, WNOHANG));
  FACT(waitpid(slow, &status, 0) == slow);
  FACT(WEXITSTATUS(status));
  FACT(waitpid(-1, &status, 0) == quick);
  FACT(WEXITSTATUS(status));
  /* An orphan's end is not reported to its grandparent. */
  pid_t middle = fork();
  if (!middle) { if (!fork()) { nap(10); _exit(9); } _exit(8); }
  FACT(WEXITSTATUS(status_of(middle)));
  signal(SIGCHLD, SIG_IGN);
  pid_t ignored = fork();
  if (!ignored) _exit(1);
  FACT(waitpid(ignored, 0, 0));
  signal(SIGCHLD, SIG_DFL);
}

static void pipes(void) {
  int p[2], q[2];
  struct stat st;
  FACT(pipe2(p, O_CLOEXEC));
  FACT(p[0] - 3);
  FACT(fcntl(p[1], F_GETFD));
  FACT(fcntl(p[1], F_GETFL));
  FACT(fcntl(p[0], F_GETPIPE_SZ));
  FACT(fstat(p[0], &st));
  FACT(S_ISFIFO(st.st_mode));
  FACT(read(p[1], buffer, 1));
  FACT(write(p[0], buffer, 1));
  FACT(lseek(p[0], 0, 0));
  FACT(pread(p[0], buffer, 1, 0));
  FACT(pipe2(q, 1 << 30));
  FACT(pipe((int *)8));
  /* More than a pipe holds, through two processes, in uneven parts. */
  pipe(q);
  pid_t pid = fork();
  if (!pid) {
    close(p[1]); close(q[0]);
    long n;
    while ((n = read(p[0], buffer, 7001)) > 0) {
      for (long i = 0; i < n; i++) buffer[i]++;
      if (write(q[1], buffer, n) != n) _exit(1);
    }
    _exit(n ? 2 : 0);
  }
  pid_t writer = fork();
  if (!writer) {
    for (int i = 0; i < 200000; i++) buffer[i] = i * 31 >> 3;
    _exit(write(p[1], buffer, 200000) == 200000 ? 0 : 1);
  }
  close(p[0]); close(p[1]); close(q[1]);
  long total = 0, wrong = 0, n;
  while ((n = read(q[0], buffer, sizeof buffer)) > 0)
    for (long i = 0; i < n; i++, total++) wrong += buffer[i] != (char)((total * 31 >> 3) + 1);
  SAY("%ld bytes, %ld wrong\n", total, wrong);
  FACT(status_of(writer));
  FACT(status_of(pid));
  close(q[0]);

  pipe2(p, O_NONBLOCK);
  FACT(read(p[0], buffer, 9));
  FACT(write(p[1], buffer, 65000));
  FACT(write(p[1], buffer, 4096));
  FACT(read(p[0], buffer, sizeof buffer));
  struct iovec v[3] = {{"ab", 2}, {"", 0}, {"cde", 3}}, w[2] = {{buffer, 4}, {buffer + 10, 4}};
  FACT(writev(p[1], v, 3));
  FACT(readv(p[0], w, 2));
  SAY("%.4s %.1s\n", buffer, buffer + 10);
  struct pollfd f[3] = {{p[0], POLLIN}, {p[1], POLLOUT}, {99, POLLIN}};
  FACT(poll(f, 3, 0));
  SAY("%x %x %x\n", f[0].revents, f[1].revents, f[2].revents);
  FACT(poll(f, 1, 20));
  if (!(pid = fork())) { nap(10); write(p[1], "!", 1); _exit(0); }
  FACT(poll(f, 1, -1));
  FACT(status_of(pid));
  close(p[1]);
  FACT(poll(f, 1, -1));
  SAY("%x\n", f[0].revents);
  FACT(read(p[0], buffer, 9));
  FACT(read(p[0], buffer, 9));
  close(p[0]);
  pipe(p);
  close(p[0]);
  signal(SIGPIPE, SIG_IGN);
  FACT(write(p[1], "x", 1));
  signal(SIGPIPE, SIG_DFL);
  if (!(pid = fork())) { write(p[1], "x", 1); _exit(0); }
  FACT(WTERMSIG(status_of(pid)));
  close(p[1]);
}

static void signals(void) {
  int status;
  sigset_t all, old, pending;
  on(SIGUSR1, note, SA_RESTART);
  on(SIGUSR2, note, 0);
  FACT(kill(getpid(), SIGUSR1));
  FACT(seen);
  sigfillset(&all);
  sigprocmask(SIG_SETMASK, &all, &old);
  kill(getpid(), SIGUSR2); kill(getpid(), SIGUSR1); kill(getpid(), SIGUSR1);
  sigpending(&pending);
  FACT(sigismember(&pending, SIGUSR1) + sigismember(&pending, SIGUSR2));
  FACT(seen);
  sigprocmask(SIG_SETMASK, &old, 0);
  SAY("%d signals: %d %d\n", (int)seen, order[1], order[2]);

  /* A read goes on after one handler and ends after the other. */
  int p[2];
  pipe(p);
  pid_t parent = getpid(), pid = fork();
  if (!pid) { nap(20); kill(parent, SIGUSR1); nap(20); write(p[1], "r", 1); nap(20); kill(parent, SIGUSR2); _exit(0); }
  FACT(read(p[0], buffer, 9));
  FACT(read(p[0], buffer, 9));
  FACT(seen);
  FACT(status_of(pid));
  if (!(pid = fork())) { nap(20); kill(parent, SIGUSR2); _exit(0); }
  struct timespec t = {5, 0}, left = {0, 0};
  FACT(nanosleep(&t, &left));
  FACT(left.tv_sec);
  FACT(status_of(pid));

  on(SIGCHLD, note, 0);
  sigemptyset(&all); sigaddset(&all, SIGCHLD);
  sigprocmask(SIG_BLOCK, &all, &old);
  if (!(pid = fork())) _exit(0);
  nap(10);
  int before = seen;
  FACT(sigsuspend(&old));
  FACT(seen - before);
  FACT(order[before & 7]);
  sigprocmask(SIG_SETMASK, &old, 0);
  FACT(status_of(pid));
  signal(SIGCHLD, SIG_DFL);

  if (!(pid = fork())) { pause(); _exit(0); }
  FACT(kill(pid, 0));
  FACT(kill(pid, SIGTERM));
  FACT(WTERMSIG(status_of(pid)));
  FACT(kill(pid, 0));
  FACT(kill(1 << 29, SIGTERM));
  FACT(kill(getpid(), 65));
  if (!(pid = fork())) { for (volatile long i = 0;; i++); }
  nap(5);
  kill(pid, SIGKILL);
  FACT(WTERMSIG(status_of(pid)));
  if (!(pid = fork())) abort();
  FACT(WTERMSIG(status_of(pid)));
  if (!(pid = fork())) *(volatile int *)16 = 1;
  FACT(WTERMSIG(status_of(pid)));
  if (!(pid = fork())) { volatile int zero = 0; _exit(5 / zero); }
  FACT(WTERMSIG(status_of(pid)));
  on(SIGALRM, note, 0);
  alarm(1);
  FACT(alarm(1));
  FACT(pause());
  FACT(alarm(0));
}

static void *fault_address;
static char *guarded;
static void repair(int signal, siginfo_t *info, void *context) {
  double d = 3.5;
  __asm__ volatile("movsd %0, %%xmm9; fld1" :: "m"(d) : "xmm9");
  fault_address = info->si_addr;
  mprotect(guarded, 4096, PROT_READ | PROT_WRITE);
  (void)signal; (void)context;
}
static void faults(void) {
  static char stack[32768];
  stack_t ss = {.ss_sp = stack, .ss_size = sizeof stack}, now;
  struct sigaction a = {.sa_sigaction = repair, .sa_flags = SA_SIGINFO | SA_ONSTACK | SA_RESETHAND};
  guarded = mmap(0, 4096, PROT_READ, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  sigaltstack(&ss, 0);
  sigaction(SIGSEGV, &a, 0);
  double kept = 1.25, after;
  __asm__ volatile("movsd %1, %%xmm9; movb $7, 9(%2); movsd %%xmm9, %0" : "=m"(after) : "m"(kept), "r"(guarded) : "xmm9", "memory");
  FACT((char *)fault_address - guarded);
  FACT(guarded[9]);
  FACT(after == 1.25);
  sigaltstack(0, &now);
  FACT(now.ss_flags);
  sigaction(SIGSEGV, 0, &a);
  FACT(a.sa_handler == SIG_DFL);
}

static void groups(void) {
  pid_t pid = fork();
  if (!pid) { FACT(setpgid(0, 0)); FACT(getpgrp() == getpid()); FACT(setsid()); _exit(0); }
  FACT(status_of(pid));
  if (!(pid = fork())) { FACT(setsid() == getpid()); FACT(getsid(0) == getpgid(0)); _exit(0); }
  FACT(status_of(pid));
  if (!(pid = fork())) { pause(); _exit(0); }
  FACT(setpgid(pid, pid));
  FACT(getpgid(pid) == pid);
  FACT(kill(-pid, SIGHUP));
  FACT(WTERMSIG(status_of(pid)));
}

static void moves(void) {
  const long P = 4096;
  char *a = mmap(0, 8 * P, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0), *b;
  for (int i = 0; i < 8; i++) a[i * P + i] = 'a' + i;
  FACT(mremap(a, 8 * P, 4 * P, 0) == a);
  FACT(mremap(a, 4 * P, 6 * P, 0) == a);
  FACT(a[3 * P + 3]);
  FACT(a[5 * P + 5]);
  mmap(a + 6 * P, P, 0, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
  FACT(mremap(a, 6 * P, 7 * P, 0) == MAP_FAILED);
  FACT((b = mremap(a, 6 * P, 40 * P, MREMAP_MAYMOVE)) != a);
  FACT(b[3 * P + 3] + b[39 * P]);
  mprotect(b, 2 * P, PROT_READ);
  FACT(mremap(b, 4 * P, 50 * P, MREMAP_MAYMOVE) == MAP_FAILED);
  a = mmap(0, 9 * P, 3, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
  FACT(mremap(b, 2 * P, 3 * P, MREMAP_MAYMOVE | MREMAP_FIXED, a) == a);
  FACT(a[P + 1]);
  FACT(a[2 * P]);
  FACT(a[8 * P]);
  FACT(mremap(a, 3 * P, 3 * P, MREMAP_MAYMOVE | MREMAP_FIXED, a + P) == MAP_FAILED);
  FACT(mremap(a + 1, P, P, 0) == MAP_FAILED);
  FACT(mremap(a, P, 0, 0) == MAP_FAILED);
  FACT(mremap(a, P, P, 8) == MAP_FAILED);
  FACT(mremap(a, P, P, MREMAP_FIXED, a + 5 * P) == MAP_FAILED);
}

/* Each process has its own code at one address. */
static int returns(char *page, char value) {
  static const char code[] = {(char)0xb8, 0, 0, 0, 0, (char)0xc3};
  mprotect(page, 4096, PROT_READ | PROT_WRITE);
  memcpy(page, code, sizeof code);
  page[1] = value;
  mprotect(page, 4096, PROT_READ | PROT_EXEC);
  int total = 0;
  for (int i = 0; i < 3000; i++) total += ((int (*)(void))page)();
  return total;
}
__asm__(".text; .balign 4096; own: .fill 4096, 1, 0xc3; .previous");
extern char own[];
static void codes(void) {
  pid_t outer = fork();
  if (outer) { FACT(WEXITSTATUS(status_of(outer))); return; }
  FACT(returns(own, 1));
  int p[2], q[2], bad = 0;
  char go = 0;
  pipe(p); pipe(q);
  pid_t pid = fork();
  if (!pid) {
    bad = returns(own, 2) != 6000;
    for (int i = 0; i < 20; i++) { write(p[1], &go, 1); read(q[0], &go, 1); bad |= ((int (*)(void))own)() != 2; }
    _exit(bad);
  }
  for (int i = 0; i < 20; i++) { read(p[0], &go, 1); bad |= ((int (*)(void))own)() != 1; write(q[1], &go, 1); }
  FACT(bad);
  FACT(WEXITSTATUS(status_of(pid)));
  FACT(returns(own, 3));
  _exit(4);
}

static void randoms(void) {
  FACT(syscall(SYS_getrandom, buffer, 0, 0));
  FACT(syscall(SYS_getrandom, buffer, 100, 1));
  FACT(syscall(SYS_getrandom, buffer, 100000, 4));
  FACT(syscall(SYS_getrandom, buffer, 8, 6));
  FACT(syscall(SYS_getrandom, buffer, 8, 8));
  FACT(syscall(SYS_getrandom, 8, 8, 0));
  int p[2], same = 0;
  long theirs = 0, mine = 0;
  pipe(p);
  pid_t pid = fork();
  if (!pid) { syscall(SYS_getrandom, &mine, 8, 0); _exit(write(p[1], &mine, 8) != 8); }
  read(p[0], &theirs, 8);
  syscall(SYS_getrandom, &mine, 8, 0);
  for (int i = 1; i < 100000 / 8; i++) same += ((long *)buffer)[i] == ((long *)buffer)[i - 1];
  SAY("%d repeated, %d shared\n", same, mine == theirs);
  FACT(status_of(pid));
}

static void programs(char *self) {
  int status, p[2];
  pipe2(p, O_CLOEXEC);
  signal(SIGUSR1, SIG_IGN);
  on(SIGUSR2, note, 0);
  global = 99;
  pid_t pid = fork();
  if (!pid) { dup2(p[1], 9); execl(self, "again", "one", "", "three", (char *)0); _exit(1); }
  FACT(WEXITSTATUS(status_of(pid)));
  /* vfork: the child changes its parent's memory. */
  volatile int shared = 0;
  pid = vfork();
  if (!pid) { shared = 1; _exit(6); }
  FACT(shared);
  FACT(WEXITSTATUS(status_of(pid)));
  pid = vfork();
  if (!pid) { shared = 2; execl(self, "again", "v", (char *)0); _exit(1); }
  int left = shared;
  FACT(WEXITSTATUS(status_of(pid)));
  FACT(left);
  char *argv[] = {"again", "spawned", 0}, *env[] = {"A=1", 0};
  posix_spawn_file_actions_t actions;
  posix_spawn_file_actions_init(&actions);
  posix_spawn_file_actions_adddup2(&actions, p[1], 9);
  int spawned = posix_spawn(&pid, self, &actions, 0, argv, env);
  FACT(waitpid(pid, &status, 0) == pid);
  FACT(spawned);
  FACT(WEXITSTATUS(status));
  FACT(posix_spawn(&pid, "/etc/none", 0, 0, argv, env));
  FACT(execl("/etc/none", "x", (char *)0));
  FACT(execl("/etc", "x", (char *)0));
  FACT(execl("/etc/text", "x", (char *)0));
  FACT(execl("/etc/plain", "x", (char *)0));
  FACT(execve(self, (char **)8, 0));
  if (!(pid = fork())) { execl("/etc/script", "x", "more", (char *)0); _exit(1); }
  FACT(WEXITSTATUS(status_of(pid)));
}

static int again(int argc, char **argv) {
  struct sigaction one, two;
  int n = 0;
  sigaction(SIGUSR1, 0, &one);
  sigaction(SIGUSR2, 0, &two);
  for (char **e = environ; *e; e++) n++;
  for (int i = 0; i < argc; i++) SAY("[%s]", argv[i]);
  SAY(" %d variables, global %d, ignored %d, handled %d, fds %d %d\n", n, global, one.sa_handler == SIG_IGN,
      two.sa_handler != SIG_DFL, fcntl(3, F_GETFD), fcntl(9, F_GETFD));
  return argc + 10;
}

/* Other programs that this file can be. */
#ifdef OTHER
int main(int argc, char **argv) {
  static int data = OTHER;
  char *heap = malloc(50000);
  long total = 0;
  memset(heap, 1, 50000);
  for (int i = 0; i < 50000; i++) total += heap[i];
  SAY("other %d %s %ld", data++, argv[1], total + argc);
  SAY(" %s\n", environ[0] ? environ[0] : "-");
  if (argc > 2) { execv(argv[2], argv + 2); return 1; }
  if (read(0, buffer, 5) == 5) SAY("read %.5s\n", buffer);
  return data;
}
#else
static void others(char *self) {
  static const char *const paths[] = {"/moves", "/stays"};
  dup2(open("/dev/null", O_RDONLY), 0);
  for (int i = 0; i < 4; i++) {
    const char *path = paths[i & 1];
    pid_t pid = fork();
    if (!pid) { execl(path, "x", "one", (char *)0); _exit(1); }
    SAY("%s %d\n", path, WEXITSTATUS(status_of(pid)));
  }
  /* A chain of both, with this program at its end. */
  int p[2], q[2];
  pipe(p); pipe(q);
  pid_t first = fork();
  if (!first) { dup2(q[1], 1); close(p[0]); close(p[1]); close(q[0]); close(q[1]); execl(paths[0], "x", "a", paths[1], "b", self, "again", "c", (char *)0); _exit(1); }
  close(q[1]);
  long n, total = 0;
  while ((n = read(q[0], buffer + total, 1000)) > 0) total += n;
  SAY("%.*s", (int)total, buffer);
  FACT(WEXITSTATUS(status_of(first)));
  for (int i = 0; i < 2; i++) {
    pipe(p);
    pid_t reader = fork();
    if (!reader) { dup2(p[0], 0); close(p[1]); execl(paths[i], "x", "r", (char *)0); _exit(1); }
    nap(10);
    write(p[1], "hello", 5);
    close(p[1]);
    FACT(WEXITSTATUS(status_of(reader)));
  }
}

int main(int argc, char **argv) {
  if (!strcmp(argv[0], "again") || argc > 2) return again(argc, argv);
  char *self = argv[1];
  memory(); waits(); pipes(); signals(); faults(); groups(); moves(); codes(); randoms(); programs(self);
  others(self);
  int fd = open("/dev/null", O_RDWR | O_CREAT | O_TRUNC, 0600);
  FACT(write(fd, buffer, 99999));
  FACT(read(fd, buffer, 9));
  int zero = open("/dev/zero", O_RDWR);
  FACT(read(zero, buffer, 200000));
  FACT(buffer[0] + buffer[199999]);
  FACT(write(zero, buffer, 9));
  FACT(access("/dev/null", W_OK));
  int file = open("/etc/plain", O_RDONLY), p[2];
  pipe(p);
  FACT(sendfile(p[1], file, 0, 4096));
  FACT(read(p[0], buffer, 99));
  FACT(sendfile(fd, file, 0, 4096));
  /* Its end is the end of the run, whoever is left. */
  if (!fork()) { nap(300); _exit(0); }
  kill(getpid(), SIGTERM);
  SAY("not reached\n");
  return 0;
}
#endif
