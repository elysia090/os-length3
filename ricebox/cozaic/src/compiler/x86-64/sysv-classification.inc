/* SysV AMD64 classification for ordinary C objects. The profile uses
 * scalar integer, SSE and x87 carriers, with at most two record lanes. */
enum AbiClass { ABI_EMPTY, ABI_INTEGER, ABI_SSE, ABI_X87, ABI_X87UP, ABI_MEMORY };
enum { ABI_SSE_ARGS=8 };
typedef struct {
    U8 lane[2],gp,fp;
    U32 width,alignment;
} AbiType;
typedef struct { U32 gp,fp,stack,alignment; } AbiArguments;
typedef struct {
    AbiType type;
    U32 stack;
    U8 gp,fp,in_memory;
} AbiArgument;

static U8 merge_abi_classes(U8 a,U8 b){
    if(a==b||b==ABI_EMPTY)return a;
    if(a==ABI_EMPTY)return b;
    if(a==ABI_MEMORY||b==ABI_MEMORY)return ABI_MEMORY;
    if(a==ABI_INTEGER||b==ABI_INTEGER)return ABI_INTEGER;
    if(a>=ABI_X87||b>=ABI_X87)return ABI_MEMORY;
    return ABI_SSE;
}
static void classify_bytes(AbiType *out,U32 offset,U32 bytes,U8 kind){
    if(!bytes)return;
    const U32 first=offset/8u,last=(offset+bytes-1u)/8u;
    for(U32 i=first;i<=last;i++)out->lane[i]=merge_abi_classes(out->lane[i],kind);
}
static void classify_object(AbiType *out,U32 type,U32 offset){
    type=unqualified(type);
    if(array_type(type)){
        const U32 element=pointed_type(type),width=(U32)object_size(element);
        const U64 count=array_extent(type);
        if(count==ARRAY_UNSIZED)return;
        for(U32 i=0;i<count;i++)classify_object(out,element,offset+i*width);
    }else if(agg(type)){
        const Record *r=records+type-RECORD_BASE;
        for(U32 row=r->first;row;row=members[row-1u].next){
            const Member *m=members+row-1u;
            if(m->flags&MEMBER_FLEXIBLE)continue;
            const U32 start=offset+(U32)m->offset;
            if(m->flags&MEMBER_BIT_FIELD)
                classify_bytes(out,start,(m->shift+m->width+7u)/8u,ABI_INTEGER);
            else classify_object(out,m->type,start);
        }
    }else if(type==TY_LDOUBLE){
        classify_bytes(out,offset,8,ABI_X87);
        classify_bytes(out,offset+8u,8,ABI_X87UP);
    }else classify_bytes(out,offset,object_bytes(type),floating_type(type)?ABI_SSE:ABI_INTEGER);
}
static AbiType describe_abi(U32 type){
    if(type==TY_VOID)return (AbiType){0};
    const U64 size=object_size(type);
    AbiType result={.width=size>UINT32_MAX?UINT32_MAX:(U32)size,
                    .alignment=object_alignment(type)};
    if(size>16u||!size){result.lane[0]=ABI_MEMORY;return result;}
    if(agg(type)||array_type(type))classify_object(&result,type,0);
    else if(type==TY_LDOUBLE){result.lane[0]=ABI_X87;result.lane[1]=ABI_X87UP;}
    else result.lane[0]=floating_type(type)?ABI_SSE:ABI_INTEGER;
    if(result.lane[0]==ABI_MEMORY||result.lane[1]==ABI_MEMORY||
       (result.lane[1]==ABI_X87UP&&result.lane[0]!=ABI_X87)){
        result.lane[0]=ABI_MEMORY;result.lane[1]=ABI_EMPTY;
    }else for(U32 i=0;i<2;i++){
        result.gp+=result.lane[i]==ABI_INTEGER;
        result.fp+=result.lane[i]==ABI_SSE;
    }
    return result;
}
static AbiType classify_abi(U32 type){
    static AbiType record_abi[LIM_RECORDS];
    if(!agg(type))return describe_abi(type);
    const U32 index=type-RECORD_BASE;
    if(!(records[index].flags&RECORD_ABI_CACHED)){
        record_abi[index]=describe_abi(type);
        records[index].flags|=RECORD_ABI_CACHED;
    }
    return record_abi[index];
}
static AbiArgument assign_argument(AbiArguments *state,U32 type){
    const AbiType shape=classify_abi(type);
    AbiArgument arg={.type=shape,.gp=(U8)state->gp,.fp=(U8)state->fp};
    if(shape.lane[0]>=ABI_X87||shape.lane[1]>=ABI_X87||
       state->gp+shape.gp>ABI_REG_ARGS||state->fp+shape.fp>ABI_SSE_ARGS){
        const U32 alignment=shape.alignment<8u?8u:shape.alignment;
        const U64 start=layout_align(state->stack,alignment);
        const U64 end=start+layout_align(shape.width,8u);
        if(end>INT32_MAX){
            fail(tok[pos].offset,"SysV argument area exceeds target capacity");return arg;
        }
        arg.in_memory=1;arg.stack=(U32)start;
        state->stack=(U32)end;
        if(alignment>state->alignment)state->alignment=alignment;
    }else{
        state->gp+=shape.gp;state->fp+=shape.fp;
    }
    return arg;
}
