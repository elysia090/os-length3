typedef unsigned long u64;
typedef long i64;
typedef unsigned int u32;
typedef unsigned char u8;
u64 slash_gate(u64);
int slash_i(int);
u32 slash_u(u32);
i64 slash_l(i64);
u64 slash_w(u64);
int slash_inspect(u32,u32,u32,u32,u32,u32,const u8 *);
int slash_inspect_mut(u8 *,u32);
long slash_choose_signed(u64 g,int x,i64 y) { return slash_gate(g) ? slash_i(x) : slash_l(y); }
long slash_choose_unsigned(u64 g,u32 x,i64 y) { return slash_gate(g) ? slash_u(x) : slash_l(y); }
u64 slash_choose_mod64(u64 g,int x,unsigned long long y) { return slash_gate(g) ? slash_i(x) : y; }
u64 slash_choice_chain(u64 g,int c,u64 a,u64 b,u64 z) { return g ? a : c ? b : z; }
int slash_choose_rank(int g,long long a,u64 b) { return (g ? a : b) < 0; }
int slash_choose_long(int g,i64 a,u32 b) { return (g ? a : b) < 0; }
int slash_offset_const(const u8 *p,i64 k) { return slash_inspect(31u,32u,33u,34u,35u,36u,p+slash_l(k)); }
int slash_offset_mut(u8 *p,i64 k) { return slash_inspect_mut(p+slash_l(k),37u); }
int slash_clz64(u64 x) { return __builtin_clzll(x); }
int slash_clz64_signed(int x) { return __builtin_clzll(slash_i(x)); }
int slash_clz64_unsigned(u32 x) { return __builtin_clzll(slash_u(x)); }
int slash_clz64_signed_result(u64 x) { return (__builtin_clzll(x)-64)<0; }
u32 slash_clz64_view(u64 x) { return (u32)__builtin_clzll(x); }
int slash_clz64_guard(int g,u64 x) { return g ? __builtin_clzll(slash_w(x)) : 9; }
