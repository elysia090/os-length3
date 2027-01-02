/* What no box asks the kernel: a filter over every call it makes (seccomp), there from its program's first instruction
 * and for every process it starts. Nothing drops it, since nothing gains privilege (no_new_privs).
 *
 * This makes the filter's program and calls nothing. As it is installed, the kernel asks it about
 * every call number there is, once: that is most of what installing it costs, some ten nanoseconds an instruction. So it
 * is a search by halves over the numbers at which the answer changes, with each answer written once. */
#pragma once
#include "../linux/abi.h"
#include "../../../toolchain/sys.h"

/* The first number that was not there to read when this was written (Linux 6.18's last is 469). From it on, the x32
 * calls (from 0x40000000) among them, a call is not there to ask until it has been read, and put among those refused
 * or left to be asked. Every call below it has been read. */
enum { UNREAD = 470 };
enum {
  ALLOWED,
  DENIED, /* EPERM, as the kernel refuses one who may not */
  ABSENT, /* ENOSYS, as a kernel without it, so a program takes its other way */
  /* Answered by an argument: */
  IOCTL,  /* denied where it types into a terminal or pastes onto one: it is the terminal of the one who ran the box */
  CLONE,  /* denied where it makes a namespace: a user namespace in the box's is the kernel's whole surface again */
  SOCKET, /* of the kind a machine talks to its host by (AF_VSOCK, in no namespace): as a kernel without that kind */
};
static const struct { u16 nr; u8 answer; } FILTER[] = {
  {16, IOCTL}, {41, SOCKET}, {56, CLONE},
  {101, DENIED}, /* ptrace: another process read or steered, the box's own included */
  {103, DENIED}, /* syslog */
  {134, DENIED}, /* uselib */
  {153, DENIED}, /* vhangup */
  {154, DENIED}, /* modify_ldt */
  {155, DENIED}, /* pivot_root: the box's tree is laid out once, before this */
  {156, DENIED}, /* _sysctl */
  {159, DENIED}, /* adjtimex */
  {163, DENIED}, /* acct */
  {164, DENIED}, /* settimeofday */
  {165, DENIED}, /* mount */
  {166, DENIED}, /* umount2 */
  {167, DENIED}, /* swapon */
  {168, DENIED}, /* swapoff */
  {169, DENIED}, /* reboot */
  {172, DENIED}, /* iopl */
  {173, DENIED}, /* ioperm */
  {175, DENIED}, /* init_module */
  {176, DENIED}, /* delete_module */
  {179, DENIED}, /* quotactl */
  {180, DENIED}, /* nfsservctl */
  {212, DENIED}, /* lookup_dcookie */
  {227, DENIED}, /* clock_settime */
  {246, DENIED}, /* kexec_load */
  {248, DENIED}, /* add_key */
  {249, DENIED}, /* request_key */
  {250, DENIED}, /* keyctl */
  {272, DENIED}, /* unshare */
  {298, DENIED}, /* perf_event_open */
  {304, DENIED}, /* open_by_handle_at */
  {305, DENIED}, /* clock_adjtime */
  {308, DENIED}, /* setns */
  {310, DENIED}, /* process_vm_readv */
  {311, DENIED}, /* process_vm_writev */
  {313, DENIED}, /* finit_module */
  {320, DENIED}, /* kexec_file_load */
  {321, DENIED}, /* bpf */
  {323, DENIED}, /* userfaultfd */
  {425, ABSENT}, /* io_uring_setup */
  {426, ABSENT}, /* io_uring_enter */
  {427, ABSENT}, /* io_uring_register */
  {428, DENIED}, /* open_tree */
  {429, DENIED}, /* move_mount */
  {430, DENIED}, /* fsopen */
  {431, DENIED}, /* fsconfig */
  {432, DENIED}, /* fsmount */
  {433, DENIED}, /* fspick */
  {435, ABSENT}, /* clone3: a filter cannot read its flags; libc falls back to clone, which it can */
  {438, DENIED}, /* pidfd_getfd */
  {440, DENIED}, /* process_madvise */
  {442, DENIED}, /* mount_setattr */
  {443, DENIED}, /* quotactl_fd */
  {467, DENIED}, /* open_tree_attr */
  {UNREAD, ABSENT},
};
enum { FILTERED = sizeof FILTER / sizeof FILTER[0] };

/* The kernel's own small machine for it (classic BPF). A jump counts from the instruction after it. */
struct bpf { u16 code; u8 yes, no; u32 k; };
enum { LOAD = 0x20, IS_EQUAL = 0x15, IS_AT_LEAST = 0x35, HAS_ANY = 0x45, RETURN = 0x06 };
enum { CALL = 0, MACHINE = 4, FIRST = 16, SECOND = 24 }; /* where the kernel shows the call, whose it is, and its arguments' low halves */
enum { RETURN_ALLOW = 0x7fff0000, RETURN_ERRNO = 0x00050000 };
#define X86_64 0xc000003eu
#define NAMESPACES (CLONE_NEWTIME | CLONE_NEWNS | CLONE_NEWCGROUP | CLONE_NEWUTS | CLONE_NEWIPC | CLONE_NEWUSER | CLONE_NEWPID | CLONE_NEWNET)

/* The numbers a change of answer is at, in order, and the answer from each on. */
struct change { u32 nr, answer; };
static u32 changes(struct change *to) {
  u32 n = 0;
  to[n++] = (struct change){0, ALLOWED};
  for (u32 i = 0; i < FILTERED; i++) {
    if (i && FILTER[i].nr != FILTER[i - 1].nr + 1 && to[n - 1].answer != ALLOWED) to[n++] = (struct change){FILTER[i - 1].nr + 1u, ALLOWED};
    if (to[n - 1].answer != FILTER[i].answer) to[n++] = (struct change){FILTER[i].nr, FILTER[i].answer};
  }
  return n;
}
/* The instruction at `here` that goes on at `yes` or at `no`, both further on. */
static struct bpf test(u32 here, u16 code, u32 k, u32 yes, u32 no) {
  return (struct bpf){code, (u8)(yes - here - 1), (u8)(no - here - 1), k};
}
/* The search for the call among n changes that end before number `end`, written from p[here]: n - 1 comparisons, each
 * going on to its half, or to the one answer that is left (at places[answer]). A half is of the numbers, not of the
 * changes: each number is asked about once, so a wide run of them is to be reached soon. */
static void halves(struct bpf *p, u32 here, const struct change *at, u32 n, u32 end, const u32 *places) {
  u32 below = 1;
  while (below < n - 1 && at[below].nr + at[below + 1].nr < at[0].nr + end) below++;
  u32 above = n - below, left = here + 1, right = left + below - 1;
  p[here] = test(here, IS_AT_LEAST, at[below].nr, above == 1 ? places[at[below].answer] : right, below == 1 ? places[at[0].answer] : left);
  if (below > 1) halves(p, left, at, below, at[below].nr, places);
  if (above > 1) halves(p, right, at + below, above, end, places);
}
/* One initial answer, then at most one gap and one change per rule.
 * The binary search takes one fewer comparison than there are answers.
 * The remaining code checks the architecture, three special calls and
 * returns one of four results. */
enum {
  MAX_CHANGES = 1 + 2 * FILTERED,
  SEARCH = 3, CLONE_CHECK = 3, SOCKET_CHECK = CLONE_CHECK + 2,
  ARGUMENT_CHECKS = SOCKET_CHECK + 2, RESULTS = 4,
  FILTER_ROOM = SEARCH + (MAX_CHANGES - 1) + ARGUMENT_CHECKS + RESULTS
};
_Static_assert(FILTER_ROOM < 256, "a jump reaches from the first instruction to the last");
/* The filter's program, put at p; its length. */
static u32 filter_program(struct bpf *p) {
  struct change at[MAX_CHANGES];
  u32 n = changes(at), here = SEARCH + n - 1, last = here + ARGUMENT_CHECKS;
  const u32 allowed = last, denied = last + 1, absent = last + 2, no_family = last + 3;
  const u32 places[] = {[ALLOWED] = allowed, [DENIED] = denied, [ABSENT] = absent, [IOCTL] = here, [CLONE] = here + CLONE_CHECK, [SOCKET] = here + SOCKET_CHECK};
  p[0] = (struct bpf){LOAD, 0, 0, MACHINE};
  p[1] = test(1, IS_EQUAL, X86_64, 2, absent);
  p[2] = (struct bpf){LOAD, 0, 0, CALL};
  halves(p, SEARCH, at, n, UNREAD, places);
  p[here] = (struct bpf){LOAD, 0, 0, SECOND};
  p[here + 1] = test(here + 1, IS_EQUAL, TIOCSTI, denied, here + 2);
  p[here + 2] = test(here + 2, IS_EQUAL, TIOCLINUX, denied, allowed);
  p[here + CLONE_CHECK] = (struct bpf){LOAD, 0, 0, FIRST};
  p[here + CLONE_CHECK + 1] = test(here + CLONE_CHECK + 1, HAS_ANY, NAMESPACES, denied, allowed);
  p[here + SOCKET_CHECK] = (struct bpf){LOAD, 0, 0, FIRST};
  p[here + SOCKET_CHECK + 1] = test(here + SOCKET_CHECK + 1, IS_EQUAL, AF_VSOCK, no_family, allowed);
  p[allowed] = (struct bpf){RETURN, 0, 0, RETURN_ALLOW};
  p[denied] = (struct bpf){RETURN, 0, 0, RETURN_ERRNO | EPERM};
  p[absent] = (struct bpf){RETURN, 0, 0, RETURN_ERRNO | ENOSYS};
  p[no_family] = (struct bpf){RETURN, 0, 0, RETURN_ERRNO | EAFNOSUPPORT};
  return no_family + 1;
}
