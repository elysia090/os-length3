/* SysV AMD64 classification for ordinary C objects. The profile uses
 * scalar integer, SSE and x87 carriers, with at most two record lanes. */
enum AbiClass { ABI_EMPTY, ABI_INTEGER, ABI_SSE, ABI_X87, ABI_X87UP, ABI_COMPLEX_X87, ABI_MEMORY };
enum { ABI_GP_ARGS=6, ABI_SSE_ARGS=8, ABI_LANES=2 };
typedef struct {
    U8 lane[ABI_LANES],gp_count,sse_count;
    U32 width,alignment;
} AbiType;
typedef struct { U32 gp_used,sse_used,stack_bytes,stack_alignment; } AbiArguments;
typedef struct {
    AbiType type;
    /* Stack argument offset, or a private register home in a call packet. */
    U32 offset;
    U8 first_gp,first_sse,on_stack;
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
            /* A small packed record can still use registers. Only a field at
             * an offset incompatible with its natural type forces MEMORY. */
            if((r->flags&RECORD_PACKED)&&(start&(object_alignment(m->type)-1u))){
                out->lane[0]=ABI_MEMORY;return;
            }
            if(m->flags&MEMBER_BIT_FIELD)
                classify_bytes(out,start,(m->shift+m->width+7u)/8u,ABI_INTEGER);
            else classify_object(out,m->type,start);
        }
    }else if(type==TY_LDOUBLE){
        classify_bytes(out,offset,8,ABI_X87);
        classify_bytes(out,offset+8u,8,ABI_X87UP);
    }else classify_bytes(out,offset,object_bytes(type),floating_or_complex(type)?ABI_SSE:ABI_INTEGER);
}
static AbiType describe_abi(U32 type){
    if(type==TY_VOID)return (AbiType){0};
    const U64 size=object_size(type);
    AbiType result={.width=size>UINT32_MAX?UINT32_MAX:(U32)size,
                    .alignment=object_alignment(type)};
    if(type==TY_LDOUBLE_COMPLEX){result.lane[0]=ABI_COMPLEX_X87;return result;}
    if(size>16u||!size){result.lane[0]=ABI_MEMORY;return result;}
    if(agg(type)||array_type(type)||complex_type(type))classify_object(&result,type,0);
    else if(type==TY_LDOUBLE){result.lane[0]=ABI_X87;result.lane[1]=ABI_X87UP;}
    else result.lane[0]=floating_type(type)?ABI_SSE:ABI_INTEGER;
    if(result.lane[0]==ABI_MEMORY||result.lane[1]==ABI_MEMORY||
       (result.lane[1]==ABI_X87UP&&result.lane[0]!=ABI_X87)){
        result.lane[0]=ABI_MEMORY;result.lane[1]=ABI_EMPTY;
    }else for(U32 i=0;i<ABI_LANES;i++){
        result.gp_count+=result.lane[i]==ABI_INTEGER;
        result.sse_count+=result.lane[i]==ABI_SSE;
    }
    return result;
}
static AbiType classify_abi(U32 type){
    static AbiType record_abi[LIM_RECORDS];
    if(!agg(type))return describe_abi(type);
    const U32 index=type-RECORD_BASE;
    const U8 flags=records[index].flags;
    if((flags&RECORD_PACKED_MEMBER)||((flags&(RECORD_PACKED|RECORD_FLEXIBLE))==(RECORD_PACKED|RECORD_FLEXIBLE))){
        fail(tok[pos].offset,"cannot pass nested or flexible packed records by value");return (AbiType){0};
    }
    if(!(flags&RECORD_ABI_CACHED)){
        record_abi[index]=describe_abi(type);
        records[index].flags|=RECORD_ABI_CACHED;
    }
    return record_abi[index];
}
/* Each register bank numbers its own class. In the two-eightbyte
 * profile only an earlier lane of the same class advances its index. */
static U32 lane_register(const AbiType *type,U32 lane,U32 first_gp,U32 first_sse){
    const U8 kind=type->lane[lane];
    return (kind==ABI_INTEGER?first_gp:first_sse)+(lane==1&&kind==type->lane[0]);
}
static AbiArgument assign_argument(AbiArguments *state,U32 type){
    const AbiType shape=classify_abi(type);
    AbiArgument arg={.type=shape,.first_gp=(U8)state->gp_used,.first_sse=(U8)state->sse_used};
    if(shape.lane[0]>=ABI_X87||shape.lane[1]>=ABI_X87||
       state->gp_used+shape.gp_count>ABI_GP_ARGS||state->sse_used+shape.sse_count>ABI_SSE_ARGS){
        const U32 alignment=shape.alignment<8u?8u:shape.alignment;
        const U64 start=layout_align(state->stack_bytes,alignment);
        const U64 end=start+layout_align(shape.width,8u);
        if(end>INT32_MAX){
            fail(tok[pos].offset,"SysV argument area exceeds target capacity");return arg;
        }
        arg.on_stack=1;arg.offset=(U32)start;
        state->stack_bytes=(U32)end;
        if(alignment>state->stack_alignment)state->stack_alignment=alignment;
    }else{
        state->gp_used+=shape.gp_count;state->sse_used+=shape.sse_count;
    }
    return arg;
}
