enum AtomicBuiltin {
    ATOMIC_INVALID, ATOMIC_LOAD, ATOMIC_STORE, ATOMIC_INIT, ATOMIC_EXCHANGE, ATOMIC_COMPARE,
    ATOMIC_ADD, ATOMIC_SUB, ATOMIC_AND, ATOMIC_OR, ATOMIC_XOR,
    ATOMIC_IS_LOCK_FREE, ATOMIC_THREAD_FENCE, ATOMIC_SIGNAL_FENCE
};
static U32 atomic_builtin_name(const U8 *text,U32 length){
    static const char prefix[]="__cozaic_atomic_";
    const U32 size=sizeof prefix-1u;
    if(length<=size||!word_equal(text,prefix,size))return ATOMIC_INVALID;
    text+=size;length-=size;
#define ATOMIC_WORD(name,op) if(length==sizeof #name-1u&&word_equal(text,#name,length))return op
    ATOMIC_WORD(load,ATOMIC_LOAD);
    ATOMIC_WORD(store,ATOMIC_STORE);
    ATOMIC_WORD(init,ATOMIC_INIT);
    ATOMIC_WORD(exchange,ATOMIC_EXCHANGE);
    ATOMIC_WORD(compare,ATOMIC_COMPARE);
    ATOMIC_WORD(add,ATOMIC_ADD);
    ATOMIC_WORD(sub,ATOMIC_SUB);
    ATOMIC_WORD(and,ATOMIC_AND);
    ATOMIC_WORD(or,ATOMIC_OR);
    ATOMIC_WORD(xor,ATOMIC_XOR);
    ATOMIC_WORD(is_lock_free,ATOMIC_IS_LOCK_FREE);
    ATOMIC_WORD(thread_fence,ATOMIC_THREAD_FENCE);
    ATOMIC_WORD(signal_fence,ATOMIC_SIGNAL_FENCE);
#undef ATOMIC_WORD
    return ATOMIC_INVALID;
}
static U32 atomic_builtin(Build *x,U32 site,U32 op){
    const int fence=op>=ATOMIC_THREAD_FENCE;
    const U32 count=fence||op==ATOMIC_IS_LOCK_FREE?1u:
                    op==ATOMIC_COMPARE?5u:op==ATOMIC_LOAD||op==ATOMIC_INIT?2u:3u;
    U32 args[5];
    for(U32 i=0;i<count&&!errmsg;i++){
        if(i)need(',',"expected , between atomic arguments");
        if(errmsg)break;
        args[i]=expression(x,2);
    }
    need(')',"expected ) after atomic arguments");
    if(errmsg)return 0;
    if(fence){
        integer_scalar(args[0]);
        ast[args[0]].next_argument=0;
        return operator_ast(A_ATOMIC,op,TY_VOID,0,0,args[0],site);
    }
    const U32 pointer=value_type(args[0]),target=pointer_type(pointer)?pointed_type(pointer):NO_TYPE;
    if(target==NO_TYPE||!(target&QUAL_ATOMIC)){
        fail(tok[site].offset,"atomic operation requires a pointer to an atomic object");return 0;
    }
    const U32 type=unqualified(target);
    if((agg(type)&&!complete_record(type,site))||(enum_type(type)&&!complete_enum(type))){
        fail(tok[site].offset,"atomic operation requires a complete object type");return 0;
    }
    const int load=op==ATOMIC_LOAD,query=op==ATOMIC_IS_LOCK_FREE;
    if(!load&&!query&&(target&QUAL_CONST)){
        fail(tok[site].offset,"atomic operation requires a writable object");return 0;
    }
    const U32 order=load?1u:op==ATOMIC_COMPARE?3u:2u;
    for(U32 i=order;i<count;i++)integer_scalar(args[i]);
    U32 value=0,expected=0;
    if(op==ATOMIC_COMPARE){
        const U32 p=value_type(args[1]);
        if(!pointer_type(p)||!compatible_type(pointed_type(p),type)){
            fail(tok[site].offset,"atomic compare requires a pointer to the expected value type");return 0;
        }
        expected=args[1];value=args[2];
        matches(value,type);
    }else if(op>=ATOMIC_ADD&&op<=ATOMIC_XOR){
        if((!value_integer(type)||type==TY_BOOL)&&!(pointer_type(type)&&op<=ATOMIC_SUB)){
            fail(tok[site].offset,"invalid atomic fetch operand type");return 0;
        }
        if(pointer_type(type))(void)pointer_stride(type,site);
        value=args[1];integer_scalar(value);
    }else if(!load&&!query){
        value=args[1];matches(value,type);
    }
    const U32 result=op==ATOMIC_STORE||op==ATOMIC_INIT?TY_VOID:
                     query||op==ATOMIC_COMPARE?TY_BOOL:type;
    const U32 id=operator_ast(A_ATOMIC,op,result,args[0],value,order<count?args[order]:0,site);
    if(id){
        ast[id].value=type;
        if(expected)ast[args[0]].next_argument=expected;
        if(op==ATOMIC_COMPARE)ast[args[order]].next_argument=args[order+1u];
        if(order<count)ast[args[count-1u]].next_argument=0;
    }
    return id;
}
