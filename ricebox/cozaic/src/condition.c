/* The admitted #if grammar: integer and fixed-width character primaries, defined,
 * unary +/-/!/~, arithmetic, relations, equality, bitwise, logic and choice.
 * No AST, rescanned substitution text, or host-dependent signed casts.
 * Keep syntax valid even in a dead operand. */
#include "condition.h"
#include "character.h"
#include <limits.h>
#include <stdint.h>

typedef unsigned long long U64;
typedef long long I64;
_Static_assert(ULLONG_MAX==18446744073709551615ull&&LLONG_MIN==-9223372036854775807ll-1,
               "preprocessor requires 64-bit two's-complement intmax and uintmax");
_Static_assert(INT32_MIN==-2147483647-1&&INT32_MAX==2147483647&&UINT32_MAX==4294967295u,
               "preprocessor requires exact-width wide character storage");
#define HIGH (1ull<<63)
#define MAX_UINT (~0ull)
enum { EXPR_DEPTH=64 };
enum Token {
    END, NUMBER, DEFINED, OPEN, CLOSE, POS, NEG, NOT,
    OR, AND, EQ, NE, LT, LE, GT, GE, SHIFT_LEFT, SHIFT_RIGHT, MUL, DIV, REM,
    BIT_OR, BIT_XOR, BIT_AND, COMPLEMENT, QUESTION, COLON, CHARACTER, WIDE_CHARACTER,
    NEGATED_NUMBER, NEGATIVE_DIFFERENCE, /* definition already validated the closed group */
    SOURCE_GROUP,
};
/* Only EVALUATE may inspect result bits. An unselected choice operand
 * needs a type, unlike a short-circuited logical operand. */
enum { VALUE_BIT=1 };
enum Demand { CHECK_ONLY=0, TYPE_ONLY=2, EVALUATE=TYPE_ONLY|VALUE_BIT };
typedef struct { U64 bits; int uns; } Value;
typedef struct {
    const U8 *p;
    U32 next,end,at;
    U8 token,leaf_names,group_slot,compound_seen;
    union {
        Value number;
        struct { U64 left,right; U8 types; } difference;
        const Replacement *group;
        CharByte byte;
        uint32_t wide; int32_t signed_wide;
    } literal;
    const char *error;
} Expr;
_Static_assert(SOURCE_GROUP<=UINT8_MAX,"conditional token and leaf mode fit existing cursor word");

static int defined_word(const U8 *p,U32 n){
    static const U8 word[]="defined";
    if(n!=sizeof(word)-1)return 0;
    for(U32 i=0;i<n;i++)if(p[i]!=word[i])return 0;
    return 1;
}
static U32 digit(U32 c){
    if(dec(c))return c-'0';
    return (c|32u)-'a'<=5u?(c|32u)-'a'+10u:16u;
}
static const char *integer(const U8 *p,U32 *stop,U32 end,Value *value){
    U32 a=*stop,base=10;
    if(p[a]=='0'){
        base=8;
        if(a+1<end&&(p[a+1]|32u)=='x'){base=16;a+=2;}
    }
    const U64 bound=base==10?MAX_UINT/10:base==16?MAX_UINT/16:MAX_UINT/8;
    const U32 last=base==10?MAX_UINT%10:base-1;
    const U32 first=a;
    U64 bits=0;
    while(a<end){
        const U32 d=digit(p[a]);
        if(d>=base)break;
        if(bits>bound||(bits==bound&&d>last))return "conditional integer exceeds uintmax_t";
        bits=bits*base+d;
        a++;
    }
    if(a==first)return "invalid conditional integer token";
    const PpIntegerSuffix suffix=pp_integer_suffix(p,a,end,1);
    a=suffix.end;
    int uns=suffix.uns;
    if(a<end&&pp_number_tail(p[a-1],p[a]))
        return "invalid conditional integer token";
    if(bits>=HIGH&&!uns){
        if(base==10)return "decimal conditional integer exceeds intmax_t without U";
        uns=1;
    }
    *value=(Value){bits,uns};
    *stop=a;
    return 0;
}
static const char *integer_token(const U8 *p,U32 length,Value *value){
    U32 stop=0;
    const char *why=integer(p,&stop,length,value);
    return why?why:stop!=length?"invalid conditional integer token":0;
}
static void read_group(Expr *e,const Replacement *r){
    Value left;
    e->error=integer_token(pp_group_number(r,0),pp_group_length(r,0),&left);
    if(e->error)return;
    const U32 n=pp_group_length(r,1);
    if(!n){
        e->literal.number=left;
        if(r->size&GROUP_NEG)e->token=NEGATED_NUMBER;
        return;
    }
    Value right;
    e->error=integer_token(pp_group_number(r,1),n,&right);
    if(e->error)return;
    e->token=NEGATIVE_DIFFERENCE;
    e->literal.difference.left=left.bits;
    e->literal.difference.right=right.bits;
    e->literal.difference.types=(U8)(left.uns|(right.uns<<1));
}
static void group_primary(Expr *e,const Replacement *r){
    if(pp_source_has_string_tail(r)){
        e->error="string literals are not allowed in preprocessing conditions";
    }else if(pp_compound_source_length(r)){
        e->token=SOURCE_GROUP;
        e->literal.group=r;
    }else{
        e->token=NUMBER;
        read_group(e,r);
    }
}
/* Conditions keep their own raw-span and diagnostic policy. */
static const char *character(Expr *e,U32 quote,int wide){
    const U8 *p=e->p;
    const CharLiteral literal=read_char_literal(p,quote+1,e->end,wide?UINT32_MAX:UINT8_MAX,0x20,0x7e);
    switch(literal.error){
    case CHAR_OK:
        if(wide)e->literal.wide=literal.unit;
        else e->literal.byte.bits=(uint8_t)literal.unit;
        e->next=literal.cursor;
        return 0;
    case CHAR_NO_UNIT:case CHAR_NO_ESCAPE:case CHAR_NO_CLOSE:
        return "unterminated conditional character constant";
    case CHAR_EMPTY:return "empty conditional character constant";
    case CHAR_BAD_ESCAPE:
        if(splice_after(p,literal.cursor,e->end))
            return "splicing inside conditional character constants is unsupported";
        return "unsupported conditional character escape";
    case CHAR_NO_HEX_DIGIT:return "hexadecimal conditional character escape requires a digit";
    case CHAR_UNIT_OVERFLOW:return wide?"conditional wide character escape exceeds 32 bits":
                                       "conditional character escape exceeds one byte";
    case CHAR_RAW_RANGE:return wide?"conditional wide character must be printable ASCII or a supported escape":
                                    "conditional character must be printable ASCII or a byte escape";
    default:
        if(p[literal.cursor]=='\\'&&splice_after(p,literal.cursor,e->end))
            return "splicing inside conditional character constants is unsupported";
        return wide?"conditional wide character constant must contain one code unit":
                    "conditional character constant must contain one byte";
    }
}
static U32 condition_space(Expr *e,U32 a){
    const U8 *p=e->p;
    const U32 end=e->end;
    for(;;){
        a=logical_space(p,a,end);
        if(!block_comment(p,a,end))break;
        const U32 next=comment_end(p,a,end);
        if(!next){
            e->at=a;e->error="block comment must close on the same preprocessing condition line";
            return end;
        }
        a=next;
    }
    return a;
}
static void scan(Expr *e){
    if(e->error){e->token=END;return;}
    for(;;){
        const U8 *p=e->p;
        U32 a=condition_space(e,e->next),end=e->end;
        if(e->error){e->token=END;return;}
        e->at=a;
        if(a==end||line_comment(p,a,end)){
            e->next=end;e->token=END;return;
        }
        U32 c=p[a],other,extra=0;
        if(dec(c)){
            e->token=NUMBER;
            e->error=integer(p,&a,end,&e->literal.number);
            e->next=a;
            return;
        }
        if(c=='\''||(c=='L'&&a+1<end&&p[a+1]=='\'')){
            const int wide=c=='L';
            e->token=wide?WIDE_CHARACTER:CHARACTER;
            e->error=character(e,a+wide,wide);
            return;
        }
        if(ident(c)){
            e->next=name_end(p,a,end);
            const U32 n=e->next-a;
            if(n==1&&(c=='u'||c=='U')&&e->next<end&&p[e->next]=='\''){
                e->error="u/U-prefixed character constants in preprocessing conditions are unsupported";
                e->token=END;return;
            }
            e->error=pp_va_error(pp_va_word(p+a,n));
            if(e->error){e->token=END;return;}
            if(e->leaf_names){
                const AliasToken leaf=pp_source_leaf(p+a,n,LEAF_INTEGER);
                if(leaf.kind==ALIAS_COMPOUND){
                    if(e->compound_seen){e->error=PP_GROUP_FANOUT_ERROR;return;}
                    e->compound_seen=1;
                    group_primary(e,leaf.replacement);
                    return;
                }
                e->token=NUMBER;
                e->literal.number=(Value){0,0};
                if(!leaf.length)e->error=PP_GROUP_LEAF_ERROR;
                else if(leaf.kind==ALIAS_NUMBER)
                    e->error=integer_token(leaf.text,leaf.length,&e->literal.number);
                return;
            }
            if(defined_word(p+a,n)){e->token=DEFINED;return;}
            const Replacement *replacement=pp_replacement(p+a,n);
            e->token=NUMBER;
            e->literal.number=(Value){0,0};
            if(!replacement)return;
            U32 length=pp_spelling_size(replacement);
            const U8 *text=pp_spelling(replacement);
            if(length&PP_SPECIAL){
                if(pp_is_alias(replacement)){
                    const AliasToken t=pp_alias_token(replacement);
                    switch(t.kind){
                    case ALIAS_NUMBER:
                        text=t.text;length=t.length;
                        goto integer_primary;
                    case ALIAS_OPERATOR:
                        text=t.text;length=t.length;
                        goto operator_primary;
                    case ALIAS_UNBOUND:
                    case ALIAS_CYCLE:
                        return; /* identifier, then zero */
                    case ALIAS_FUNCTION:
                        e->error="object alias to a function macro is unsupported";
                        return;
                    case ALIAS_COMPOUND:
                        replacement=t.replacement;
                        goto compound_primary;
                    case ALIAS_QUOTED:
                        replacement=t.replacement;
                        goto quoted_primary;
                    }
                }
                if(pp_is_operator(replacement)){
                    length=pp_operator_length(replacement);
                    goto operator_primary;
                }
                if(pp_is_quoted(replacement))goto quoted_primary;
                if(pp_is_function(replacement)){
                    const U32 next=e->next=condition_space(e,e->next);
                    if(next<end&&p[next]=='(')e->error="function macro calls in preprocessing conditions are unsupported";
                    return; /* a bare name is not substituted */
                }
compound_primary:
                group_primary(e,replacement);
                return;
            }
integer_primary:
            if(!length)continue;
            e->error=integer_token(text,length,&e->literal.number);
            return;
operator_primary:
            /* Expansion advances the name, not the borrowed spelling. */
            c=text[0];other=length==2?text[1]:0;
            goto punctuation;
quoted_primary:
            if(pp_is_string(replacement))goto string_primary;
            /* The source definition already validated exactly one
             * byte token. Keep the cursor past the original name. */
            e->token=CHARACTER;
            e->literal.byte.bits=pp_character_bits(replacement);
            return;
string_primary:
            e->error="string literals are not allowed in preprocessing conditions";return;
        }
        other=a+1<end?p[a+1]:0;
        extra=1;
        e->next=a+1;
punctuation:
        switch(c){
        case '(':e->token=OPEN;return;
        case ')':e->token=CLOSE;return;
        case '?':e->token=QUESTION;return;
        case ':':
            if(other!='>'){e->token=COLON;return;} /* not the :> digraph */
            break;
        case '+':case '-':
            if(other!=c&&other!='='){e->token=c=='+'?POS:NEG;return;}
            break;
        case '*':case '/':case '%':
            if(other!='='&&!(c=='/'&&other=='*')&&!(c=='%'&&(other==':'||other=='>'))){
                e->token=c=='*'?MUL:c=='/'?DIV:REM;return;
            }
            break;
        case '!':case '=':
            if(other=='='){e->token=c=='!'?NE:EQ;e->next+=extra;return;}
            if(c=='!'){e->token=NOT;return;}
            break;
        case '<':case '>':
            if(other==c){
                if(extra&&a+2<end&&p[a+2]=='=')break;
                e->token=c=='<'?SHIFT_LEFT:SHIFT_RIGHT;
                e->next+=extra;
                return;
            }
            e->token=other=='='?(c=='<'?LE:GE):(c=='<'?LT:GT);
            e->next+=other=='=';
            return;
        case '&':case '|':
            if(extra&&other=='\\'){
                const U32 joined=joined_logic_end(p,a,end,end,c);
                if(joined){other=c;extra=joined-e->next;}
            }
            if(other==c){e->token=c=='&'?AND:OR;e->next+=extra;return;}
            if(other!='='){e->token=c=='&'?BIT_AND:BIT_OR;return;}
            break;
        case '^':case '~':
            if(other!='='){e->token=c=='^'?BIT_XOR:COMPLEMENT;return;}
            break;
        }
        e->error="unsupported conditional expression token";
        e->token=END;
        return;
    }
}
static Value defined_operand(Expr *e,int needed){
    const U8 *p=e->p;
    U32 a=condition_space(e,e->next);
    const int paren=a<e->end&&p[a]=='(';
    if(paren)a=condition_space(e,a+1);
    if(e->error)return (Value){0,0};
    U32 stop=name_end(p,a,e->end);
    if(stop==a){e->at=a;e->error="defined requires a macro name";return (Value){0,0};}
    e->error=pp_va_error(pp_va_word(p+a,stop-a));
    if(e->error){e->at=a;return (Value){0,0};}
    e->next=stop;
    if(paren){
        U32 close=condition_space(e,stop);
        if(e->error)return (Value){0,0};
        if(close==e->end||p[close]!=')'){
            e->at=close;e->error="expected ')' after defined operand";return (Value){0,0};
        }
        e->next=close+1;
    }
    Value value={needed&&pp_replacement(p+a,stop-a)!=0,0};
    scan(e);
    return value;
}
static Value parse(Expr *e,unsigned min,U32 depth,enum Demand want);
/* Borrow the sealed closed range and let its actual '(' charge depth.
 * Names resolve in the current table. No evaluated primary or
 * shadow expression is stored, even for a closed child group.
 * A child's error is at this invocation; the caller owns its own
 * subsequent lookahead. Keep the child frame off the old path. */
__attribute__((noinline)) static Value source_group(Expr *e,U32 depth,enum Demand want){
    const Replacement *r=e->literal.group;
    const int named=pp_named_integer_group(r),mark=named&&e->leaf_names;
    const U32 slot=named?r->compound.offset[1]:0;
    if(mark&&!pp_group_enter(e->group_slot,slot)){
        e->error=PP_GROUP_CYCLE_ERROR;return (Value){0};
    }
    Expr child={.p=pp_compound_source(r),.end=pp_compound_source_length(r),
                .leaf_names=named,.group_slot=(U8)slot};
    scan(&child);
    const Value value=parse(&child,1,depth,want);
    if(mark)pp_group_leave(e->group_slot);
    if(child.error)e->error=child.error;
    else if(child.token!=END)e->error="unexpected conditional expression token";
    else scan(e);
    return value;
}
static void overflow(Expr *e,U32 at){
    e->at=at;e->error="signed integer overflow in preprocessing condition";
}
static inline Value negate_word(Value value){
    value.bits=0ull-value.bits;
    return value;
}
static inline Value negated(Expr *e,U32 at,Value value){
    if(!value.uns&&value.bits==HIGH)overflow(e,at);
    else value=negate_word(value);
    return value;
}
static inline Value additive(Expr *e,U32 at,Value a,Value b,int subtract){
    const int u=a.uns||b.uns;
    /* Do the modulo reduction in unsigned C even for a signed
     * expression. An add can overflow for equal operand signs,
     * a subtract for different signs, both when the left sign flips. */
    const U64 bits=subtract?a.bits-b.bits:a.bits+b.bits;
    if(!u){
        const U64 other=subtract?a.bits^b.bits:b.bits^bits;
        if((other&(a.bits^bits))&HIGH)overflow(e,at);
    }
    return (Value){bits,u};
}
static Value primary(Expr *e,U32 depth,enum Demand want){
    const enum Token op=e->token;
    const U32 at=e->at;
    Value value={0,0};
    if(e->error)return value;
    if(op==NUMBER){value=e->literal.number;scan(e);return value;}
    if(op==NEGATED_NUMBER){
        value=e->literal.number;
        /* A decoded signed literal is nonnegative, so this unary
         * operator cannot overflow; general unary minus still can. */
        if(want==EVALUATE)value=negate_word(value);
        scan(e);
        return value;
    }
    if(op==NEGATIVE_DIFFERENCE){
        const U32 types=e->literal.difference.types;
        if(want==EVALUATE){
            const Value left={e->literal.difference.left,types&1u};
            const Value right={e->literal.difference.right,types>>1};
            value=additive(e,at,negate_word(left),right,1);
        }else if(want==TYPE_ONLY)value.uns=types!=0;
        if(!e->error)scan(e);
        return value;
    }
    if(op==SOURCE_GROUP)return source_group(e,depth,want);
    if(op==CHARACTER||op==WIDE_CHARACTER){
        if(want==EVALUATE){
            /* Exact-width signed views give the two's-complement word,
             * independent of the host char or wchar_t ABI. */
            value.bits=op==CHARACTER?(U64)e->literal.byte.signed_value:(U64)e->literal.signed_wide;
        }
        scan(e);return value;
    }
    if(op==DEFINED)return defined_operand(e,want==EVALUATE);
    if(op!=OPEN&&op!=POS&&op!=NEG&&op!=NOT&&op!=COMPLEMENT){
        e->error="expected conditional operand";
        return value;
    }
    if(depth==EXPR_DEPTH){e->error="conditional expression nesting exceeds 64";return value;}
    scan(e);
    if(op==OPEN){
        value=parse(e,1,depth+1,want);
        if(e->error)return value;
        if(e->token!=CLOSE){e->error="expected ')' in conditional expression";return value;}
        scan(e);
    }else{
        value=primary(e,depth+1,op==NOT&&want==TYPE_ONLY?CHECK_ONLY:want);
        if(want==EVALUATE&&!e->error){
            if(op==NOT)value=(Value){!value.bits,0};
            else if(op==COMPLEMENT)value.bits=~value.bits;
            else if(op==NEG)value=negated(e,at,value);
        }else if(op==NOT&&want==TYPE_ONLY)value.uns=0;
    }
    return value;
}
enum { COMMON_TYPE=16, LEFT_TYPE=32, RANK_MASK=COMMON_TYPE-1 };
/* A binding also chooses the result type: both operands, only the
 * promoted left operand for a shift, or signed intmax_t for a test. */
static unsigned binding(enum Token t){
    switch(t){
    case QUESTION:return 1;
    case OR:return 2;
    case AND:return 3;
    case BIT_OR:return 4|COMMON_TYPE;
    case BIT_XOR:return 5|COMMON_TYPE;
    case BIT_AND:return 6|COMMON_TYPE;
    case EQ:case NE:return 7;
    case LT:case LE:case GT:case GE:return 8;
    case SHIFT_LEFT:case SHIFT_RIGHT:return 9|LEFT_TYPE;
    case POS:case NEG:return 10|COMMON_TYPE;
    case MUL:case DIV:case REM:return 11|COMMON_TYPE;
    default:return 0;
    }
}
static I64 as_signed(U64 bits){
    /* Every cast is in range; the two cases equal a representation
     * re-interpretation without a host-defined unsigned-to-signed cast. */
    return bits<HIGH?(I64)bits:-1-(I64)~bits;
}
static Value multiply(Expr *e,U32 at,U64 a,U64 b,int u){
    if(u)return (Value){a*b,1};
    const U64 low_mask=0xffffffffull,negative=(a^b)&HIGH;
    const U64 x=(a&HIGH)?0ull-a:a,y=(b&HIGH)?0ull-b:b;
    const U64 xh=x>>32,yh=y>>32;
    /* Both high limbs nonzero implies a magnitude at least 2^64.
     * Otherwise only one cross term can contribute to the upper limb. */
    if(xh&&yh)goto out_of_range;
    U64 word=(x&low_mask)*(y&low_mask);
    const U64 wide_high=xh|yh; /* at most one has bits */
    if(wide_high){
        /* Select the small factor before multiplication: choosing
         * between products would execute both in Clang/Wasm. */
        const U64 small=xh?y:x;
        const U64 upper=(word>>32)+wide_high*small;
        if(upper>>32)goto out_of_range;
        word=(upper<<32)|(word&low_mask);
    }
    if(word>(negative?HIGH:HIGH-1))goto out_of_range;
    return (Value){negative?0ull-word:word,0};
out_of_range:
    overflow(e,at);return (Value){0};
}
static Value division(Expr *e,U32 at,enum Token op,U64 a,U64 b,int u){
    if(!b){
        e->at=at;e->error="division by zero in preprocessing condition";
        return (Value){0};
    }
    if(u)return (Value){op==DIV?a/b:a%b,1};
    /* C11 requires a representable quotient for either operator,
     * even when a remainder of zero could otherwise be synthesized. */
    if(a==HIGH&&b==MAX_UINT){overflow(e,at);return (Value){0};}
    const I64 x=as_signed(a),y=as_signed(b);
    return (Value){(U64)(op==DIV?x/y:x%y),0};
}
static Value shift(Expr *e,U32 at,enum Token op,Value a,U64 count){
    /* In the unsigned representation this also excludes negative
     * signed counts, before Wasm/x86 can mask an out-of-range count. */
    if(count>=64){
        e->at=at;e->error="conditional shift count is outside 0..63";
        return (Value){0};
    }
    if(op==SHIFT_LEFT){
        if(!a.uns&&a.bits>((HIGH-1)>>count)){
            overflow(e,at);
            return (Value){0};
        }
        a.bits<<=count;
    }else{
        /* For a negative left operand, complement-shift-complement
         * supplies sign extension without a host signed shift. */
        a.bits=a.uns||a.bits<HIGH?a.bits>>count:~(~a.bits>>count);
    }
    return a;
}
static Value apply(Expr *e,enum Token op,U32 at,Value a,Value b){
    const int u=a.uns||b.uns;
    int yes;
    switch(op){
    case BIT_OR:return (Value){a.bits|b.bits,u};
    case BIT_XOR:return (Value){a.bits^b.bits,u};
    case BIT_AND:return (Value){a.bits&b.bits,u};
    case MUL:return multiply(e,at,a.bits,b.bits,u);
    case DIV:case REM:return division(e,at,op,a.bits,b.bits,u);
    case POS:case NEG:return additive(e,at,a,b,op==NEG);
    case SHIFT_LEFT:case SHIFT_RIGHT:return shift(e,at,op,a,b.bits);
    case EQ:yes=a.bits==b.bits;break;
    case NE:yes=a.bits!=b.bits;break;
    case LT:yes=u?a.bits<b.bits:as_signed(a.bits)<as_signed(b.bits);break;
    case LE:yes=u?a.bits<=b.bits:as_signed(a.bits)<=as_signed(b.bits);break;
    case GT:yes=u?a.bits>b.bits:as_signed(a.bits)>as_signed(b.bits);break;
    default:yes=u?a.bits>=b.bits:as_signed(a.bits)>=as_signed(b.bits);break;
    }
    return (Value){yes,0};
}
static Value choice(Expr *e,Value test,U32 depth,enum Demand want){
    if(depth==EXPR_DEPTH){
        e->error="conditional expression nesting exceeds 64";return (Value){0};
    }
    /* Keep the type bit on both paths. Route the (possibly absent)
     * value bit to exactly one operand with a single predicate. */
    const unsigned true_value=(want&VALUE_BIT)&&test.bits!=0;
    const enum Demand true_want=(want&TYPE_ONLY)|true_value, false_want=want^true_value;
    scan(e);
    Value yes=parse(e,1,depth+1,true_want);
    if(e->error)return yes;
    if(e->token!=COLON){e->error="expected ':' in conditional expression";return yes;}
    scan(e);
    const Value no=parse(e,1,depth+1,false_want);
    if(false_want&VALUE_BIT)yes.bits=no.bits;
    if(want!=CHECK_ONLY)yes.uns|=no.uns;
    return yes;
}
static Value parse(Expr *e,unsigned min,U32 depth,enum Demand want){
    Value lhs=primary(e,depth,want);
    while(!e->error){
        const enum Token op=e->token;
        const unsigned rule=binding(op),rank=rule&RANK_MASK;
        if(rank<min)break;
        /* The alternative recurses at the same rank. Everything still
         * at that rank belongs to it, not to a left-associative chain. */
        if(op==QUESTION)return choice(e,lhs,depth,want);
        const U32 at=e->at;
        const enum Demand rhs_want=want==EVALUATE?
            ((op==AND&&!lhs.bits)||(op==OR&&lhs.bits)?CHECK_ONLY:EVALUATE):
            (rule&COMMON_TYPE?want:CHECK_ONLY);
        scan(e);
        const Value rhs=parse(e,rank+1,depth,rhs_want);
        if(e->error)break;
        if(want==EVALUATE){
            /* A live logical RHS implies a nondecisive LHS; substitute
             * the already-known truth value instead of testing it again. */
            if(op==AND||op==OR)lhs=(Value){rhs_want==EVALUATE?rhs.bits!=0:op==OR,0};
            else lhs=apply(e,op,at,lhs,rhs);
        }else if(want==TYPE_ONLY&&!(rule&LEFT_TYPE))lhs.uns=(rule&COMMON_TYPE)?lhs.uns|rhs.uns:0;
    }
    return lhs;
}
int pp_condition(const U8 *p,U32 start,U32 end,U32 *at,const char **reason){
    Expr e={.p=p,.next=start,.end=end};
    scan(&e);
    const Value value=parse(&e,1,0,EVALUATE);
    if(!e.error&&e.token!=END)e.error="unexpected conditional expression token";
    if(e.error){*at=e.at;*reason=e.error;return -1;}
    return value.bits!=0;
}
