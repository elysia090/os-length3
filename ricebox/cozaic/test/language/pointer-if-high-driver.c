#include <stdint.h>
#include <stdio.h>
#include <string.h>

_Static_assert(sizeof(void *)==8 && sizeof(unsigned long)==8 && sizeof(unsigned int)==4,"LP64 oracle");
typedef unsigned char u8;
typedef unsigned int u32;

u32 tiny_if(u8 *);
u32 edge8(u8 *);
u32 edge32(u8 *);
u32 else_if_home(u32, u8 *, u8 *);

/* The pinned test linker maps this real small live object at its
   section VMA, not an integer cast or an allocation of 4 GiB. */
__attribute__((section(".proof_high"),aligned(8))) static u8 at_boundary[48]={92,14,131};
static u8 same_contents[48]={92,14,131};

int main(void) {
  if((uintptr_t)at_boundary!=0x100000000UL || (uint32_t)(uintptr_t)at_boundary ||
     !(uintptr_t)same_contents || &at_boundary[0]==&same_contents[0] ||
     memcmp(at_boundary,same_contents,sizeof at_boundary)) return 71;
  if(tiny_if(0)!=11 || edge8(0)!=17 || edge32(0)!=19 ||
     else_if_home(0,at_boundary,0)!=29) return 72;
  if(tiny_if(at_boundary)!=31 || edge8(at_boundary)!=37 || edge32(at_boundary)!=39 ||
     else_if_home(0,0,at_boundary)!=41 || else_if_home(1,0,at_boundary)!=25) return 73;
  if(tiny_if(same_contents)!=31 || edge8(same_contents)!=37 || edge32(same_contents)!=39 ||
     else_if_home(0,at_boundary,same_contents)!=41) return 74;
  puts("mapped=0000000100000000 live=9 null=4");
  return 0;
}
