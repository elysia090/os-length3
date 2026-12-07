#include <stdarg.h>
struct Mix { long a; double b; };
struct Big { long a[3]; };
struct Over { _Alignas(32) long a; };
double consume(va_list);
double forwarded(double first, ...) {
    va_list a, copy;
    va_start(a, first);
    va_copy(copy,a);
    double from_gcc=consume(a);
    double from_copy=va_arg(copy,double);
    unsigned char i=va_arg(copy,int);
    struct Mix m=va_arg(copy,struct Mix);
    long double d=va_arg(copy,long double);
    va_end(copy); va_end(a);
    return first+from_gcc+from_copy+i+m.a+m.b+d;
}
struct Big gp_full(int a,int b,int c,int d,int e,...) {
    va_list v; va_start(v,e);
    struct Mix m=va_arg(v,struct Mix);
    double z=va_arg(v,double);
    long j=va_arg(v,long);
    struct Over align=va_arg(v,struct Over);
    struct Big r={{a+b+c+d+e+m.a,(long)(m.b+z),j+align.a}};
    va_end(v); return r;
}
double fp_full(double a,double b,double c,double d,double e,double f,double g,double h,...) {
    va_list v; va_start(v,h);
    struct Mix m=va_arg(v,struct Mix);
    long k=va_arg(v,long);
    struct Big tail=va_arg(v,struct Big);
    long double z=va_arg(v,long double);
    va_end(v); return a+b+c+d+e+f+g+h+m.a+m.b+k+tail.a[2]+z;
}
double named_stack(long a,long b,long c,long d,long e,long f,long g,long double marker,...) {
    va_list v; va_start(v,marker);
    long i=va_arg(v,long); double x=va_arg(v,double);
    long double tail=va_arg(v,long double);
    va_end(v);
    return a+b+c+d+e+f+g+marker+i+x+tail;
}
