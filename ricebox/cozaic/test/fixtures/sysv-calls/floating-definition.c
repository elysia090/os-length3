struct Mix { float f; double d; };
struct Both { int a; double b; };
struct Extended { long double x; };
struct Mix mix(struct Mix v, float a, double b) {
    v.f += a; v.d *= b; return v;
}
struct Both both(struct Both v, double d) { v.a += d; v.b++; return v; }
struct Extended ext(struct Extended v, long double s) { v.x /= s; return v; }
long double extended(long double a, unsigned long b, double c) {
    return a + (long double)b - c;
}
double sse(float a,double b) { return (a<0 ? -a : a) * b; }
int truth(long double a, double b) { return !!a + 2*(!b) + 4*(a>b); }
unsigned long as_unsigned(double a,long double b) { return (unsigned long)a + (unsigned long)b; }
long double update(long double a) { long double b=a++; return (a+2)*b; }
double local(void) { return (double)(0x1.0000000000000002p0L-1L)*0x1p64 + 0.125f + .375; }
double stacked(double a,double b,double c,double d,double e,double f,double g,double h,struct Mix v,double z) {
    return a+b+c+d+e+f+g+h+v.f+v.d+z;
}
double promoted(double x,int c,long double z) {
    return x+c+(double)z;
}
struct Reversed { double real; long word; };
struct Reversed reversed(struct Reversed a) {
    a.real+=0.5; a.word+=20; return a;
}
