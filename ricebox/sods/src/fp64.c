// Scalar binary64 for the mapped CPU. The Wasm fragment calls these two
// plain Wasm exports back-to-back, with no host call or suspension between
// them. The flags since the last operation are scratch, not guest MXCSR.
// No host rounding mode, compiler binary floating point, or native CPU is
// consulted. Keep three guard/round/sticky bits through the final rounding.
#include <stdint.h>
#define API(n) __attribute__((export_name(n)))
#define SIGN (UINT64_C(1)<<63)
#define HIDDEN (UINT64_C(1)<<52)
#define FRAC (HIDDEN-1)
#define EXP (UINT64_C(0x7ff)<<52)
#define QNAN (UINT64_C(1)<<51)
#define INDEF (SIGN|EXP|QNAN)
enum { IE=1, DE=2, ZE=4, OE=8, UE=16, PE=32 };
enum { FADD, FSUB, FMUL, FDIV, FROM_I32, FROM_I64, TO_I32_Z, TO_I64_Z, UCOMI, COMI, TO_I32_R, TO_I64_R, FMIN, FMAX };
static unsigned raised;
API("mappedFpFlags") unsigned fp_flags(void) { return raised; }
static uint64_t jam(uint64_t x, int right) {
    if (right<=0) return x;
    if (right>=64) return x!=0;
    return (x>>right) | ((x<<(64-right))!=0);
}
static uint64_t quiet(uint64_t n) { return n|QNAN; }
static int isnanbits(uint64_t x) { return (x & ~SIGN)>EXP; }
static uint64_t invalid(void) { raised|=IE; return INDEF; }
static uint64_t signmask(unsigned s) {return (uint64_t)s<<63;}
typedef struct {uint64_t m; int e; unsigned s;} Parts;
static Parts unpack(uint64_t x, unsigned c) {
    int exp=(int)((x>>52)&0x7ffu); uint64_t m=x&FRAC; unsigned s=x>>63;
    if (!exp && m) {
        if (c&0x40) m=0;
        else {
            raised|=DE;
            int k=__builtin_clzll(m)-11;
            return (Parts){m<<k,-1022-k,s};
        }
    }
    return (Parts){!exp ? m : m|HIDDEN,exp ? exp-1023 : -1022,s};
}
static uint64_t rounded(unsigned s, int e, uint64_t m, unsigned c) {
    if (!m) return signmask(s);
    const uint64_t leading=HIDDEN<<3;
    if (m>=2*leading) { m=jam(m,1); ++e; }
    else if (m<leading) { int k=__builtin_clzll(m)-8; m<<=k; e-=k; }
    unsigned mode=(c>>13)&3u, r=m&7u;
    // x86 detects tininess after rounding with the full normal significand
    // but before clipping the exponent into the subnormal result format.
    int carry=(m>>3)==2*HIDDEN-1 && r && (!mode ? r>=4 : (s?mode==1:mode==2));
    int tiny=e+carry < -1022;
    if (e < -1022) { m=jam(m,-1022-e); e=-1022; }
    unsigned rem=m&7u; uint64_t mant=m>>3;
    if (rem) {
        raised|=PE;
        if (!mode ? rem>4 || (rem==4 && (mant&1)) : (s?mode==1:mode==2)) ++mant;
    }
    if (mant>=2*HIDDEN) {mant>>=1; ++e;}
    if (e>1023) {
        raised|=OE|PE;
        return signmask(s) | ((!mode || (s?mode==1:mode==2)) ? EXP : EXP-1);
    }
    if (tiny && (c&0x8000)) { raised|=UE|PE; return signmask(s); }
    if (tiny && rem) raised|=UE;
    if (mant<HIDDEN) {
        if (c&0x8000) { raised|=UE|PE; return signmask(s); }
        if (rem) raised|=UE;
        return signmask(s)|mant;
    }
    return signmask(s)|((uint64_t)(e+1023)<<52)|(mant&FRAC);
}
static uint64_t product(uint64_t a,uint64_t b,int *bump) {
    uint64_t a0=(uint32_t)a,a1=a>>32,b0=(uint32_t)b,b1=b>>32;
    uint64_t w0=a0*b0,t=a1*b0+(w0>>32),w1=(uint32_t)t;
    w1+=a0*b1;
    uint64_t h=a1*b1+(t>>32)+(w1>>32),l=(w1<<32)|(uint32_t)w0;
    *bump=(h&(UINT64_C(1)<<41))!=0;
    int k=49+*bump;
    return (h<<(64-k)) | (l>>k) | ((l<<(64-k))!=0);
}
static uint64_t fromint(uint64_t n,unsigned c) {
    if (!n) return 0;
    unsigned sign=n>>63; if (sign) n=0-n;
    int e=63-__builtin_clzll(n);
    return rounded(sign,e,e>55 ? jam(n,e-55) : n<<(55-e),c);
}
static uint64_t toint(uint64_t x, unsigned op, unsigned c) {
    unsigned bits=(op==TO_I64_R||op==TO_I64_Z)?64:32, mode=op>=TO_I32_R ? (c>>13)&3 : 3;
    uint64_t invalidValue=UINT64_C(1)<<(bits-1);
    if ((x&~SIGN)>=EXP) {raised=IE;return invalidValue;}
    Parts a=unpack(x,c); raised &= ~DE; /* CVTxx2SI specifies invalid/precision, not denormal. */
    uint64_t mag=a.m;
    if (!mag) return 0;
    int shift=52-a.e, fractional=0;
    if (a.e>=(int)bits) {raised=IE;return invalidValue;}
    if (shift>0) {
        uint64_t q=shift>=64 ? 0 : mag>>shift;
        uint64_t r=shift>=64 ? mag : mag&((UINT64_C(1)<<shift)-1);
        fractional=r!=0;
        if (fractional && ((!mode && shift<=53 &&
              (r>(UINT64_C(1)<<(shift-1)) || (r==(UINT64_C(1)<<(shift-1))&&(q&1)))) ||
              (a.s?mode==1:mode==2))) ++q;
        mag=q;
    } else mag<<=-shift;
    if (mag>invalidValue || (mag==invalidValue && !a.s)) {raised=IE;return invalidValue;}
    if(fractional) raised|=PE;
    uint64_t answer=a.s ? 0-mag : mag;
    return bits==32 ? (uint32_t)answer : answer;
}
API("mappedFp64") uint64_t fp64(unsigned op, uint64_t a, uint64_t b, unsigned c) {
    raised=0;
    if (op==FROM_I32 || op==FROM_I64) return fromint(op==FROM_I32 ? (uint64_t)(int64_t)(int32_t)b : b,c);
    if (op==TO_I32_Z || op==TO_I64_Z || op==TO_I32_R || op==TO_I64_R) return toint(b,op,c);
    unsigned compare=op==UCOMI || op==COMI, minmax=op==FMIN || op==FMAX;
    if (isnanbits(a) || isnanbits(b)) {
        if (minmax) { raised=IE;return (c&0x40) && (b&~SIGN)<HIDDEN ? b&SIGN : b; } // Hardware chooses the second operand, including its NaN encoding.
        if ((isnanbits(a)&&!(a&QNAN)) || (isnanbits(b)&&!(b&QNAN)) || op==COMI) raised=IE;
        return compare ? 0x45 : quiet(isnanbits(a)?a:b);
    }
    Parts x=unpack(a,c), y=unpack(b,c);
    if (!x.m) a=signmask(x.s);
    if (!y.m) b=signmask(y.s);
    if (minmax) {
        if (a==b || (!(a&~SIGN)&&!(b&~SIGN))) return b;
        int below=x.s!=y.s ? (int)x.s : x.s ? a>b : a<b;
        return below==(op==FMIN) ? a : b;
    }
    if (compare) {
        if (a==b || (!(a&~SIGN)&&!(b&~SIGN))) return 0x40;
        if (x.s!=y.s) return x.s;
        return x.s ? a>b : a<b;
    }
    unsigned sx=x.s,sy=y.s^(op==FSUB),s=sx^sy;
    int ai=(a&~SIGN)==EXP,bi=(b&~SIGN)==EXP;
    if (op==FADD || op==FSUB) {
        if (ai || bi) {
            if (ai&&bi&&s) return invalid();
            return (ai?signmask(sx):signmask(sy))|EXP;
        }
        if (!x.m && !y.m) return signmask(sx==sy ? sx : ((c>>13)&3)==1);
        if (!x.m) return rounded(sy,y.e,y.m<<3,c);
        if (!y.m) return rounded(sx,x.e,x.m<<3,c);
        if (x.e<y.e || (x.e==y.e && x.m<y.m)) {
            Parts tmp=x;x=y;y=tmp; unsigned t=sx;sx=sy;sy=t;
        }
        uint64_t hi=x.m<<3, lo=jam(y.m<<3,x.e-y.e);
        if (sx!=sy && hi==lo) return signmask(((c>>13)&3)==1);
        return rounded(sx,x.e,sx==sy?hi+lo:hi-lo,c);
    }
    if (op==FMUL) {
        if (ai||bi) {if (!x.m||!y.m) return invalid(); return signmask(s)|EXP;}
        if (!x.m || !y.m) return signmask(s);
        int bump; uint64_t m=product(x.m,y.m,&bump);
        return rounded(s,x.e+y.e+bump,m,c);
    }
    if (op==FDIV) {
        if ((ai&&bi)||(!x.m&&!y.m)) return invalid();
        if (ai) return signmask(s)|EXP;
        if (bi) return signmask(s);
        if (!y.m) {raised=ZE;return signmask(s)|EXP;}
        if (!x.m) return signmask(s);
        uint64_t n=x.m,d=y.m,q=1; int e=x.e-y.e;
        if (n<d) {n<<=1;--e;} n-=d;
        for (int i=0;i<55;i++){ q<<=1; n<<=1; if (n>=d){n-=d;++q;} }
        return rounded(s,e,q|(n!=0),c);
    }
    __builtin_trap();
}
