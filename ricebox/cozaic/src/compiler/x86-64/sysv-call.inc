/* A call packet has the ABI stack arguments at its base, followed by
 * private homes for values which will be loaded into argument registers. */
static void automatic_address(Buf*,const Var*,U32,U32);
static void align_automatic(Buf*,const Var*);

static void xmm_move(Buf *b,U32 opcode,U32 operand,U32 width){
    put(b,0x66);
    if(width==8)put(b,0x48);
    op3(b,0x0f,opcode,operand);
}
static void stack_address(Buf *b,U32 reg,U32 offset){
    op4(b,0x48,0x8d,0x84|(reg<<3),0x24);le32(b,offset);
}
static void stack_store(Buf *b,U32 offset,U32 width){
    scalar_store(b,0,0x84,width);put(b,0x24);le32(b,offset);
}
static void stack_register(Buf *b,U32 reg,U32 offset){
    op4(b,reg>=8?0x4c:0x48,0x8b,0x84|((reg&7u)<<3),0x24);le32(b,offset);
}
static void stack_xmm(Buf *b,U32 reg,U32 offset){
    xmm_move(b,0x6e,0x84|(reg<<3),8);put(b,0x24);le32(b,offset);
}
static void xmm_frame_store(Buf *b,U32 reg,U32 offset,U32 width){
    xmm_move(b,0x7e,0x85|(reg<<3),width);le32(b,offset);
}
static void xmm_from_rax(Buf *b,U32 reg,U32 width){xmm_move(b,0x6e,0xc0|(reg<<3),width);}
static void xmm_to_rax(Buf *b,U32 reg,U32 width){xmm_move(b,0x7e,0xc0|(reg<<3),width);}

/* Register lanes are stored whole, including the final partial lane.
 * Their private home is distinct from an ABI-visible return object. */
static U32 reserve_register_lanes(Build *x,U32 type){
    const U32 alignment=object_alignment(type);
    return reserve_frame(x,layout_align(object_size(type),8u),alignment<8u?8u:alignment,pos);
}
static Var reserve_return_object(Build *x,Buf *b,U32 type){
    Var object={.name=pos,.ty=type,.alignment=object_alignment(type)};
    place_object(x,&object);
    align_automatic(b,&object);
    return object;
}
static void named_call(Buf *b,U32 symbol){
    put(b,0xe8);
    emit_ref(b,symbol,fn[symbol].definition==FN_LOCAL_DEF?REF_LOCAL_CALL:REL_PLT32);
    fn[symbol].used=1;
}
static U32 argument_type(U32 formal,U32 arg){
    return formal!=NO_TYPE?formal:default_argument_type(value_type(arg));
}

static void call_return_value(Build *x,Buf *b,U32 type,const AbiType *shape){
    if(shape->lane[0]==ABI_COMPLEX_X87){
        const U32 home=reserve_register_lanes(x,type);
        op2(b,0xdb,0xbd);le32(b,home);
        op2(b,0xdb,0xbd);le32(b,home+16u);
        frame_address(b,0,home);
    }else if(shape->lane[0]==ABI_X87){
        const Var temp=reserve_return_object(x,b,type);
        automatic_address(b,&temp,2,0);
        op2(b,0xdb,0x3a); /* fstpt [rdx] */
        op3(b,0x48,0x89,0xd0);
    }else if(floating_type(type)){
        xmm_to_rax(b,0,object_bytes(type));
    }else if(composite_value(type)&&shape->lane[0]!=ABI_MEMORY){
        const U32 home=reserve_register_lanes(x,type);
        for(U32 i=0;i<ABI_LANES;i++){
            const U32 index=lane_register(shape,i,0,0),offset=home+8u*i;
            if(shape->lane[i]==ABI_INTEGER)frame_store(b,index?2:0,offset,8);
            else if(shape->lane[i]==ABI_SSE)xmm_frame_store(b,index,offset,8);
        }
        frame_address(b,0,home);
    }
}
static void sysv_call(Build *x,Buf *b,const N *n,U32 depth){
    const Signature *sig=signatures+n->ast3-SIGNATURE_BASE;
    const AbiType result=classify_abi(n->ty);
    const int hidden=result.lane[0]==ABI_MEMORY;
    const int indirect=n->kind==A_INDIRECT_CALL;
    AbiArguments state={.gp_used=(U32)hidden,.stack_alignment=16};
    /* Active packets reserve only their syntactic argument nodes, not
     * the maximum for every nested call. Each belongs to a distinct AST edge. */
    const U32 slots=n->narg?n->narg:1u;
    AbiArgument args[slots];
    U16 types[slots];
    const U16 *params=signature_params(sig);
    U32 arg=n->ast2;
    for(U32 i=0;i<n->narg;i++,arg=ast[arg].next_argument){
        types[i]=(U16)argument_type(i<sig->count?params[i]:NO_TYPE,arg);
        args[i]=assign_argument(&state,types[i]);
    }
    if(errmsg)return;
    U64 size=state.stack_bytes;
    for(U32 i=0;i<n->narg;i++)if(!args[i].on_stack){
        args[i].offset=(U32)size;size+=layout_align(args[i].type.width,8u);
    }
    const U32 callee=(U32)size;
    size+=indirect?8u:0;
    if(size>INT32_MAX-32768){fail(tok[pos].offset,"SysV call packet exceeds target capacity");return;}
    Var buffer={0};
    if(hidden)buffer=reserve_return_object(x,b,n->ty);
    const U32 saved=x->sp;
    const U32 words=(U32)size/8u;
    const U32 adjustment=words+((saved+words)&1u);
    U32 restore=0;
    if(state.stack_alignment>16){
        restore=reserve_frame(x,8,8,pos);
        frame_store(b,4,restore,8);
        call_stack(x,b,adjustment,1);
        op3(b,0x48,0x81,0xe4);le32(b,0u-state.stack_alignment);
        x->sp=0;
    }else call_stack(x,b,adjustment,1);
    if(indirect){emit(x,b,n->value,depth+1u);stack_store(b,callee,8);}
    arg=n->ast2;
    for(U32 i=0;i<n->narg&&!errmsg;i++,arg=ast[arg].next_argument){
        const U32 type=types[i],offset=args[i].offset,width=args[i].type.width;
        emit_as(x,b,arg,type,depth+1u,0);
        if(composite_value(type)||type==TY_LDOUBLE){
            stack_address(b,2,offset);copy_record(b,width);
        }else stack_store(b,offset,width);
    }
    if(hidden)automatic_address(b,&buffer,7,0);
    for(U32 i=0;i<n->narg;i++)if(!args[i].on_stack){
        const AbiArgument *arg=args+i;
        for(U32 part=0;part<ABI_LANES;part++){
            const U32 index=lane_register(&arg->type,part,arg->first_gp,arg->first_sse);
            const U32 offset=arg->offset+8u*part;
            if(arg->type.lane[part]==ABI_INTEGER)stack_register(b,abi_reg(index),offset);
            else if(arg->type.lane[part]==ABI_SSE)stack_xmm(b,index,offset);
        }
    }
    if(sig->style!=SIG_PROTOTYPE)op2(b,0xb0,state.sse_used);
    if(indirect){op3(b,0xff,0x94,0x24);le32(b,callee);}
    else named_call(b,n->value);
    if(restore){
        op3(b,0x48,0x8b,0xa5);le32(b,restore);
        x->sp=saved;
    }else call_stack(x,b,adjustment,0);
    call_return_value(x,b,n->ty,&result);
    if(x->sp!=saved)fail(0,"incorrect SysV call frame");
}

static AbiArguments sysv_formals(Build *x,Buf *b,const U16 *carriers){
    const Fn *f=x->f;
    const AbiType result=classify_abi(f->ty);
    AbiArguments state={.gp_used=(U32)(result.lane[0]==ABI_MEMORY),.stack_alignment=16};
    if(state.gp_used){
        x->return_buffer=reserve_frame(x,8,8,f->name);
        frame_store(b,7,x->return_buffer,8);
    }
    for(U32 i=0;i<f->nparam&&!errmsg;i++){
        const Formal *formal=formals+f->first_param+i;
        const U32 object=formal_object(formal),flags=object&(QUALIFIERS|OBJECT_REGISTER),type=object&~(QUALIFIERS|OBJECT_REGISTER);
        const U32 carrier=carriers?carriers[i]:type;
        const AbiArgument arg=assign_argument(&state,carrier);
        const U32 name=formal->name,slot=x->vn++;
        const int lanes=agg(type)||complex_type(type);
        const int narrow_float=type==TY_FLOAT&&carrier==TY_DOUBLE;
        const U32 width=carrier==type?arg.type.width:object_bytes(type);
        const U32 alignment=carrier==type?arg.type.alignment:object_alignment(type);
        const U32 home=arg.on_stack&&!narrow_float?16u+arg.offset:
            reserve_frame(x,lanes?layout_align(width,8u):width,
                          lanes&&alignment<8u?8u:alignment,name);
        x->v[slot]=(Var){.name=name,.ty=type,.mode=VAR_OBJECT,.offset=home,.qualifiers=flags};
        index_local(x,slot);
        if(narrow_float){
            if(arg.on_stack){
                /* All eight SSE argument registers already have homes. */
                op4(b,0xf2,0x0f,0x5a,0x85);le32(b,16u+arg.offset);
                xmm_frame_store(b,0,home,4);
            }else{
                const U32 reg=arg.first_sse;
                op4(b,0xf2,0x0f,0x5a,0xc0u|(reg<<3)|reg);
                xmm_frame_store(b,reg,home,4);
            }
            continue;
        }
        if(arg.on_stack)continue;
        for(U32 part=0;part<ABI_LANES;part++){
            const U32 index=lane_register(&arg.type,part,arg.first_gp,arg.first_sse);
            const U32 offset=home+8u*part,lane_width=lanes?8u:width;
            if(arg.type.lane[part]==ABI_INTEGER)frame_store(b,abi_reg(index),offset,lane_width);
            else if(arg.type.lane[part]==ABI_SSE)xmm_frame_store(b,index,offset,lane_width);
        }
    }
    return state;
}
static void sysv_return(Build *x,Buf *b,U32 type){
    const AbiType result=classify_abi(type);
    if(result.lane[0]==ABI_MEMORY){
        op3(b,0x48,0x8b,0x95);le32(b,x->return_buffer);
        copy_record(b,result.width);
    }else if(result.lane[0]==ABI_COMPLEX_X87){
        op3(b,0xdb,0x68,16); /* imag first, leaving real in ST(0) */
        op2(b,0xdb,0x28);
    }else if(result.lane[0]==ABI_X87)op2(b,0xdb,0x28); /* fldt [rax] */
    else if(floating_type(type))xmm_from_rax(b,0,result.width);
    else if(composite_value(type)){
        op3(b,0x48,0x89,0xc1); /* source in RCX */
        for(U32 i=0;i<ABI_LANES;i++){
            if(result.lane[i]==ABI_EMPTY)continue;
            const U32 index=lane_register(&result,i,0,0);
            const U32 bytes=result.width-8u*i;
            /* A tail can end at the last byte of a mapped object. */
            if(bytes<8){
                const U32 home=reserve_register_lanes(x,type);
                const U32 offset=home+8u*i;
                push(x,b,0);push(x,b,1);
                frame_address(b,2,offset);
                op4(b,0x48,0x8d,0x41,8u*i);
                copy_record(b,bytes);
                pop(x,b,1);pop(x,b,0);
                if(result.lane[i]==ABI_INTEGER){
                    const U32 reg=index?2u:0u;
                    op3(b,0x48,0x8b,0x85|(reg<<3));le32(b,offset);
                }else{
                    xmm_move(b,0x6e,0x85|(index<<3),8);le32(b,offset);
                }
            }else if(result.lane[i]==ABI_INTEGER)
                op4(b,0x48,0x8b,0x41|(index?16u:0u),8u*i);
            else{
                xmm_move(b,0x6e,0x41|(index<<3),8);put(b,8u*i);
            }
        }
    }
}
