/* Verify the bounded ELF wire format without calling Cozaic's integer writer. */
#include "../../src/compiler/elf/object.c"
#include <stdio.h>
#include <string.h>

/* An independent byte oracle from the ELF64 Shdr layout. */
static void oracle(U8 *out,const Section *s){
    U64 value[]={s->name,s->type,s->flags,0,s->offset,s->size,s->link,s->info,s->align,s->stride};
    unsigned width[]={4,4,8,8,8,8,4,4,8,8};
    for(unsigned j=0;j<sizeof width/sizeof *width;j++)
        for(unsigned k=0;k<width[j];k++)*out++=(U8)(value[j]>>(8*k));
}
int main(void){
    Section s[SH_COUNT];U8 expected[64*SH_COUNT],buffer[sizeof expected+16],want[sizeof buffer];
    const U32 step=0x1280ff23u;
    for(U32 i=0;i<SH_COUNT;i++){
        U32 x=step*i+0xfb24ad3cu;
        s[i]=(Section){x,x+step,x+2u*step,x+3u*step,x+4u*step,x+5u*step,x+6u*step,x+7u*step,x+8u*step};
        oracle(expected+i*64,s+i);
    }
    for(U32 initial=0;initial<8;initial++)for(U32 cap=0;cap<=sizeof expected+1;cap++){
        memset(buffer,0x5a,sizeof buffer);memset(want,0x5a,sizeof want);
        U32 n=cap<sizeof expected?cap:sizeof expected;
        memcpy(want+initial,expected,n);
        Buf b={initial,initial+cap,buffer};errmsg=0;at_error=123;
        section_headers(&b,s,SH_COUNT);
        if(b.n!=initial+n||memcmp(buffer,want,sizeof want))return 1;
        if(cap<sizeof expected){
            if(!errmsg||strcmp(errmsg,"module exceeds output capacity")||at_error)return 2;
        }else if(errmsg||at_error!=123)return 3;
    }
    puts("ELF64 section table: 4624 capacity/start states, exact prefixes, canaries and diagnostics");
}
