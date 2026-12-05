static RealBits real_node(const N *n){
    return (RealBits){(U64)n->ast1<<32|n->value,(U16)n->ast2};
}
static int constant_truth(U32 type,RealBits value){
    if(!floating_type(type))return value.bits!=0;
    return unpack_real(type,value).magnitude!=0;
}
static RealBits cast_constant(RealBits value,U32 from,U32 to,U32 site){
    if(from==to)return value;
    const int source_real=floating_type(from),target_real=floating_type(to);
    if(!source_real&&!target_real)return (RealBits){integer_bits(value.bits,to),0};
    if(to==TY_BOOL)return (RealBits){(U64)constant_truth(from,value),0};
    UnpackedReal a;
    if(source_real)a=unpack_real(from,value);
    else{
        const int negative=!unsigned_integer(from)&&(value.bits>>63)!=0;
        a=(UnpackedReal){negative?0ull-value.bits:value.bits,0,negative,REAL_FINITE};
    }
    if(target_real){
        if(a.kind!=REAL_FINITE)return real_special(to,a.kind,a.negative);
        magnitude_set(&real_left,a.magnitude);magnitude_set(&real_right,1);
        return round_real(&real_left,&real_right,to,a.scale,a.negative,0);
    }
    U64 bits=0;
    if(a.kind!=REAL_FINITE||
       (a.magnitude&&a.scale>=0&&(a.scale>=64||a.magnitude>(~0ULL>>(U32)a.scale)))){
        fail(site,"floating constant is outside the destination integer range");return value;
    }
    if(a.magnitude&&a.scale>=0)bits=a.magnitude<<(U32)a.scale;
    else if(a.scale>-64&&a.magnitude)bits=a.magnitude>>(U32)-a.scale;
    const U64 mask=integer_mask(to);
    const int uns=unsigned_integer(to);
    const U64 limit=uns?mask:(mask>>1)+(U32)a.negative;
    if(bits>limit||(uns&&a.negative&&bits))
        fail(site,"floating constant is outside the destination integer range");
    return (RealBits){integer_bits(a.negative?0ull-bits:bits,to),0};
}
static RealBits unary_arithmetic_constant(const N *n,RealBits operand){
    const U32 type=ast[n->ast1].ty;
    if(n->op=='!')return (RealBits){(U64)!constant_truth(type,operand),0};
    if(floating_type(type))return flip_real_sign(type,operand);
    return (RealBits){unary_constant(n,operand.bits),0};
}
static RealBits binary_arithmetic_constant(const N *n,RealBits left,RealBits right){
    const U32 op=n->op,a=ast[n->ast1].ty,b=ast[n->ast2].ty,type=n->value;
    if(op==T_LOG_AND)return (RealBits){(U64)(constant_truth(a,left)&&constant_truth(b,right)),0};
    if(op==T_LOG_OR)return (RealBits){(U64)(constant_truth(a,left)||constant_truth(b,right)),0};
    if(!floating_type(type))return (RealBits){binary_constant(n,left.bits,right.bits),0};
    left=cast_constant(left,a,type,n->site);
    right=cast_constant(right,b,type,n->site);
    if(op=='+'||op=='-'||op=='*'||op=='/')return arithmetic_real(type,op,left,right);
    return (RealBits){(U64)compare_real_constants(type,op,left,right),0};
}
typedef struct { U64 left; U16 id,exponent; U8 phase,live,select_left; } ConstantFrame;
_Static_assert(sizeof(ConstantFrame)==16&&LIM_AST<=UINT16_MAX,
               "constant evaluation path fits the compiler stack");
static int constant_pointer_difference(const N *n,U64 *value);

/* A long flat expression creates a deep left spine. Walk the typed
 * tree with one path bounded by the number of nodes in the expression. */
static RealBits evaluate_arithmetic(U32 root,U32 count,const char *required,int real_operands){
    if(!root||errmsg)return (RealBits){0};
    ConstantFrame path[count];
    U32 depth=1;
    RealBits result={0};
    path[0]=(ConstantFrame){.id=(U16)root,.live=1};
    while(depth&&!errmsg){
        ConstantFrame *const frame=path+depth-1;
        const N *const n=ast+frame->id;
        const int live=frame->live;
        int demand=live;
        U32 child=0;
        if(!value_integer(n->ty)&&!(real_operands&&floating_type(n->ty))){
            fail(n->kind==A_CALL?n->op&TOKEN_SITE_MASK:n->site,required);break;
        }
        switch(n->kind){
        case A_CONST:case A_CONST64:result=(RealBits){live?atom_value(n):0,0};break;
        case A_REAL:result=live?real_node(n):(RealBits){0};break;
        case A_POINTER_OP:
            result=(RealBits){0};
            if(live&&!constant_pointer_difference(n,&result.bits))fail(n->site,required);
            break;
        case A_CAST:case A_WIDTH_CAST:
            /* C17 admits a floating literal directly under an integer cast
             * in an integer constant expression, including array bounds. */
            if(ast[n->ast1].kind==A_REAL&&!real_operands){
                result=live?cast_constant(real_node(ast+n->ast1),ast[n->ast1].ty,n->ty,n->site):(RealBits){0};
            }else if(!frame->phase){
                frame->phase=1;child=n->ast1;
            }else result=live?cast_constant(result,ast[n->ast1].ty,n->ty,n->site):(RealBits){0};
            break;
        case A_UNARY:
            if(!frame->phase){frame->phase=1;child=n->ast1;}
            else result=live?unary_arithmetic_constant(n,result):(RealBits){0};
            break;
        case A_CHOICE:
            if(!frame->phase){
                frame->phase=1;child=n->ast1;
            }else if(frame->phase==1){
                frame->phase=2;frame->select_left=(U8)constant_truth(ast[n->ast1].ty,result);
                child=n->ast2;demand=live&&frame->select_left;
            }else if(frame->phase==2){
                frame->phase=3;frame->left=result.bits;frame->exponent=result.exponent;
                child=n->ast3;demand=live&&!frame->select_left;
            }else if(!live)result=(RealBits){0};
            else if(frame->select_left)
                result=cast_constant((RealBits){frame->left,frame->exponent},ast[n->ast2].ty,n->ty,n->site);
            else result=cast_constant(result,ast[n->ast3].ty,n->ty,n->site);
            break;
        case A_BINARY:
            if(!frame->phase){
                frame->phase=1;child=n->ast1;
            }else if(frame->phase==1){
                frame->phase=2;frame->left=result.bits;frame->exponent=result.exponent;
                child=n->ast2;
                if(n->op==T_LOG_AND)demand=live&&constant_truth(ast[n->ast1].ty,result);
                else if(n->op==T_LOG_OR)demand=live&&!constant_truth(ast[n->ast1].ty,result);
            }else result=live?binary_arithmetic_constant(n,(RealBits){frame->left,frame->exponent},result):
                              (RealBits){0};
            break;
        default:fail(n->kind==A_CALL?n->op&TOKEN_SITE_MASK:n->site,required);break;
        }
        if(!child){--depth;continue;}
        if(depth==count){fail(n->site,"invalid constant expression tree");break;}
        path[depth++]=(ConstantFrame){.id=(U16)child,.live=(U8)demand};
    }
    return result;
}
static U64 evaluate_constant(U32 root,U32 count,const char *required){
    if(root&&!errmsg&&integer_atom(ast+root))return atom_value(ast+root);
    return evaluate_arithmetic(root,count,required,0).bits;
}
#include "complex-constant.inc"
static RealBits arithmetic_initializer(U32 root,U32 count,U32 type){
    const char *required=floating_type(type)?"expected scalar arithmetic initializer":
                                             "expected scalar integer initializer";
    const N *n=ast+root;
    if(complex_values&&!errmsg&&root&&!integer_atom(n)&&n->kind!=A_REAL)
        return complex_initializer(root,count,type).real;
    const RealBits result=!errmsg&&root&&integer_atom(n)?(RealBits){atom_value(n),0}:
                          !errmsg&&n->kind==A_REAL?real_node(n):
                          evaluate_arithmetic(root,count,required,1);
    if(errmsg)return (RealBits){0};
    return cast_constant(result,n->ty,type,n->site);
}
static U64 file_integer_initializer(U32 type){
    const U32 mark=na;
    ++const_context;
    const U32 n=expression(0,2);
    --const_context;
    const U64 bits=arithmetic_initializer(n,na-mark,type).bits;
    na=mark;
    return bits;
}
