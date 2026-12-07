/* External C producers; the tested compiler cannot precompute effects. */
typedef unsigned long u64;
typedef long i64;
_Static_assert(sizeof(long)==8 && sizeof(int)==4, "x86-64 Linux LP64");

int lp_not_u(u64), lp_not_s(i64);
int lp_truth_and(int, int), lp_truth_or(int, int);
int lp_truth_mixed_and(int, int), lp_truth_mixed_or(int, int);
int lp_truth_while(u64), lp_truth_for(i64), lp_truth_choice(i64), lp_truth_stamp(u64);
int lp_truth_not_for(i64), lp_truth_branch(int);
void lp_truth_void(u64, i64);

static unsigned int trace;
u64 lp_truth_left(int k) {
    trace = trace*10 + 1;
    return k==0 ? 0 : k<0 ? 0x8000000000000000UL : 0x100000000UL;
}
int lp_truth_left_word(int k) { trace=trace*10+1; return k; }
i64 lp_truth_right(int k) {
    trace = trace*10 + 2;
    return k==0 ? 0 : k<0 ? -0x100000000L : 0x100000000L;
}
int lp_truth_right_word(int k) { trace=trace*10+2; return k; }
u64 lp_truth_next(void) { trace=trace*10+4; return 0x100000000UL; }
void lp_truth_note(int tag) { trace=trace*10+(unsigned int)tag; }

int main(int argc, char **argv) {
    (void)argv;
    if (lp_not_u(0)!=1 || lp_not_u(0x100000000UL)!=0 || lp_not_u(1)!=0 ||
        lp_not_s(0)!=1 || lp_not_s(-0x100000000L)!=0 ||
        lp_not_s(-9223372036854775807L-1L)!=0) return 51;
    for (int a=-1; a<=1; ++a) {
        for (int b=-1; b<=1; ++b) {
            int and_value=a!=0 && b!=0, or_value=a!=0 || b!=0;
            unsigned int and_trace=a ? 12 : 1, or_trace=a ? 1 : 12;
            trace=0;
            if (lp_truth_and(a,b)!=and_value || trace!=and_trace) return 52;
            trace=0;
            if (lp_truth_or(a,b)!=or_value || trace!=or_trace) return 53;
            trace=0;
            if (lp_truth_mixed_and(a,b)!=and_value || trace!=and_trace) return 54;
            trace=0;
            if (lp_truth_mixed_or(a,b)!=or_value || trace!=or_trace) return 55;
        }
    }
    trace=0;
    if (lp_truth_while(0)!=1 || trace!=4) return 56;
    trace=0;
    if (lp_truth_while(0x100000000UL)!=0 || trace!=0) return 57;
    if (lp_truth_for(-0x100000000L)!=1 || lp_truth_for(0)!=0) return 58;
    trace=0; lp_truth_void(0x100000000UL,-0x100000000L);
    if (trace) return 59;
    lp_truth_void(0,-0x100000000L); lp_truth_void(0,0);
    if (trace!=23) return 60;
    trace=0;
    if (lp_truth_choice(-0x100000000L)!=11 || trace!=1) return 61;
    if (lp_truth_choice(0)!=12 || trace!=12) return 62;
    if (lp_truth_stamp(0)!=0 || lp_truth_stamp(0x100000000UL)!=(argc==2?14:13)) return 63;
    trace=0;
    if (lp_truth_branch(0)!=17 || trace!=2) return 64;
    trace=0;
    if (lp_truth_branch(1)!=31 || trace!=2) return 65;
    trace=0;
    if (lp_truth_branch(-1)!=31 || trace!=2) return 66;
    if (lp_truth_not_for(0)!=1 || lp_truth_not_for(-0x100000000L)!=0) return 67;
    return 0;
}
