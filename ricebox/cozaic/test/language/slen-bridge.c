typedef unsigned long u64;
typedef unsigned char u8;
u64 observe(const u8 *, unsigned);
u64 address_once(const char *);
int order_mark(int);

u64 aligned_view(const char *s) {
  const u8 *p = (const u8 *)(address_once(s) & ~7ul);
  return observe(p, 1u) + ((u64)s & 7ul);
}
u64 same_address_view(const char *s) {
  const unsigned char *p = (const unsigned char *)s;
  return observe(p, 2u);
}
long signed_diff(const u8 *a, const char *s) {
  const u8 *p = a;
  return p - (const u8 *)s;
}
unsigned long unsigned_diff(const u8 *a, const char *s) {
  const u8 *p = a;
  return (u64)(p - (const u8 *)s);
}
int signed_negative(const u8 *a, const char *s, long zero) {
  const u8 *p = a;
  return (p - (const u8 *)s) < zero;
}
u64 unsigned_shift(const u8 *a, const char *s) {
  const u8 *p = a;
  return (u64)(p - (const u8 *)s) >> 1;
}
u64 order_step(const u8 *s, int go) {
  const u8 *p = s;
  u64 z = go;
  while (z) p += 8, z = observe(p, 3u);
  return observe(p, 4u);
}
u64 local_far(const u8 *s, u64 a, u64 b, u64 c, u64 d,
               u64 e, u64 f, u64 g, u64 h, u64 i, u64 j,
               u64 k, u64 l, u64 m, u64 n, u64 q) {
  const u8 *p = s;
  u64 z = 0;
  p += 8, z = observe(p, 5u);
  return z+a+b+c+d+e+f+g+h+i+j+k+l+m+n+q;
}
u64 sequential_while(const u8 *s, int go) {
  const u8 *p = s;
  u64 z = go;
  while (z) p += 8, z = order_mark(11);
  if (!go) p += 8;
  return observe(p, 6u);
}
u64 mode_reuse(const u8 *a, const u8 *b) {
  u64 z = 0;
  { const u8 *p = a; p += 1, z = observe(p, 7u); }
  { int p = 5; p += 2; z = z + (u64)p; }
  { const u8 *p = b; z = z + observe(p, 8u); }
  return z;
}
u64 shadow_cursor(const u8 *a, const u8 *b) {
  const u8 *p = a;
  u64 z = 0;
  { const u8 *p = b; p += 1, z = observe(p, 7u); }
  return z + observe(p, 8u);
}
int bit64(unsigned long long v) {
  if (!v) return -1;
  return __builtin_ctzll(v);
}
