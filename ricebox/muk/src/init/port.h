/* The line to the host: one virtio port that carries frames both ways, each a kind, a 32-bit little-endian length, then
 * the bytes. (What the kinds say is at the head of session.c.) */
#pragma once
#include "../linux/calls.h"
#include "../linux/text.h"

enum { POLLIN = 1, POLLOUT = 4 };
struct pollfd { int fd; short events, revents; };
/* Match distribution/runtime/guest/machine.ts. The port carries one
 * byte of kind and a little-endian length. A start may carry more
 * than an interactive data chunk because it includes argv and env. */
enum {
  FRAME = sizeof(u8) + sizeof(u32), CHUNK = 4096, MOST = 16384,
  SIZE_BYTES = 2 * sizeof(u16), SEED_BYTES = 32,
  EPOCH_OFFSET = 2 * sizeof(u8), SIGNAL_BYTES = EPOCH_OFFSET + sizeof(u32),
  MS_PER_SECOND = 1000, NS_PER_MS = 1000000
};

static int port;
static u8 out[FRAME + CHUNK]; /* one frame, while the port has not taken it */
static u32 out_size;
static u8 in[FRAME + MOST];
static u32 in_size;

static void nap(void) { i64 millisecond[2] = {0, NS_PER_MS}; sys2(SYS_nanosleep, (i64)millisecond, 0); }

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
  /* Keep the existing message limit and leave room for errno and LF. */
  enum { MESSAGE = 100 };
  char text[MESSAGE + sizeof " \n" - 1 + U64_DIGITS], *to = text;
  while (*what && to < text + MESSAGE) *to++ = *what++;
  to = decimal(append(to, " "), 0 - (u64)error);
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
