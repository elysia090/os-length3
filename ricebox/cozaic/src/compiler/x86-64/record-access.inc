/* Record values occupy memory. The existing eight-byte pair ABI keeps
 * its register representation. RDX carries a place and RAX a value. */
static int record_in_memory(U32 type){return agg(type)&&!legacy_pair(type);}
static int address_value(U32 type){return type==TY_LDOUBLE||(type>=TY_DERIVED&&(array_type(type)||record_in_memory(type)));}

static U64 member_offset(const N *n){return (U64)n->ast2<<32|n->value;}
static void add_member_offset(Buf *b,U64 offset){
    if(!offset)return;
    if(offset<=127u)op4(b,0x48,0x83,0xc2,(U32)offset);
    else if(offset<=INT32_MAX){op3(b,0x48,0x81,0xc2);le32(b,(U32)offset);}
    else{
        op2(b,0x49,0xb8);le64(b,offset);
        op3(b,0x4c,0x01,0xc2); /* add rdx,r8 */
    }
}

static void copy_record(Buf *b,U64 size){
    if(size==1||size==2||size==4||size==8){
        accumulator_load(b,0x00,(U32)size,0);
        scalar_store(b,0,0x02,(U32)size);
        op3(b,0x48,0x89,0xd0);
        return;
    }
    op3(b,0x48,0x89,0xc6); /* source in RSI */
    op3(b,0x48,0x89,0xd7); /* destination in RDI */
    op3(b,0x48,0x89,0xd0); /* assignment value uses the destination */
    if(size<=UINT32_MAX){put(b,0xb9);le32(b,(U32)size);}
    else{op2(b,0x48,0xb9);le64(b,size);}
    op2(b,0xf3,0xa4);
}

static void extract_field(Buf *b,U32 type,U32 bits,U32 shift,int uns){
    const int wide=wide_integer(type)||bits+shift>32u;
    const U32 carrier=wide?64u:32u;
    const U32 left=carrier-bits-shift,right=carrier-bits;
    if(left){word_op(b,0xc1,0xe0,wide);put(b,left);}
    if(right){word_op(b,0xc1,uns?0xe8:0xf8,wide);put(b,right);}
    if(wide&&!wide_integer(type))op2(b,0x89,0xc0);
}

static void load_field(Buf *b,const N *n){
    const U32 bits=(n->ast3>>8)&127u,shift=n->ast3&7u;
    const U32 bytes=(bits+shift+7u)/8u;
    const U32 whole=bytes==8?8u:bytes>=4?4u:bytes>=2?2u:1u;
    accumulator_load(b,0x02,whole,0);
    for(U32 i=whole;i<bytes;i++){
        op4(b,0x44,0x0f,0xb6,0x42);put(b,i); /* movzx r8d,[rdx+i] */
        op4(b,0x49,0xc1,0xe0,8u*i);
        op3(b,0x4c,0x09,0xc0);
    }
    extract_field(b,n->ty,bits,shift,(n->ast3&UNSIGNED_BIT_FIELD)!=0);
}

/* Visit exactly the field's bytes. Preserve the other bits in either
 * partial byte and keep the value in RAX for the assignment or update. */
static void store_field(Buf *b,const N *n){
    const U32 bits=(n->ast3>>8)&127u,shift=n->ast3&7u;
    extract_field(b,n->ty,bits,0,(n->ast3&UNSIGNED_BIT_FIELD)!=0);
    if(!shift&&(bits==8||bits==16||bits==32||bits==64)){
        scalar_store(b,0,0x02,bits/8u);
        return;
    }
    const U32 bytes=(bits+shift+7u)/8u;
    const U64 mask=(~0ull>>(64u-bits))<<shift;
    op3(b,0x49,0x89,0xc0);
    if(shift)op4(b,0x49,0xc1,0xe0,shift);
    for(U32 i=0;i<bytes;i++){
        const U32 part=(U32)(mask>>(8u*i))&0xffu;
        if(part!=0xffu){
            op4(b,0x44,0x0f,0xb6,0x4a);put(b,i); /* movzx r9d,[rdx+i] */
            op4(b,0x41,0x80,0xe0,part);
            op4(b,0x41,0x80,0xe1,part^0xffu);
            op3(b,0x45,0x08,0xc8);
        }
        scalar_store(b,8,0x42,1);put(b,i);
        if(i+1u<bytes)op4(b,0x49,0xc1,0xe8,8);
    }
}
