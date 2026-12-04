/* Evaluate one expanded preprocessing-token stream. The parser checks
 * dead operands for syntax and types without evaluating their values. */
#include "pp_condition.h"
#include "c_literal_escape.h"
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
enum { EXPR_DEPTH=128 };
enum Token {
    END, NUMBER, OPEN, CLOSE, POS, NEG, NOT,
    OR, AND, EQ, NE, LT, LE, GT, GE, SHIFT_LEFT, SHIFT_RIGHT, MUL, DIV, REM,
    BIT_OR, BIT_XOR, BIT_AND, COMPLEMENT, QUESTION, COLON,
};
/* Only EVALUATE may inspect result bits. An unselected choice operand
 * needs a type, unlike a short-circuited logical operand. */
enum { VALUE_BIT=1 };
enum Demand { CHECK_ONLY=0, TYPE_ONLY=2, EVALUATE=TYPE_ONLY|VALUE_BIT };
typedef struct { U64 bits; int uns; } Value;
typedef struct {
    U32 head,end,at;
    enum Token token;
    Value number;
    const char *error;
} Expr;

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
    if(pp_number_step(p,a,end))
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
static const char *character(Value *out,PpToken t,U32 quote){
    const U32 max=!quote?UINT8_MAX:t.text[0]=='u'?UINT16_MAX:UINT32_MAX;
    const CharLiteral literal=read_char_literal(t.text,quote+1,t.length,max,0x20,0x7e);
    switch(literal.error){
    case CHAR_OK:
        if(max==UINT8_MAX){
            const CharByte byte={.bits=(uint8_t)literal.unit};
            *out=(Value){(U64)byte.signed_value,0};
        }else if(t.text[0]=='L'){
            const U32 unit=literal.unit;
            *out=(Value){unit<=INT32_MAX?unit:(U64)unit-(1ull<<32),0};
        }else *out=(Value){literal.unit,1};
        return 0;
    case CHAR_NO_UNIT:case CHAR_NO_ESCAPE:case CHAR_NO_CLOSE:
        return "unterminated conditional character constant";
    case CHAR_EMPTY:return "empty conditional character constant";
    case CHAR_BAD_ESCAPE:return "unsupported conditional character escape";
    case CHAR_NO_HEX_DIGIT:return "hexadecimal conditional character escape requires a digit";
    case CHAR_UNIT_OVERFLOW:return max==UINT32_MAX?"conditional wide character escape exceeds 32 bits":
               max==UINT16_MAX?"conditional wide character escape exceeds 16 bits":
                               "conditional character escape exceeds one byte";
    case CHAR_RAW_RANGE:return quote?"conditional wide character must be printable ASCII or a supported escape":
                                     "conditional character must be printable ASCII or a byte escape";
    default:
        return quote?"conditional wide character constant must contain one code unit":
                     "conditional character constant must contain one byte";
    }
}
static enum Token punctuation(PpToken t){
    const U32 c=t.text[0],other=t.length==2?t.text[1]:0;
    if(t.length==1)switch(c){
    case '(':return OPEN;
    case ')':return CLOSE;
    case '?':return QUESTION;
    case ':':return COLON;
    case '+':return POS;
    case '-':return NEG;
    case '*':return MUL;
    case '/':return DIV;
    case '%':return REM;
    case '!':return NOT;
    case '<':return LT;
    case '>':return GT;
    case '&':return BIT_AND;
    case '|':return BIT_OR;
    case '^':return BIT_XOR;
    case '~':return COMPLEMENT;
    }
    switch(c){
    case '!':if(other=='=')return NE;break;
    case '=':if(other=='=')return EQ;break;
    case '<':if(other=='=')return LE;if(other=='<')return SHIFT_LEFT;break;
    case '>':if(other=='=')return GE;if(other=='>')return SHIFT_RIGHT;break;
    case '&':if(other=='&')return AND;break;
    case '|':if(other=='|')return OR;break;
    }
    return END;
}
static void scan(Expr *e){
    PpToken t;
    e->token=END;
    if(e->error)return;
    if(!pp_token_next(&e->head,&t)){e->at=e->end;return;}
    e->at=t.origin;
    if(t.kind==PP_ATOM_PUNCT){
        e->token=punctuation(t);
        if(e->token==END)e->error="unsupported conditional expression token";
    }else{
        e->token=NUMBER;
        e->number=(Value){0,0};
        if(t.kind==PP_ATOM_NUMBER)e->error=integer_token(t.text,t.length,&e->number);
        else if(t.kind==PP_ATOM_QUOTE){
            const U32 quote=t.text[0]=='\''||t.text[0]=='"'?0:t.text[1]=='8'?2:1;
            if(t.text[quote]=='\'')e->error=character(&e->number,t,quote);
            else e->error="string literals are not allowed in preprocessing conditions";
        }
    }
}
static Value parse(Expr *e,unsigned min,U32 depth,enum Demand want);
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
    if(op==NUMBER){value=e->number;scan(e);return value;}
    if(op!=OPEN&&op!=POS&&op!=NEG&&op!=NOT&&op!=COMPLEMENT){
        e->error="expected conditional operand";
        return value;
    }
    if(depth==EXPR_DEPTH){e->error="conditional expression nesting exceeds 128";return value;}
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
        e->error="conditional expression nesting exceeds 128";return (Value){0};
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
int pp_condition(U32 head,U32 end,U32 *at,const char **reason){
    Expr e={.head=head,.end=end};
    scan(&e);
    const Value value=parse(&e,1,0,EVALUATE);
    if(!e.error&&e.token!=END)e.error="unexpected conditional expression token";
    if(e.error){*at=e.at;*reason=e.error;return -1;}
    return value.bits!=0;
}
