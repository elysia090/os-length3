/* The filter: every call answered as the table says, by the program's own steps; then installed on this process, and asked
 * of the kernel. No namespace is made and no privilege is needed. */
#define UNIT "muk-filter"
#include "../../../toolchain/io.h"
#include "../../src/linux/calls.h"
#include "../../src/box/filter.h"

static struct bpf program[FILTER_ROOM];

/* What the program returns for a call, as the kernel would run it. */
static u32 answered(u32 machine, u32 call, u32 first, u32 second) {
  u32 a = 0;
  for (const struct bpf *p = program;; p++) {
    if (p->code == LOAD) a = p->k == MACHINE ? machine : p->k == CALL ? call : p->k == FIRST ? first : second;
    else if (p->code == IS_EQUAL) p += a == p->k ? p->yes : p->no;
    else if (p->code == IS_AT_LEAST) p += a >= p->k ? p->yes : p->no;
    else if (p->code == HAS_ANY) p += a & p->k ? p->yes : p->no;
    else return p->k;
  }
}
/* What the table says, read from its start. */
static u32 expected(u32 call, u32 first, u32 second) {
  const u32 denied = RETURN_ERRNO | EPERM, absent = RETURN_ERRNO | ENOSYS;
  if (call >= UNREAD) return absent;
  for (u32 i = 0; i < FILTERED; i++) {
    if (FILTER[i].nr != call) continue;
    switch (FILTER[i].answer) {
      case DENIED: return denied;
      case ABSENT: return absent;
      case IOCTL: return second == TIOCSTI || second == TIOCLINUX ? denied : RETURN_ALLOW;
      case CLONE: return first & NAMESPACES ? denied : RETURN_ALLOW;
      case SOCKET: return first == AF_VSOCK ? RETURN_ERRNO | EAFNOSUPPORT : RETURN_ALLOW;
    }
  }
  return RETURN_ALLOW;
}
static void check(u32 call, u32 first, u32 second) {
  if (answered(X86_64, call, first, second) != expected(call, first, second)) fail("a call is not answered as the table says", "");
  if (answered(0x40000003 /* i386 */, call, first, second) != (RETURN_ERRNO | ENOSYS)) fail("another machine's call is answered", "");
}

static int main_(int argc, char **argv, char **envp) {
  (void)argc; (void)argv; (void)envp;
  u32 count = filter_program(program);
  if (count > FILTER_ROOM) fail("filter: ", "too long");
  static const u32 edges[] = {0x40000000, 0x40000000 + 16, 0x40000000 + UNREAD, 0x7fffffff, ~0u};
  for (u32 call = 0; call < 2 * UNREAD; call++)
    for (u32 bit = 0; bit < 32; bit++) check(call, 1u << bit, 0), check(call, AF_VSOCK, TIOCSTI ^ 1u << bit), check(call, 0, TIOCLINUX), check(call, 0, TIOCSTI);
  for (u32 i = 0; i < sizeof edges / sizeof *edges; i++) check(edges[i], 0, 0);

  struct { u16 len; struct bpf *filter; } given = {(u16)count, program};
  if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0) < 0 || sys3(SYS_seccomp, SECCOMP_SET_MODE_FILTER, 0, (i64)&given) < 0) fail("filter: ", "not installed");
  if (sys1(SYS_getpid, 0) <= 0) fail("getpid: ", "not allowed");
  if (ioctl(-1, TIOCSTI, 0) != -EPERM) fail("TIOCSTI: ", "not refused before the descriptor is checked");
  if (ioctl(-1, TIOCLINUX, 0) != -EPERM) fail("TIOCLINUX: ", "not refused");
  if (sys3(SYS_socket, AF_VSOCK, 1, 0) != -EAFNOSUPPORT) fail("AF_VSOCK: ", "not refused");
  if (sys1(SYS_clone3, 0) != -ENOSYS || sys1(999999, 0) != -ENOSYS) fail("new calls: ", "not refused");
  if (sys1(SYS_unshare, CLONE_NEWNS) != -EPERM) fail("unshare: ", "not refused");
  put_line("ok mandatory filter", 19); flush(); return 0;
}
