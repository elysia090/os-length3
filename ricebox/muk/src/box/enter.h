/* The box's process, from its first instruction in the box's namespaces to its program's: every step in the one order
 * it is safe in. */
#pragma once
#include "filter.h"
#include "identity.h"
#include "terminal.h"
#include "../linux/process.h"

static void set_filter(void) {
  struct bpf made[FILTER_ROOM];
  struct { u16 len; struct bpf *filter; } program = {(u16)filter_program(made), made};
  ok(sys3(SYS_seccomp, SECCOMP_SET_MODE_FILTER, 0, (i64)&program), "the filter: ", "it is not set");
}
/* Where it runs: made if nothing is there, while it is root and the root may be written. Whether it is still to be
 * entered as the one it runs as: root in a user namespace may not enter a directory of someone it does not know. */
static int enter_cwd(void) {
  i64 r = chdir(box.cwd);
  if (r == -ENOENT) make_dirs(box.cwd, 1), r = chdir(box.cwd);
  if (r < 0 && r != -EACCES) die("process.cwd: ", box.cwd, r);
  return r < 0;
}

/* `mask`: the signals muk was started with; `pipe`: parent.h's; `in_cgroup`: it was made in one lent it. */
__attribute__((noreturn)) static void enter(const u64 *mask, const int *pipe, int in_cgroup) {
  const char *root = box.root ? box.root : "rootfs";
  /* Nothing is done before muk has said who is who. The writer's end is closed first, so that muk's is the only one. */
  ok(close(pipe[1]), "parent pipe: ", "the child's writer was not closed");
  arm();
  wait_for_parent(pipe[0]);
  open_lent();
  if (box.spaces & CLONE_NEWUSER) { /* root there, to the box's things; each of the two can disarm it, mapped or not */
    sys3(SYS_setresgid, 0, 0, 0);
    sys3(SYS_setresuid, 0, 0, 0);
    arm_again(pipe[0]);
  }
  /* A network made for it has its loopback up, as runc leaves one: the box may have no right to bring it up itself. (One
   * lent is as its lender left it.) */
  if (box.spaces & CLONE_NEWNET) ok(loopback_up(), "the network: ", "its loopback is not brought up");
  i64 umask = sys1(SYS_umask, 0);
  /* (its cgroup namespace begins where it is, so it is made here, in the cgroup lent it) */
  if (in_cgroup && box.spaces & CLONE_NEWCGROUP) ok(sys1(SYS_unshare, CLONE_NEWCGROUP), "the box's cgroup namespace", "");

  /* What is the host's, by the host's paths; then the root is the box's, and they mean nothing any more. */
  i64 tree = take_root(root);
  take_mounts();
  if (box.own_dev && box.user) take_devices();
  if (box.terminal) connect_console();
  turn_to(tree, root);

  place_mounts();
  if (box.own_dev) make_devices();
  if (box.terminal) make_terminal();
  int cwd_later = enter_cwd();
  hide_paths();
  freeze_paths();
  restrict_mount("/", MS_NODEV | (box.read_only ? MS_RDONLY : 0)); /* no file of the root is a device, whatever it holds */
  sys1(SYS_umask, box.umask >= 0 ? box.umask : umask);

  name_box();
  set_limits();
  become();
  arm_again(pipe[0]); /* the last that can disarm it is past */
  ok(close(pipe[0]), "parent pipe: ", "the child's reader was not closed");
  give_home();
  if (cwd_later) ok(chdir(box.cwd), "process.cwd: ", box.cwd);
  ok(sys3(SYS_close_range, 3, ~0u, CLOSE_RANGE_CLOEXEC), "descriptors: ", "not closed across exec");
  ok(sigmask(SIG_SETMASK, mask, 0), "signals: ", "not restored");
  set_filter(); /* last: what is done above is what a box may not do */
  die("exec ", box.args.at[0], exec_path(box.args.at, box.env.at));
}
