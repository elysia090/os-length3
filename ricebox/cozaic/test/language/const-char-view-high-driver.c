#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
typedef unsigned char u8;
typedef unsigned long u64;
u64 view_first(u8 *,u8 *,int);
u64 view_stack(u8 *);
u8 bytes[48] __attribute__((section(".proof_high")));
static unsigned count;
u64 char_seen(const char *p,u64 tag) {
    unsigned k=count++;
    if(k>2u || (const void *)p!=(const void *)(bytes+(k?16u:0u)) || tag!=(k+1u)*11UL) exit(70);
    return tag;
}
u64 char_seventh(u64 a,u64 b,u64 c,u64 d,u64 e,u64 f,const char *p) {
    if(a!=0x100000000UL || b!=3UL || c!=5UL || d!=7UL || e!=9UL || f!=11UL ||
       (const void *)p!=(const void *)bytes) exit(71);
    ++count;
    return 109UL;
}
int main(void) {
    if ((uintptr_t)(void *)bytes!=0x100000000UL) return 72;
    if(view_first(bytes,bytes+16,1)!=66UL || view_stack(bytes)!=109UL || count!=4u) return 73;
    puts("mapped_high=0000000100000000 identities=4");
    return 0;
}
