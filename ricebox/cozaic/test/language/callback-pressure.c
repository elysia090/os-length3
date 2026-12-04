typedef unsigned char u8;
typedef unsigned int u32;
typedef unsigned long u64;

u64 hook_long(void);
u32 hook_word(void);
void target(const u8 *,u64,u32);  /* A call through the shadow must not use this. */

void stack_seven(const u8 *s,u64 a,u64 b,u64 c,u64 d,u64 e,
                 void (*each)(const u8 *,u64,u32)) {
    if (a+b+c+d+e==15ul) each(s,hook_long(),hook_word());
}
void stack_sixteen(const u8 *s,u64 a,u64 b,u64 c,u64 d,u64 e,u64 f,u64 g,
                   u64 h,u64 i,u64 j,u64 k,u64 l,u64 m,u64 n,
                   void (*each)(const u8 *,u64,u32)) {
    if (a+b+c+d+e+f+g+h+i+j+k+l+m+n==105ul) each(s,hook_long(),hook_word());
}
void shadow(const u8 *s,void (*target)(const unsigned char *,unsigned long,unsigned int)) {
    target(s,hook_long(),hook_word());
}
void choose(int k,const u8 *s,void (*ranked)(const u8 *,unsigned long long,int),
            void (*plain)(const u8 *,u64,u32)) {
    if(k) ranked(s,hook_long(),-1);
    else plain(s,hook_long(),hook_word());
}
static inline void local_shape(const u8 *s,void (*each)(const u8 *,u64,u32)) {
    each(s,0ul,0u);
}
