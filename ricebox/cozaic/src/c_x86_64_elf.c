/* Cozaic: independent C subset to x86-64 Linux ELF relocatable objects. */
#include "c_literal_escape.h"
#include "compiler_core.h"
#include "pp_lex.h"
typedef unsigned char U8;
typedef unsigned short U16;
typedef unsigned U32;
typedef unsigned long long U64;
typedef int I32;
_Static_assert(sizeof(U32)==4 && sizeof(U64)==8,"32-bit unsigned and 64-bit long long needed");
#define LIM_CODE (384u*1024u)
#define LIM_TOKENS 48000u
#define LIM_AST 8192u
#define LIM_FN 128u
#define LIM_DATA 128u
#define LIM_PAIR 16u
#define LIM_TYPE_ALIASES (LIM_PAIR+32u)
#define LIM_TAGS (LIM_PAIR+32u)
#define LIM_ENUM 384u
#define LIM_ENUM_TYPES 64u
#define ENUM_BUCKETS 512u
#define LIM_LOCAL 96u
#define ABI_REG_ARGS 6u
#define LIM_ARGS 16u
#define LIM_DEPTH 96u
/* Parentheses require both an expression and a unary parser frame. */
#define EXPRESSION_PARSE_DEPTH (2u*LIM_DEPTH)
#define LIM_RELOC 32768u

/* The promoted LP64 ranks have adjacent signed/unsigned codes.
 * Narrow types keep their own storage and argument type. */
enum { TY_INT=0,TY_UINT,TY_LONG,TY_ULONG,TY_LLONG,TY_ULLONG,TY_VOID,TY_PAIR,
       TY_S8=TY_PAIR+LIM_PAIR,TY_U8,TY_S16,TY_U16,TY_CHAR,TY_BOOL,TY_PCONST_CHAR,TY_PCONST_UCHAR,TY_PUCHAR,TY_PULONG, TY_ENUM=64, TY_ARRAY=128 };
enum { T_END=0,T_ID=256,T_NUMBER,T_INT,T_UNSIGNED,T_VOID,T_RETURN,T_IF,T_ELSE,T_WHILE,T_FOR,T_CONST,
       T_BREAK,T_CONTINUE,T_EXTERN,T_TYPEDEF,T_STRUCT,T_LOG_AND,T_LOG_OR,T_EQ,T_NE,T_LE,T_GE,T_SHL,T_SHR,T_INC,T_DEC,
       T_ADD_EQ,T_SUB_EQ,T_MUL_EQ,T_DIV_EQ,T_REM_EQ,T_AND_EQ,T_OR_EQ,T_XOR_EQ,T_SHL_EQ,T_SHR_EQ,T_ENUM,
       T_UNSIGNED_NUMBER,T_LONG,T_LONG_NUMBER,T_ULONG_NUMBER,T_LLONG_NUMBER,T_ULLONG_NUMBER,
       T_SIGNED,T_SHORT,T_CHAR,T_BOOL,T_STATIC,T_INLINE,T_SIZEOF,T_ALIGNOF,T_STATIC_ASSERT,T_U16_NUMBER,T_STRING };
/* One token row holds a full integer magnitude. Numeric spellings do
 * not use the name length. The high 16 value bits fit in the part of
 * the source offset beyond the 128 KiB input and two tag bits. IDs and
 * string tokens retain their original offset and length. */
enum { WIDE_TYPES=TY_ULLONG-TY_LONG+1, T_FULL_INTEGER=1u<<15,
       TOKEN_SITE_BITS=18, TOKEN_SITE_MASK=(1u<<TOKEN_SITE_BITS)-1,
       TOKEN_VALUE_HIGH_BITS=32-TOKEN_SITE_BITS };
typedef struct {U32 offset,value; U16 len,kind;} Tok;
_Static_assert(sizeof(Tok)==12&&COZAIC_INPUT_CAP<=TOKEN_SITE_MASK&&(U32)T_STRING<T_FULL_INTEGER&&TY_ULLONG<8,
               "numeric payload and source site fit the token");
_Static_assert(T_ULLONG_NUMBER-T_LONG_NUMBER+1==WIDE_TYPES,"wide literal token types are contiguous");
typedef struct {U32 n,cap; U8 *p;} Buf;
static U8 source[COZAIC_INPUT_CAP+1], output[COZAIC_OUTPUT_CAP], code[LIM_CODE];
static Tok tok[LIM_TOKENS];
static U32 pos,nt,nf,at_error,count_depth,source_len,unevaluated,const_context;
static const char *errmsg;
static const char outside_token[]="character outside limited-C token grammar";
static Buf compiled_code;
static void fail(U32 at,const char *msg){if(!errmsg){errmsg=msg;at_error=at&TOKEN_SITE_MASK;}}
static void put(Buf *b,U32 x){if(b->n<b->cap)b->p[b->n++]=(U8)x;else fail(0,"module exceeds output capacity");}
static void bytes(Buf *b,const U8 *x,U32 n){
    for(U32 k=0;k<n&&!errmsg;++k)put(b,x[k]);
}
static int letter(U32 x){return x=='_' || (x|32u)-'a'<=25u;}
static int digit(U32 x){return x>='0'&&x<='9';}
static int ws(U32 c){return c==' '||c=='\t'||c=='\r'||c=='\n'||c=='\v'||c=='\f';}
static int same(U32 a,U32 an,U32 b,U32 bn){
    if(an!=bn)return 0;
    for(U32 i=0;i<an;++i)if(source[a+i]!=source[b+i])return 0;
    return 1;
}
/* The lexer has already found the exact span. A fixed-length comparison
 * observes only the requested bytes and does not scan for a sentinel. */
static int word_equal(const U8 *text,const char *spelling,U32 n){
    for(U32 i=0;i<n;++i)if(text[i]!=(U8)spelling[i])return 0;
    return 1;
}
static U32 word(const U8 *text,U32 n){
    /* T_END is the reserved-word rejection, not an ordinary identifier. */
#define WORD(w,k) \
    _Static_assert(sizeof(#w)==length+1u,"keyword in wrong length bucket"); \
    if(word_equal(text,#w,length))return k
#define RESERVED(w) WORD(w,T_END)
#define KEYWORDS(n, ...) case n: { enum {length=n}; __VA_ARGS__; break; }
    switch(n){
        KEYWORDS(2, WORD(if,T_IF); RESERVED(do))
        KEYWORDS(3, WORD(int,T_INT); WORD(for,T_FOR))
        KEYWORDS(4, WORD(void,T_VOID); WORD(else,T_ELSE); WORD(enum,T_ENUM);
                    WORD(long,T_LONG); RESERVED(auto); RESERVED(case); WORD(char,T_CHAR); RESERVED(goto))
        KEYWORDS(5, WORD(while,T_WHILE); WORD(const,T_CONST); WORD(break,T_BREAK);
                    RESERVED(float); WORD(short,T_SHORT); RESERVED(union); WORD(_Bool,T_BOOL))
        KEYWORDS(6, WORD(return,T_RETURN); WORD(extern,T_EXTERN); WORD(struct,T_STRUCT);
                    RESERVED(double); WORD(inline,T_INLINE); WORD(signed,T_SIGNED);
                    WORD(sizeof,T_SIZEOF); WORD(static,T_STATIC); RESERVED(switch))
        KEYWORDS(7, WORD(typedef,T_TYPEDEF); RESERVED(default); RESERVED(_Atomic))
        KEYWORDS(8, WORD(unsigned,T_UNSIGNED); WORD(continue,T_CONTINUE);
                    RESERVED(register); RESERVED(restrict); RESERVED(volatile);
                    RESERVED(_Alignas); WORD(_Alignof,T_ALIGNOF); RESERVED(_Complex); RESERVED(_Generic))
        KEYWORDS(9, RESERVED(_Noreturn))
        KEYWORDS(10, RESERVED(_Imaginary))
        KEYWORDS(13, RESERVED(_Thread_local))
        KEYWORDS(14, WORD(_Static_assert,T_STATIC_ASSERT))
        default:break;
    }
#undef KEYWORDS
#undef RESERVED
#undef WORD
    return T_ID;
}
/* The lexer selects the first C17 candidate for the magnitude, base
 * and suffix. LP64 makes long and long long equal in width but keeps
 * them distinct ranks. The bound is checked before each digit. */
static U32 integer_literal(U32 start,U32 *cursor,U64 *out){
    U32 a=start,base=10;
    U64 limit=~0ull/10;
    U32 last=5;
    if(source[a]=='0'){
        if((source[a+1]|32u)=='x'){
            a+=2;base=16;limit=~0ull>>4;last=15;
            if(char_hex(source[a])>=16){fail(start,"expected hex digits");return T_NUMBER;}
        }else{base=8;limit=~0ull>>3;last=7;}
    }
    U64 bits=0;
    while(a<source_len){
        const U32 d=char_hex(source[a]);
        if(d>=base)break;
        if(bits>limit||(bits==limit&&d>last)){
            fail(start,"integer literal exceeds 64 bits");return T_NUMBER;
        }
        bits=bits*base+d;++a;
    }
    if(base==8&&digit(source[a])){
        fail(start,"invalid digit in octal integer literal");return T_NUMBER;
    }
    const PpIntegerSuffix suffix=pp_integer_suffix(source,a,source_len,1);
    if(pp_number_step(source,suffix.end,source_len)||
       (suffix.end==a&&a==start)){
        fail(start,"invalid integer literal spelling or suffix");return T_NUMBER;
    }
    if(base==10&&!suffix.uns&&bits>0x7fffffffffffffffULL){
        fail(start,"decimal integer literal exceeds signed long long");return T_NUMBER;
    }
    *cursor=suffix.end;
    *out=bits;
    if(!suffix.longs){
        if(bits<=0x7fffffffULL&&!suffix.uns)return TY_INT;
        if(bits<=0xffffffffULL&&(suffix.uns||base!=10))return TY_UINT;
    }
    return (suffix.longs==2?TY_LLONG:TY_LONG)+(suffix.uns||bits>0x7fffffffffffffffULL);
}
static inline int append_token(U32 a,U32 width,U32 kind,U32 value,U32 len){
    if(width>65535||nt+1>=LIM_TOKENS){fail(a,"token capacity exceeded");return 0;}
    tok[nt++]=(Tok){a,value,(U16)len,(U16)kind};
    return 1;
}
static int full_integer(U32 kind){return (kind&T_FULL_INTEGER)!=0;}
static U64 full_magnitude(const Tok *t){
    const U64 high=(U64)((t->kind>>3)&3u)<<TOKEN_VALUE_HIGH_BITS|
                   (t->offset>>TOKEN_SITE_BITS);
    return high<<48|(U64)t->len<<32|t->value;
}
static U32 integer_token_type(U32 kind){
    if(kind==T_NUMBER)return TY_INT;
    if(kind==T_UNSIGNED_NUMBER)return TY_UINT;
    if(kind==T_U16_NUMBER)return TY_U16;
    if(kind-T_LONG_NUMBER<WIDE_TYPES)return TY_LONG+kind-T_LONG_NUMBER;
    return full_integer(kind)?kind&7u:(U32)-1;
}
static U32 utf8_unit(U32 code,U32 *n){
    if(code<0x80){*n=1;return code;}
    if(code<0x800){*n=2;return (0xc0u|(code>>6))<<8|(0x80u|(code&63u));}
    U32 tail=(0x80u|((code>>6)&63u))<<8|(0x80u|(code&63u));
    if(code<0x10000){*n=3;return (0xe0u|(code>>12))<<16|tail;}
    *n=4;
    return (0xf0u|(code>>18))<<24|(0x80u|((code>>12)&63u))<<16|tail;
}
static const char *character_error(CharLiteral literal,U32 prefix){
    switch(literal.error){
    case CHAR_NO_UNIT:return "unterminated character";
    case CHAR_NO_ESCAPE:return "unterminated escape";
    case CHAR_EMPTY:return "invalid unescaped character";
    case CHAR_RAW_RANGE:return literal.unit<128?"invalid unescaped character":"expected one ASCII character";
    case CHAR_BAD_ESCAPE:return "unsupported character escape";
    case CHAR_NO_HEX_DIGIT:return "hexadecimal character escape requires a digit";
    case CHAR_UNIT_OVERFLOW:return prefix?"character escape exceeds its code unit":"character escape exceeds one byte";
    default:return "expected one ASCII character";
    }
}
static U32 character_token(U32 start,U32 open,U32 prefix,U32 *cursor,U32 *kind){
    const U32 max=!prefix?UINT8_MAX:prefix=='u'?UINT16_MAX:UINT32_MAX;
    U32 a=open+1,count=0,value=0;
    do{
        U32 width=1,part;
        if(a+1<source_len&&source[a]=='\\'&&(source[a+1]=='u'||source[a+1]=='U')){
            if(!pp_ucn_size(source,a,source_len)){
                fail(start,"invalid universal character in character constant");return 0;
            }
            part=pp_name_code(source,&a,source_len);
            if((part<0xa0&&part!='$'&&part!='@'&&part!='`')||part-0xd800u<0x800u||part>0x10ffffu){
                fail(start,"invalid universal character in character constant");return 0;
            }
            if(!prefix)part=utf8_unit(part,&width);
            else if(part>max){fail(start,"character escape exceeds its code unit");return 0;}
        }else{
            const CharLiteral literal=read_char_unit(source,a,source_len,max,1,0x7f);
            if(literal.error){fail(start,character_error(literal,prefix));return 0;}
            part=literal.unit;a=literal.cursor;
        }
        /* GCC's target conventions retain the last code unit for a
         * prefixed multicharacter constant and the low four UTF-8/byte
         * units for an ordinary one. One ordinary byte is signed. */
        value=prefix||width==4?part:(value<<(8u*width))|part;
        count+=width;
    }while(a<source_len&&source[a]!='\'');
    if(a==source_len){fail(start,"expected one ASCII character");return 0;}
    *cursor=a+1;
    *kind=prefix=='u'?T_U16_NUMBER:prefix=='U'?T_UNSIGNED_NUMBER:T_NUMBER;
    if(!prefix&&count==1){
        const CharByte byte={.bits=(uint8_t)value};
        return (U32)byte.signed_value;
    }
    return value;
}
static U32 ordinary_string_end(U32 a){
    while(a<source_len){
        const U32 c=source[a++];
        if(c=='"')return a;
        if(c=='\\'){
            if(a==source_len||!simple_char_escape(source[a++]))return 0;
        }else if(c-0x20u>0x5eu)return 0;
    }
    return 0;
}
static void lex(void){
    U32 s=0;nt=0;
    while(s<source_len&&!errmsg){
        const U32 a=s;U32 c=source[s++],k=c,v=0;
        if(ws(c))continue;
        if(c=='/'&&source[s]=='/'){while(s<source_len&&source[s]!='\n'){if(source[s++]>=128)fail(s-1,"non-ASCII source byte");}continue;}
        if(c=='/'&&source[s]=='*'){
            ++s;while(s<source_len&&!(source[s]=='*'&&source[s+1]=='/')){if(source[s++]>=128)fail(s-1,"non-ASCII source byte");}
            if(s==source_len){fail(a,"unterminated comment");break;}
            s+=2;continue;
        }
        if(letter(c)){
            while(letter(source[s])||digit(source[s]))++s;
            if(source[s]=='"'&&literal_prefix(source+a,s-a,'"')){
                /* Each prefix used to occupy an ID row before its
                 * quote failed. Keep that capacity error first. */
                if(append_token(a,s-a,T_ID,0,s-a))fail(s,outside_token);
                break;
            }
            if(source[s]=='\''&&s==a+1&&(c=='u'||c=='U'||c=='L'))
                v=character_token(a,s,c,&s,&k);
            else{
                k=word(source+a,s-a);
                if(k==T_END)fail(a,"C keyword outside the implemented grammar");
            }
        }else if(digit(c)){
            U64 bits;
            const U32 ty=integer_literal(a,&s,&bits);
            if(errmsg)break;
            if(bits>0xffffffffULL){
                const U32 site=a|((U32)(bits>>48)<<TOKEN_SITE_BITS);
                k=T_FULL_INTEGER|((U32)(bits>>62)<<3)|ty;
                if(!append_token(site,0,k,(U32)bits,(U32)(bits>>32)))break;
                continue;
            }
            k=ty==TY_INT?T_NUMBER:ty==TY_UINT?T_UNSIGNED_NUMBER:T_LONG_NUMBER+ty-TY_LONG;
            if(!append_token(a,0,k,(U32)bits,0))break;
            continue;
        }else if(c=='\''){
            v=character_token(a,a,0,&s,&k);
        }else if(c=='"'){
            const U32 end=ordinary_string_end(s);
            if(!end){fail(a,"unsupported or unterminated ordinary string literal");break;}
            s=end;k=T_STRING;
        }else{
            U32 d=source[s];
            switch(c){
                case '&':if(d=='&')k=T_LOG_AND;else if(d=='=')k=T_AND_EQ;break;
                case '|':if(d=='|')k=T_LOG_OR;else if(d=='=')k=T_OR_EQ;break;
                case '=':if(d=='=')k=T_EQ;break;
                case '!':if(d=='=')k=T_NE;break;
                case '>':if(d=='>')k=T_SHR;else if(d=='=')k=T_GE;break;
                case '<':if(d=='<')k=T_SHL;else if(d=='=')k=T_LE;break;
                case '+':if(d=='+')k=T_INC;else if(d=='=')k=T_ADD_EQ;break;
                case '-':if(d=='-')k=T_DEC;else if(d=='=')k=T_SUB_EQ;break;
                case '*':if(d=='=')k=T_MUL_EQ;break;
                case '/':if(d=='=')k=T_DIV_EQ;break;
                case '%':if(d=='=')k=T_REM_EQ;break;
                case '^':if(d=='=')k=T_XOR_EQ;break;
                case '(' :case ')' :case '{' :case '}' :case '[' :case ']' :
                case ';' :case ',' :case '~' : case '?':case ':':case '.':break;
                default:fail(a,outside_token);break;
            }
            if(k!=c){
                ++s;if((k==T_SHL||k==T_SHR)&&source[s]=='='){++s;k=k==T_SHL?T_SHL_EQ:T_SHR_EQ;}
            }
        }
        if(!append_token(a,s-a,k,v,s-a))break;
    }
    tok[nt]=(Tok){source_len,0,0,T_END};
}
static U32 cur(void){return tok[pos].kind;}
static int number_kind(U32 k){return k==T_NUMBER||k==T_UNSIGNED_NUMBER;}
static int take(U32 k){if(cur()==k){++pos;return 1;}return 0;}
static U32 need(U32 k,const char*s){const U32 i=pos;if(!take(k))fail(tok[pos].offset,s);return i;}
typedef struct Build Build;
typedef struct { U32 field[2],scalar[2]; } Pair;
typedef struct { U32 name,type; } TypeAlias;
_Static_assert(sizeof(TypeAlias)==8,"type identities fit the existing alias row");
static Pair pair[LIM_PAIR];
static TypeAlias aliases[LIM_TYPE_ALIASES];
typedef struct { U32 name,type; } Tag;
static Tag tags[LIM_TAGS];
static U32 ntypes,naliases,ntags,nenum_types;
static U8 enum_rep[LIM_ENUM_TYPES];
_Static_assert(TY_ENUM+LIM_ENUM_TYPES==TY_ARRAY,"enum identities fit the type code");
#define NO_TYPE ((U32)-1)
#define TYPE_KEYWORD ((U32)-2)
static int agg(U32 type){return type-TY_PAIR<LIM_PAIR;}
static int narrow_integer(U32 ty){return ty-TY_S8<=TY_BOOL-TY_S8;}
static int enum_type(U32 ty){return ty-TY_ENUM<LIM_ENUM_TYPES;}
static U32 representation(U32 ty){return enum_type(ty)?enum_rep[ty-TY_ENUM]:ty;}
static int compatible_type(U32 a,U32 b){
    return a==b||(!(enum_type(a)&&enum_type(b))&&representation(a)==representation(b));
}
static int complete_enum(U32 ty){return enum_type(ty)&&representation(ty)!=TY_VOID;}
static int value_integer(U32 ty){return ty<=TY_ULLONG||narrow_integer(ty)||complete_enum(ty);}
static int wide_integer(U32 ty){return ty-TY_LONG<WIDE_TYPES;}
static int unsigned_integer(U32 ty){
    ty=representation(ty);
    return ty<=TY_ULLONG?(int)(ty&1u):ty==TY_U8||ty==TY_U16||ty==TY_BOOL;
}
static U32 promote(U32 ty){return narrow_integer(ty)?TY_INT:representation(ty);}
static int opaque_pointer(U32 type){return type-TY_PCONST_CHAR<=TY_PULONG-TY_PCONST_CHAR;}
/* A borrowed callback is void (const unsigned char *, integer, integer).
 * The two independent ranks fit in existing type rows, not in pointer
 * bits. Their narrower tag is not a value or an object type. */
enum { CALLBACK_TAG=0x100u, CALLBACK_RANK_BITS=3u, CALLBACK_RANK_MASK=7u };
_Static_assert((U32)TY_ULLONG<=CALLBACK_RANK_MASK&&(U32)TY_PULONG<CALLBACK_TAG,
               "borrowed callback type code is disjoint");
static int callback_type(U32 type){return type-CALLBACK_TAG<64u;}
static void callback_parameters(U32 type,U32 formals[3]){
    formals[0]=TY_PCONST_UCHAR;
    formals[1]=(type>>CALLBACK_RANK_BITS)&CALLBACK_RANK_MASK;
    formals[2]=type&CALLBACK_RANK_MASK;
}
/* SysV carrier width does not give a pointer integer rank or operations. */
static int qword_scalar(U32 type){return wide_integer(type)||opaque_pointer(type)||callback_type(type);}
static int qword_object(U32 type){return qword_scalar(type)||agg(type);}
static U32 object_bytes(U32 ty){
    if(narrow_integer(ty))return ty==TY_S16||ty==TY_U16?2u:1u;
    return 4u<<qword_object(ty);
}
static U32 object_alignment(U32 ty){return agg(ty)?4u:object_bytes(ty);}
static U32 integer_width(U32 ty){return object_bytes(ty)*8u;}
static U64 integer_mask(U32 ty){return ~0ull>>(64u-integer_width(ty));}
static U64 integer_bits(U64 value,U32 ty){
    if(ty==TY_BOOL)return value!=0;
    const U64 mask=integer_mask(ty),sign=(mask>>1)+1;
    const U64 low=value&mask;
    return low|(!unsigned_integer(ty)&&(low&sign)?~mask:0ull);
}
static int names(U32 a,U32 b){return same(tok[a].offset,tok[a].len,tok[b].offset,tok[b].len);}
/* Small scopes use their existing scan. Populated scopes share the
 * identifier's cached hash from the otherwise unused token value.
 * See test/perf/preprocessing.md for the paired lookup benchmarks. */
enum { NAME_BUCKETS=256, NAME_INDEX_MIN=8 };
_Static_assert(LIM_FN<NAME_BUCKETS&&LIM_LOCAL<NAME_BUCKETS,
               "one-byte one-based name indices");
static U32 name_hash(U32 name){
    Tok *t=tok+name;
    if(t->value)return t->value;
    U32 h=2166136261u;
    const U32 end=t->offset+t->len;
    for(U32 i=t->offset;i<end;i++)h=(h^source[i])*16777619u;
    return t->value=(h^(h>>16))|1u<<31;
}
static int main_name(U32 name){
    return tok[name].len==4&&word_equal(source+tok[name].offset,"main",4);
}
static U32 tag_type(U32 use){
    for(U32 i=ntags;i;--i){
        const U32 tag=tags[i-1].name;
        if(tag<use&&names(use,tag))return tags[i-1].type;
    }
    return NO_TYPE;
}
static U32 alias_type(U32 use){
    /* Bodies are parsed after file declarations. Token order, not
     * existence in the finished table, determines visibility. */
    for(U32 i=naliases;i>0;--i){
        const TypeAlias *a=&aliases[i-1];
        if(a->name<use&&names(use,a->name))return a->type;
    }
    return NO_TYPE;
}
static int scalar_head(U32 k){
    return k==T_INT||k==T_UNSIGNED||k==T_LONG||k==T_SIGNED||k==T_SHORT||k==T_CHAR||k==T_BOOL;
}
/* Type specifiers are order independent. Only long may appear twice;
 * signedness and int can accompany the permitted width specifiers. */
static U32 scalar_type(int *qualified){
    enum { SPEC_INT=1,SPEC_SHORT=2,SPEC_CHAR=4,SPEC_BOOL=8,SPEC_SIGNED=16,SPEC_UNSIGNED=32 };
    const U32 start=pos;
    U32 spec=0,longs=0;
    while(scalar_head(cur())||cur()==T_CONST){
        const U32 site=pos++,k=tok[site].kind;
        if(k==T_CONST){*qualified=1;continue;}
        if(k==T_LONG&&++longs<=2)continue;
        const U32 bit=k==T_INT?SPEC_INT:k==T_SHORT?SPEC_SHORT:k==T_CHAR?SPEC_CHAR:
                      k==T_BOOL?SPEC_BOOL:k==T_SIGNED?SPEC_SIGNED:k==T_UNSIGNED?SPEC_UNSIGNED:0;
        if(!bit||(spec&bit)){fail(tok[site].offset,"repeated integer type specifier");return TY_INT;}
        spec|=bit;
    }
    const U32 sign=spec&(SPEC_SIGNED|SPEC_UNSIGNED);
    const U32 uns=(spec&SPEC_UNSIGNED)!=0;
    const U32 width=spec&(SPEC_SHORT|SPEC_CHAR|SPEC_BOOL);
    if(sign!=(SPEC_SIGNED|SPEC_UNSIGNED)){
        if(width==SPEC_BOOL&&!longs&&spec==SPEC_BOOL)return TY_BOOL;
        if(width==SPEC_CHAR&&!longs&&!(spec&SPEC_INT))return sign?TY_S8+uns:TY_CHAR;
        if(width==SPEC_SHORT&&!longs)return TY_S16+uns;
        if(!width)return (longs==2?TY_LLONG:longs?TY_LONG:TY_INT)+uns;
    }
    fail(tok[start].offset,"invalid combination of integer type specifiers");
    return TY_INT;
}
/* Each lookahead follows a live token. Share the same bounded
 * optional name/delimiter with both pointer and halfword parameters.
 * LOWER-BOUND.md, Opaque byte pointer parameters. */
static int plain_parameter_tail(U32 at){
    U32 tail=tok[at].kind;
    if(tail==T_ID)tail=tok[at+1].kind;
    return tail==','||tail==')';
}
static U32 pointer_parameter_tail(U32 star){
    return tok[star].kind=='*'&&plain_parameter_tail(star+1)?star+1:0;
}
enum PointerUse { POINTER_PARAMETER, POINTER_LOCAL, POINTER_CAST };
static U32 const_pointer(U32 base,enum PointerUse use){
    const U32 k=tok[base].kind;
    U32 at=base,ty=TY_PCONST_UCHAR;
    if(k==T_CHAR){
        if(use!=POINTER_PARAMETER)return NO_TYPE;
        ty=TY_PCONST_CHAR;
    }
    else if(k==T_UNSIGNED){
        if(tok[++at].kind!=T_CHAR)return NO_TYPE;
    }else if(k!=T_ID)return NO_TYPE;
    if(tok[at+1].kind!='*')return NO_TYPE;
    const U32 next=at+2,tail=tok[next].kind;
    /* Each mode has a closed tail before lookup or cursor advance.
     * LOWER-BOUND.md, Aligned byte cursors. */
    if(use==POINTER_PARAMETER?!plain_parameter_tail(next):
       use==POINTER_CAST?tail!=')':tail!=T_ID||tok[next+1].kind!='=')
        return NO_TYPE;
    if(k==T_ID&&alias_type(base)!=TY_U8)return NO_TYPE;
    pos=next;return ty;
}
static const char narrow_main[]="narrow integer types are outside the main entry-point subset";
static const char narrow_visible[]="narrow integer transport requires a visible function declaration";
enum TypeUse { TYPE_VALUE, TYPE_VALUE_OR_VOID, TYPE_SCALAR_TYPEDEF, TYPE_FUNCTION_PARAMETER, TYPE_LOCAL_OBJECT, TYPE_CAST };
static U32 enum_specifier(Build *x);
static void static_assertion(Build *x);
static int integer_constant_expression(Build *x,U64 *value,U32 *type,const char *required);
static U32 type_using(Build *x,enum TypeUse use,U32 hint,int *readonly){
    const U32 start=pos;
    U32 target=NO_TYPE;
    int qualified=0;
    if(hint==TYPE_KEYWORD){
        if(take(T_CONST)){
            if(use==TYPE_FUNCTION_PARAMETER){
                target=const_pointer(pos,POINTER_PARAMETER);
                if(target!=NO_TYPE)return target;
            }
            qualified=1;
            while(take(T_CONST)){}
            hint=cur()==T_ID?alias_type(pos):TYPE_KEYWORD;
        }
        if(hint==TYPE_KEYWORD){
            const U32 k=cur();
            if(scalar_head(k))target=scalar_type(&qualified);
            else if((use==TYPE_VALUE_OR_VOID||use==TYPE_CAST)&&take(T_VOID))target=TY_VOID;
            else if(k==T_ENUM)target=enum_specifier(x);
            else if(take(T_STRUCT)){
                const U32 name=pos;
                if(!take(T_ID)){fail(tok[name].offset,"expected pair struct tag");return TY_INT;}
                target=tag_type(name);
                if(target==NO_TYPE){fail(tok[name].offset,"unknown pair struct tag");return TY_INT;}
                if(enum_type(target)){fail(tok[name].offset,"enum tag does not name a pair struct");return TY_INT;}
            }
        }
    }
    if(hint!=TYPE_KEYWORD&&hint!=NO_TYPE){
        ++pos;target=hint;
    }
    while(take(T_CONST))qualified=1;
    if(target==NO_TYPE){fail(tok[pos].offset,"expected int, unsigned int, or declared type name");return TY_INT;}
    if(readonly)*readonly=qualified;
    else if(qualified&&use!=TYPE_FUNCTION_PARAMETER&&use!=TYPE_CAST){
        fail(tok[start].offset,"qualified type needs an object declaration");return TY_INT;
    }
    if(target==TY_U8&&!qualified){
        if(use==TYPE_FUNCTION_PARAMETER){
            const U32 next=pointer_parameter_tail(pos);
            if(next){pos=next;return TY_PUCHAR;}
        }else if((use==TYPE_VALUE_OR_VOID||use==TYPE_LOCAL_OBJECT)&&cur()=='*'&&
                 tok[pos+1].kind==T_ID&&tok[pos+2].kind==(use==TYPE_LOCAL_OBJECT?'=':'(')){
            ++pos;return TY_PUCHAR;
        }
    }
    return target;
}
static U32 type(enum TypeUse use){
    return type_using(0,use,cur()==T_ID?alias_type(pos):TYPE_KEYWORD,0);
}
/* Selected only where the spelling starts with the three live
 * tokens void ( *. Inner parameter names are outside this corridor. */
static U32 callback_formal(U32 *name){
    pos+=3;
    *name=need(T_ID,"expected a borrowed callback parameter name");
    need(')',"expected ) after borrowed callback name");
    need('(',"expected borrowed callback's parameter types");
    if(errmsg)return TY_INT;
    const U32 first=pos;
    if(type(TYPE_FUNCTION_PARAMETER)!=TY_PCONST_UCHAR)
        fail(tok[first].offset,"borrowed callback requires a const unsigned char * first parameter");
    need(',',"expected , after borrowed callback byte view");
    if(errmsg)return TY_INT;
    const U32 second=pos,a=type(TYPE_FUNCTION_PARAMETER);
    if(a>TY_ULLONG)fail(tok[second].offset,"borrowed callback requires an int, long, or long long second parameter");
    need(',',"expected , after borrowed callback second parameter");
    if(errmsg)return TY_INT;
    const U32 third=pos,b=type(TYPE_FUNCTION_PARAMETER);
    if(b>TY_ULLONG)fail(tok[third].offset,"borrowed callback requires an int, long, or long long third parameter");
    need(')',"expected ) after three borrowed callback parameter types");
    return errmsg?TY_INT:CALLBACK_TAG|(a<<CALLBACK_RANK_BITS)|b;
}
static U32 type_hint(void){
    const U32 k=cur();
    if(scalar_head(k)||k==T_CONST||k==T_VOID||k==T_STRUCT||k==T_ENUM)return TYPE_KEYWORD;
    return k==T_ID?alias_type(pos):NO_TYPE;
}

enum { FN_DECL_ONLY, FN_PUBLIC_DEF, FN_LOCAL_DEF };
typedef struct {
    U32 name,nparam,param[LIM_ARGS],pty[LIM_ARGS],ty,begin,end,definition;
    U32 start,code_end,used;
} Fn;
static Fn fn[LIM_FN];
enum { DATA_DECLARED, DATA_TENTATIVE, DATA_DEFINED, DATA_LOCAL_ZERO, DATA_LOCAL_VALUE };
typedef struct { U64 value; U32 name,ty,offset; int readonly,defined,used; } Data;
static Data data[LIM_DATA];
static U32 nd;
static int local_data(const Data*d){return d->defined>=DATA_LOCAL_ZERO;}
static int later_local_data(const Data*d,U32 at){return local_data(d)&&d->name>=at;}

typedef struct {U32 name,bits,bucket;} Enumerator;
static Enumerator enumerators[LIM_ENUM];
static U16 enum_indices[ENUM_BUCKETS];
static U32 nenum;
_Static_assert(ENUM_BUCKETS>LIM_ENUM&&!(ENUM_BUCKETS&(ENUM_BUCKETS-1u)),
               "enum lookup requires spare buckets and a power-of-two capacity");
/* One-based bucket index plus the current entry's backpointer. Stale
 * buckets are vacant without clearing a table or carrying a generation. */
static U32 enum_slot(U32 name,const Enumerator **found){
    U32 h=2166136261u;
    const U32 end=tok[name].offset+tok[name].len;
    for(U32 i=tok[name].offset;i<end;i++)h=(h^source[i])*16777619u;
    U32 slot=h&(ENUM_BUCKETS-1u);
    for(;;slot=(slot+1u)&(ENUM_BUCKETS-1u)){
        const U32 index=enum_indices[slot];
        if(!index||index>nenum||enumerators[index-1u].bucket!=slot){*found=0;return slot;}
        const Enumerator *e=&enumerators[index-1u];
        if(names(name,e->name)){*found=e;return slot;}
    }
}
static int enum_value(U32 name,U32 *bits){
    if(!nenum)return 0;
    const Enumerator *e;
    enum_slot(name,&e);
    if(!e||e->name>=name)return 0;
    if(bits)*bits=e->bits;
    return 1;
}
/* At a higher signed rank, all lower unsigned values fit iff the
 * higher width is greater. Otherwise set the high rank's unsigned bit.
 * LOWER-BOUND.md, Distinct LP64 long-long ranks. */
static U32 usual_integer_type(U32 a,U32 b){
    a=promote(a);b=promote(b);
    const U32 hi=a>b?a:b,lo=a>b?b:a;
    return hi|(unsigned_integer(lo)&&wide_integer(hi)==wide_integer(lo));
}
static U8 function_indices[NAME_BUCKETS];
static U32 function_bucket(U32 name){
    const U32 hash=name_hash(name);
    U32 slot=hash&(NAME_BUCKETS-1u);
    while(function_indices[slot]){
        const U32 candidate=fn[function_indices[slot]-1u].name;
        if(name_hash(candidate)==hash&&names(name,candidate))break;
        slot=(slot+1u)&(NAME_BUCKETS-1u);
    }
    return slot;
}
static int findfn(U32 name){
    if(nf<NAME_INDEX_MIN){
        for(U32 i=0;i<nf;i++)if(names(name,fn[i].name))return (int)i;
        return -1;
    }
    return (int)function_indices[function_bucket(name)]-1;
}
static void index_function(U32 index){
    if(nf<NAME_INDEX_MIN)return;
    U32 first=index;
    if(nf==NAME_INDEX_MIN){
        for(U32 i=0;i<NAME_BUCKETS;i++)function_indices[i]=0;
        first=0;
    }
    for(U32 i=first;i<=index;i++)function_indices[function_bucket(fn[i].name)]=(U8)(i+1u);
}
static int finddata(U32 name){
    for(U32 i=0;i<nd;i++)if(names(name,data[i].name))return (int)i;
    return -1;
}
static void data_decl(U32 name,U32 ty,int readonly,int ext,int local,U32 *nlocal){
    if(alias_type(name)!=NO_TYPE){fail(tok[name].offset,"typedef conflicts with an ordinary declaration");return;}
    if(enum_value(name,0)){fail(tok[name].offset,"enumerator conflicts with an ordinary declaration");return;}
    if(!value_integer(ty)||findfn(name)>=0){
        fail(tok[name].offset,"global data requires an integer scalar type");return;
    }
    int prior=finddata(name);
    if(prior<0){
        if(nd>=LIM_DATA){fail(tok[name].offset,"too many global scalar symbols");return;}
        prior=(int)nd++;
        data[prior]=(Data){.name=name,.ty=ty,.readonly=readonly,
                           .defined=local?DATA_LOCAL_ZERO:DATA_DECLARED};
        *nlocal+=(U32)local;
    }
    Data *d=data+prior;
    if(local!=local_data(d)&&!(ext&&local_data(d))){
        fail(tok[name].offset,"conflicting scalar data linkage");return;
    }
    if(!compatible_type(d->ty,ty)||d->readonly!=readonly){fail(tok[name].offset,"conflicting scalar data type");return;}
    if(cur()==';'||cur()==','){
        if(!ext&&d->defined==DATA_DECLARED)d->defined=DATA_TENTATIVE;
        return;
    }
    if(d->defined==DATA_DEFINED||d->defined==DATA_LOCAL_VALUE){
        fail(tok[name].offset,"duplicate scalar data definition");return;
    }
    need('=',"expected integer data initializer");
    if(errmsg)return;
    U64 bits;
    if(!integer_constant_expression(0,&bits,0,"expected scalar integer initializer"))return;
    if(cur()!=','&&cur()!=';'){fail(tok[pos].offset,"expected , or ; after scalar data");return;}
    d->value=integer_bits(bits,ty);
    d->defined=local_data(d)?DATA_LOCAL_VALUE:DATA_DEFINED;
}
static void bind_alias(U32 name,U32 ty){
    const U32 old=alias_type(name);
    if(old!=NO_TYPE){
        if(!compatible_type(old,ty))fail(tok[name].offset,"conflicting typedef types");
        return;
    }
    if(findfn(name)>=0||finddata(name)>=0||enum_value(name,0)){
        fail(tok[name].offset,"typedef conflicts with an ordinary declaration");return;
    }
    if(naliases==LIM_TYPE_ALIASES){fail(tok[name].offset,"too many typedef names");return;}
    aliases[naliases++]=(TypeAlias){name,ty};
}
static int unshadowed(U32 name){
    if(alias_type(name)==NO_TYPE)return 1;
    fail(tok[name].offset,"a typedef name cannot be shadowed in this subset");
    return 0;
}
static void declare_scalar_typedef(void){
    const U32 ty=type(TYPE_SCALAR_TYPEDEF);
    if(errmsg)return;
    do{
        const U32 name=need(T_ID,"expected scalar typedef name");
        if(errmsg)return;
        if(!value_integer(ty)){fail(tok[name].offset,"this typedef requires an integer scalar type");return;}
        bind_alias(name,ty);
    }while(!errmsg&&take(','));
    need(';',"expected ; after scalar typedef");
}
static void declare_pair(int alias_required){
    need(T_STRUCT,"expected two-integer struct");
    const U32 tag=cur()==T_ID?pos++:0;
    Pair p={0};
    if(!alias_required&&!tag){fail(tok[pos].offset,"expected pair struct tag");return;}
    need('{',"expected inline pair definition");
    p.scalar[0]=type(TYPE_VALUE);p.field[0]=need(T_ID,"expected first pair member");
    if(take(','))p.scalar[1]=p.scalar[0];
    else{need(';',"expected ; after first pair member");p.scalar[1]=type(TYPE_VALUE);}
    p.field[1]=need(T_ID,"expected second pair member");
    need(';',"expected ; after second pair member");
    need('}',"a pair is exactly two 32-bit integer members");
    const U32 alias=alias_required?need(T_ID,"expected pair typedef name"):0;
    need(';',"expected ; after pair definition");
    if(errmsg)return;
    if(p.scalar[0]>TY_UINT||p.scalar[1]>TY_UINT||names(p.field[0],p.field[1])){
        fail(tok[p.field[0]].offset,"pair members must be two differently named int/unsigned fields");return;
    }
    if(ntypes==LIM_PAIR||(tag&&(tag_type(tag)!=NO_TYPE||ntags==LIM_TAGS))){
        fail(tok[alias?alias:tag].offset,"conflicting or excessive pair types");return;
    }
    if(alias)bind_alias(alias,TY_PAIR+ntypes);
    if(errmsg)return;
    if(tag)tags[ntags++]=(Tag){tag,TY_PAIR+ntypes};
    pair[ntypes++]=p;
}
static U32 declarations(void){
    U32 nlocal=0;
    pos=nf=nd=ntypes=naliases=nenum=ntags=nenum_types=0;
    while(cur()!=T_END&&!errmsg){
        if(cur()==T_STATIC_ASSERT){static_assertion(0);continue;}
        if(take(T_TYPEDEF)){
            if(cur()==T_STRUCT)declare_pair(1);
            else declare_scalar_typedef();
            continue;
        }
        if(cur()==T_STRUCT&&tok[pos+1].kind==T_ID&&tok[pos+2].kind=='{'){declare_pair(0);continue;}
        const int local=take(T_STATIC);
        if(local)(void)take(T_INLINE);
        const int ext=!local&&take(T_EXTERN);
        int readonly=0;
        const U32 type_at=pos,storage=cur();
        if(storage==T_INLINE||(local&&(storage==T_EXTERN||storage==T_STATIC))){
            fail(tok[pos].offset,"only file-scope static inline function definitions are supported");goto reject_head;
        }
        const U32 ty=type_using(0,TYPE_VALUE_OR_VOID,type_hint(),&readonly);
        if(errmsg)goto reject_head;
        if(storage==T_ENUM&&take(';'))continue;
        U32 name=need(T_ID,"expected declaration name");
        if(errmsg)goto reject_head;
        if((narrow_integer(ty)&&main_name(name))||
           (ty==TY_PUCHAR&&(local||readonly||main_name(name)))){
            fail(tok[type_at].offset,narrow_integer(ty)?narrow_main:"unsupported unsigned char * function declaration");
            goto reject_head;
        }
        if(!take('(')){
            if(local&&(tok[type_at-1].kind!=T_STATIC||!value_integer(ty)||main_name(name)||
                       (cur()!=';'&&cur()!=','&&cur()!='='))){
                fail(tok[name].offset,"static inline requires a function definition");goto reject_head;
            }
            for(;;){
                data_decl(name,ty,readonly,ext,local,&nlocal);
                if(errmsg||!take(','))break;
                name=need(T_ID,"expected integer data name");
                if(errmsg)break;
            }
            need(';',"expected ; after scalar data");
            continue;
        }
        if(local){
            if(ty!=TY_VOID&&!value_integer(ty)){
                fail(tok[type_at].offset,"static inline functions require a scalar or void return");goto reject_head;
            }
            if(main_name(name)){
                fail(tok[name].offset,"static inline main is outside subset");goto reject_head;
            }
        }
        if(readonly||finddata(name)>=0||alias_type(name)!=NO_TYPE||enum_value(name,0)){fail(tok[name].offset,"invalid or conflicting function declaration");goto reject_head;}
        U32 n=0,pn[LIM_ARGS],pt[LIM_ARGS];
        if(cur()==T_VOID&&tok[pos+1].kind==')')++pos;
        else if(cur()==')'){fail(tok[pos].offset,"use (void) for a zero-argument prototype");goto reject_head;}
        else do{
            if(n>=LIM_ARGS){fail(tok[pos].offset,"too many parameters");break;}
            const U32 param_at=pos;
            if(cur()==T_VOID&&tok[pos+1].kind=='('&&tok[pos+2].kind=='*')
                pt[n]=callback_formal(&pn[n]);
            else {
                pt[n]=type(TYPE_FUNCTION_PARAMETER);
                if(pt[n]==TY_ULONG&&!local&&!errmsg){
                    const U32 next=pointer_parameter_tail(pos);
                    /* Only an ordinary external formal, never an
                     * inner callback type or a main parameter. */
                    if(next&&!main_name(name)){pos=next;pt[n]=TY_PULONG;}
                }
                pn[n]=cur()==T_ID?pos++:0;
            }
            if(errmsg)break;
            const int callback=callback_type(pt[n]);
            if((narrow_integer(pt[n])||opaque_pointer(pt[n])||callback)&&main_name(name)){
                fail(tok[param_at].offset,narrow_integer(pt[n])?narrow_main:pt[n]==TY_PCONST_CHAR?
                     "const char * parameters are outside the main entry-point subset":
                     pt[n]==TY_PCONST_UCHAR?
                     "const unsigned char * parameters are outside the main entry-point subset":
                     callback?"borrowed callbacks are outside the main entry-point subset":
                     "unsigned char * parameters are outside the main entry-point subset");break;
            }
            if(local&&!value_integer(pt[n])&&!opaque_pointer(pt[n])&&!callback){
                fail(tok[param_at].offset,"static inline functions require scalar parameters");break;
            }
            if(!errmsg&&pn[n]&&!unshadowed(pn[n]))break;
            ++n;
        }while(!errmsg&&take(','));
        need(')',"expected closing parenthesis");if(errmsg)goto reject_head;
        int found=findfn(name);
        if(found>=0&&(local||fn[found].definition==FN_LOCAL_DEF)){
            fail(tok[name].offset,"redeclaration of a static inline function is outside subset");goto reject_head;
        }
        if(found<0){
            if(nf==LIM_FN){fail(tok[name].offset,"too many functions");goto reject_head;}
            found=(int)nf++;fn[found]=(Fn){0};fn[found].name=name;fn[found].nparam=n;fn[found].ty=ty;for(U32 i=0;i<n;++i)fn[found].pty[i]=pt[i];
            index_function((U32)found);
        }
        Fn*f=&fn[found];if(!compatible_type(f->ty,ty)||f->nparam!=n){fail(tok[name].offset,"conflicting function declaration");goto reject_head;}
        for(U32 i=0;i<n;++i)if(!compatible_type(pt[i],f->pty[i]))fail(tok[name].offset,"conflicting parameter type");
        if(cur()==';'){
            if(local){fail(tok[pos].offset,"static inline requires a function definition");goto reject_head;}
            ++pos;continue;
        }
        if(f->definition){fail(tok[name].offset,"duplicate function definition");goto reject_head;}
        if(cur()!='{'){fail(tok[pos].offset,"expected function body");goto reject_head;}
        for(U32 i=0;i<n;++i){
            if(!pn[i]){fail(tok[pos].offset,"parameter of a definition needs a name");goto reject_head;}
            f->param[i]=pn[i];
        }
        f->definition=local?FN_LOCAL_DEF:FN_PUBLIC_DEF;f->begin=pos++;
        nlocal+=local;
        U32 depth=1;
        while(cur()!=T_END&&depth&&!errmsg){U32 k=cur();++pos;if(k=='{')++depth;else if(k=='}')--depth;if(depth>LIM_DEPTH)fail(tok[pos-1].offset,"block nesting too deep");}
        if(depth){fail(tok[pos].offset,"unclosed function body");break;}
        f->end=pos;
        continue;
    reject_head:
        /* The loop entered without a prior error. Only a rejected
         * plain static header keeps the old prefix diagnostic; body
         * and earlier-phase errors never pass through this projection.
         * LOWER-BOUND.md, File-scope static definitions. */
        if(local&&tok[type_at-1].kind==T_STATIC){
            errmsg="only file-scope static inline function definitions are supported";
            at_error=tok[type_at-1].offset;
        }
        break;
    }
    if(!nt&&!errmsg)fail(0,"empty translation unit");
    return nlocal;
}

enum { A_CONST=1,A_VAR,A_INDEX,A_DATA,A_CALL,A_BINARY,A_UNARY,A_ASSIGN,A_CHANGE,A_CHOICE,A_MEMBER,A_PAIR,A_CAST,A_CONST64,
       A_WIDTH_CAST,A_CTZ,A_BYTE_INDEX,A_COPY_FIXED,A_BYTE_OFFSET,A_CLZLL,A_BYTE_STEP,A_CHAR_BYTE,A_CTZLL,A_STRING,A_CALLBACK,A_WORD_ADDRESS,A_MUTABLE_ASSIGN,A_ARRAY };
typedef struct {
    U32 kind,ty,op,ast1,ast2,ast3,value;
    union { U32 narg,site; };
    U32 args[LIM_ARGS];
} N;
static N ast[LIM_AST];
static U32 na;
enum VarMode { VAR_SCALAR, VAR_ARRAY, VAR_READONLY, VAR_POINTER_PENDING, VAR_ENUM };
typedef struct {U32 name,ty,mode,offset,count;} Var;
struct Build {
    Fn *f;
    Var v[LIM_LOCAL];
    U32 vn,frame,sp,loops,name_scope,tag_scope;
    int indexed_names;
    U32 break_patch[LIM_DEPTH],continue_patch[LIM_DEPTH];
};
static U32 allocast(U32 kind){
    if(++na>=LIM_AST){fail(tok[pos].offset,"expression too complex");return 0;}
    ast[na]=(N){.kind=kind,.site=tok[pos].offset&TOKEN_SITE_MASK};return na;
}
static U32 leaf(U32 kind,U32 ty,U32 value){U32 n=allocast(kind);ast[n].ty=ty;ast[n].value=value;return n;}
static U32 integer_leaf(U32 ty,U64 bits,U32 at){
    const U32 high=(U32)(bits>>32);
    const U32 id=leaf(wide_integer(ty)&&high?A_CONST64:A_CONST,ty,(U32)bits);
    if(id){
        ast[id].ast1=high; /* a constant's high limb is not a child */
        ast[id].site=at&TOKEN_SITE_MASK;
    }
    return id;
}
static U32 op_ast(U32 kind,U32 op,U32 ty,U32 a,U32 b,U32 c){U32 n=allocast(kind);ast[n].ty=ty;ast[n].op=op;ast[n].ast1=a;ast[n].ast2=b;ast[n].ast3=c;return n;}
static U32 operator_ast(U32 kind,U32 op,U32 ty,U32 a,U32 b,U32 c,U32 site){
    const U32 n=op_ast(kind,op,ty,a,b,c);
    if(n)ast[n].site=tok[site].offset&TOKEN_SITE_MASK;
    return n;
}
/* A binding enters and leaves this index in lexical stack order.
 * A bucket head always selects the most recent live binding. */
static U8 local_heads[NAME_BUCKETS],local_links[LIM_LOCAL];
static int varno(Build *x,U32 name){
    if(!x)return -1;
    if(!x->indexed_names){
        for(U32 j=x->vn;j>0;--j)if(names(x->v[j-1].name,name))return (int)(j-1);
        return -1;
    }
    const U32 hash=name_hash(name);
    for(U32 entry=local_heads[hash&(NAME_BUCKETS-1u)];entry;entry=local_links[entry-1u]){
        const U32 candidate=x->v[entry-1u].name;
        if(name_hash(candidate)==hash&&names(name,candidate))return (int)(entry-1u);
    }
    return -1;
}
static int bind_local(Build*x,U32 name,U32 base){
    if(x->vn>=LIM_LOCAL){fail(tok[name].offset,"too many live variables");return 0;}
    if(base<x->vn&&varno(x,name)>=(int)base){
        fail(tok[name].offset,"duplicate variable");return 0;
    }
    return 1;
}
static void index_local(Build *x,U32 index){
    U32 first=index;
    if(!x->indexed_names){
        if(x->vn<NAME_INDEX_MIN)return;
        for(U32 i=0;i<NAME_BUCKETS;i++)local_heads[i]=0;
        x->indexed_names=1;first=0;
    }
    for(U32 i=first;i<=index;i++){
        const U32 bucket=name_hash(x->v[i].name)&(NAME_BUCKETS-1u);
        local_links[i]=local_heads[bucket];
        local_heads[bucket]=(U8)(i+1u);
    }
}
static void restore_locals(Build *x,U32 count){
    if(x->indexed_names){
        for(U32 i=x->vn;i>count;){
            --i;
            const U32 bucket=name_hash(x->v[i].name)&(NAME_BUCKETS-1u);
            local_heads[bucket]=local_links[i];
        }
    }
    x->vn=count;
}
static U32 define(Build*x,U32 name,U32 ty,U32 count,U32 base,int readonly){
    if(!bind_local(x,name,base))return 0;
    if(agg(ty)&&count){fail(tok[name].offset,"arrays of pairs are not supported");return 0;}
    if(count&&!value_integer(ty)){fail(tok[name].offset,"arrays require an integer scalar type");return 0;}
    const U32 width=object_bytes(ty);
    const U32 mask=object_alignment(ty)-1u;
    const U32 frame=(x->frame+mask)&~mask;
    if(count>2048u||frame+(count?count*width:width)>32768u){
        fail(tok[name].offset,"automatic array frame exceeds capacity");return 0;
    }
    x->frame=frame+(count?count*width:width);
    /* The extent is no longer needed after allocation. Store the
     * complete mode even when this binding reuses a metadata slot.
     * LOWER-BOUND.md, Initialized automatic const scalars. */
    const U32 mode=count?VAR_ARRAY:readonly?VAR_READONLY:VAR_SCALAR;
    x->v[x->vn]=(Var){name,ty,mode,0u-x->frame,count};
    const U32 index=x->vn++;
    index_local(x,index);
    return index;
}
/* Existing integer operators have a dword contract, not an implicit
 * conversion from a long operand. Widening is a transfer, never a
 * way to admit a binary/unary operator without a typed lowering. */
static void integer32(U32 n){
    if(n&&ast[n].ty>TY_UINT)
        fail(tok[pos].offset,wide_integer(ast[n].ty)?
             "64-bit integer operation outside scalar transport":"expected an integer value");
}
static void integer_scalar(U32 n){
    if(n&&!value_integer(ast[n].ty))fail(tok[pos].offset,"expected an integer value");
}
static void matches(U32 n,U32 ty){
    if(!n)return;
    if(agg(ty)){
        if(ast[n].ty!=ty)fail(tok[pos].offset,"expected matching pair type");
    }else integer_scalar(n);
}
static void matches_argument(U32 n,U32 ty,int visible,U32 call_site){
    if(callback_type(ty)){
        fail(tok[call_site].offset,"passing a callback argument is outside the subset");return;
    }
    if(!n||errmsg)return;
    if(!opaque_pointer(ty)){
        if(!visible&&(narrow_integer(ty)||narrow_integer(ast[n].ty))){
            fail(tok[call_site].offset,narrow_visible);return;
        }
        matches(n,ty);return;
    }
    /* The completed Fn table alone does not establish source visibility.
     * Matching the nominal type requires no conversion or extra value read. */
    if(!visible)
        fail(tok[call_site].offset,"pointer forwarding requires a visible function declaration");
    else if(ast[n].ty!=ty)fail(tok[pos].offset,ty==TY_PCONST_CHAR?
                             "expected matching const char * argument":
                             ty==TY_PCONST_UCHAR?"expected matching const unsigned char * argument":
                             ty==TY_PUCHAR?"expected matching unsigned char * argument":
                             "expected matching unsigned long * argument");
}
static int writable(U32 n){
    const N *v=ast+n;
    return !v->op&&!opaque_pointer(v->ty)&&(v->kind==A_VAR||v->kind==A_INDEX||
           (v->kind==A_DATA&&!data[v->value].readonly)||
           (v->kind==A_MEMBER&&ast[v->ast1].kind==A_VAR));
}
/* These contexts are disjoint from types and never inherited by operands. */
#define FOR_UPDATE_ROOT ((U32)-4)
#define STATEMENT_ROOT ((U32)-5)
#define MUTABLE_INIT_ROOT ((U32)-6)
#define IF_CONDITION_ROOT ((U32)-7)
static U32 expression_in(Build*,U32,U32);
static U32 expression(Build*x,U32 min){return expression_in(x,min,NO_TYPE);}
static U32 unary_in(Build*,U32);
static U32 unary(Build*x){return unary_in(x,NO_TYPE);}
static int plain_char_param(Build*x,U32 slot){
    return slot<x->f->nparam&&x->v[slot].ty==TY_PCONST_CHAR;
}
static int automatic_byte_cursor(Build*x,const N*n){
    return n->kind==A_VAR&&!n->op&&n->ty==TY_PCONST_UCHAR&&
           n->value>=x->f->nparam&&n->value<x->vn&&x->v[n->value].mode==VAR_SCALAR;
}
enum { STEP_ULONG_INC=128 }; /* Disjoint from old INC 0 and ADD 1..127. */
static U32 byte_step(U32 n,U32 imm){
    ast[n].kind=A_BYTE_STEP;ast[n].ty=TY_VOID;ast[n].op=imm;
    return n;
}
/* For a proven dword result, these producers also establish zero
 * in the upper half. Not a claim about a separate routine or a merge. */
static int establishes_eax(const N *n){
    while(n->kind==A_CAST)n=ast+n->ast1;
    switch(n->kind){
    case A_WIDTH_CAST:case A_CTZ:case A_CLZLL:case A_CTZLL:case A_CONST:case A_VAR:case A_INDEX:case A_DATA:case A_MEMBER:
    case A_UNARY:case A_BINARY:case A_CHANGE:case A_BYTE_INDEX:case A_CHAR_BYTE:return 1;
    default:return 0;
    }
}
static U32 value_cast(Build*x,U32 ty,U32 at){
    const char *pointer_error="const unsigned char * cast requires a byte address or const char * parameter";
    if(cur()=='{'){
        fail(at,ty==TY_PCONST_UCHAR?pointer_error:"scalar compound literals are not supported");
        return 0;
    }
    const U32 operand=unary(x);
    if(errmsg||!operand)return 0;
    N *n=ast+operand;
    if(ty==TY_ULONG||ty==TY_PCONST_UCHAR){
        const int named_char=n->kind==A_VAR&&plain_char_param(x,n->value);
        const int address_value=n->ty==TY_ULONG&&n->kind!=A_CONST&&n->kind!=A_CONST64;
        if(named_char||(ty==TY_PCONST_UCHAR&&address_value))
            return op_ast(A_CAST,0,ty,operand,0,0);
        if(ty==TY_PCONST_UCHAR){fail(at,pointer_error);return 0;}
    }
    if(!value_integer(n->ty)){fail(at,"integer cast requires an integer operand");return 0;}
    if(ty==n->ty||(!narrow_integer(ty)&&!narrow_integer(n->ty)&&
                   object_bytes(ty)==object_bytes(n->ty))){
        if(n->kind==A_CAST){n->ty=ty;return operand;}
        return op_ast(A_CAST,0,ty,operand,0,0);
    }
    return op_ast(A_WIDTH_CAST,0,ty,operand,0,0);
}
static U32 pair_values(Build*x,U32 ty){
    need('{',"expected pair initializer");
    U32 a=expression(x,1);integer32(a);need(',',"expected second pair value");
    U32 b=expression(x,1);integer32(b);take(',');
    need('}',"expected closing pair initializer brace");
    return op_ast(A_PAIR,0,ty,a,b,0);
}
static U32 long_bit_count(U32 len,const U8*text){
    const U32 split=sizeof "__builtin_c"-1u;
    if(len!=sizeof "__builtin_clzll"-1u)return 0;
    const U32 direction=text[split];
    if(direction!='l'&&direction!='t')return 0;
    if(!word_equal(text,"__builtin_c",split)||!word_equal(text+split+1,"zll",3))return 0;
    return direction=='l'?A_CLZLL:A_CTZLL;
}
static U32 bit_count_argument(Build*x,U32 name,U32 kind){
    const U32 child=cur()==')'?0:expression(x,1);
    if(errmsg)return 0;
    if(!child||cur()==','){
        fail(tok[name].offset,kind==A_CTZ?"__builtin_ctz requires exactly one argument":
                                         kind==A_CTZLL?"__builtin_ctzll requires exactly one argument":
                                         "__builtin_clzll requires exactly one argument");return 0;
    }
    if(!take(')')){fail(tok[pos].offset,"expected ) after builtin argument");return 0;}
    if(!value_integer(ast[child].ty)){
        fail(tok[name].offset,kind==A_CTZ?"__builtin_ctz requires an integer argument":
                                         kind==A_CTZLL?"__builtin_ctzll requires an integer argument":
                                         "__builtin_clzll requires an integer argument");return 0;
    }
    return op_ast(kind,0,TY_INT,child,0,0);
}
static const char copy_destination[]="fixed byte copy requires & of a mutable unsigned long local";
static const char copy_discard[]="fixed byte copy requires a discarded expression statement";
static int copy_place(Build*x,int local,U32 exact_type){
    if(cur()!=T_ID)return -1;
    const int i=varno(x,pos);
    /* Parameters are the first live slots; scope rewinds drop only
     * later bindings. A place is not a source-valued pointer. */
    if(i<0||((U32)i>=x->f->nparam)!=local||x->v[i].mode!=VAR_SCALAR)return -1;
    const U32 ty=x->v[i].ty;
    if(exact_type==NO_TYPE?(ty!=TY_U16&&ty!=TY_UINT&&ty!=TY_ULONG):ty!=exact_type)return -1;
    ++pos;
    return i;
}
static U32 copy_failure(const Tok *prior,const char *error){
    fail(prior?prior->offset:tok[pos].offset,prior?copy_destination:error);
    return 0;
}
static U32 copy_arguments(Build*x,U32 name){
    if(errmsg)return 0;
    const int load=take('&');
    const Tok *dest=tok+pos;
    const int dst=copy_place(x,load,load?NO_TYPE:TY_PUCHAR);
    if(dst<0)return copy_failure(0,copy_destination);
    /* A dword local destination is provisional through the closing
     * ')'. Preserve its first failure without re-parsing.
     * LOWER-BOUND.md, Fixed-width byte copies. */
    const Tok *prior=load&&x->v[dst].ty==TY_UINT?dest:0;
    if(!take(','))return copy_failure(prior,"expected , after fixed byte copy destination");
    const char *source_error=load?"fixed byte copy requires a const unsigned char * parameter":
                                  "fixed byte store requires & of an unsigned scalar parameter";
    if(!load&&!take('&'))return copy_failure(0,source_error);
    const int src=copy_place(x,0,load?TY_PCONST_UCHAR:NO_TYPE);
    if(src<0)return copy_failure(prior,source_error);
    if(!take(','))return copy_failure(prior,"expected , after fixed byte copy source");
    const U32 width=object_bytes(x->v[load?dst:src].ty);
    const Tok *size=tok+pos;
    const U32 kind=size->kind;
    /* The fixed copy size is a literal of one of these small magnitudes. */
    if((!number_kind(kind)&&kind-T_LONG_NUMBER>=WIDE_TYPES)||size->value!=width)
        return copy_failure(prior,width==8u?"fixed byte copy requires literal size 8":
                                  width==4u?"fixed byte copy requires literal size 4":
                                            "fixed byte copy requires literal size 2");
    ++pos;
    if(!take(')'))return copy_failure(prior,"expected ) after fixed byte copy arguments");
    /* TY_VOID is only a nonvalue fence. The C builtin returns a pointer,
     * which this statement-only effect never computes or exposes. */
    const U32 n=op_ast(A_COPY_FIXED,0,TY_VOID,(U32)src,name,0);
    if(n)ast[n].value=(U32)dst;
    return n;
}
static const char borrowed_callback_statement[]="borrowed callback requires a complete discarded call statement";
static U32 call_arguments(Build*x,U32 site,U32 kind,U32 target,U32 result,
                          const U32 *types,U32 count,int visible){
    U32 a[LIM_ARGS],ac=0;
    if(!take(')')){
        do{
            if(ac==LIM_ARGS){fail(tok[site].offset,"too many call arguments");break;}
            const U32 formal=ac<count?types[ac]:NO_TYPE;
            a[ac]=expression_in(x,1,visible?formal:NO_TYPE);
            if(formal!=NO_TYPE)matches_argument(a[ac],formal,visible,site);
            ++ac;
        }while(!errmsg&&take(','));
        need(')',"expected ) after arguments");
    }
    if(ac!=count){fail(tok[site].offset,"wrong number of call arguments");return 0;}
    if(errmsg)return 0; /* Never allocate a call after operand/delimiter failure. */
    if(kind==A_CALLBACK){
        if(cur()!=';'){fail(tok[pos].offset,borrowed_callback_statement);return 0;}
    }
    const U32 n=leaf(kind,result,target);
    ast[n].op=tok[site].offset; /* calls use the site word for argument count */
    ast[n].narg=ac;for(U32 i=0;i<ac;i++)ast[n].args[i]=a[i];
    return n;
}
static U32 primary(Build*x,U32 context){
    const int statement_root=context==STATEMENT_ROOT;
    U32 n=0;
    const U32 kind=cur();
    if(kind=='('){
        ++pos;
        const U32 hint=type_hint();
        if(hint!=NO_TYPE){
            const U32 at=tok[pos-1].offset;
            U32 ty=cur()==T_CONST?const_pointer(pos+1,POINTER_CAST):NO_TYPE;
            if(ty==NO_TYPE)ty=type_using(x,TYPE_CAST,hint,0);
            need(')',agg(ty)?"expected ) after pair type":"expected ) after type");
            if(errmsg)return 0;
            if(value_integer(ty)||ty==TY_PCONST_UCHAR)return value_cast(x,ty,at);
            if(!agg(ty)){fail(at,"cast requires an admitted scalar or pair type");return 0;}
            n=pair_values(x,ty);
        }else{n=expression(x,1);need(')',"expected )");}
    }
    else if(integer_token_type(kind)!=NO_TYPE){
        const Tok *t=tok+pos++;
        n=integer_leaf(integer_token_type(kind),full_integer(kind)?full_magnitude(t):t->value,t->offset);
    }
    else if(kind==T_ID){
        U32 k=pos++;
        if(take('(')){
            const int slot=varno(x,k);
            if(slot>=0){
                const U32 ty=x->v[slot].ty;
                if((U32)slot>=x->f->nparam||!callback_type(ty)){
                    fail(tok[k].offset,"a local scalar cannot be called");return 0;
                }
                if(!statement_root){fail(tok[k].offset,borrowed_callback_statement);return 0;}
                U32 types[3];callback_parameters(ty,types);
                /* Only the checked formal slot enters the shared call;
                 * the delimiter excludes value and loop-update uses.
                 * LOWER-BOUND.md, Borrowed typed callback calls. */
                return call_arguments(x,k,A_CALLBACK,(U32)slot,TY_VOID,types,3,1);
            }
            int f=findfn(k);
            if(f<0){
                const Tok *name=tok+k;
                /* Intrinsics do not reserve tokens or override the
                 * ordinary identifier lookup and visibility rules. */
                const U8 *text=source+name->offset;
                const U32 intrinsic=
                    name->len==sizeof "__builtin_ctz"-1u&&word_equal(text,"__builtin_ctz",name->len)?A_CTZ:
                    name->len==sizeof "__builtin_memcpy"-1u&&word_equal(text,"__builtin_memcpy",name->len)?A_COPY_FIXED:
                    long_bit_count(name->len,text);
                const int object=intrinsic?finddata(k):-1;
                if(!intrinsic||(object>=0&&!later_local_data(data+object,k))||
                   alias_type(k)!=NO_TYPE||enum_value(k,0)){
                    fail(name->offset,"unknown function");return 0;
                }
                n=intrinsic==A_COPY_FIXED?copy_arguments(x,k):bit_count_argument(x,k,intrinsic);
                if(!n)return 0;
            }else{
                /* The declaration pass already found this Fn, but
                 * only a preceding declaration grants a typed offset
                 * or a mutable byte pointer result. Reuse its ordinal.
                 * LOWER-BOUND.md, Borrowed byte offsets at calls. */
                const Fn *target=fn+f;
                const int visible=target->name<=k;
                if(!visible){
                    if(target->definition==FN_LOCAL_DEF){
                        fail(tok[k].offset,"static inline function is not yet visible");return 0;
                    }
                    if(narrow_integer(target->ty)){fail(tok[k].offset,narrow_visible);return 0;}
                    if(target->ty==TY_PUCHAR){
                        fail(tok[k].offset,"pointer result requires a visible function declaration");return 0;
                    }
                }
                n=call_arguments(x,k,A_CALL,(U32)f,target->ty,target->pty,target->nparam,visible);
                if(!n)return 0;
            }
        }else{
            int i=varno(x,k);
            if(i<0){
                U32 bits;
                if(enum_value(k,&bits))n=integer_leaf(TY_INT,bits,tok[k].offset);
                else{
                    int g=finddata(k);
                    if(g<0){fail(tok[k].offset,"unknown variable");return 0;}
                    if(later_local_data(data+g,k)){
                        fail(tok[k].offset,"static scalar data is not yet visible");return 0;
                    }
                    n=leaf(A_DATA,data[g].ty,(U32)g);
                    if(n)ast[n].site=tok[k].offset;
                }
            }else if(x->v[i].mode==VAR_ENUM){
                n=integer_leaf(TY_INT,x->v[i].offset,tok[k].offset);
            }else{
                const Var*v=&x->v[i];
                if(callback_type(v->ty)){fail(tok[k].offset,borrowed_callback_statement);return 0;}
                if(v->mode==VAR_POINTER_PENDING){
                    fail(tok[k].offset,v->ty==TY_PUCHAR?"mutable byte local cannot read its own initializer":
                         "byte cursor cannot read its own initializer");return 0;
                }
                const int array=v->mode==VAR_ARRAY;
                if(array&&unevaluated&&cur()!='['){
                    n=leaf(A_ARRAY,TY_ARRAY,v->count);
                    if(n)ast[n].ast1=v->ty;
                    return n;
                }
                if(array||(((v->ty==TY_PCONST_UCHAR&&(U32)i<x->f->nparam)||
                             (v->ty==TY_PUCHAR&&(U32)i>=x->f->nparam&&v->mode==VAR_SCALAR))&&take('['))){
                    if(array)need('[',"arrays only support scalar subscripting");
                    const U32 arg=expression(x,1);
                    if(array)integer_scalar(arg);
                    else if(arg&&ast[arg].ty!=(v->ty==TY_PUCHAR?TY_ULONG:TY_UINT))
                        fail(tok[pos].offset,v->ty==TY_PUCHAR?"byte read requires an unsigned long index":
                             "byte read requires an unsigned int index");
                    need(']',"expected ]");
                    /* A byte view retains the character type for integer promotions.
                     * It has no writable address.
                     * LOWER-BOUND.md, Indexed reads from mutable byte locals. */
                    n=op_ast(array?A_INDEX:A_BYTE_INDEX,0,array?v->ty:TY_U8,arg,0,0);
                    ast[n].value=(U32)i;
                }else{
                    n=leaf(A_VAR,v->ty,(U32)i);
                    /* A_VAR reads ignore op; the shared writability
                     * predicate observes it before any update. */
                    if(n){
                        ast[n].site=tok[k].offset;
                        if(v->mode==VAR_READONLY)ast[n].op=T_CONST;
                    }
                }
            }
        }
    }else {fail(tok[pos].offset,"unsupported or missing expression");return 0;}
    while(!errmsg&&take('.')){
        const U32 name=pos;
        if(!take(T_ID)){fail(tok[name].offset,"expected pair member name");return 0;}
        if(!agg(ast[n].ty)){fail(tok[name].offset,"member access requires a pair");return 0;}
        const Pair*p=&pair[ast[n].ty-TY_PAIR];
        U32 which=names(name,p->field[0])?0:names(name,p->field[1])?1:2;
        if(which>1){fail(tok[name].offset,"unknown pair member");return 0;}
        n=op_ast(A_MEMBER,0,p->scalar[which],n,0,0);ast[n].value=which*4u;
    }
    const U32 post=cur();
    if(post==T_INC||post==T_DEC){
        const U32 k=pos++;
        const int update_root=context==FOR_UPDATE_ROOT;
        const int bare_post=(statement_root||update_root)&&kind==T_ID&&post==T_INC&&!errmsg&&n&&
                            ast[n].kind==A_VAR&&!ast[n].op;
        if(statement_root&&bare_post&&plain_char_param(x,ast[n].value)&&(cur()==','||cur()==';'))
            return byte_step(n,0);
        if(!writable(n)||agg(ast[n].ty)){fail(tok[k].offset,"increment needs a writable scalar lvalue");return 0;}
        if(bare_post&&ast[n].ty==TY_ULONG&&ast[n].value>=x->f->nparam){
            const U32 tail=cur();
            /* The for list owns its delimiters. A preceding comma in
             * an ordinary statement still denotes the old char-step list.
             * Reuse the bound home; never compute the discarded old value.
             * LOWER-BOUND.md, Discarded unsigned-long for updates. */
            if(update_root?(tail==')'||tail==','):(tail==';'&&k>=2u&&tok[k-2].kind!=','))
                return byte_step(n,STEP_ULONG_INC);
        }
        integer_scalar(n);
        n=operator_ast(A_CHANGE,post,ast[n].ty,n,0,0,k);ast[n].value=1;
    }
    return n;
}
static U32 char_byte(Build*x){
    if(tok[pos+1].kind==T_ID){
        /* Only a live ID licenses the second lookahead. Do not
         * take a prefix of *p++, *p[i], or another postfix form.
         * LOWER-BOUND.md, Plain-char reads and discarded increments. */
        const U32 tail=tok[pos+2].kind;
        if(tail!='('&&tail!='['&&tail!='.'&&tail!=T_INC&&tail!=T_DEC){
            const int slot=varno(x,pos+1);
            if(slot>=0&&plain_char_param(x,(U32)slot)){
                pos+=2;return leaf(A_CHAR_BYTE,TY_CHAR,(U32)slot);
            }
        }
    }
    fail(tok[pos].offset,"unsupported or missing expression");return 0;
}
static U32 char_view_argument(Build*x){
    const U32 at=pos;
    /* Test the whole argument before binding either name. A nonmatch
     * must still be parsed at the opening parenthesis, including its
     * original first diagnostic. LOWER-BOUND.md, Named char-view offsets. */
    if(tok[at+1].kind!=T_CONST||tok[at+2].kind!=T_CHAR||
       tok[at+3].kind!='*'||tok[at+4].kind!=')'||tok[at+5].kind!=T_ID)goto other;
    U32 end=at+6;
    const int offset=tok[end].kind=='+';
    if(offset){
        if(tok[end+1].kind!=T_ID)goto other;
        end+=2;
    }
    if(tok[end].kind!=','&&tok[end].kind!=')')goto other;
    const int base=varno(x,at+5);
    if(base<0||(U32)base<x->f->nparam||x->v[base].ty!=TY_PUCHAR||x->v[base].mode!=VAR_SCALAR)goto other;
    if(!offset){pos=end;return leaf(A_VAR,TY_PCONST_CHAR,(U32)base);}
    const int index=varno(x,end-1);
    if(index<0||x->v[index].ty!=TY_ULONG||
       (x->v[index].mode!=VAR_SCALAR&&x->v[index].mode!=VAR_READONLY))goto other;
    pos=end;
    /* Only two independent homes are needed. Reuse A_BYTE_OFFSET's
     * full-width index load and add from the base home; no cast IR.
     * An exhausted arena is a real failure, never a grammar retry. */
    const U32 idx=allocast(A_VAR);
    if(!idx)return 0;
    ast[idx].ty=TY_ULONG;ast[idx].value=(U32)index;
    const U32 n=allocast(A_BYTE_OFFSET);
    if(n){ast[n].ty=TY_PCONST_CHAR;ast[n].value=(U32)base;ast[n].ast1=idx;}
    return n;
other:
    return primary(x,NO_TYPE);
}
static U32 size_operand(Build *x,U32 site){
    const int alignment=tok[pos++].kind==T_ALIGNOF;
    const U32 operand=pos;
    U32 type=NO_TYPE;
    U64 extent=1;
    if(take('(')){
        const U32 hint=type_hint();
        if(hint!=NO_TYPE){
            type=type_using(x,TYPE_CAST,hint,0);
            /* For size alone a pointer type needs only its ABI width.
             * Keep this type-name grammar outside ordinary declarators. */
            while(take('*')){
                type=TY_PCONST_CHAR;
                while(take(T_CONST)){}
            }
            while(!errmsg&&take('[')){
                const U32 bound_site=pos;
                U64 bound;
                U32 bound_type;
                if(!integer_constant_expression(x,&bound,&bound_type,"expected constant array type bound"))return 0;
                need(']',"expected ] after array type bound");
                if(!bound||(!unsigned_integer(bound_type)&&(bound>>63))){
                    fail(tok[bound_site].offset,"array type bound must be positive");return 0;
                }
                if(bound>0x7fffffffffffffffULL/extent){
                    fail(tok[bound_site].offset,"array type exceeds the target object size");return 0;
                }
                extent*=bound;
            }
            need(')',"expected ) after type name");
        }else pos=operand;
    }
    if(type==NO_TYPE){
        if(alignment){fail(tok[operand].offset,"_Alignof requires a parenthesized type name");return 0;}
        ++unevaluated;
        const U32 child=unary(x);
        --unevaluated;
        if(errmsg||!child)return 0;
        type=ast[child].ty;
        if(type==TY_ARRAY){
            type=ast[child].ast1;extent=ast[child].value;
        }
    }
    if(errmsg)return 0;
    if(type==TY_VOID||(enum_type(type)&&!complete_enum(type))){
        fail(tok[site].offset,"size or alignment requires a complete object type");return 0;
    }
    const U32 width=object_bytes(type);
    if(extent>0x7fffffffffffffffULL/width){
        fail(tok[site].offset,"array type exceeds the target object size");return 0;
    }
    return integer_leaf(TY_ULONG,alignment?object_alignment(type):extent*width,tok[site].offset);
}
static U32 unary_in(Build*x,U32 context){
    if(++count_depth>EXPRESSION_PARSE_DEPTH){fail(tok[pos].offset,"expression nesting too deep");--count_depth;return 0;}
    const U32 site=pos;
    U32 k=cur(),n=0;
    if(k==T_SIZEOF||k==T_ALIGNOF)n=size_operand(x,site);
    else if(k=='+'||k=='-'||k=='!'||k=='~'||k==T_INC||k==T_DEC){
        const U32 operand=++pos;U32 a=unary(x);
        if(k==T_INC||k==T_DEC){
            integer_scalar(a);
            if(!writable(a))fail(tok[pos].offset,"increment needs a writable scalar lvalue");
            n=operator_ast(A_CHANGE,k,ast[a].ty,a,0,0,site);
        }else if(context==IF_CONDITION_ROOT&&k=='!'&&!errmsg&&a&&
                 pos==operand+1u&&cur()==')'&&ast[a].kind==A_VAR&&!ast[a].op&&
                 ast[a].ty==TY_PUCHAR&&ast[a].value>=x->f->nparam){
            /* The single resolved name is already live. Only the
             * closing if can consume this isolated leaf directly.
             * LOWER-BOUND.md, Closed mutable local null tests. */
            ast[a].op='!';n=a;
        }else{
            integer_scalar(a);
            if(k=='+'){
                /* The root is not shared. Keep its value carrier and
                 * mark its otherwise unused op if it was writable. */
                n=a;
                if(!errmsg&&narrow_integer(ast[a].ty))n=op_ast(A_CAST,0,promote(ast[a].ty),a,0,0);
                else if(!errmsg&&writable(n))ast[n].op='+';
            }else n=operator_ast(A_UNARY,k,k=='!'?TY_INT:promote(ast[a].ty),a,0,0,site);
        }
    }else if(k=='*')n=char_byte(x);
    else if(k=='&'&&context==TY_PULONG){
        const U32 start=pos++;
        /* The visible formal and closed tail authorize just one live
         * place lookup. No address operator in nested expressions.
         * LOWER-BOUND.md, Borrowed unsigned-long out parameters. */
        const int slot=plain_parameter_tail(pos)?copy_place(x,1,TY_ULONG):-1;
        if(slot<0)fail(tok[start].offset,"word out argument requires & of a mutable unsigned long local");
        else n=leaf(A_WORD_ADDRESS,TY_PULONG,(U32)slot);
    }else if(k==T_STRING){
        /* Only a complete argument with the visible exact formal can
         * decay the static array. Do not give it a general C value.
         * LOWER-BOUND.md, Direct ordinary string arguments. */
        const U32 end=tok[pos+1].kind;
        if(unevaluated){
            U32 count=1;
            do{
                const Tok *t=tok+pos++;
                const U32 close=t->offset+t->len-1;
                for(U32 i=t->offset+1;i<close;i++){
                    if(source[i]=='\\')++i;
                    ++count;
                }
            }while(cur()==T_STRING);
            n=leaf(A_ARRAY,TY_ARRAY,count);
            if(n)ast[n].ast1=TY_CHAR;
        }else if(context==TY_PCONST_CHAR&&(end==','||end==')'))n=leaf(A_STRING,TY_PCONST_CHAR,pos++);
        else fail(tok[pos].offset,outside_token);
    }else if(k=='('&&context==TY_PCONST_CHAR)n=char_view_argument(x);
    else n=primary(x,context);
    --count_depth;return n;
}
static U32 prec(U32 k){
    switch(k){
    case '=':case T_ADD_EQ:case T_SUB_EQ:case T_MUL_EQ:case T_DIV_EQ:case T_REM_EQ:
    case T_AND_EQ:case T_OR_EQ:case T_XOR_EQ:case T_SHL_EQ:case T_SHR_EQ:return 1;
    case '?':return 2;case T_LOG_OR:return 3;case T_LOG_AND:return 4;
    case '|':return 5;case '^':return 6;case '&':return 7;
    case T_EQ:case T_NE:return 8;
    case '<':case '>':case T_LE:case T_GE:return 9;
    case T_SHL:case T_SHR:return 10;
    case '+':case '-':return 11;
    case '*':case '/':case '%':return 12;
    default:return 0;
    }
}
static U64 binary_constant(const N *n,U64 a,U64 b);
static int integer_atom(const N *n){return n->kind==A_CONST||n->kind==A_CONST64;}
static U64 atom_value(const N *n){
    return integer_bits((n->kind==A_CONST64?(U64)n->ast1<<32:0u)|n->value,n->ty);
}
static U32 expression_in(Build*x,U32 min,U32 context){
    if(errmsg)return 0;
    if(++count_depth>EXPRESSION_PARSE_DEPTH){fail(tok[pos].offset,"expression nesting too deep");--count_depth;return 0;}
    U32 n=unary_in(x,context);
    while(!errmsg){
        U32 k=cur(),p=prec(k);if(!p||p<min)break;
        const U32 site=pos++;
        if(k=='?'){
            integer_scalar(n);
            U32 a=expression(x,1);need(':',"expected : in conditional");U32 b=expression(x,p);
            const U32 left=ast[a].ty,right=ast[b].ty;
            if(context==MUTABLE_INIT_ROOT&&!errmsg&&a&&b){
                const U32 zero=left==TY_PUCHAR?b:right==TY_PUCHAR?a:0;
                /* A_CONST carries only integer, character or enum
                 * atoms. At this closed root, EAX zero and a full
                 * pointer already share the old choice's RAX result.
                 * LOWER-BOUND.md, Closed mutable pointer choices. */
                if(zero&&ast[zero].kind==A_CONST&&!ast[zero].value&&cur()==';'){
                    n=op_ast(A_CHOICE,k,TY_PUCHAR,n,a,b);break;
                }
            }
            /* The selected value uses the common type of both
             * arms, not the width or signedness of the control.
             * LOWER-BOUND.md, Backward byte search and scalar operations. */
            integer_scalar(a);integer_scalar(b);
            n=operator_ast(A_CHOICE,k,errmsg?TY_INT:usual_integer_type(left,right),n,a,b,site);continue;
        }
        U32 b=expression(x,p+(p!=1));
        if(p==1){
            N *lhs=ast+n;
            const U32 ty=lhs->ty;
            if(k==T_ADD_EQ&&!errmsg&&n&&b&&ty==TY_PCONST_UCHAR&&
               lhs->kind==A_VAR&&!lhs->op&&
               ast[b].kind==A_CONST&&ast[b].ty<=TY_UINT&&ast[b].value-1u<127u){
                const U32 end=cur();
                const int formal=context==FOR_UPDATE_ROOT&&lhs->value<x->f->nparam&&(end==','||end==')');
                const int local=context==STATEMENT_ROOT&&(end==','||end==';')&&automatic_byte_cursor(x,lhs);
                /* Only a complete discarded root can update the
                 * private binding, not expose a writable pointer.
                 * LOWER-BOUND.md, Aligned byte cursors. */
                if(formal||local){n=byte_step(n,ast[b].value);break;}
            }
            if(k=='='&&context==STATEMENT_ROOT&&!errmsg&&n&&b&&ty==TY_PUCHAR&&
               ast[b].ty==ty&&lhs->kind==A_VAR&&!lhs->op&&lhs->value>=x->f->nparam&&
               cur()==';'&&site>=2u&&tok[site-1].kind==T_ID&&tok[site-2].kind!=','){
                /* The resolved leaf is live. Its ID ends a bare target;
                 * a preceding comma means the old char-step item. Reuse
                 * this unattached row without making an assignment value.
                 * LOWER-BOUND.md, Discarded mutable byte local rebinding. */
                lhs->kind=A_MUTABLE_ASSIGN;lhs->ty=TY_VOID;lhs->ast1=b;break;
            }
            if(!writable(n))fail(tok[pos].offset,"assignment needs a writable lvalue");
            if(agg(ty)&&k!='=')fail(tok[pos].offset,"compound assignment only for integers");
            matches(b,ty);
            if(k!='=')integer_scalar(n);
            const int shift=k==T_SHL_EQ||k==T_SHR_EQ;
            const U32 common=k=='='||errmsg?ty:shift?promote(ty):usual_integer_type(ty,ast[b].ty);
            n=operator_ast(A_ASSIGN,k,ty,n,b,0,site);
            if(n)ast[n].value=common;
        }else{
            const U32 left=ast[n].ty,right=ast[b].ty;
            if(k=='-'&&!errmsg&&n&&b&&left==TY_PCONST_UCHAR&&right==TY_PCONST_UCHAR&&
               (automatic_byte_cursor(x,ast+n)||automatic_byte_cursor(x,ast+b))){
                /* Byte stride is one. In one live allocation the
                 * full address delta is the signed LP64 difference.
                 * LOWER-BOUND.md, Aligned byte cursors. */
                n=op_ast(A_BINARY,k,TY_LONG,n,b,0);
                if(n)ast[n].value=TY_LONG; /* subtraction carrier, not integer conversions of pointer types */
                continue;
            }
            if(!errmsg&&n&&b&&k=='+'&&left==context&&(right==TY_UINT||right==TY_LONG)&&
               (context==TY_PCONST_UCHAR||context==TY_PUCHAR)&&
               ast[n].kind==A_VAR&&ast[n].value<x->f->nparam){
                const U32 end=cur();
                if(end==','||end==')'){
                    /* Only the root of this direct argument can
                     * keep an address. Its unattached variable node
                     * already holds the exact home and nominal type.
                     * LOWER-BOUND.md, Borrowed byte offsets at calls. */
                    ast[n].kind=A_BYTE_OFFSET;ast[n].ast1=b;break;
                }
            }
            integer_scalar(n);integer_scalar(b);
            if(p==10){
                /* Independently promoted operands. The count's type
                 * never participates in choosing the shifted type. */
                n=operator_ast(A_BINARY,k,promote(left),n,b,0,site);
            }else if(p==3||p==4){
                n=operator_ast(A_BINARY,k,TY_INT,n,b,0,site);
            }else{
                const U32 common=errmsg?TY_INT:usual_integer_type(left,right);
                /* Pure bitwise constants have no arithmetic errors in
                 * a dead branch. Retain one node for formerly flat enum
                 * chains even when the source exceeds the tree capacity. */
                if(!errmsg&&const_context&&(k=='|'||k=='&'||k=='^')&&
                   integer_atom(ast+n)&&integer_atom(ast+b)){
                    const N op={.op=k,.value=common};
                    const U64 v=binary_constant(&op,atom_value(ast+n),atom_value(ast+b));
                    na=n-1;
                    n=integer_leaf(common,v,tok[site].offset);
                    continue;
                }
                n=operator_ast(A_BINARY,k,p==8||p==9?TY_INT:common,n,b,0,site);
                if(n)ast[n].value=common;
            }
        }
    }
    --count_depth;return n;
}


/* Required constant contexts use the already typed expression tree.
 * Dead operands still have to be integer constant expressions, but
 * are never evaluated for arithmetic errors. All arithmetic here uses
 * unsigned host values and checks the target's signed range. */
static U64 shift_constant(const N *n,U64 left,U64 count){
    const U32 type=n->ty,width=integer_width(type);
    if(count>=width){fail(ast[n->ast2].site,"constant shift count is outside the left operand width");return 0;}
    if(n->op==T_SHL){
        if(!unsigned_integer(type)&&(left>>63||left>(integer_mask(type)>>1)>>count)){
            fail(ast[n->ast1].site,"signed constant shift is outside the result type");return 0;
        }
        return integer_bits(left<<count,type);
    }
    U64 value=left>>count;
    if(count&&!unsigned_integer(type)&&(left>>63))value|=~0ull<<(64u-count);
    return integer_bits(value,type);
}
static U64 constant_overflow(const N *n){
    fail(n->site,"signed integer overflow in constant expression");
    return 0;
}
static U64 binary_constant(const N *n,U64 a,U64 b){
    if(n->op==T_SHL||n->op==T_SHR)return shift_constant(n,a,b);
    const U32 type=n->value;
    const int sign=!unsigned_integer(type);
    a=integer_bits(a,type);b=integer_bits(b,type);
    const U64 high=1ull<<63;
    const U64 comparison=sign?high:0u;
    switch(n->op){
    case T_EQ:return a==b;
    case T_NE:return a!=b;
    case '<':return (a^comparison)<(b^comparison);
    case '>':return (a^comparison)>(b^comparison);
    case T_LE:return (a^comparison)<=(b^comparison);
    case T_GE:return (a^comparison)>=(b^comparison);
    case '&':return a&b;
    case '|':return a|b;
    case '^':return a^b;
    case '+':case '-':{
        const int subtract=n->op=='-';
        const U64 result=integer_bits(subtract?a-b:a+b,type);
        const U64 overflow=(subtract?a^b:a^~b)&(a^result);
        return sign&&(overflow&high)?constant_overflow(n):result;
    }
    case '*':case '/':case '%':{
        const U64 min=(integer_mask(type)>>1)+1;
        const int neg_a=sign&&(a&high),neg_b=sign&&(b&high);
        const U64 x=neg_a?0ull-a:a,y=neg_b?0ull-b:b;
        if(n->op=='*'){
            if(sign&&y&&x>(min-((neg_a^neg_b)==0))/y)return constant_overflow(n);
            return integer_bits(neg_a^neg_b?0ull-x*y:x*y,type);
        }
        if(!y){fail(n->site,"division by zero in constant expression");return 0;}
        if(sign&&x==min&&neg_a&&b==~0ull)return constant_overflow(n);
        if(n->op=='%')return integer_bits(neg_a?0ull-x%y:x%y,type);
        return integer_bits(neg_a^neg_b?0ull-x/y:x/y,type);
    }
    default:fail(n->site,"unsupported operator in constant expression");return 0;
    }
}
static U64 unary_constant(const N *n,U64 value){
    if(n->op=='!')return value==0;
    if(n->op=='~')return integer_bits(~value,n->ty);
    if(!unsigned_integer(n->ty)&&value==~(integer_mask(n->ty)>>1))return constant_overflow(n);
    return integer_bits(0ull-value,n->ty);
}
typedef struct { U64 left; U32 id; U8 phase,live,select_left; } ConstantFrame;
_Static_assert(sizeof(ConstantFrame)<=16,"constant evaluation path fits the compiler stack");

/* A long flat expression creates a deep left spine. Walk the typed
 * tree with one path bounded by the number of nodes in this expression. */
static U64 evaluate_constant(U32 root,U32 count,const char *required){
    if(!root||errmsg)return 0;
    ConstantFrame path[count];
    U32 depth=1;
    U64 result=0;
    path[0]=(ConstantFrame){.id=root,.live=1};
    while(depth&&!errmsg){
        ConstantFrame *const frame=path+depth-1;
        const N *const n=ast+frame->id;
        const int live=frame->live;
        int demand=live;
        U32 child=0;
        if(!value_integer(n->ty)){
            fail(n->kind==A_CALL?n->op:n->site,required);break;
        }
        switch(n->kind){
        case A_CONST:case A_CONST64:
            result=live?atom_value(n):0;
            break;
        case A_CAST:case A_WIDTH_CAST:case A_UNARY:
            if(!frame->phase){
                frame->phase=1;child=n->ast1;
            }else result=!live?0:n->kind==A_UNARY?unary_constant(n,result):integer_bits(result,n->ty);
            break;
        case A_CHOICE:
            if(!frame->phase){
                frame->phase=1;child=n->ast1;
            }else if(frame->phase==1){
                frame->phase=2;frame->select_left=result!=0;
                child=n->ast2;demand=live&&frame->select_left;
            }else if(frame->phase==2){
                frame->phase=3;frame->left=result;
                child=n->ast3;demand=live&&!frame->select_left;
            }else result=live?integer_bits(frame->select_left?frame->left:result,n->ty):0;
            break;
        case A_BINARY:
            if(!frame->phase){
                frame->phase=1;child=n->ast1;
            }else if(frame->phase==1){
                frame->phase=2;frame->left=result;
                child=n->ast2;
                if(n->op==T_LOG_AND)demand=live&&result;
                else if(n->op==T_LOG_OR)demand=live&&!result;
            }else if(!live)result=0;
            else if(n->op==T_LOG_AND)result=frame->left&&result;
            else if(n->op==T_LOG_OR)result=frame->left||result;
            else result=binary_constant(n,frame->left,result);
            break;
        default:fail(n->kind==A_CALL?n->op:n->site,required);break;
        }
        if(!child){--depth;continue;}
        if(depth==count){fail(n->site,"invalid constant expression tree");break;}
        path[depth++]=(ConstantFrame){.id=child,.live=(U8)demand};
    }
    return result;
}
static int integer_constant_expression(Build *x,U64 *value,U32 *type,const char *required){
    const U32 mark=na;
    ++const_context;
    const U32 n=expression(x,2);
    --const_context;
    const U64 bits=evaluate_constant(n,na-mark,required);
    if(type)*type=ast[n].ty;
    *value=bits;
    na=mark;
    return !errmsg;
}
static U32 enum_specifier(Build *x){
    const U32 start=pos++;
    const U32 tag=cur()==T_ID?pos++:0;
    if(!take('{')){
        const U32 type=tag?tag_type(tag):NO_TYPE;
        if(!complete_enum(type))fail(tok[tag?tag:start].offset,"expected a complete enum type");
        return errmsg?TY_INT:type;
    }
    const U32 scope=x?x->tag_scope:0;
    U32 type=NO_TYPE;
    if(tag){
        for(U32 i=scope;i<ntags;i++)if(names(tag,tags[i].name)){
            fail(tok[tag].offset,"enum tag conflicts with an existing tag");return TY_INT;
        }
        if(ntags==LIM_TAGS){fail(tok[tag].offset,"too many file-scope tags");return TY_INT;}
        if(nenum_types==LIM_ENUM_TYPES){fail(tok[tag].offset,"too many live enum types");return TY_INT;}
        /* Register the tag at its declaration point. C17 permits
         * a tag-only enum specifier after the type is complete. */
        type=TY_ENUM+nenum_types;
        enum_rep[nenum_types++]=TY_VOID;
        tags[ntags++]=(Tag){tag,type};
    }
    U32 previous=0,negative=0;
    int first=1;
    do{
        const U32 name=need(T_ID,"expected enumerator name");
        if(errmsg)return TY_INT;
        U32 bits;
        if(take('=')){
            const U32 expr=pos;
            U64 value;
            U32 type;
            if(!integer_constant_expression(x,&value,&type,"expected integer constant expression for enumerator"))
                return TY_INT;
            bits=(U32)value;
            if((unsigned_integer(type)&&value>0x7fffffffu)||integer_bits(bits,TY_INT)!=value){
                fail(tok[expr].offset,"enumerator value is outside int");return TY_INT;
            }
        }else{
            if(!first&&previous==0x7fffffffu){
                fail(tok[name].offset,"implicit enumerator overflows int");return TY_INT;
            }
            bits=first?0:previous+1u;
        }
        U32 bucket=0;
        if(x){
            if(!unshadowed(name)||!bind_local(x,name,x->name_scope))return TY_INT;
        }else{
            const Enumerator *existing;
            bucket=enum_slot(name,&existing);
            if(existing||alias_type(name)!=NO_TYPE||findfn(name)>=0||finddata(name)>=0){
                fail(tok[name].offset,"enumerator conflicts with an ordinary declaration");return TY_INT;
            }
            if(nenum==LIM_ENUM){fail(tok[name].offset,"too many enumerators");return TY_INT;}
        }
        if(x){
            const U32 index=x->vn++;
            x->v[index]=(Var){.name=name,.ty=TY_INT,.mode=VAR_ENUM,.offset=bits};
            index_local(x,index);
        }
        else{
            enumerators[nenum]=(Enumerator){name,bits,bucket};
            enum_indices[bucket]=(U16)++nenum;
        }
        negative|=bits>>31;
        previous=bits;first=0;
    }while(take(',')&&cur()!='}');
    need('}',"expected } after enum constants");
    if(errmsg)return TY_INT;
    /* GCC's x86-64 C17 profile uses int for a negative enumerator and
     * unsigned int otherwise. The enumerator constants always have int. */
    const U32 rep=negative?TY_INT:TY_UINT;
    if(type==NO_TYPE){
        if(cur()==';')return rep; /* an anonymous list without a declarator */
        if(nenum_types==LIM_ENUM_TYPES){fail(tok[start].offset,"too many live enum types");return TY_INT;}
        type=TY_ENUM+nenum_types++;
    }
    enum_rep[type-TY_ENUM]=(U8)rep;
    return type;
}
static void static_assertion(Build *x){
    const U32 at=pos++;
    need('(',"expected ( after _Static_assert");
    U64 value;
    if(!integer_constant_expression(x,&value,0,"expected integer constant expression in static assertion"))return;
    need(',',"expected , after static assertion expression");
    need(T_STRING,"expected static assertion message");
    while(take(T_STRING)){}
    need(')',"expected ) after static assertion");
    need(';',"expected ; after static assertion");
    if(!value)fail(tok[at].offset,"static assertion failed");
}

/* Machine bytes emitted here are target x86-64, not compiler-host instructions.
 * Temporaries are words on the run-time stack, counted separately from fixed
 * frame bytes. Scalars use EAX or RAX by width; RDX is an lvalue address. */
enum { REF_LOCAL_CALL=0, REF_STATIC_DATA=1, REL_PC32_LITERAL=2, REL_PLT32=4, REL_GOTPCREL=9 };
typedef struct {U32 address,index,kind;} Rel;
static Rel rel[LIM_RELOC];
static U32 nr,local_tail,literal_head;
static void le16(Buf*b,U32 a){put(b,a);put(b,a>>8);}
static void le32(Buf*b,U32 a){le16(b,a);le16(b,a>>16);}
static void le64(Buf*b,U64 a){le32(b,(U32)a);le32(b,(U32)(a>>32));}
static void op2(Buf*b,U32 a,U32 c){put(b,a);put(b,c);}
static void op3(Buf*b,U32 a,U32 c,U32 d){put(b,a);put(b,c);put(b,d);}
static void op4(Buf*b,U32 a,U32 c,U32 d,U32 e){op3(b,a,c,d);put(b,e);}
static void word_op(Buf*b,U32 opcode,U32 operands,int wide){
    if(wide)put(b,0x48);
    op2(b,opcode,operands);
}
static U32 read32(const U8*p){return (U32)p[0]|(U32)p[1]<<8|(U32)p[2]<<16|(U32)p[3]<<24;}
static void patch32(Buf*b,U32 where,U32 a){
    if(errmsg)return;
    if(where>b->n||b->n-where<4u){fail(0,"invalid internal patch");return;}
    for(U32 i=0;i<4;i++)b->p[where+i]=(U8)(a>>(8u*i));
}
static void align(Buf*b,U32 a){while(!errmsg&&b->n%a)put(b,0);}
static U32 hole(Buf*b){U32 at=b->n;le32(b,0);return at;}
static void branch_to(Buf*b,U32 at,U32 target){patch32(b,at,target-(at+4u));}
static U32 jump(Buf*b){put(b,0xe9);return hole(b);}
/* Truth observes the operand's own width, not a common arithmetic type. */
static void test_zero(Buf*b,U32 ty){
    word_op(b,0x85,0xc0,wide_integer(ty));
}
static U32 jump_flags(Buf*b,U32 opcode){
    op2(b,0x0f,opcode);return hole(b);
}
static U32 jump_if(Buf*b,U32 opcode,U32 ty){
    test_zero(b,ty);return jump_flags(b,opcode);
}
static void imm(Buf*b,U32 k){put(b,0xb8);le32(b,k);}
static void push(Build*x,Buf*b,U32 r){put(b,0x50+r);++x->sp;}
static void pop(Build*x,Buf*b,U32 r){
    if(r>=8u)put(b,0x41);
    put(b,0x58+(r&7u));
    if(!x->sp)fail(0,"unbalanced internal stack");else --x->sp;
}
/* Loads and stores observe the declared width. Narrow value loads
 * extend into EAX, and byte register stores select the low registers
 * rather than the legacy high-byte encodings. */
static void scalar_store(Buf*b,U32 r,U32 operand,U32 width){
    if(width==2u)put(b,0x66);
    if(width==8u||r>=8u||(width==1u&&r>=4u))
        put(b,0x40u|(width==8u?8u:0u)|(r>=8u?4u:0u));
    op2(b,width==1u?0x88:0x89,operand|((r&7u)<<3));
}
static void accumulator_load(Buf*b,U32 operand,U32 width,int sign){
    if(width<4u){op3(b,0x0f,0xb5u+width+(sign?8u:0u),operand);return;}
    if(width==8u||sign)put(b,0x48);
    op2(b,sign?0x63:0x8b,operand);
}
/* Parameter homes come first. The signed short displacement
 * bound applies only to the already checked parameter slots.
 * LOWER-BOUND.md, Sequenced for updates and borrowed steps. */
_Static_assert(LIM_ARGS*8u<=128u,"parameter homes fit a signed byte displacement");
static void frame_store(Buf*b,U32 r,U32 disp,U32 width){
    scalar_store(b,r,0x85,width);le32(b,disp);
}
static void frame_load(Buf*b,U32 disp,U32 width,int sign){
    accumulator_load(b,0x85,width,sign);le32(b,disp);
}
static U32 abi_reg(U32 i){static const U8 regs[]={7,6,2,1,8,9};return regs[i];}
static void boolcc(Buf*b,U32 k){op3(b,0x0f,k,0xc0);op3(b,0x0f,0xb6,0xc0);}
static void end_function(Buf*b){op2(b,0xc9,0xc3);} /* leave; ret */
static U32 compound(U32 k){
    switch(k){
    case T_ADD_EQ:return '+';case T_SUB_EQ:return '-';case T_MUL_EQ:return '*';
    case T_DIV_EQ:return '/';case T_REM_EQ:return '%';case T_AND_EQ:return '&';
    case T_OR_EQ:return '|';case T_XOR_EQ:return '^';case T_SHL_EQ:return T_SHL;
    case T_SHR_EQ:return T_SHR;default:return 0;
    }
}
static U32 shift_operand(U32 k,int uns){return k==T_SHL?0xe0:uns?0xe8:0xf8;}
/* Input ECX/EAX or RCX/RAX. A wide value result is RAX; a
 * comparison always yields EAX. Preserves an already spilled lvalue. */
static void binop(Buf*b,U32 k,int uns,int wide){
    U32 condition=0;
    switch(k){
    case '+':word_op(b,0x01,0xc8,wide);return;
    case '-':word_op(b,0x29,0xc1,wide);word_op(b,0x89,0xc8,wide);return;
    case '*':
        if(wide)put(b,0x48); /* only the low word is observed, for either sign */
        op3(b,0x0f,0xaf,0xc1);return;
    case '&':word_op(b,0x21,0xc8,wide);return;
    case '|':word_op(b,0x09,0xc8,wide);return;
    case '^':word_op(b,0x31,0xc8,wide);return;
    case '/':case '%':
        if(wide)op2(b,0x48,0x91); /* dividend -> rax, divisor -> rcx */
        else{
            op3(b,0x41,0x89,0xc0); /* divisor -> r8d */
            op2(b,0x89,0xc8); /* dividend -> eax */
        }
        if(uns)op2(b,0x31,0xd2); /* zero entire rdx */
        else{
            if(wide)put(b,0x48);
            put(b,0x99); /* cqo or cdq */
        }
        op3(b,wide?0x48:0x41,0xf7,(uns?0xf0:0xf8)+(wide?1u:0u));
        if(k=='%')word_op(b,0x89,0xd0,wide);
        return;
    case T_SHL:case T_SHR:
        if(wide)put(b,0x48);
        put(b,0x91); /* exchange at left width, so CL is shift count */
        word_op(b,0xd3,shift_operand(k,uns),wide);return;
    case T_EQ:condition=0x94;break;
    case T_NE:condition=0x95;break;
    case '<':condition=uns?0x92:0x9c;break;
    case '>':condition=uns?0x97:0x9f;break;
    case T_LE:condition=uns?0x96:0x9e;break;
    case T_GE:condition=uns?0x93:0x9d;break;
    default:fail(0,"invalid internal binary operation");return;
    }
    word_op(b,0x39,0xc1,wide);boolcc(b,condition);
}
static void emit(Build*,Buf*,U32,U32);
static void call(Build*,Buf*,const N*,U32);

static void canonical_narrow(Buf *b,U32 ty){
    accumulator_load(b,0xc0,object_bytes(ty),!unsigned_integer(ty));
}
static void project_integer(Buf *b,U32 from,U32 to,int want_value){
    if(from==to)return;
    if(to==TY_BOOL){
        test_zero(b,from);boolcc(b,0x95);
    }else if(want_value&&narrow_integer(to))canonical_narrow(b,to);
    else if(want_value&&wide_integer(from)&&!wide_integer(to))op2(b,0x89,0xc0);
}
/* A store or a fixed call slot uses only the low bits of a narrow
 * argument. A value used inside another expression is canonical EAX
 * (or RAX for a wide integer). _Bool uses truth of the entire source. */
static void emit_as(Build*x,Buf*b,U32 id,U32 to,U32 depth,int want_value){
    if(errmsg)return;
    if(!id||depth>LIM_DEPTH){emit(x,b,id,depth);return;}
    const N*n=ast+id;
    const U32 from=n->ty;
    if(!value_integer(from)||!value_integer(to)){
        emit(x,b,id,depth);return;
    }
    if(!want_value&&from==to&&narrow_integer(to)&&n->kind==A_CALL){
        call(x,b,n,depth);return;
    }
    const int widen=wide_integer(to)&&!wide_integer(from);
    const int narrow=wide_integer(from)&&!wide_integer(to)&&to!=TY_BOOL;
    if(((widen&&!narrow_integer(from))||narrow)&&n->kind==A_VAR){
        frame_load(b,x->v[n->value].offset,4,widen&&!unsigned_integer(from));
        if(want_value&&narrow_integer(to))canonical_narrow(b,to);
        return;
    }
    if(widen&&n->kind==A_CONST){
        if(!unsigned_integer(from)&&(n->value>>31)){
            op3(b,0x48,0xc7,0xc0);le32(b,n->value);
        }else imm(b,n->value);
        return;
    }
    if(narrow&&n->kind==A_CONST64){
        imm(b,n->value);
        if(want_value&&narrow_integer(to))canonical_narrow(b,to);
        return;
    }
    emit(x,b,id,depth);
    if(errmsg)return;
    if(widen){
        if(!unsigned_integer(from))op3(b,0x48,0x63,0xc0); /* movsxd rax,eax */
        else if(!narrow_integer(from)&&!establishes_eax(n)&&
                !(n->kind==A_ASSIGN&&n->op=='='&&wide_integer(ast[n->ast2].ty)))
            op2(b,0x89,0xc0);
    }else{
        const int canonical=want_value&&!(narrow&&n->kind==A_CONST&&!narrow_integer(to));
        project_integer(b,from,to,canonical);
    }
}
static void emit_ref(Buf*b,U32 index,U32 kind){
    /* Outgoing rows grow from the front, private CALL fixes from the
     * back. Share the old cap and never compact retained rows.
     * LOWER-BOUND.md, File-scope static inline definitions. */
    if(nr>=local_tail){fail(tok[pos].offset,"text relocation capacity exceeded");return;}
    const Rel row={b->n,index,kind};
    if(kind==REF_LOCAL_CALL)rel[--local_tail]=row;
    else rel[nr++]=row;
    le32(b,0);
}
static void literal_address(Buf*b,U32 index){
    if(b->cap-b->n<7u){fail(0,"module exceeds output capacity");return;}
    op3(b,0x48,0x8d,0x05); /* lea rax,[rip+disp32] */
    emit_ref(b,index,REL_PC32_LITERAL);
    if(errmsg)return;
    /* Each argument occurrence is emitted once. Its borrowed token
     * threads the live sites; there is no other payload or index
     * buffer. LOWER-BOUND.md, Direct ordinary string arguments. */
    tok[index].value=literal_head;
    literal_head=index;
}
static void frame_address(Buf*b,U32 reg,U32 offset){
    op3(b,0x48,0x8d,0x85|(reg<<3));le32(b,offset); /* LEA reg,[rbp+disp32] */
}
static void address(Build*x,Buf*b,U32 id,U32 depth){
    const N*n=&ast[id];
    if(n->kind==A_MEMBER){
        address(x,b,n->ast1,depth+1);
        if(n->value){op4(b,0x48,0x83,0xc2,n->value);}
        return;
    }
    if(n->kind==A_DATA){
        Data *d=data+n->value;
        if(local_data(d)){
            op3(b,0x48,0x8d,0x15); /* lea rdx,[rip+disp32] in this object */
            emit_ref(b,n->value,REF_STATIC_DATA);
        }else{
            op3(b,0x48,0x8b,0x15); /* mov rdx,[rip+disp32] to obtain global address */
            emit_ref(b,n->value,REL_GOTPCREL);d->used=1;
        }
        return;
    }
    const Var*v=&x->v[n->value];
    if(n->kind==A_INDEX){
        const U32 width=object_bytes(v->ty);
        const U32 scale=width==8u?3u:width==4u?2u:width==2u?1u:0u;
        emit(x,b,n->ast1,depth+1);op4(b,0x48,0x8d,0x94,0x05|(scale<<6));
        le32(b,v->offset); /* lea rdx,[rbp+rax*width+disp32] */
    }else frame_address(b,2,v->offset);
}
/* AMD64 integer stack calls use eight-byte slots. Reserve once, evaluate
 * in the established order, and pop the register slots. A narrow result
 * forwarded as the same type needs only the specified low bits, even
 * when this carrier reserves a whole slot. */
static void call_stack(Build*x,Buf*b,U32 words,int reserve){
    if(!words)return;
    U32 n=8u*words;
    op2(b,0x48,n<=127u?0x83:0x81);put(b,reserve?0xec:0xc4);
    if(n<=127u)put(b,n);else le32(b,n);
    if(reserve)x->sp+=words;
    else if(x->sp>=words)x->sp-=words;
    else fail(0,"unbalanced outgoing call frame");
}
static void call(Build*x,Buf*b,const N*n,U32 depth){
    U32 borrowed_types[3];
    const int borrowed=n->kind==A_CALLBACK;
    const U32 *types;
    if(borrowed){
        callback_parameters(x->v[n->value].ty,borrowed_types);
        types=borrowed_types;
    }else types=fn[n->value].pty;
    const U32 saved=x->sp;
    const U32 in_reg=n->narg<ABI_REG_ARGS?n->narg:ABI_REG_ARGS;
    const U32 on_stack=n->narg-in_reg;
    const U32 pad=(saved+on_stack)&1u;
    call_stack(x,b,n->narg+pad,1);
    for(U32 i=0;i<n->narg;i++){
        emit_as(x,b,n->args[i],types[i],depth+1,0);
        if(i==0)op4(b,0x48,0x89,0x04,0x24);  /* mov [rsp],rax */
        else{op4(b,0x48,0x89,0x44,0x24);put(b,8u*i);}
    }
    for(U32 i=0;i<in_reg;i++)pop(x,b,abi_reg(i));
    if(borrowed){
        /* Each of at most 16 aligned formal homes adds at most 8
         * bytes to its prefix's 8*i bound. The private home cannot
         * change during argument calls. One m64 read/transfer, no
         * relocation. LOWER-BOUND.md, Borrowed typed callback calls. */
        op3(b,0xff,0x55,x->v[n->value].offset); /* call [rbp+disp8] */
    }else{
        put(b,0xe8);
        emit_ref(b,n->value,fn[n->value].definition==FN_LOCAL_DEF?REF_LOCAL_CALL:REL_PLT32);
        fn[n->value].used=1;
    }
    call_stack(x,b,on_stack+pad,0);
    if(x->sp!=saved)fail(0,"incorrect outgoing call frame");
}
static void emit(Build*x,Buf*b,U32 id,U32 depth){
    if(errmsg)return;
    if(!id||depth>LIM_DEPTH){fail(tok[pos].offset,"empty or too deep expression");return;}
    const N*n=&ast[id];const U32 a=n->ast1,c=n->ast2,k=n->op;
    switch(n->kind){
    case A_CONST:imm(b,n->value);return;
    case A_STRING:literal_address(b,n->value);return;
    case A_CONST64:
        if(a==0xffffffffu&&(n->value>>31)){
            op3(b,0x48,0xc7,0xc0);le32(b,n->value);
        }else{
            op2(b,0x48,0xb8);le64(b,(U64)a<<32|n->value);
        }
        return;
    case A_CAST:emit(x,b,a,depth);return; /* representation-preserving view */
    case A_WIDTH_CAST:
        /* Interpret the child at its own type, exactly once. A
         * cross-width chain must retain each intermediate value.
         * LOWER-BOUND.md, Explicit integer width casts. */
        emit_as(x,b,a,n->ty,depth,1);return;
    case A_VAR:
        frame_load(b,x->v[n->value].offset,object_bytes(n->ty),
                   narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        return;
    case A_WORD_ADDRESS:
        /* Direct RAX address; this does not read the local's bytes. */
        frame_address(b,0,x->v[n->value].offset);return;
    case A_MEMBER:
        if(ast[a].kind==A_VAR){address(x,b,id,depth);op2(b,0x8b,0x02);}
        else{
            emit(x,b,a,depth+1);
            if(n->value)op4(b,0x48,0xc1,0xe8,32);
            else op2(b,0x89,0xc0);
        }
        return;
    case A_PAIR:
        emit(x,b,a,depth+1);op2(b,0x89,0xc0);push(x,b,0);
        emit(x,b,c,depth+1);op4(b,0x48,0xc1,0xe0,32);
        pop(x,b,1);op3(b,0x48,0x09,0xc8);return;
    case A_DATA:
        if(local_data(data+n->value)){
            accumulator_load(b,0x05,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
            emit_ref(b,n->value,REF_STATIC_DATA);return;
        }
        /* fall through */
    case A_INDEX:
        address(x,b,id,depth);
        accumulator_load(b,0x02,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        return;
    case A_CHAR_BYTE:
        /* One full home load, then one signed byte into EAX.
         * No wider read or unsigned byte range assumption.
         * LOWER-BOUND.md, Plain-char reads and discarded increments. */
        op4(b,0x48,0x8b,0x45,x->v[n->value].offset);
        op3(b,0x0f,0xbe,0x00);return;
    case A_BYTE_INDEX:
        /* Canonicalize the unsigned index before addressing. Its
         * evaluation may call out, so load the base afterwards.
         * One byte operand, without an intermediate address.
         * LOWER-BOUND.md, Borrowed unsigned byte reads. */
        emit_as(x,b,a,TY_ULONG,depth+1,0);
        if(errmsg)return;
        op3(b,0x48,0x8b,0x95);le32(b,x->v[n->value].offset); /* mov rdx,[rbp+disp32] */
        op4(b,0x0f,0xb6,0x04,0x02); /* movzx eax,byte [rdx+rax] */
        return;
    case A_BYTE_OFFSET:
        /* Use the current full home after index evaluation.
         * Only a separate discarded for-update item may change
         * it; the private binding cannot escape into the index.
         * LOWER-BOUND.md, Borrowed byte offsets at calls. */
        emit_as(x,b,a,TY_ULONG,depth+1,0);
        if(!errmsg){op3(b,0x48,0x03,0x85);le32(b,x->v[n->value].offset);}
        return;
    case A_COPY_FIXED:fail(tok[c].offset,copy_discard);return;
    case A_CALL:case A_CALLBACK:
        call(x,b,n,depth);
        if(!errmsg&&narrow_integer(n->ty))canonical_narrow(b,n->ty);
        return;
    case A_CTZ:case A_CLZLL:case A_CTZLL:{
        const int leading=n->kind==A_CLZLL;
        const int full=n->kind!=A_CTZ;
        emit_as(x,b,a,full?TY_ULLONG:TY_UINT,depth+1,0);
        if(errmsg)return;
        /* On nonzero inputs, BSF at its input width returns a canonical int.
         * BSR64 returns an index m in [0,63] in full RAX, so XOR AL
         * changes only the low six bits to 63-m. No LZCNT or helper.
         * LOWER-BOUND.md, Aligned byte cursors and Backward byte search. */
        if(leading){op4(b,0x48,0x0f,0xbd,0xc0);op2(b,0x34,0x3f);}
        else{if(full)put(b,0x48);op3(b,0x0f,0xbc,0xc0);}
        return;
    }
    case A_UNARY:
        emit(x,b,a,depth+1);
        if(k=='!'){test_zero(b,ast[a].ty);boolcc(b,0x94);}
        else word_op(b,0xf7,k=='-'?0xd8:0xd0,wide_integer(n->ty));
        return;
    case A_CHOICE:{
        const int wide=wide_integer(n->ty);
        emit(x,b,a,depth+1);U32 otherwise=jump_if(b,0x84,ast[a].ty);
        /* Convert in each selected edge, not before the fork or
         * after losing the source type at the merge. Keep dword
         * joins unchanged. LOWER-BOUND.md, Backward byte search and scalar operations. */
        if(wide)emit_as(x,b,c,n->ty,depth+1,0);else emit(x,b,c,depth+1);
        U32 end=jump(b);
        branch_to(b,otherwise,b->n);
        if(wide)emit_as(x,b,n->ast3,n->ty,depth+1,0);else emit(x,b,n->ast3,depth+1);
        branch_to(b,end,b->n);return;
    }
    case A_BINARY:{
        const U32 common=n->value;
        const int shift=k==T_SHL||k==T_SHR;
        const int wide=wide_integer(shift?n->ty:common);
        const int reconcile=wide&&!shift;
        if(reconcile)emit_as(x,b,a,common,depth+1,0);else emit(x,b,a,depth+1);
        if(shift&&wide&&ast[c].kind==A_CONST&&ast[c].value<64u){
            /* A pure, in-range count needs neither CL nor an LHS spill.
             * Substitute it with RAX still holding the left value. */
            const U32 count=ast[c].value;
            if(!errmsg&&count){
                word_op(b,count==1u?0xd1:0xc1,shift_operand(k,unsigned_integer(n->ty)),1);
                if(count!=1u)put(b,count);
            }
            return;
        }
        if(k==T_LOG_AND||k==T_LOG_OR){
            U32 shorted=jump_if(b,k==T_LOG_AND?0x84:0x85,ast[a].ty);
            emit(x,b,c,depth+1);test_zero(b,ast[c].ty);boolcc(b,0x95);
            U32 end=jump(b);branch_to(b,shorted,b->n);imm(b,k==T_LOG_OR);
            branch_to(b,end,b->n);return;
        }
        push(x,b,0);
        if(reconcile)emit_as(x,b,c,common,depth+1,0);else emit(x,b,c,depth+1);
        if(wide&&k=='-'){
            /* RHS is RAX; LHS is the already-owned top temporary.
             * Subtract into that slot and pop the result, not a copy. */
            op4(b,0x48,0x29,0x04,0x24); /* sub [rsp],rax */
            pop(x,b,0);return;
        }
        pop(x,b,1);
        const U32 ty=shift?n->ty:common;
        binop(b,k,unsigned_integer(ty),wide);
        return;
    }
    case A_ASSIGN:{
        const U32 ty=n->ty,width=object_bytes(ty),common=n->value;
        address(x,b,a,depth);push(x,b,2);
        if(k=='=')emit_as(x,b,c,ty,depth+1,1);
        else{
            const U32 op=compound(k);
            const int wide=wide_integer(common);
            const int signed_load=!unsigned_integer(ty)&&(width<4u||(width==4u&&wide));
            accumulator_load(b,0x02,width,signed_load);
            if(wide&&width<4u&&signed_load)op3(b,0x48,0x63,0xc0);
            push(x,b,0);
            if(wide&&op!=T_SHL&&op!=T_SHR)emit_as(x,b,c,common,depth+1,0);
            else emit(x,b,c,depth+1);
            pop(x,b,1);
            binop(b,op,unsigned_integer(common),wide);
            project_integer(b,common,ty,1);
        }
        pop(x,b,2);
        scalar_store(b,0,0x02,width);
        return;
    }
    case A_CHANGE:{
        const U32 ty=n->ty,width=object_bytes(ty);
        const int wide=wide_integer(ty);
        address(x,b,a,depth);
        accumulator_load(b,0x02,width,narrow_integer(ty)&&!unsigned_integer(ty));
        if(n->value)word_op(b,0x89,0xc1,wide); /* postfix: save old value */
        word_op(b,0x83,k==T_INC?0xc0:0xe8,wide);put(b,1);
        project_integer(b,promote(ty),ty,1);
        scalar_store(b,0,0x02,width);
        if(n->value)word_op(b,0x89,0xc8,wide);
        return;
    }
    default:fail(0,"invalid internal expression");return;
    }
}

#define NO_PATCH 0xffffffffu
static void pend(Buf*b,U32 *head){
    U32 at=jump(b);patch32(b,at,*head);*head=at;
}
static void resolve(Buf*b,U32 head,U32 at){
    while(head!=NO_PATCH&&!errmsg){
        U32 next=read32(b->p+head);branch_to(b,head,at);head=next;
    }
}
static void decl_stmt(Build*x,Buf*b,U32 base,U32 hint,enum TypeUse use){
    int readonly=0,cursor=0;
    const U32 type_at=pos;
    if(hint==TYPE_KEYWORD&&use==TYPE_LOCAL_OBJECT&&take(T_CONST)){
        cursor=const_pointer(pos,POINTER_LOCAL)==TY_PCONST_UCHAR;
        if(!cursor)pos=type_at;
    }
    const U32 ty=cursor?TY_PCONST_UCHAR:type_using(x,use,hint,&readonly);
    if(errmsg||(tok[type_at].kind==T_ENUM&&take(';')))return;
    const int pointer_local=cursor||ty==TY_PUCHAR;
    if(readonly&&!value_integer(ty)){
        fail(tok[type_at].offset,"const local requires a scalar integer type");return;
    }
    do {
        U32 name=pos,count=0;
        if(!take(T_ID)){fail(tok[name].offset,"expected variable name");return;}
        if(errmsg||!unshadowed(name))return;
        if(take('[')){
            if(readonly){fail(tok[pos-1].offset,"const local arrays are outside subset");return;}
            const U32 len=pos;
            U64 extent;
            U32 extent_type;
            if(!integer_constant_expression(x,&extent,&extent_type,"expected constant array length"))return;
            if(!extent){fail(tok[len].offset,"zero-length arrays are not supported");return;}
            if(extent>2048u){fail(tok[len].offset,"automatic array frame exceeds capacity");return;}
            count=(U32)extent;
            need(']',"expected ] after array length");
        }
        /* Bind before parsing the initializer. Its one frame store
         * initializes the slot; expression writes still use writable. */
        U32 val=define(x,name,ty,count,base,readonly);
        if(take('=')){
            if(count){fail(tok[name].offset,"array initializers are not supported");return;}
            if(pointer_local){
                if(errmsg)return;
                /* The new slot hides any outer binding but cannot be
                 * read before its one exact initializer completes.
                 * LOWER-BOUND.md, Initialized mutable byte locals. */
                x->v[val].mode=VAR_POINTER_PENDING;
            }
            na=0;U32 n=agg(ty)&&cur()=='{'?pair_values(x,ty):
                expression_in(x,1,ty==TY_PUCHAR?MUTABLE_INIT_ROOT:NO_TYPE);
            if(pointer_local){
                if(n&&ast[n].ty!=ty)fail(tok[pos].offset,cursor?
                     "byte cursor requires a matching pointer initializer":"mutable byte local requires a matching pointer initializer");
                need(';',cursor?"expected ; after byte cursor declaration":"expected ; after mutable byte pointer declaration");
                if(errmsg)return;
            }else matches(n,ty);
            emit_as(x,b,n,ty,0,0);frame_store(b,0,x->v[val].offset,object_bytes(ty));
            if(pointer_local){if(!errmsg)x->v[val].mode=VAR_SCALAR;return;}
        }else if(readonly){
            fail(tok[name].offset,"const local requires an initializer");return;
        }
    }while(!errmsg&&take(','));
    need(';',"expected ; after declaration");
}
enum { BRANCH_NONNULL_HOME=0 };
/* subject is an integer type, or one home slot for the if-only sentinel. */
typedef struct {U32 subject,opcode;} BranchTest;
static BranchTest condition(Build*x,Buf*b,U32 context){
    na=0;const U32 n=expression_in(x,1,context);
    const N *v=&ast[n];
    if(context==IF_CONDITION_ROOT&&!errmsg&&n&&v->kind==A_VAR&&v->op=='!')
        return (BranchTest){v->value,BRANCH_NONNULL_HOME};
    integer_scalar(n);
    const int invert=v->kind==A_UNARY&&v->op=='!'&&wide_integer(ast[v->ast1].ty);
    const U32 operand=invert?v->ast1:n;
    /* The statement consumes only the false edge, not the Boolean:
     * (!x)==0 iff x!=0. Keep the operand at the unary child's depth. */
    emit(x,b,operand,(U32)invert);
    return (BranchTest){ast[operand].ty,invert?0x85u:0x84u};
}
static U32 skip_nonnull_home(Build*x,Buf*b,U32 slot){
    const U32 disp=x->v[slot].offset;
    const int compact=disp>=0u-128u;
    /* Compare the full initialized home, not the pointee. Only
     * nonnull takes the false edge of the branch-only negation. */
    op3(b,0x48,0x83,compact?0x7d:0xbd);
    if(compact)put(b,disp);else le32(b,disp);
    put(b,0);
    return jump_flags(b,0x85u);
}
static void emit_byte_step(Build*x,Buf*b,U32 slot,U32 stride){
    const U32 disp=x->v[slot].offset;
    /* One full home RMW; a formal INC is always compact, but the
     * discarded scalar home may be deeper. Branches set their flags.
     * LOWER-BOUND.md, Discarded unsigned-long increment. */
    const int increment=!stride||stride==STEP_ULONG_INC;
    const int compact=!stride||disp>=0u-128u;
    op3(b,0x48,increment?0xff:0x83,compact?0x45:0x85);
    if(compact)put(b,disp);else le32(b,disp);
    if(!increment)put(b,stride);
}
enum Discarded { DISCARD_STATEMENT, DISCARD_FOR_INIT, DISCARD_FOR_UPDATE };
static void expr_stmt(Build*x,Buf*b,enum Discarded mode){
    const int statement_end=mode==DISCARD_STATEMENT;
    const U32 root=statement_end?STATEMENT_ROOT:mode==DISCARD_FOR_UPDATE?FOR_UPDATE_ROOT:NO_TYPE;
    na=0;U32 n=expression_in(x,1,root);
    if(statement_end&&n&&ast[n].kind==A_MUTABLE_ASSIGN){
        const N *effect=ast+n;
        need(';',"expected ; after expression");
        if(errmsg)return;
        /* The fixed home does not need an address or spill across the
         * RHS. Keep the old value live until its exact result is in RAX.
         * LOWER-BOUND.md, Discarded mutable byte local rebinding. */
        emit_as(x,b,effect->ast1,TY_PUCHAR,1,0);
        if(!errmsg)frame_store(b,0,x->v[effect->value].offset,8u);
        return;
    }
    if(n&&ast[n].kind==A_BYTE_STEP){
        if(!statement_end){emit_byte_step(x,b,ast[n].value,ast[n].op);return;}
        if(ast[n].op==STEP_ULONG_INC){
            need(';',"expected ; after expression");
            if(!errmsg)emit_byte_step(x,b,ast[n].value,STEP_ULONG_INC);
            return;
        }
        if(ast[n].op){
            /* One leading automatic cursor step may precede only
             * one named automatic scalar assignment. Validate the
             * whole statement before either effect, then the new home
             * is visible to the assignment. No generic comma value.
             * LOWER-BOUND.md, Aligned byte cursors. */
            const U32 slot=ast[n].value,stride=ast[n].op;
            U32 tail=0;
            if(take(',')){
                const U32 start=pos;
                na=0;tail=expression(x,1);
                const N *t=ast+tail;
                if(errmsg)return;
                if(t->kind!=A_ASSIGN||t->op!='='||!value_integer(t->ty)||
                   ast[t->ast1].kind!=A_VAR||ast[t->ast1].value<x->f->nparam){
                    fail(tok[start].offset,"expected an automatic scalar assignment after byte cursor step");return;
                }
            }
            need(';',"expected ; after expression");
            if(errmsg)return;
            emit_byte_step(x,b,slot,stride);
            if(tail)emit(x,b,tail,0);
            return;
        }
        while(!errmsg){
            emit_byte_step(x,b,ast[n].value,0);
            if(!take(',')){need(';',"expected ; after expression");break;}
            const U32 start=pos;
            na=0;n=expression_in(x,1,root);
            /* Only more steps may enter this list. In particular,
             * never dispatch a fixed copy as an item. */
            if(!n||ast[n].kind!=A_BYTE_STEP||ast[n].op){
                fail(tok[start].offset,"expected discarded const char * postincrement");
                break;
            }
        }
        return;
    }
    if(n&&ast[n].kind==A_CHAR_BYTE){
        fail(tok[pos].offset,"plain char read requires an integer value context");return;
    }
    if(n&&ast[n].kind==A_COPY_FIXED){
        const N *effect=ast+n;
        if(!statement_end){fail(tok[effect->ast2].offset,copy_discard);return;}
        need(';',"expected ; after expression");
        if(errmsg)return;
        /* Width follows the proven scalar place, not the direction
         * or pointer carrier. Both directions use one exact access
         * to the caller's bytes. LOWER-BOUND.md, Fixed-width byte copies. */
        const Var *dst=x->v+effect->value,*src=x->v+effect->ast1;
        const int store=dst->ty==TY_PUCHAR;
        const U32 width=object_bytes((store?src:dst)->ty);
        frame_load(b,src->offset,store?width:8u,0);
        if(store){
            op3(b,0x48,0x8b,0x95);le32(b,dst->offset); /* mov rdx,[rbp+disp32] */
            scalar_store(b,0,0x02,width); /* mov [rdx],ax/eax/rax */
        }else{
            accumulator_load(b,0x00,width,0);
            frame_store(b,0,dst->offset,width);
        }
        return;
    }
    if(n&&opaque_pointer(ast[n].ty))
        fail(tok[pos].offset,ast[n].ty==TY_PCONST_CHAR?
             "const char * values may only be forwarded as call arguments":
             ast[n].ty==TY_PCONST_UCHAR?
             "const unsigned char * values may only be forwarded as call arguments":
             ast[n].ty==TY_PUCHAR?"unsigned char * values may only be forwarded or used in fixed stores":
             "unsigned long * values may only be forwarded as call arguments");
    emit(x,b,n,0);
    if(statement_end)need(';',"expected ; after expression");
}
static void statement(Build*x,Buf*b,U32 depth,int allow_decl,U32 scope_base){
    if(errmsg)return;
    if(depth>=LIM_DEPTH){fail(tok[pos].offset,"statement nesting too deep");return;}
    if(take('{')){
        const U32 restore=x->vn,base=depth==0?0:x->vn,tags_before=ntags,enums_before=nenum_types;
        const U32 old_name_scope=x->name_scope,old_tag_scope=x->tag_scope;
        x->name_scope=base;x->tag_scope=ntags;
        while(cur()!='}'&&cur()!=T_END&&!errmsg)statement(x,b,depth+1,1,base);
        need('}',"expected }");
        restore_locals(x,restore);x->name_scope=old_name_scope;x->tag_scope=old_tag_scope;
        ntags=tags_before;nenum_types=enums_before;
        return;
    }
    const U32 hint=type_hint();
    if(hint!=NO_TYPE){
        if(!allow_decl){fail(tok[pos].offset,"use a block for declarations");return;}
        decl_stmt(x,b,scope_base,hint,TYPE_LOCAL_OBJECT);return;
    }
    if(cur()==T_TYPEDEF){fail(tok[pos].offset,"only file-scope typedef declarations are supported");return;}
    if(cur()==T_STATIC_ASSERT){
        if(allow_decl)static_assertion(x);
        else fail(tok[pos].offset,"use a block for declarations");
        return;
    }
    if(take(T_RETURN)){
        const U32 ty=x->f->ty;
        if(ty!=TY_VOID){
            na=0;const U32 n=expression(x,1);
            /* The exact pointer value is already a qword home or a
             * call result in RAX, not an integer conversion. */
            if(ty==TY_PUCHAR){
                if(n&&ast[n].ty!=ty)fail(tok[pos].offset,"expected matching unsigned char * return value");
            }else matches(n,ty);
            emit_as(x,b,n,ty,0,!narrow_integer(ty));
        }
        need(';',"expected ; after return");end_function(b);return;
    }
    if(take(T_IF)){
        need('(',"expected ( after if");
        const BranchTest test=condition(x,b,IF_CONDITION_ROOT);
        need(')',"expected ) after if");
        U32 skip;
        if(test.opcode==BRANCH_NONNULL_HOME){
            if(errmsg)return;
            skip=skip_nonnull_home(x,b,test.subject);
        }else skip=jump_if(b,test.opcode,test.subject);
        statement(x,b,depth+1,0,0);
        if(take(T_ELSE)){
            U32 end=jump(b);branch_to(b,skip,b->n);statement(x,b,depth+1,0,0);
            branch_to(b,end,b->n);
        }else branch_to(b,skip,b->n);
        return;
    }
    if(take(T_WHILE)||take(T_FOR)){
        int for_loop=tok[pos-1].kind==T_FOR;
        const U32 restore=x->vn,tags_before=ntags,enums_before=nenum_types;
        const U32 old_name_scope=x->name_scope,old_tag_scope=x->tag_scope;
        if(for_loop){x->name_scope=restore;x->tag_scope=ntags;}
        need('(',"expected loop header");
        if(for_loop){
            const U32 init=type_hint();
            if(init!=NO_TYPE)decl_stmt(x,b,restore,init,TYPE_VALUE);
            else{if(cur()!=';')expr_stmt(x,b,DISCARD_FOR_INIT);need(';',"expected first ; in for");}
        }
        U32 cond_at=b->n,skip=NO_PATCH;
        if(!for_loop||cur()!=';'){
            const BranchTest test=condition(x,b,NO_TYPE);skip=jump_if(b,test.opcode,test.subject);
        }
        U32 update=0,update_end=0;
        if(for_loop){
            need(';',"expected second ; in for");
            update=pos;
            U32 nesting=0;
            while(!errmsg&&cur()!=T_END){
                if(cur()==')'&&!nesting)break;
                U32 k=cur();++pos;if(k=='(')++nesting;else if(k==')')--nesting;
                if(nesting>LIM_DEPTH)fail(tok[pos-1].offset,"for update nesting too deep");
            }
            update_end=pos;
        }
        need(')',"expected ) after loop");
        U32 level=x->loops++;
        x->break_patch[level]=x->continue_patch[level]=NO_PATCH;
        statement(x,b,depth+1,0,0);
        if(for_loop){
            resolve(b,x->continue_patch[level],b->n);
            U32 end=pos;pos=update;
            /* Each item owns the existing expression arena in
             * turn. Continue targets the first, and the backedge
             * follows the last; separators emit no operations. */
            while(pos!=update_end&&!errmsg){
                expr_stmt(x,b,DISCARD_FOR_UPDATE);
                if(errmsg||pos==update_end)break;
                const U32 separator=pos;
                if(pos>update_end||!take(',')||pos==update_end||cur()==','){
                    fail(tok[separator].offset,"invalid for update");break;
                }
            }
            pos=end;
        }else resolve(b,x->continue_patch[level],cond_at);
        U32 back=jump(b);branch_to(b,back,cond_at);
        if(skip!=NO_PATCH)branch_to(b,skip,b->n);
        resolve(b,x->break_patch[level],b->n);
        --x->loops;restore_locals(x,restore);x->name_scope=old_name_scope;x->tag_scope=old_tag_scope;
        ntags=tags_before;nenum_types=enums_before;
        return;
    }
    if(take(T_BREAK)||take(T_CONTINUE)){
        if(!x->loops){fail(tok[pos-1].offset,"loop jump outside loop");return;}
        U32 *head=tok[pos-1].kind==T_BREAK?x->break_patch:x->continue_patch;
        need(';',"expected ; after loop jump");pend(b,head+x->loops-1);return;
    }
    if(take(';'))return;
    expr_stmt(x,b,DISCARD_STATEMENT);
}
static void body(Fn*f){
    Build x={0};x.f=f;pos=f->begin;
    Buf*b=&compiled_code;f->start=b->n;
    op4(b,0x55,0x48,0x89,0xe5);op3(b,0x48,0x81,0xec);U32 frame=hole(b);
    for(U32 i=0;i<f->nparam;i++){
        U32 v=define(&x,f->param[i],f->pty[i],0,0,0);
        const U32 width=object_bytes(f->pty[i]);
        if(i<ABI_REG_ARGS)frame_store(b,abi_reg(i),x.v[v].offset,width);
        else {
            frame_load(b,16u+8u*(i-ABI_REG_ARGS),width,0);
            frame_store(b,0,x.v[v].offset,width);
        }
    }
    statement(&x,b,0,0,0);
    if(pos!=f->end||x.sp)fail(tok[pos].offset,"incomplete function body");
    if(f->ty==TY_VOID)end_function(b);
    else if(main_name(f->name)){imm(b,0);end_function(b);}
    else op2(b,0x0f,0x0b); /* Missing required value, if executed, is outside contract. */
    patch32(b,frame,(x.frame+15u)&~15u);
    f->code_end=b->n;
}

enum { SH_NULL, SH_TEXT, SH_RELA, SH_SYM, SH_STR, SH_DATA, SH_RODATA, SH_STACK, SH_SHSTR, SH_COUNT };
typedef struct {U32 name,type,flags,offset,size,link,info,align,stride;} Section;
enum { N_TEXT=1, N_RELA=N_TEXT+sizeof ".text", N_SYM=N_RELA+sizeof ".rela.text",
       N_STR=N_SYM+sizeof ".symtab", N_DATA=N_STR+sizeof ".strtab",
       N_RODATA=N_DATA+sizeof ".data", N_STACK=N_RODATA+sizeof ".rodata",
       N_SHSTR=N_STACK+sizeof ".note.GNU-stack" };
static const U8 shstr[]="\0.text\0.rela.text\0.symtab\0.strtab\0.data\0.rodata\0.note.GNU-stack\0.shstrtab";
/* Reserve the section table once, not once per byte or record: same
 * bounded publication, lower resident compile wall on the matched native
 * and Worker fixtures. Keep the observable short prefix (test/perf/elf.md). */
enum { SH_BYTES=64 };
static void write32(U8 *p,U32 x){
    p[0]=(U8)x;p[1]=(U8)(x>>8);p[2]=(U8)(x>>16);p[3]=(U8)(x>>24);
}
static void field64(U8 *p,U32 lo,U32 hi){
    write32(p,lo);write32(p+4,hi);
}
static void pack_shdr(U8 *p,const Section *s){
    field64(p,s->name,s->type);field64(p+8,s->flags,0);
    field64(p+16,0,0);field64(p+24,s->offset,0);
    field64(p+32,s->size,0);field64(p+40,s->link,s->info);
    field64(p+48,s->align,0);field64(p+56,s->stride,0);
}
static void short_shdr(Buf *b,const Section *s,U32 remaining){
    if(remaining){
        U8 record[SH_BYTES];pack_shdr(record,s);
        for(U32 i=0;i<remaining;i++)b->p[b->n+i]=record[i];
        b->n+=remaining;
    }
    fail(0,"module exceeds output capacity");
}
static void section_headers(Buf *b,const Section *s){
    const U32 available=b->cap-b->n;
    const U32 whole=available<SH_BYTES*SH_COUNT?available/SH_BYTES:SH_COUNT;
    U8 *out=b->p+b->n;
    for(U32 i=0;i<whole;i++)pack_shdr(out+i*SH_BYTES,s+i);
    b->n+=whole*SH_BYTES;
    if(whole!=SH_COUNT)short_shdr(b,s+whole,available%SH_BYTES);
}
static void symbol(Buf*b,U32 name,U32 info,U32 sh,U32 val,U32 sz){
    le32(b,name);op2(b,info,0);le16(b,sh);le64(b,val);le64(b,sz);
}
static void data_section(Buf*b,Section*s,int readonly){
    for(U32 i=0;i<nd;i++)if(data[i].defined&&data[i].readonly==readonly){
        const U32 natural=object_alignment(data[i].ty);
        if(natural>s->align)s->align=natural;
    }
    align(b,s->align);s->offset=b->n;
    for(U32 i=0;i<nd&&!errmsg;i++)if(data[i].defined&&data[i].readonly==readonly){
        const U32 width=object_bytes(data[i].ty);
        align(b,object_alignment(data[i].ty));
        data[i].offset=b->n-s->offset;
        for(U32 j=0;j<width;j++)put(b,(U32)(data[i].value>>(8u*j)));
    }
    s->size=b->n-s->offset;
}
static void literal_data(Buf*b,Section*s){
    for(U32 i=literal_head;i!=NO_TYPE&&!errmsg;){
        Tok *t=tok+i;
        const U32 next=t->value, d=b->n-s->offset;
        U32 a=t->offset+1u;
        const U32 end=t->offset+t->len-1u;
        /* Lexing certified each escape and the closing quote. Decode
         * directly into the owning section; no second delimiter scan
         * or temporary. Reuse the link as an offset only on success. */
        while(a<end&&!errmsg){
            U32 c=source[a++];
            if(c=='\\')c=simple_char_escape(source[a++]);
            put(b,c);
        }
        if(errmsg)return;
        put(b,0);
        if(errmsg)return;
        t->value=d;
        i=next;
    }
    s->size=b->n-s->offset;
}
static void string_symbol(Buf*b,U32 name){
    const Tok*n=tok+name;bytes(b,source+n->offset,n->len);put(b,0);
}
static U32 build_elf(U32 nlocal){
    Buf b={0,COZAIC_OUTPUT_CAP,output};
    const int has_literals=literal_head!=NO_TYPE;
    const U32 literal_sym=2u+nlocal,first_global=literal_sym+has_literals;
    Section s[SH_COUNT]={
        {0,0,0,0,0,0,0,0,0},
        {N_TEXT,1,6,0,0,0,0,16,0},
        {N_RELA,4,0,0,0,SH_SYM,SH_TEXT,8,24},
        {N_SYM,2,0,0,0,SH_STR,first_global,8,24},
        {N_STR,3,0,0,0,0,0,1,0},
        {N_DATA,1,3,0,0,0,0,4,0},
        {N_RODATA,1,2,0,0,0,0,4,0},
        {N_STACK,1,0,0,0,0,0,1,0},
        {N_SHSTR,3,0,0,0,0,0,1,0},
    };
    U32 fi[LIM_FN]={0},fo[LIM_FN]={0},di[LIM_DATA]={0},dso[LIM_DATA]={0},nsym=first_global,ns=1;
    U32 local=2;
    for(U32 i=0;i<nf;i++)if(fn[i].definition||fn[i].used){
        fi[i]=fn[i].definition==FN_LOCAL_DEF?local++:nsym++;
        fo[i]=ns;ns+=tok[fn[i].name].len+1u;
    }
    const U32 file_objects=local;
    for(U32 i=0;i<nd;i++)if(data[i].defined||data[i].used){
        di[i]=local_data(data+i)?local++:nsym++;
        dso[i]=ns;ns+=tok[data[i].name].len+1u;
    }
    bytes(&b,(const U8[]){0x7f,'E','L','F',2,1,1,0,0,0,0,0,0,0,0,0},16);
    le16(&b,1);le16(&b,62);le32(&b,1);le64(&b,0);le64(&b,0);
    U32 shoff=b.n;le64(&b,0);
    le32(&b,0);le16(&b,64);le16(&b,0);le16(&b,0);le16(&b,64);le16(&b,SH_COUNT);le16(&b,SH_SHSTR);
    align(&b,16u);s[SH_TEXT].offset=b.n;s[SH_TEXT].size=compiled_code.n;
    bytes(&b,code,compiled_code.n);
    data_section(&b,s+SH_DATA,0);data_section(&b,s+SH_RODATA,1);
    if(has_literals&&!errmsg)literal_data(&b,s+SH_RODATA);
    align(&b,8u);s[SH_RELA].offset=b.n;
    for(U32 i=0;i<nr&&!errmsg;i++){
        const Rel*r=rel+i;
        const int literal=r->kind==REL_PC32_LITERAL;
        const U32 index=literal?literal_sym:r->kind==REL_PLT32?fi[r->index]:di[r->index];
        const U32 kind=r->kind==REF_STATIC_DATA?REL_PC32_LITERAL:r->kind;
        le64(&b,r->address);le64(&b,(U64)index<<32|kind);
        /* A=d-4 is a section-relative literal, A=-4 a named object. */
        le64(&b,(literal?(U64)tok[r->index].value:0u)-4u);
    }
    s[SH_RELA].size=b.n-s[SH_RELA].offset;
    align(&b,8u);s[SH_SYM].offset=b.n;
    symbol(&b,0,0,SH_NULL,0,0);symbol(&b,0,3,SH_TEXT,0,0);
    /* Symbol order is by binding, not the order of name bytes. */
    if(file_objects!=2u)for(U32 i=0;i<nf&&!errmsg;i++)if(fn[i].definition==FN_LOCAL_DEF){
        const Fn*f=fn+i;
        symbol(&b,fo[i],0x02,SH_TEXT,f->start,f->code_end-f->start);
    }
    if(local!=file_objects)for(U32 i=0;i<nd&&!errmsg;i++)if(di[i]&&di[i]<literal_sym){
        const Data*d=data+i;
        symbol(&b,dso[i],0x01,d->readonly?SH_RODATA:SH_DATA,d->offset,object_bytes(d->ty));
    }
    if(has_literals&&!errmsg)symbol(&b,0,3,SH_RODATA,0,0);
    for(U32 i=0;i<nf&&!errmsg;i++)if(fi[i]>=first_global){
        const Fn*f=fn+i;
        symbol(&b,fo[i],0x12,f->definition?SH_TEXT:SH_NULL,
               f->definition?f->start:0,f->definition?f->code_end-f->start:0);
    }
    for(U32 i=0;i<nd&&!errmsg;i++)if(di[i]>=first_global){
        const Data*d=data+i;
        symbol(&b,dso[i],0x11,d->defined?(d->readonly?SH_RODATA:SH_DATA):SH_NULL,
               d->defined?d->offset:0,d->defined?object_bytes(d->ty):0);
    }
    s[SH_SYM].size=b.n-s[SH_SYM].offset;
    s[SH_STR].offset=b.n;put(&b,0);
    for(U32 i=0;i<nf&&!errmsg;i++)if(fi[i])string_symbol(&b,fn[i].name);
    for(U32 i=0;i<nd&&!errmsg;i++)if(di[i])string_symbol(&b,data[i].name);
    s[SH_STR].size=b.n-s[SH_STR].offset;
    s[SH_STACK].offset=b.n;
    s[SH_SHSTR].offset=b.n;bytes(&b,shstr,sizeof shstr);s[SH_SHSTR].size=sizeof shstr;
    align(&b,8u);patch32(&b,shoff,b.n);
    if(!errmsg)section_headers(&b,s);
    return b.n;
}

U8 *compiler_input(void){return source;}
const U8 *compiler_output(void){return output;}
const char *compiler_error(void){return errmsg;}
U32 compiler_error_at(void){return at_error;}
U32 compiler_run(U32 n){
    errmsg=0;at_error=count_depth=na=unevaluated=const_context=0;
    if(n>COZAIC_INPUT_CAP){fail(0,"source exceeds 128 KiB");return 0;}
    source_len=n;source[n]=0;lex();if(errmsg)return 0;
    const U32 nlocal=declarations();if(errmsg)return 0;
    compiled_code=(Buf){0,LIM_CODE,code};nr=0;local_tail=LIM_RELOC;literal_head=NO_TYPE;
    for(U32 i=0;i<nf&&!errmsg;i++)if(fn[i].definition)body(&fn[i]);
    if(errmsg)return 0;
    /* An early prototype can order the caller's body before a visible
     * callee. Only here are all starts known, including offset zero. */
    for(U32 i=local_tail;i<LIM_RELOC&&!errmsg;i++)
        branch_to(&compiled_code,rel[i].address,fn[rel[i].index].start);
    if(errmsg)return 0;
    U32 out=build_elf(nlocal);return errmsg?0:out;
}
#ifdef __wasm__
void *memset(void *dst,int x,__SIZE_TYPE__ n){U8 *p=dst;for(__SIZE_TYPE__ i=0;i<n;i++)p[i]=(U8)x;return dst;}
void *memcpy(void *dst,const void *src,__SIZE_TYPE__ n){
    U8 *p=dst;const U8 *q=src;for(__SIZE_TYPE__ i=0;i<n;i++)p[i]=q[i];return dst;
}
#endif
