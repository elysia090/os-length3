int same_record(const char *,const char *,unsigned);
int read_int(const char *p) { return *p; }
int read_neg(const char *p) { return *p < 0; }
long read_long(const char *p) { return *p; }
unsigned long read_unsigned_view(const char *p) { return (unsigned int)*p; }
int read_truth(const char *p) { return !!*p; }
int read_after_step(const char *p) { p++; return *p; }
int step_if(const char *p,const char *q,unsigned sel) {
    if(sel) p++, q++;
    else q++;
    return same_record(p,q,1u);
}
int step_twice(const char *p) {
    p++, p++;
    return same_record(p,p,2u);
}
int step_loop(const char *p,const char *q,unsigned n,unsigned stop) {
    while(n) {
        n-=1u;
        if(n==2u) continue;
        if(n==1u&&stop) break;
        p++, q++;
    }
    return same_record(p,q,3u);
}
int read_step_slot16(unsigned long a,unsigned long b,unsigned long c,unsigned long d,
                    unsigned long e,unsigned long f,unsigned long g,unsigned long h,
                    unsigned long i,unsigned long j,unsigned long k,unsigned long l,
                    unsigned long m,unsigned long n,unsigned long o,const char *p) {
    if(a+b+c+d+e+f+g+h+i+j+k+l+m+n+o!=120UL)return 300;
    p++;
    return *p;
}
