#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef unsigned char u8;
typedef unsigned long u64;
u8 *copy_assign(u8 *,u8 *);
u8 *call_assign(int,u8 *,u64);
u8 *shadow_assign(u8 *,u8 *,u8 *,u64);
u8 *two_assignments(u8 *,u8 *,u8 *,u64);
u8 *far_assign(u8 *,u8 *);
__attribute__((section(".proof_high"),aligned(8))) static u8 hi[48]={92,14,131};
static u8 lo[48]={92,14,131};
static u8 *want,*result,*seen[2];
static unsigned called,displayed;
static u64 nonce;
u8 *select_byte(u8 *p,u64 tag){
  if(called++ || p!=want || tag!=nonce) _Exit(84);
  return result;
}
void observe_byte(u8 *p,u64 tag){
  if(displayed==2 || p!=seen[displayed] || tag!=nonce+displayed) _Exit(85);
  ++displayed;
}
int main(void){
  if((uintptr_t)hi!=0x100000000UL || (uint32_t)(uintptr_t)hi ||
     !(uintptr_t)lo || &hi[0]==&lo[0] || memcmp(hi,lo,sizeof hi)) return 81;
  if(copy_assign(lo,hi)!=hi || copy_assign(hi,lo)!=lo ||
     far_assign(lo,hi)!=hi || copy_assign(hi,0) || copy_assign(0,hi)!=hi) return 82;
  nonce=0xbababa0000000001UL;want=hi;result=lo;
  if(call_assign(0,hi,nonce)!=hi || called || call_assign(1,hi,nonce)!=lo || called!=1) return 83;
  called=displayed=0;want=lo;result=hi;seen[0]=hi;seen[1]=lo;
  if(shadow_assign(lo,0,lo,nonce)!=lo || called!=1 || displayed!=2) return 86;
  called=displayed=0;want=hi;result=0;seen[0]=lo;
  if(two_assignments(0,hi,lo,nonce) || called!=1 || displayed!=1) return 87;
  puts("mapped=0000000100000000 copies=7 selected=3 skipped=1");
  return 0;
}
