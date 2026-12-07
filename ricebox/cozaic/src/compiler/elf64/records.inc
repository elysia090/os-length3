/* ELF64 records are written explicitly in little-endian byte order.
 * Section placement and symbol ordering are decided by the caller. */
enum { SH_NULL, SH_TEXT, SH_RELA, SH_SYM, SH_STR, SH_DATA, SH_RODATA, SH_STACK, SH_SHSTR,
       SH_COUNT, SH_RELDATA=SH_COUNT, SH_RELRO, SH_RELRELRO, SH_ADDRESS_COUNT,
       SH_TDATA=SH_ADDRESS_COUNT, SH_TBSS, SH_RELTDATA, SH_TLS_COUNT,
       SH_BSS=SH_TLS_COUNT };
/* This layout row is not a wire struct. It holds only 32-bit quantities;
 * the high halves of ELF64 fields and ET_REL sh_addr are zero. */
typedef struct {U32 name,type,flags,offset,size,link,info,align,stride;} Section;
/* Name offsets address the concatenated .shstrtab fragments. The
 * caller assigns .bss a name and index after the enabled fragments. */
enum { N_TEXT=1, N_RELA=N_TEXT+sizeof ".text", N_SYM=N_RELA+sizeof ".rela.text",
       N_STR=N_SYM+sizeof ".symtab", N_DATA=N_STR+sizeof ".strtab",
       N_RODATA=N_DATA+sizeof ".data", N_STACK=N_RODATA+sizeof ".rodata",
       N_SHSTR=N_STACK+sizeof ".note.GNU-stack" };
static const U8 shstr[]="\0.text\0.rela.text\0.symtab\0.strtab\0.data\0.rodata\0.note.GNU-stack\0.shstrtab";
enum { N_RELDATA=sizeof shstr,N_RELRO=N_RELDATA+sizeof ".rela.data",
       N_RELRELRO=N_RELRO+sizeof ".data.rel.ro" };
static const U8 address_shstr[]=".rela.data\0.data.rel.ro\0.rela.data.rel.ro";
enum { N_TDATA=sizeof shstr+sizeof address_shstr,N_TBSS=N_TDATA+sizeof ".tdata",
       N_RELTDATA=N_TBSS+sizeof ".tbss" };
static const U8 tls_shstr[]=".tdata\0.tbss\0.rela.tdata";
static const U8 bss_shstr[]=".bss";

enum { SH_BYTES=64 };
/* Two adjacent words encode one 64-bit field or two 32-bit fields.
 * No host alignment is required. */
static void field64(U8 *p,U32 lo,U32 hi){
    write32(p,lo);write32(p+4,hi);
}
static void pack_shdr(U8 *p,const Section *s){
    field64(p,s->name,s->type);field64(p+8,s->flags,0);
    field64(p+16,0,0);field64(p+24,s->offset,0);
    field64(p+32,s->size,0);field64(p+40,s->link,s->info);
    field64(p+48,s->align,0);field64(p+56,s->stride,0);
}
static void short_shdr(Buf *b,const Section *s,U32 remaining){
    if(remaining){
        U8 record[SH_BYTES];pack_shdr(record,s);
        for(U32 i=0;i<remaining;i++)b->p[b->n+i]=record[i];
        b->n+=remaining;
    }
    fail(0,"module exceeds output capacity");
}
/* The caller supplies count initialized rows and b->n <= b->cap.
 * Reserve complete records in one step. On overflow write only the
 * fitting prefix of the next record, then report capacity exhaustion. */
static void section_headers(Buf *b,const Section *s,U32 count){
    const U32 available=b->cap-b->n;
    const U32 whole=available<SH_BYTES*count?available/SH_BYTES:count;
    U8 *out=b->p+b->n;
    for(U32 i=0;i<whole;i++)pack_shdr(out+i*SH_BYTES,s+i);
    b->n+=whole*SH_BYTES;
    if(whole!=count)short_shdr(b,s+whole,available%SH_BYTES);
}
static void symbol_with_visibility(Buf*b,U32 name,U32 info,U32 sh,U32 val,U32 sz,U8 visibility){
    le32(b,name);op2(b,info,visibility==VISIBILITY_HIDDEN?2u:0u);
    le16(b,sh);le64(b,val);le64(b,sz);
}
static void symbol(Buf*b,U32 name,U32 info,U32 sh,U32 val,U32 sz){
    symbol_with_visibility(b,name,info,sh,val,sz,VISIBILITY_UNSPECIFIED);
}
