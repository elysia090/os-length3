#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
typedef unsigned char u8;
typedef unsigned long u64;
u64 inspect(u8 *,u64);
int promoted(u8 *,u64);
u64 rebound_index(u8 *,u8 *,u64);
u64 shadow_index(u8 *,u8 *,u64);
u64 index_effect(u8 *,u64);
int lazy_index(u8 *,u64,u64);
__attribute__((section(".proof_high"),aligned(8))) static u8 high[48]={0,127,128,255,31};
static u8 low[48]={63,41,19,0,133};
static unsigned count;
u64 choose_wide(u64 i){if(++count!=1||i!=3) _Exit(73); high[i]=231; return i;}
int main(void){
 if((uintptr_t)high!=0x100000000UL || (uint32_t)(uintptr_t)high ||
    !(uintptr_t)low || &high[0]==&low[0]) return 71;
 if(inspect(high,2)!=128 || inspect(low,2)!=19 || !promoted(high,0) ||
    promoted(high,3) || rebound_index(low,high,3)!=255 ||
    shadow_index(high,low,2)!=5*(3*128+19)+128) return 72;
 if(lazy_index(high,3,3)||count || index_effect(high,3)!=231 || count!=1) return 74;
 puts("mapped=0000000100000000 valid_indices=0..3 effects=1 skipped=1");
 return 0;
}
