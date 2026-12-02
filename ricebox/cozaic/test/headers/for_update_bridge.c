typedef unsigned int u32;
typedef unsigned char u8;
int eq_record(u32 index,u32 stage,const u8 *place);
int step_trace(const u8 *p,u32 limit,u32 mode) {
    u32 i=0;
    for (; i<limit; (p)+=2, eq_record(i,1u,p), ++i, eq_record(i,2u,p+1u)) {
        if (i==1u) continue;
        if (i==3u&&mode) break;
        if (i==2u&&mode==2u) return eq_record(i,4u,p);
        eq_record(i,0u,p);
    }
    return eq_record(i,3u,p);
}
int step_cap(const u8 *p,u32 n) {
    for (;n;n-=1u,p+=+127u) {}
    return eq_record(n,5u,p);
}
int step_single(const u8 *p,u32 n) {
    for (;n;p+=1) {n-=1u;}
    return eq_record(n,6u,p);
}
int step_shadow(const u8 *p) {
    u32 s=0;
    for (u32 p=1u;p<3u;s+=p,p+=1u) {}
    return eq_record(s,7u,p);
}
int step_slot16(unsigned long a, unsigned long b, unsigned long c, unsigned long d,
                unsigned long e, unsigned long f, unsigned long g, unsigned long h,
                unsigned long i, unsigned long j, unsigned long k, unsigned long l,
                unsigned long m, unsigned long n, unsigned long o, const u8 *p) {
    u32 loops=1u;
    for (;loops;loops-=1u,p+=127) {}
    return eq_record((u32)(a+b+c+d+e+f+g+h+i+j+k+l+m+n+o),8u,p);
}
