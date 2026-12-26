/* A box ends with its muk. Its process asks the kernel to be killed when muk dies; but the kernel tells it of no death
 * that came before it asked, and takes the asking back when the process changes who it is. So each asking is followed
 * by a look at a pipe whose one writer is muk: at its end, muk is gone.
 *
 * The pipe also holds the box's process back: muk writes one byte once it has said, from outside, who is who in the
 * box's user namespace. Linux closes a dying process's files before it tells its children, so a muk lost before the
 * asking is seen here, and one lost after it is seen by the kernel. (A process in a new PID namespace has no other
 * way: its parent's number is not one it can ask about.) */
#pragma once
#include "../linux/fail.h"

static i64 read_byte(i64 pipe, u8 *byte) {
  i64 n;
  do n = sys3(SYS_read, pipe, (i64)byte, 1); while (n == -EINTR);
  return n;
}
static void arm(void) { ok(prctl(PR_SET_PDEATHSIG, SIGKILL, 0), "PDEATHSIG: ", "not set"); }
/* Once armed, and the pipe empty: whether muk is there still. */
static void parent_is_there(i64 pipe) {
  u8 byte;
  i64 n = read_byte(pipe, &byte);
  if (n == -EAGAIN) return;
  if (!n) leave(1);
  if (n > 0) fail("parent pipe: ", "unexpected data after setup");
  die("parent pipe: ", "cannot check its owner", n);
}
static void wait_for_parent(i64 pipe) {
  u8 byte;
  i64 n = ok(read_byte(pipe, &byte), "parent pipe: ", "cannot wait for setup");
  if (!n) leave(1);
  if (byte) fail("parent pipe: ", "invalid setup byte");
  ok(sys3(SYS_fcntl, pipe, F_SETFL, O_NONBLOCK), "parent pipe: ", "not made nonblocking");
  parent_is_there(pipe);
}
static void arm_again(i64 pipe) { arm(), parent_is_there(pipe); }
static void let_child_go(i64 pipe) {
  i64 n;
  do n = sys3(SYS_write, pipe, (i64)"", 1); while (n == -EINTR);
  if (ok(n, "parent pipe: ", "cannot tell the child that setup is ready") != 1) fail("parent pipe: ", "the setup byte was not written");
}
