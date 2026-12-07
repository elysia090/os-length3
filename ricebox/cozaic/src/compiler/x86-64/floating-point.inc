/* Binary32/64 move through RAX as bits, as they do for spills and object
 * loads. Binary80 values use a memory address and leave x87 empty between
 * expressions. Only the ABI return boundary leaves a value in ST(0). */
static U32 x87_home(Build *x){
    if(!x->x87_scratch)x->x87_scratch=reserve_frame(x,16,16,pos);
    return x->x87_scratch;
}
static void x87_frame(Buf *b,U32 opcode,U32 operand,U32 home){
    op2(b,opcode,0x85|(operand<<3));le32(b,home);
}
static void x87_result(Build *x,Buf *b){
    const U32 home=reserve_frame(x,16,16,pos);
    x87_frame(b,0xdb,7,home); /* fstpt */
    frame_address(b,0,home);
}
static void wide_immediate(Buf *b,U64 value){
    if(value<=0xffffffffULL)imm(b,(U32)value);
    else{op2(b,0x48,0xb8);le64(b,value);}
}
static void real_immediate(Build *x,Buf *b,U32 type,RealBits value){
    wide_immediate(b,value.bits);
    if(type==TY_LDOUBLE){
        const U32 home=reserve_frame(x,16,16,pos);
        frame_store(b,0,home,8);
        imm(b,value.exponent);
        frame_store(b,0,home+8u,8);
        frame_address(b,0,home);
    }
}
static void real_negate(Build *x,Buf *b,U32 type){
    if(type==TY_FLOAT){put(b,0x35);le32(b,0x80000000u);}
    else if(type==TY_DOUBLE){op4(b,0x48,0x0f,0xba,0xf8);put(b,63);}
    else{op4(b,0xdb,0x28,0xd9,0xe0);x87_result(x,b);} /* fldt; fchs */
}
static void real_sse(Buf *b,U32 type,U32 opcode,U32 operands){
    op4(b,type==TY_FLOAT?0xf3:0xf2,0x0f,opcode,operands);
}
static void compare_real(Buf *b,U32 op){
    switch(op){
    case '>':boolcc(b,0x97);return;
    case T_GE:boolcc(b,0x93);return;
    case T_NE:
        op3(b,0x0f,0x95,0xc0);op3(b,0x0f,0x9a,0xc1);
        op2(b,0x08,0xc8);break; /* not equal, including unordered */
    default:
        op3(b,0x0f,op==T_EQ?0x94:op=='<'?0x92:0x96,0xc0);
        op3(b,0x0f,0x9b,0xc1);op2(b,0x20,0xc8);
        break;
    }
    op3(b,0x0f,0xb6,0xc0);
}
static void real_binary(Build *x,Buf *b,U32 type,U32 op){
    const int arithmetic=op=='+'||op=='-'||op=='*'||op=='/';
    if(type==TY_LDOUBLE){
        if(arithmetic){
            op4(b,0xdb,0x29,0xdb,0x28); /* fldt [rcx]; fldt [rax] */
            op2(b,0xde,op=='+'?0xc1:op=='-'?0xe9:op=='*'?0xc9:0xf9);
            x87_result(x,b);return;
        }
        op4(b,0xdb,0x28,0xdb,0x29);
        op4(b,0xdf,0xe9,0xdd,0xd8); /* fucomip st(1); fstp st(0) */
    }else{
        const U32 width=object_bytes(type);
        xmm_move(b,0x6e,0xc1,width); /* left in xmm0 */
        xmm_from_rax(b,1,width);
        if(arithmetic){
            real_sse(b,type,op=='+'?0x58:op=='-'?0x5c:op=='*'?0x59:0x5e,0xc1);
            xmm_to_rax(b,0,width);return;
        }
        if(type==TY_DOUBLE)put(b,0x66);
        op3(b,0x0f,0x2e,0xc1); /* ucomis xmm0,xmm1 */
    }
    compare_real(b,op);
}
static void integer_to_sse(Buf *b,U32 from,U32 to){
    const U32 prefix=to==TY_FLOAT?0xf3:0xf2;
    U32 small=0,end=0;
    if(!wide_integer(from)){
        if(unsigned_integer(from))op2(b,0x89,0xc0);
        else op3(b,0x48,0x63,0xc0);
    }else if(unsigned_integer(from)){
        op3(b,0x48,0x85,0xc0);
        small=jump_flags(b,0x89);
        op3(b,0x48,0x89,0xc1);op3(b,0x48,0xd1,0xe8);
        op3(b,0x83,0xe1,1);op3(b,0x48,0x09,0xc8); /* sticky half */
        op4(b,prefix,0x48,0x0f,0x2a);put(b,0xc0);
        real_sse(b,to,0x58,0xc0);
        end=jump(b);branch_to(b,small,b->n);
    }
    op4(b,prefix,0x48,0x0f,0x2a);put(b,0xc0);
    if(end)branch_to(b,end,b->n);
    xmm_to_rax(b,0,object_bytes(to));
}
static void sse_to_integer(Buf *b,U32 from,U32 to){
    const U32 prefix=from==TY_FLOAT?0xf3:0xf2,width=object_bytes(from);
    xmm_from_rax(b,0,width);
    U32 low=0,end=0;
    if(wide_integer(to)&&unsigned_integer(to)){
        wide_immediate(b,from==TY_FLOAT?0x5f000000u:0x43e0000000000000ULL);
        xmm_from_rax(b,1,width);
        if(from==TY_DOUBLE)put(b,0x66);
        op3(b,0x0f,0x2e,0xc1);
        low=jump_flags(b,0x82);
        real_sse(b,from,0x5c,0xc1);
        op4(b,prefix,0x48,0x0f,0x2c);put(b,0xc0);
        op4(b,0x48,0x0f,0xba,0xe8);put(b,63);
        end=jump(b);branch_to(b,low,b->n);
    }
    op4(b,prefix,0x48,0x0f,0x2c);put(b,0xc0);
    if(end)branch_to(b,end,b->n);
}
static void to_x87(Build *x,Buf *b,U32 from){
    const U32 scratch=x87_home(x);
    if(floating_type(from)){
        frame_store(b,0,scratch,object_bytes(from));
        x87_frame(b,from==TY_FLOAT?0xd9:0xdd,0,scratch); /* fld s/l */
    }else{
        if(!wide_integer(from)){
            if(unsigned_integer(from))op2(b,0x89,0xc0);
            else op3(b,0x48,0x63,0xc0);
        }
        frame_store(b,0,scratch,8);
        x87_frame(b,0xdf,5,scratch); /* fildq */
        if(wide_integer(from)&&unsigned_integer(from)){
            op3(b,0x48,0x85,0xc0);
            const U32 done=jump_flags(b,0x89);
            wide_immediate(b,0x43f0000000000000ULL); /* 2^64 */
            frame_store(b,0,scratch,8);
            x87_frame(b,0xdc,0,scratch); /* faddl */
            branch_to(b,done,b->n);
        }
    }
    x87_result(x,b);
}
static void x87_to_integer(Build *x,Buf *b,U32 to){
    const U32 scratch=x87_home(x);
    const int large_unsigned=wide_integer(to)&&unsigned_integer(to);
    if(large_unsigned){
        op2(b,0x31,0xc9);
        wide_immediate(b,0x43e0000000000000ULL); /* 2^63 */
        frame_store(b,0,scratch,8);
        x87_frame(b,0xdd,0,scratch);
        op2(b,0xdf,0xe9); /* load threshold then compare & pop */
        const U32 low=jump_flags(b,0x87);
        x87_frame(b,0xdc,4,scratch); /* fsubl */
        op2(b,0x48,0xb9);le64(b,1ULL<<63);
        branch_to(b,low,b->n);
    }
    /* Preserve the caller's rounding/precision mode. FISTTP needs SSE3. */
    x87_frame(b,0xd9,7,scratch+8u); /* fnstcw */
    frame_load(b,scratch+8u,2,0);
    put(b,0x0d);le32(b,0x0c00);
    frame_store(b,0,scratch+10u,2);
    x87_frame(b,0xd9,5,scratch+10u); /* fldcw */
    x87_frame(b,0xdf,7,scratch); /* fistpq */
    x87_frame(b,0xd9,5,scratch+8u);
    frame_load(b,scratch,8,0);
    if(large_unsigned)op3(b,0x48,0x09,0xc8);
}
static void convert_real(Build *x,Buf *b,U32 from,U32 to,int want_value){
    if(from==to)return;
    if(to==TY_BOOL){test_zero(b,from);boolcc(b,0x95);return;}
    if(to==TY_LDOUBLE){to_x87(x,b,from);return;}
    if(from==TY_LDOUBLE){
        op2(b,0xdb,0x28);
        if(floating_type(to)){
            const U32 home=x87_home(x);
            x87_frame(b,to==TY_FLOAT?0xd9:0xdd,3,home); /* fstp s/l */
            frame_load(b,home,object_bytes(to),0);return;
        }
        x87_to_integer(x,b,to);
    }else if(floating_type(from)){
        if(floating_type(to)){
            xmm_from_rax(b,0,object_bytes(from));
            real_sse(b,from,0x5a,0xc0); /* cvtss2sd / cvtsd2ss */
            xmm_to_rax(b,0,object_bytes(to));return;
        }
        sse_to_integer(b,from,to);
    }else{integer_to_sse(b,from,to);return;}
    project_integer(b,TY_LONG,to,want_value);
}
static void load_arithmetic_place(Buf *b,const N *place){
    if(address_value(place->ty))op3(b,0x48,0x89,0xd0);
    else if(place->kind==A_BIT_FIELD)load_field(b,place);
    else accumulator_load(b,0x02,object_bytes(place->ty),narrow_integer(place->ty)&&!unsigned_integer(place->ty));
}
static void store_arithmetic_place(Buf *b,const N *place){
    if(address_value(place->ty))copy_record(b,object_size(place->ty));
    else if(place->kind==A_BIT_FIELD)store_field(b,place);
    else scalar_store(b,0,0x02,object_bytes(place->ty));
}
static void emit_real_assignment(Build *x,Buf *b,const N *n,U32 depth){
    const N *place=ast+n->ast1;
    const U32 common=n->value;
    load_arithmetic_place(b,place);
    convert_real(x,b,place->ty,common,1);
    push(x,b,0);
    emit_as(x,b,n->ast2,common,depth+1u,0);
    pop(x,b,1);
    real_binary(x,b,common,compound(n->op));
    convert_real(x,b,common,place->ty,1);
    pop(x,b,2);
    store_arithmetic_place(b,place);
}
static void emit_real_change(Build *x,Buf *b,const N *n){
    const N *place=ast+n->ast1;
    const U32 type=n->ty;
    push(x,b,2);
    load_arithmetic_place(b,place);
    if(n->value&&type==TY_LDOUBLE){
        const U32 old=reserve_frame(x,16,16,pos);
        frame_address(b,2,old);
        copy_record(b,16);
    }
    if(n->value)push(x,b,0);
    push(x,b,0);
    const RealBits one=type==TY_FLOAT?(RealBits){0x3f800000u,0}:
                       type==TY_DOUBLE?(RealBits){0x3ff0000000000000ULL,0}:
                       (RealBits){1ULL<<63,16383};
    real_immediate(x,b,type,one);
    pop(x,b,1);real_binary(x,b,type,n->op==T_INC?'+':'-');
    if(n->value)pop(x,b,8);
    pop(x,b,2);store_arithmetic_place(b,place);
    if(n->value)op3(b,0x4c,0x89,0xc0);
}
