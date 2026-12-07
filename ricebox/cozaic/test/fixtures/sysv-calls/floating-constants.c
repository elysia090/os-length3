_Static_assert((int)3.99==3, "C17 integer constant expression");
_Static_assert(!(_Bool)0.0, "floating literal converts directly to bool");
struct RealSet {
    long double l;
    double d;
    float f;
    int i;
};
struct RealSet cases[]={
    {0x1.0000000000000002p0L,0x1.00000000000008p0,0x1.000001p0f,3.7},
    {1.0L/(1.0L+3.0L), ((long double)22)/7.0L, 22.f/7.f,(int)(2.25+1.875)},
    {1.000000000000000000108420217248550443400745280086994171142578125L,
     1.00000000000000011102230246251565404236316680908203125,1.000000059604644775390625f,0.125<1U},
    {0x0.0000000000000002p-16382L, 0x1p-1074,0x1p-149f,1.0?-11:9U},
    {-0.0L,-0.0,-0.0f,1.0 == 1.0L},
    {1.0L/0.0L,1.0/0.0,1.0f/0.0f,0.0!=1.0L},
    {0x1.fffffffffffffffep16383L,0x1.fffffffffffffp1023,0x1.fffffep127f,(int)1.0L+5},
    {18446744073709551615UL,18446744073709551615UL, 18446744073709551615UL,
     0.0L ? 0 : 0x1p4f},
    {(0x1.0000000000000002p0L-1.0L)*0x1p63L,1.00e300-9.9e299,(2e-30f*3e-3f)/.25f,3.5 >= 3},
};
