/* A complex expression carries the address of two consecutive real
 * components. Keep the scalar register convention for each operation. */
static void complex_component_load(Buf *b,U32 real,U32 offset){
    if(real==TY_LDOUBLE){
        if(offset)op4(b,0x48,0x83,0xc0,offset);
    }else{
        accumulator_load(b,offset?0x40:0x00,object_bytes(real),0);
        if(offset)put(b,offset);
    }
}
static void complex_component_store(Buf *b,U32 real,U32 home){
    if(real==TY_LDOUBLE){frame_address(b,2,home);copy_record(b,16);}
    else frame_store(b,0,home,object_bytes(real));
}
static U32 complex_home(Build *x,U32 real){
    const U32 width=object_bytes(real);
    return reserve_frame(x,2u*width,width,pos);
}
static void complex_zero_component(Buf *b,U32 real,U32 home){
    imm(b,0);
    if(real==TY_LDOUBLE){frame_store(b,0,home,8);frame_store(b,0,home+8u,8);}
    else frame_store(b,0,home,object_bytes(real));
}
static void complex_test_zero(Buf *b,U32 type){
    if(type==TY_FLOAT_COMPLEX){
        op3(b,0x48,0x8b,0x00);
        op2(b,0x48,0xb9);le64(b,0x7fffffff7fffffffULL);
        op3(b,0x48,0x85,0xc8);
    }else if(type==TY_DOUBLE_COMPLEX){
        op3(b,0x48,0x8b,0x08);
        op4(b,0x48,0x0b,0x48,8);
        op3(b,0x48,0xd1,0xe1);
    }else{
        op3(b,0x48,0x8b,0x08);
        op4(b,0x48,0x0b,0x48,16);
        op4(b,0x0f,0xb7,0x50,8);
        op4(b,0x66,0x0b,0x50,24);
        op2(b,0x81,0xe2);le32(b,0x7fffu);
        op3(b,0x48,0x09,0xd1);
    }
}
static void convert_complex(Build *x,Buf *b,U32 from,U32 to,int want_value){
    if(from==to)return;
    const int source_complex=complex_type(from),target_complex=complex_type(to);
    const U32 source=source_complex?complex_component(from):from;
    if(!target_complex){
        if(to==TY_BOOL){complex_test_zero(b,from);boolcc(b,0x95);return;}
        complex_component_load(b,source,0);
        convert_real(x,b,source,to,want_value);
        return;
    }
    const U32 real=complex_component(to),width=object_bytes(real),home=complex_home(x,real);
    if(source_complex){
        push(x,b,0);complex_component_load(b,source,0);
    }
    convert_real(x,b,source,real,1);
    complex_component_store(b,real,home);
    if(source_complex){
        pop(x,b,0);complex_component_load(b,source,object_bytes(source));
        convert_real(x,b,source,real,1);
        complex_component_store(b,real,home+width);
    }else complex_zero_component(b,real,home+width);
    frame_address(b,0,home);
}
static void emit_complex_literal(Build *x,Buf *b,const N *n,U32 depth){
    const U32 real=complex_component(n->ty),width=object_bytes(real),home=complex_home(x,real);
    if(n->ast1){
        emit_as(x,b,n->ast1,real,depth+1u,0);
        complex_component_store(b,real,home);
    }else complex_zero_component(b,real,home);
    emit_as(x,b,n->ast2,real,depth+1u,0);
    complex_component_store(b,real,home+width);
    frame_address(b,0,home);
}
static void negate_complex(Build *x,Buf *b,U32 type){
    const U32 real=complex_component(type),width=object_bytes(real),home=complex_home(x,real);
    push(x,b,0);complex_component_load(b,real,0);
    real_negate(x,b,real);complex_component_store(b,real,home);
    pop(x,b,0);complex_component_load(b,real,width);
    real_negate(x,b,real);complex_component_store(b,real,home+width);
    frame_address(b,0,home);
}
/* The compiler runtime implements the full-range multiplication and
 * division ABI for four real components, including NaN recovery. */
static void complex_runtime_operation(Build *x,Buf *b,U32 type,U32 op,U32 left,U32 right){
    const U32 real=complex_component(type),width=object_bytes(real);
    const U32 adjust=(real==TY_LDOUBLE?8u:0u)+(x->sp&1u);
    call_stack(x,b,adjust,1);
    for(U32 i=0;i<2;i++){
        const U32 source=i?right:left;
        if(real==TY_LDOUBLE){
            frame_load(b,source,8,0);
            stack_address(b,2,i*32u);
            copy_record(b,32);
        }else for(U32 j=0;j<2;j++){
            frame_load(b,source,8,0);complex_component_load(b,real,j*width);
            xmm_from_rax(b,2u*i+j,width);
        }
    }
    put(b,0xe8);
    runtime_call_site(b,(op=='*'?RUNTIME_MULSC3:RUNTIME_DIVSC3)+real-TY_FLOAT);
    call_stack(x,b,adjust,0);
    const AbiType shape=classify_abi(type);
    call_return_value(x,b,type,&shape);
}
/* RCX and RAX carry the converted operands. Retain the original
 * domains so real/complex addition leaves the imaginary part alone. */
static void complex_binary(Build *x,Buf *b,U32 type,U32 op,int lc,int rc){
    const U32 real=complex_component(type),width=object_bytes(real);
    const U32 homes=reserve_frame(x,16,8,pos);
    const U32 left=homes,right=homes+8u;
    frame_store(b,1,left,8);frame_store(b,0,right,8);
    if((op=='*'&&lc&&rc)||(op=='/'&&rc)){
        complex_runtime_operation(x,b,type,op,left,right);
        return;
    }
    const int comparison=op==T_EQ||op==T_NE;
    const U32 home=comparison?0:complex_home(x,real);
    for(U32 j=0;j<2;j++){
        if(j&&!comparison&&(op=='+'||op=='-')&&(!lc||!rc)){
            frame_load(b,lc?left:right,8,0);complex_component_load(b,real,width);
            if(!lc&&op=='-')real_negate(x,b,real);
        }else{
            frame_load(b,left,8,0);complex_component_load(b,real,lc?j*width:0);
            if(j&&!lc&&comparison){
                if(real==TY_LDOUBLE)real_immediate(x,b,real,(RealBits){0});
                else imm(b,0);
            }
            push(x,b,0);
            frame_load(b,right,8,0);complex_component_load(b,real,rc?j*width:0);
            if(j&&!rc&&comparison){
                if(real==TY_LDOUBLE)real_immediate(x,b,real,(RealBits){0});
                else imm(b,0);
            }
            pop(x,b,1);real_binary(x,b,real,op);
        }
        if(!comparison)complex_component_store(b,real,home+j*width);
        else if(!j)push(x,b,0);
        else{pop(x,b,1);op2(b,op==T_EQ?0x21:0x09,0xc8);}
    }
    if(!comparison)frame_address(b,0,home);
}
static void emit_complex_assignment(Build *x,Buf *b,const N *n,U32 depth){
    const N *place=ast+n->ast1;
    const U32 common=n->value;
    load_arithmetic_place(b,place);
    convert_complex(x,b,place->ty,common,1);
    push(x,b,0);
    emit_as(x,b,n->ast2,common,depth+1u,0);
    pop(x,b,1);
    complex_binary(x,b,common,compound(n->op),complex_type(place->ty),complex_type(ast[n->ast2].ty));
    convert_complex(x,b,common,place->ty,1);
    pop(x,b,2);
    store_arithmetic_place(b,place);
}
