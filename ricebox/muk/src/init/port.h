/* The line to the host: one virtio port that carries frames both ways, each a kind, a 32-bit little-endian length, then
 * the bytes. (What the kinds say is at the head of session.c.) */
#pragma once
#include "../linux/calls.h"
#include "../linux/text.h"

enum { POLLIN = 1, POLLOUT = 4 };
struct pollfd { int fd; short events, revents; };
enum { FRAME = 5, CHUNK = 4096 /* the most output in one */, MOST = 16384 /* the most bytes in one of the host's */ };

static int port;
static u8 out[FRAME + CHUNK]; /* one frame, while the port has not taken it */
static u32 out_size;
static u8 in[FRAME + MOST];
static u32 in_size;

static void nap(void) { i64 millisecond[2] = {0, 1000000}; sys2(SYS_nanosleep, (i64)millisecond, 0); }

/* The frame that is out goes to the port, if it takes it now. */
static void flush(void) { if (out_size && sys3(SYS_write, port, (i64)out, out_size) > 0) out_size = 0; }
static void drain(void) { for (flush(); out_size; flush()) nap(); }
/* The `n` bytes at out + FRAME, sent as a frame. */
static void frame_out(char kind, u32 n) { out[0] = (u8)kind, st32(out + 1, n), out_size = FRAME + n, flush(); }
/* A frame outside the flow of output, such as the first and the last: it is waited for. */
static void send(char kind, const void *data, u32 n) {
  drain();
  memcpy(out + FRAME, data, n);
  frame_out(kind, n);
  drain();
}
/* What cannot be gone on from is said to the host and on the kernel's console, and the machine stands still. */
__attribute__((noreturn)) static void fail(const char *what, i64 error) {
  char text[160], *to = text;
  while (*what && to < text + 100) *to++ = *what++;
  to = decimal(append(to, " "), (u64)-error);
  if (port > 0) send('!', text, (u32)(to - text));
  *to++ = '\n';
  sys3(SYS_write, 2, (i64)text, to - text);
  for (;;) sys4(SYS_poll, 0, 0, -1, 0);
}
static i64 check(i64 r, const char *what) {
  if (r < 0) fail(what, r);
  return r;
}

/* The size of the frame at the head of `in`, once it is whole; 0 until then. */
static u32 frame_in(void) {
  for (;;) {
    if (in_size >= FRAME) {
      u32 n = ld32(in + 1);
      if (n > MOST) fail("a frame from the host", -EINVAL);
      if (in_size >= FRAME + n) return FRAME + n;
    }
    i64 r = sys3(SYS_read, port, (i64)(in + in_size), sizeof in - in_size);
    if (r <= 0) return 0;
    in_size += (u32)r;
  }
}
static void frame_done(u32 n) {
  memmove(in, in + n, in_size - n);
  in_size -= n;
}
