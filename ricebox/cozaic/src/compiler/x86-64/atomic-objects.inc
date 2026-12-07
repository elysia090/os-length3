/* Aligned 1-, 2-, 4- and 8-byte accesses are lock-free on AMD64.
 * XCHG and locked CMPXCHG supply sequentially consistent updates. */
static int atomic_lock_free(U32 type){
    const U64 size=object_size(type);
    return size<=8u&&size&&!(size&(size-1u))&&object_alignment(type)>=size;
}
static U32 atomic_home(Build *x,U32 type){
    const U32 alignment=object_alignment(type);
    return reserve_frame(x,object_size(type),alignment<16u?alignment:16u,pos);
}
static void atomic_runtime_call(Build *x,Buf *b,U32 symbol){
    const U32 pad=x->sp&1u;
    call_stack(x,b,pad,1);
    put(b,0xe8);runtime_call_site(b,symbol);
    call_stack(x,b,pad,0);
}
static void atomic_memory_value(Buf *b,U32 type){
    if(!address_value(type))
        accumulator_load(b,0x00,object_bytes(type),narrow_integer(type)&&!unsigned_integer(type));
}
static void atomic_bits_value(Build *x,Buf *b,U32 type){
    if(address_value(type)){
        const U32 home=atomic_home(x,type);
        frame_store(b,0,home,object_bytes(type));
        frame_address(b,0,home);
    }else if(narrow_integer(type))canonical_narrow(b,type);
}
static void atomic_value_home(Buf *b,U32 type,U32 home){
    if(address_value(type)){frame_address(b,2,home);copy_record(b,object_size(type));}
    else frame_store(b,0,home,object_bytes(type));
}
static void atomic_load_value(Build *x,Buf *b,U32 type){
    if(atomic_lock_free(type)){
        accumulator_load(b,0x02,object_bytes(type),0);
        atomic_bits_value(x,b,type);
    }else{
        const U32 output=atomic_home(x,type);
        op3(b,0x48,0x89,0xd6);       /* object in RSI */
        frame_address(b,2,output);  /* result in RDX */
        put(b,0xbf);le32(b,(U32)object_size(type));
        put(b,0xb9);le32(b,5);       /* sequentially consistent */
        atomic_runtime_call(x,b,RUNTIME_ATOMIC_LOAD);
        frame_address(b,0,output);
        atomic_memory_value(b,type);
    }
}
/* RDX is the destination and RAX the new value. Exchange returns the
 * old value, while assignment returns the converted new value. */
static void atomic_store_value(Build *x,Buf *b,U32 type,int exchange,int result){
    if(atomic_lock_free(type)){
        const U32 width=object_bytes(type);
        if(address_value(type))accumulator_load(b,0x00,width,0);
        if(result&&!exchange)op3(b,0x48,0x89,0xc1);
        if(width==2)put(b,0x66);
        if(width==8)put(b,0x48);
        op2(b,width==1?0x86:0x87,0x02); /* xchg [rdx], accumulator */
        if(result&&!exchange)op3(b,0x48,0x89,0xc8);
        if(result||exchange)atomic_bits_value(x,b,type);
        return;
    }
    if(!address_value(type)){
        const U32 home=atomic_home(x,type);
        frame_store(b,0,home,object_bytes(type));
        frame_address(b,0,home);
    }
    op3(b,0x48,0x89,0xd6);
    op3(b,0x48,0x89,0xc2);
    put(b,0xbf);le32(b,(U32)object_size(type));
    if(exchange){
        const U32 out=atomic_home(x,type);
        frame_address(b,1,out);
        op2(b,0x41,0xb8);le32(b,5);
        atomic_runtime_call(x,b,RUNTIME_ATOMIC_EXCHANGE);
        frame_address(b,0,out);
        atomic_memory_value(b,type);
    }else{
        if(result)push(x,b,0);
        put(b,0xb9);le32(b,5);
        atomic_runtime_call(x,b,RUNTIME_ATOMIC_STORE);
        if(result){pop(x,b,0);atomic_memory_value(b,type);}
    }
}
/* RDI points to the atomic object, RSI to expected and RDX to desired. */
static void atomic_compare_values(Build *x,Buf *b,U32 type){
    if(!atomic_lock_free(type)){
        op3(b,0x48,0x89,0xd1);
        op3(b,0x48,0x89,0xf2);
        op3(b,0x48,0x89,0xfe);
        put(b,0xbf);le32(b,(U32)object_size(type));
        op2(b,0x41,0xb8);le32(b,5);
        op2(b,0x41,0xb9);le32(b,5);
        atomic_runtime_call(x,b,RUNTIME_ATOMIC_COMPARE);
        return;
    }
    const U32 width=object_bytes(type);
    accumulator_load(b,0x06,width,0);
    if(width<4u)op4(b,0x44,0x0f,width==1?0xb6:0xb7,0x02);
    else op3(b,width==8?0x4c:0x44,0x8b,0x02); /* desired in R8 */
    put(b,0xf0);
    if(width==2)put(b,0x66);
    op4(b,width==8?0x4c:0x44,0x0f,width==1?0xb0:0xb1,0x07);
    const U32 success=jump_flags(b,0x84);
    scalar_store(b,0,0x06,width);
    op2(b,0x31,0xc0);
    const U32 end=jump(b);
    branch_to(b,success,b->n);imm(b,1);
    branch_to(b,end,b->n);
}
static void convert_atomic_value(Build *x,Buf *b,U32 from,U32 to){
    if(floating_operands(from,to)){
        if(complex_type(from)||complex_type(to))convert_complex(x,b,from,to,1);
        else convert_real(x,b,from,to,1);
    }else if(wide_integer(to)&&!wide_integer(from)&&!pointer_type(from)&&!unsigned_integer(from))
        op3(b,0x48,0x63,0xc0);
    else project_integer(b,from,to,1);
}
static void prepare_atomic_operand(Build *x,Buf *b,U32 type,U32 common,U32 right,U32 depth){
    if(right)emit_as(x,b,right,pointer_type(type)?TY_LONG:common,depth+1u,1);
    else{imm(b,1);convert_atomic_value(x,b,TY_INT,common);}
    if(pointer_type(type)){
        const U64 size=object_size(pointed_type(type));
        if(size)scale_index(b,size);
        else multiply_runtime_stride(b,type,pos);
    }
}
static void atomic_fetch_delta(Build *x,Buf *b,U32 type,U32 right,U32 op,int previous,U32 depth){
    const U32 width=object_bytes(type);
    push(x,b,2);
    prepare_atomic_operand(x,b,type,type,right,depth);
    if(op=='-')word_op(b,0xf7,0xd8,width==8);
    pop(x,b,2);
    if(!previous)op3(b,0x48,0x89,0xc1);
    put(b,0xf0);
    if(width==2)put(b,0x66);
    if(width==8)put(b,0x48);
    op3(b,0x0f,width==1?0xc0:0xc1,0x02);
    if(!previous)word_op(b,0x01,0xc8,width==8);
    if(narrow_integer(type))canonical_narrow(b,type);
}
/* Preserve the address and RHS across retries. On failure CMPXCHG
 * replaces the saved expected value, so no separate reload is needed. */
static void atomic_modify(Build *x,Buf *b,U32 type,U32 common,U32 right,U32 op,int previous,U32 depth){
    if(atomic_lock_free(type)&&(pointer_type(type)||(value_integer(type)&&value_integer(common)))&&type!=TY_BOOL&&
       (op=='+'||op=='-')){
        atomic_fetch_delta(x,b,type,right,op,previous,depth);return;
    }
    const U32 homes=reserve_frame(x,16,8,pos),rhs=homes+8u;
    const U32 before=atomic_home(x,type),after=atomic_home(x,type);
    frame_store(b,2,homes,8);
    prepare_atomic_operand(x,b,type,common,right,depth);
    frame_store(b,0,rhs,8);
    frame_load(b,homes,8,0);op3(b,0x48,0x89,0xc2);
    atomic_load_value(x,b,type);
    atomic_value_home(b,type,before);
    const U32 retry=b->n;
    frame_address(b,0,before);atomic_memory_value(b,type);
    convert_atomic_value(x,b,type,common);push(x,b,0);
    frame_load(b,rhs,8,0);pop(x,b,1);
    if(complex_type(common))complex_binary(x,b,common,op,complex_type(type),right&&complex_type(ast[right].ty));
    else if(floating_type(common))real_binary(x,b,common,op);
    else binop(b,op,unsigned_integer(common),qword_scalar(common));
    convert_atomic_value(x,b,common,type);
    atomic_value_home(b,type,after);
    frame_load(b,homes,8,0);op3(b,0x48,0x89,0xc7);
    frame_address(b,6,before);frame_address(b,2,after);
    atomic_compare_values(x,b,type);
    op2(b,0x85,0xc0);branch_to(b,jump_flags(b,0x84),retry);
    frame_address(b,0,previous?before:after);atomic_memory_value(b,type);
}
static void emit_atomic_builtin(Build *x,Buf *b,const N *n,U32 depth){
    const U32 op=n->op,type=n->value;
    for(U32 arg=n->ast3;arg;arg=ast[arg].next_argument)emit(x,b,arg,depth+1u);
    if(op>=ATOMIC_THREAD_FENCE){
        if(op==ATOMIC_THREAD_FENCE)op3(b,0x0f,0xae,0xf0);
        return;
    }
    emit(x,b,n->ast1,depth+1u);
    if(op==ATOMIC_IS_LOCK_FREE){imm(b,(U32)atomic_lock_free(type));return;}
    op3(b,0x48,0x89,0xc2);
    if(op==ATOMIC_LOAD){atomic_load_value(x,b,type);return;}
    if(op>=ATOMIC_ADD&&op<=ATOMIC_XOR){
        static const U8 ops[]={'+','-','&','|','^'};
        atomic_modify(x,b,type,type,n->ast2,ops[op-ATOMIC_ADD],1,depth);return;
    }
    push(x,b,2);
    if(op==ATOMIC_COMPARE){
        emit(x,b,ast[n->ast1].next_argument,depth+1u);push(x,b,0);
        emit_as(x,b,n->ast2,type,depth+1u,1);
        if(!address_value(type)){
            const U32 home=atomic_home(x,type);
            frame_store(b,0,home,object_bytes(type));frame_address(b,0,home);
        }
        op3(b,0x48,0x89,0xc2);
        pop(x,b,6);pop(x,b,7);
        atomic_compare_values(x,b,type);
    }else{
        emit_as(x,b,n->ast2,type,depth+1u,1);pop(x,b,2);
        atomic_store_value(x,b,type,op==ATOMIC_EXCHANGE,0);
    }
}
