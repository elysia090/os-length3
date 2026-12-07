#include <stdarg.h>
struct Mix { long a; double b; };
struct Big { long a[3]; };
struct Over { _Alignas(32) long a; };
double forwarded(double,...);
struct Big gp_full(int,int,int,int,int,...);
double fp_full(double,double,double,double,double,double,double,double,...);
double named_stack(long,long,long,long,long,long,long,long double,...);
double consume(va_list ap){
    double f=va_arg(ap,double); int i=va_arg(ap,int);
    struct Mix m=va_arg(ap,struct Mix); long double d=va_arg(ap,long double);
    return f+i+m.a+m.b+d;
}
int main(void) {
    double (*fn)(double,...)=forwarded;
    struct Mix m={7,3.5};
    if(fn(0.25,1.75f,(unsigned char)5,m,0.5L)!=35.75)return 1;
    struct Over o={58};
    struct Big a=gp_full(1,2,3,4,5,m,0.5,40L,o);
    if(a.a[0]!=22 || a.a[1]!=4 || a.a[2]!=98)return 2;
    struct Big t={{1,4,8}};
    if(fp_full(1,2,3,4,5,6,7,8,m,3L,t,1.5L)!=59)return 3;
    if(named_stack(1,2,3,4,5,6,7,0.5L,8L,9.25f,2.25L)!=48)return 4;
    return 0;
}
