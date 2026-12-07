struct Odd { char x[3]; };
struct Two { int x,y,z; };
struct Wide { long a,b,c; };
struct Odd odd(struct Odd v) { v.x[2] += v.x[0]; return v; }
struct Two two(long a,long b,long c,long d,long e,struct Two v,long f) {
    v.x += a + e; v.y += b + d; v.z += c + f; return v;
}
struct Wide wide(long f,struct Wide v) { v.a += f; v.c += v.b; return v; }
