/* Exact Muk startup helpers on real Linux. A subreaper owns every test process; pipe gates order
 * supervisor death without making the real startup path depend on test hooks or sleeps. */
#define UNIT "muk"
#include "../../toolchain/sys.h"
#define main_ __attribute__((unused)) muk_main_
#include "../src/muk.c"
#undef main_

enum phase {
  NO_MAP, BUFFERED, ARMED, CHECKED, REARM, DENIED, DENIED_AGAIN, BAD_FLAGS, BAD_FD, BAD_BYTE, EXTRA, LIVE,
};

static const char phases[][40] = {
  "no map", "buffered map before arm", "after arm, before check", "after the live check",
  "owner loss in a re-arm gap", "arm denied", "re-arm denied", "nonblocking setup denied",
  "read failed", "bad map byte", "extra pipe data", "live startup and original exit",
};
_Static_assert(sizeof phases / sizeof phases[0] == LIVE + 1, "every phase has a name");

static void send_phase(int fd, const void *value, u64 size) {
  i64 n;
  do n = sys3(SYS_write, fd, (i64)value, size); while (n == -EINTR);
  if (n != (i64)size) die("test write: ", "a phase was not sent", n);
}

static void read_phase(int fd, void *value, u64 size) {
  for (u64 at = 0; at < size;) {
    i64 n = sys3(SYS_read, fd, (i64)((u8 *)value + at), size - at);
    if (n == -EINTR) continue;
    if (n <= 0) die("test read: ", "a phase was not received", n);
    at += (u64)n;
  }
}

static void phase_at(int fd, u8 expected) {
  u8 byte;
  read_phase(fd, &byte, 1);
  if (byte != expected) fail("test read: ", "wrong phase");
}

static int collect(i64 child) {
  int status;
  i64 r;
  do r = sys4(SYS_wait4, child, (i64)&status, 0, 0); while (r == -EINTR);
  if (r != child) die("test wait: ", "not an owned child", r);
  return status;
}

static void deny(int call, int operation, u32 arg) {
  /* This belongs to the test process only: inject actual kernel EPERM for one operation. */
  struct bpf rules[] = {
    {0x20, 0, 0, 0}, {0x15, 0, 3, (u32)call}, {0x20, 0, 0, 16 + 8 * arg}, {0x15, 0, 1, (u32)operation},
    {0x06, 0, 0, 0x00050000 | EPERM}, {0x06, 0, 0, 0x7fff0000},
  };
  struct { u16 len; struct bpf *filter; } program = {sizeof rules / sizeof rules[0], rules};
  ok(sys6(SYS_prctl, 38 /* PR_SET_NO_NEW_PRIVS */, 1, 0, 0, 0, 0), "test no_new_privs", "");
  ok(sys3(SYS_seccomp, 1 /* SECCOMP_SET_MODE_FILTER */, 0, (i64)&program), "test filter", "");
}

static void init(enum phase mode, int *told, int gate, int notes) {
  if (sys1(SYS_getpid, 0) != 1 || sys1(110 /* getppid */, 0) != 0)
    fail("test namespace: ", "expected PID 1 with an invisible parent");
  sys1(SYS_close, told[1]);
  phase_at(gate, 'g');
  if (mode == DENIED) deny(SYS_prctl, 1 /* PR_SET_PDEATHSIG */, 0);
  if (mode == BAD_FLAGS) deny(SYS_fcntl, 4 /* F_SETFL */, 1);
  arm_parent();
  if (mode == ARMED) { send_phase(notes, "a", 1); phase_at(gate, 'g'); }
  ready_from_parent(told[0]);
  /* In these cases even reaching the trusted setup between the checks is a regression. */
  if (mode == NO_MAP || mode == BUFFERED || mode == DENIED || mode == BAD_FLAGS || mode == BAD_BYTE || mode == EXTRA)
    send_phase(notes, "x", 1);
  if (mode == CHECKED) { send_phase(notes, "r", 1); phase_at(gate, 'g'); }
  if (mode == REARM) {
    if (!sys3(SYS_setresuid, -1, 1, -1)) {
      int signal = -1;
      ok(sys2(SYS_prctl, 2 /* PR_GET_PDEATHSIG */, (i64)&signal), "test arm state", "");
      if (signal) fail("test credential change: ", "the death signal was not cleared");
      send_phase(notes, "c", 1);
    } else {
      /* A one-UID user namespace cannot change IDs. Test the same unarmed state there. */
      ok(sys2(SYS_prctl, 1 /* PR_SET_PDEATHSIG */, 0), "test re-arm", "");
      send_phase(notes, "u", 1);
    }
    phase_at(gate, 'g');
  }
  if (mode == DENIED_AGAIN) deny(SYS_prctl, 1 /* PR_SET_PDEATHSIG */, 0);
  if (mode == BAD_FD) sys1(SYS_close, told[0]);
  rearm_parent(told[0]);
  send_phase(notes, "v", 1);
  leave(37);
}

static void check(enum phase mode) {
  int notes[2], gate[2];
  ok(sys2(SYS_pipe2, (i64)notes, O_CLOEXEC), "test notes", "");
  ok(sys2(SYS_pipe2, (i64)gate, O_CLOEXEC), "test gate", "");
  i64 supervisor = ok(sys1(SYS_fork, 0), "test supervisor", "");
  if (!supervisor) {
    sys1(SYS_close, notes[0]);
    sys1(SYS_close, gate[1]);
    int told[2];
    ok(sys2(SYS_pipe2, (i64)told, O_CLOEXEC), "test parent pipe", "");
    i64 child = ok(sys6(SYS_clone, CLONE_NEWPID | SIGCHLD, 0, 0, 0, 0, 0), "test PID namespace", "");
    if (!child) init(mode, told, gate[0], notes[1]);
    sys1(SYS_close, gate[0]);
    if (mode == BAD_BYTE) send_phase(told[1], "x", 1);
    else if (mode != NO_MAP) tell_child(told[1]);
    if (mode == EXTRA) send_phase(told[1], "x", 1);
    sys1(SYS_close, told[0]);
    send_phase(notes[1], &child, sizeof child);
    sys1(SYS_close, notes[1]);
    int status = collect(child);
    leave(status & 127 ? 128 + (status & 127) : status >> 8);
  }
  sys1(SYS_close, notes[1]);
  sys1(SYS_close, gate[0]);
  i64 child;
  read_phase(notes[0], &child, sizeof child);
  if (child <= 0) fail("test PID namespace: ", "missing child identity");
  if (mode == ARMED || mode == CHECKED || mode == REARM) {
    send_phase(gate[1], "g", 1);
    if (mode == REARM) {
      u8 state;
      read_phase(notes[0], &state, 1);
      if (state != 'c' && state != 'u') fail("test read: ", "no re-arm gap");
      if (state == 'c') {
        static const char said[] = "verified kernel credential reset\n";
        send_phase(1, said, sizeof said - 1);
      }
    } else phase_at(notes[0], mode == ARMED ? 'a' : 'r');
  }
  if (mode <= REARM) {
    ok(sys2(SYS_kill, supervisor, SIGKILL), "test stop", "");
    if (collect(supervisor) != SIGKILL) fail("test stop: ", "no actual supervisor death");
    if (mode == NO_MAP || mode == BUFFERED || mode == REARM) send_phase(gate[1], "g", 1);
    int status = collect(child);
    if (status != (mode == ARMED || mode == CHECKED ? SIGKILL : 1 << 8)) fail("test child exit: ", phases[mode]);
  } else {
    send_phase(gate[1], "g", 1);
    if (mode == LIVE) phase_at(notes[0], 'v');
    if (collect(supervisor) != ((mode == LIVE ? 37 : 1) << 8)) fail("test child exit: ", phases[mode]);
  }
  u8 byte;
  if (read_parent(notes[0], &byte) != 0) fail("test unexpected admission: ", phases[mode]);
  sys1(SYS_close, notes[0]);
  sys1(SYS_close, gate[1]);
  send_phase(1, "ok ", 3);
  send_phase(1, phases[mode], slen(phases[mode]));
  send_phase(1, "\n", 1);
}

static int main_(int argc, char **argv, char **envp) {
  (void)argc; (void)argv; (void)envp;
  ok(sys2(SYS_prctl, 36 /* PR_SET_CHILD_SUBREAPER */, 1), "test reaper", "");
  for (enum phase mode = NO_MAP; mode <= LIVE; mode++) check(mode);
  return 0;
}
