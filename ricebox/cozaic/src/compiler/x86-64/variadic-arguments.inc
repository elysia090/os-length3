/* The va_list used by GCC and musl points to the next integer and SSE
 * register homes, the overflow stack area and the register save area. */
enum { VA_GP_END=ABI_REG_ARGS*8, VA_FP_END=VA_GP_END+ABI_SSE_ARGS*16 };
static void save_variadic_registers(Build *x,Buf *b){
    const AbiArguments *named=&x->named_args;
    const U32 home=x->va_registers=reserve_frame(x,VA_FP_END,16,pos);
    for(U32 i=named->gp;i<ABI_REG_ARGS;i++)frame_store(b,abi_reg(i),home+8u*i,8);
    if(named->fp==ABI_SSE_ARGS)return;
    op2(b,0x84,0xc0); /* AL gives the caller's bound on live vector arguments. */
    const U32 no_sse=jump_flags(b,0x84);
    for(U32 i=named->fp;i<ABI_SSE_ARGS;i++)xmm_frame_store(b,i,home+VA_GP_END+16u*i,8);
    branch_to(b,no_sse,b->n);
}
static void start_variadic(Build *x,Buf *b){
    const AbiArguments *named=&x->named_args;
    op2(b,0xc7,0x00);le32(b,8u*named->gp);
    op3(b,0xc7,0x40,4);le32(b,VA_GP_END+16u*named->fp);
    frame_address(b,1,16u+named->stack);
    op4(b,0x48,0x89,0x48,8);
    frame_address(b,1,x->va_registers);
    op4(b,0x48,0x89,0x48,16);
}
static void advance_va_stack(Buf *b,const AbiType *shape){
    const U32 align=shape->alignment,step=(U32)layout_align(shape->width,8);
    op4(b,0x48,0x8b,0x42,8);
    if(align>8){
        op2(b,0x48,0x05);le32(b,align-1u);
        op2(b,0x48,0x25);le32(b,0u-align);
    }
    op3(b,0x48,0x8d,0x88);le32(b,step);
    op4(b,0x48,0x89,0x4a,8);
}
static U32 check_va_gp(Buf *b,U32 gp){
    op2(b,0x8b,0x0a);
    op3(b,0x83,0xf9,VA_GP_END-8u*gp);
    return jump_flags(b,0x87);
}
static U32 check_va_fp(Buf *b,U32 fp){
    op4(b,0x44,0x8b,0x42,4);
    op3(b,0x41,0x81,0xf8);le32(b,VA_FP_END-16u*fp);
    return jump_flags(b,0x87);
}
static void va_register_address(Buf *b,int fp,U32 offset,int load){
    /* r9 is the base, ecx and r8d hold the original GP and SSE offsets. */
    op4(b,fp?0x4b:0x49,load?0x8b:0x8d,0x44,fp?0x01:0x09);
    put(b,offset);
}
static void next_variadic(Build *x,Buf *b,U32 type){
    const AbiType shape=classify_abi(type);
    op3(b,0x48,0x89,0xc2);
    U32 done=0;
    if(shape.lane[0]<ABI_X87&&shape.lane[1]<ABI_X87){
        const U32 gp_overflow=shape.gp?check_va_gp(b,shape.gp):0;
        const U32 fp_overflow=shape.fp?check_va_fp(b,shape.fp):0;
        op4(b,0x4c,0x8b,0x4a,16);
        if(shape.gp)op3(b,0x83,0x02,8u*shape.gp);
        if(shape.fp)op4(b,0x83,0x42,4,16u*shape.fp);
        if(record_in_memory(type)){
            const Var temp=abi_temporary(x,b,type,1);
            U32 gp=0,fp=0;
            for(U32 lane=0;lane<2;lane++){
                if(shape.lane[lane]==ABI_EMPTY)continue;
                const int vector=shape.lane[lane]==ABI_SSE;
                va_register_address(b,vector,vector?16u*fp++:8u*gp++,1);
                frame_store(b,0,temp.offset+8u*lane,8);
            }
            frame_address(b,0,temp.offset);
        }else va_register_address(b,shape.fp!=0,0,0);
        done=jump(b);
        if(gp_overflow)branch_to(b,gp_overflow,b->n);
        if(fp_overflow)branch_to(b,fp_overflow,b->n);
    }
    advance_va_stack(b,&shape);
    if(done)branch_to(b,done,b->n);
    if(!address_value(type))accumulator_load(b,0x00,object_bytes(type),narrow_integer(type)&&!unsigned_integer(type));
}
static void emit_variadic(Build *x,Buf *b,const N *n,U32 depth){
    emit(x,b,n->ast1,depth+1u);
    switch(n->kind){
    case A_VA_START:start_variadic(x,b);break;
    case A_VA_ARG:next_variadic(x,b,n->ty);break;
    case A_VA_COPY:
        push(x,b,0);emit(x,b,n->ast2,depth+1u);pop(x,b,2);
        copy_record(b,24);break;
    default:break; /* va_end evaluates its operand and releases no allocation. */
    }
}
