/* Cozaic: independent C subset to x86-64 Linux ELF relocatable objects. */
#include "../lex/character.h"
#include "record-layout.h"
#include "core.h"
#include "../lex/token.h"
#include "../compile-scratch.h"
typedef unsigned char U8;
typedef unsigned short U16;
typedef unsigned U32;
typedef unsigned long long U64;
typedef int I32;
_Static_assert(sizeof(U32)==4 && sizeof(U64)==8,"32-bit unsigned and 64-bit long long needed");
#define LIM_CODE COZAIC_CODE_BYTES
#define COMPACT_TOKENS 48000u
/* A real token consumes at least one expanded byte; reserve a
 * separate final entry for EOF, including for an exactly full input. */
#define LIM_TOKENS (COZAIC_LARGE_HOST?COZAIC_HOSTED_INPUT_CAP+1u: \
                    COZAIC_WIDE_HOST?128u*1024u:COMPACT_TOKENS)
#if COZAIC_WIDE_HOST
typedef U32 TokenIndex;
#define TOKEN_INDEX_MAX UINT32_MAX
#else
typedef U16 TokenIndex;
#define TOKEN_INDEX_MAX UINT16_MAX
#endif
#define LIM_AST 8192u
#define LIM_FN 4096u
#define ORDINARY_FN 128u
#define LIM_DATA 4096u
#define ORDINARY_DATA 128u
#define LIM_TYPE_ALIASES 512u
#define COMPACT_TAGS 96u
#define LIM_TAGS (COZAIC_LARGE_HOST?384u:COMPACT_TAGS)
#define COMPACT_RECORDS 96u
#define LIM_RECORDS (COZAIC_LARGE_HOST?384u:COZAIC_WIDE_HOST?192u:COMPACT_RECORDS)
#define COMPACT_MEMBERS 1536u
#define LIM_MEMBERS (COZAIC_LARGE_HOST?3072u:COMPACT_MEMBERS)
#define LIM_FILE_ENUMERATORS 1023u
#define LIM_ENUM_TYPES 64u
#define ENUM_BUCKETS 2048u
#define LIM_ARGS 127u
#define LIM_BODY_BINDINGS 511u
#define LIM_LOCAL (LIM_ARGS+LIM_BODY_BINDINGS)
#define LIM_DEPTH 96u
#define LIM_STATEMENT_DEPTH 128u
/* Parentheses require both an expression and a unary parser frame. */
#define EXPRESSION_PARSE_DEPTH (2u*LIM_DEPTH)
#define LIM_RELOC 32768u

/* The promoted LP64 ranks have adjacent signed/unsigned codes.
 * Narrow types keep their own storage and argument type. */
enum { TY_INT=0,TY_UINT,TY_LONG,TY_ULONG,TY_LLONG,TY_ULLONG,TY_VOID,
       TY_S8,TY_U8,TY_S16,TY_U16,TY_CHAR,TY_BOOL,TY_PCONST_CHAR,TY_PCONST_UCHAR,TY_PUCHAR,TY_PULONG,
       TY_FLOAT,TY_DOUBLE,TY_LDOUBLE,TY_FLOAT_COMPLEX,TY_DOUBLE_COMPLEX,TY_LDOUBLE_COMPLEX,
       TY_ENUM=64, TY_DERIVED=128 };
enum { T_END=0,T_ID=256,T_NUMBER,T_INT,T_UNSIGNED,T_VOID,T_RETURN,T_IF,T_ELSE,T_WHILE,T_FOR,T_CONST,
       T_BREAK,T_CONTINUE,T_EXTERN,T_TYPEDEF,T_STRUCT,T_LOG_AND,T_LOG_OR,T_EQ,T_NE,T_LE,T_GE,T_SHL,T_SHR,T_INC,T_DEC,
       T_ADD_EQ,T_SUB_EQ,T_MUL_EQ,T_DIV_EQ,T_REM_EQ,T_AND_EQ,T_OR_EQ,T_XOR_EQ,T_SHL_EQ,T_SHR_EQ,T_ENUM,
       T_UNSIGNED_NUMBER,T_LONG,T_LONG_NUMBER,T_ULONG_NUMBER,T_LLONG_NUMBER,T_ULLONG_NUMBER,
       T_SIGNED,T_SHORT,T_CHAR,T_BOOL,T_STATIC,T_INLINE,T_SIZEOF,T_ALIGNOF,T_STATIC_ASSERT,T_U16_NUMBER,T_STRING,
       T_STRING8,T_STRING16,T_STRING32,T_STRING_WIDE,T_VOLATILE,T_RESTRICT,T_ARROW,T_UNION,T_AUTO,T_REGISTER,T_ALIGNAS,T_THREAD_LOCAL,T_NORETURN,T_DO,T_SWITCH,T_CASE,T_DEFAULT,T_GOTO,T_GENERIC,T_FLOAT,T_DOUBLE,T_REAL_NUMBER,T_ELLIPSIS,T_VA_LIST,T_FUNC_NAME,T_COMPLEX,T_ATOMIC,T_GNU_ATTRIBUTE };
/* One token row holds a full integer magnitude. Integer tokens
 * borrow the unused length and split the high 16 value bits between
 * the offset above the source site and the kind above the 3-bit type.
 * The highest kind bit marks this format. IDs and string tokens keep
 * their original offset and length. */
enum { WIDE_TYPES=TY_ULLONG-TY_LONG+1, T_FULL_INTEGER=1u<<15,
       TOKEN_SITE_BITS=COZAIC_LARGE_HOST?23:18+COZAIC_WIDE_HOST,
       TOKEN_SITE_MASK=(1u<<TOKEN_SITE_BITS)-1,
       TOKEN_VALUE_HIGH_BITS=32-TOKEN_SITE_BITS,
       TOKEN_VALUE_KIND_MASK=(1u<<(16-TOKEN_VALUE_HIGH_BITS))-1u };
typedef struct {U32 offset,value; U16 len,kind;} Tok;
_Static_assert(sizeof(Tok)==12&&COZAIC_HOSTED_INPUT_CAP<=TOKEN_SITE_MASK&&
               (U32)T_GNU_ATTRIBUTE<T_FULL_INTEGER&&TY_ULLONG<8&&
               TOKEN_VALUE_HIGH_BITS<=16&&3+16-TOKEN_VALUE_HIGH_BITS<=15,
               "numeric payload and source site fit the token");
_Static_assert(T_ULLONG_NUMBER-T_LONG_NUMBER+1==WIDE_TYPES,"wide literal token types are contiguous");
typedef struct {U32 n,cap; U8 *p;} Buf;
static U8 source[COZAIC_HOSTED_INPUT_CAP+1], output[COZAIC_HOSTED_OUTPUT_CAP];
CompileScratch cozaic_scratch;
static Tok tok[LIM_TOKENS];
static U32 pos,nt,nf,at_error,count_depth,source_len,const_context;
static int hosted_language,complex_values,ucn_names;
#if COZAIC_LARGE_HOST
#define OUTPUT_CAPACITY (hosted_language?COZAIC_HOSTED_OUTPUT_CAP:COZAIC_OUTPUT_CAP)
#else
#define OUTPUT_CAPACITY COZAIC_OUTPUT_CAP
#endif
static const char *errmsg;
static const char outside_token[]="character outside limited-C token grammar";
static Buf compiled_code;
static void fail(U32 at,const char *msg){if(!errmsg){errmsg=msg;at_error=at&TOKEN_SITE_MASK;}}
static void put(Buf *b,U32 x){if(b->n<b->cap)b->p[b->n++]=(U8)x;else fail(0,"module exceeds output capacity");}
/* One bounded publication copy preserves the visible prefix at capacity.
 * See test/perf/elf.md for the paired native and Worker measurements. */
static void bytes(Buf *b,const U8 *x,U32 n){
    if(errmsg)return;
    const U32 available=b->cap-b->n;
    const U32 copy=n<available?n:available;
    HOST_COPY(b->p+b->n,x,copy);
    b->n+=copy;
    if(copy!=n)fail(0,"module exceeds output capacity");
}
static int digit(U32 x){return x>='0'&&x<='9';}
static int ws(U32 c){return c==' '||c=='\t'||c=='\r'||c=='\n'||c=='\v'||c=='\f';}
static int same(U32 a,U32 an,U32 b,U32 bn){
    if(an!=bn)return 0;
    for(U32 i=0;i<an;++i)if(source[a+i]!=source[b+i])return 0;
    return 1;
}
/* The lexer has already found the exact span. A fixed-length comparison
 * observes only the requested bytes and does not scan for a sentinel. */
#ifdef __wasm__
static inline U16 spelling16(const void *p){
    U16 bits;
    HOST_COPY(&bits,p,sizeof bits);
    return bits;
}
static inline U32 spelling32(const void *p){
    U32 bits;
    HOST_COPY(&bits,p,sizeof bits);
    return bits;
}
static inline U64 spelling64(const void *p){
    U64 bits;
    HOST_COPY(&bits,p,sizeof bits);
    return bits;
}
/* Fixed-width loads let the Wasm build compare short constant spellings
 * a word at a time. The final load ends at the end of each spelling. */
static inline int word_equal(const U8 *text,const char *spelling,U32 n){
    if(n>=8u){
        for(U32 i=0;i<n-8u;i+=8u)
            if(spelling64(text+i)!=spelling64(spelling+i))return 0;
        return spelling64(text+n-8u)==spelling64(spelling+n-8u);
    }
    if(n>=4u)
        return spelling32(text)==spelling32(spelling)&&spelling32(text+n-4u)==spelling32(spelling+n-4u);
    if(n>=2u)
        return spelling16(text)==spelling16(spelling)&&(n==2u||text[2]==(U8)spelling[2]);
    return n==0u||text[0]==(U8)spelling[0];
}
#else
static int word_equal(const U8 *text,const char *spelling,U32 n){
    for(U32 i=0;i<n;++i)if(text[i]!=(U8)spelling[i])return 0;
    return 1;
}
#endif
static U32 word(const U8 *text,U32 n){
    /* T_END is the reserved-word rejection, not an ordinary identifier. */
#define WORD(w,k) \
    _Static_assert(sizeof(#w)==length+1u,"keyword in wrong length bucket"); \
    if(word_equal(text,#w,length))return k
#define RESERVED(w) WORD(w,T_END)
#define KEYWORDS(n, ...) case n: { enum {length=n}; __VA_ARGS__; break; }
    switch(n){
        KEYWORDS(2, WORD(if,T_IF); WORD(do,T_DO))
        KEYWORDS(3, WORD(int,T_INT); WORD(for,T_FOR))
        KEYWORDS(4, WORD(void,T_VOID); WORD(else,T_ELSE); WORD(enum,T_ENUM);
                    WORD(long,T_LONG); WORD(auto,T_AUTO); WORD(case,T_CASE); WORD(char,T_CHAR); WORD(goto,T_GOTO))
        KEYWORDS(5, WORD(while,T_WHILE); WORD(const,T_CONST); WORD(break,T_BREAK);
                    WORD(float,T_FLOAT); WORD(short,T_SHORT); WORD(union,T_UNION); WORD(_Bool,T_BOOL))
        KEYWORDS(6, WORD(return,T_RETURN); WORD(extern,T_EXTERN); WORD(struct,T_STRUCT);
                    WORD(double,T_DOUBLE); WORD(inline,T_INLINE); WORD(signed,T_SIGNED);
                    WORD(sizeof,T_SIZEOF); WORD(static,T_STATIC); WORD(switch,T_SWITCH))
        KEYWORDS(7, WORD(typedef,T_TYPEDEF); WORD(default,T_DEFAULT); WORD(_Atomic,hosted_language?T_ATOMIC:T_END))
        KEYWORDS(8, WORD(unsigned,T_UNSIGNED); WORD(continue,T_CONTINUE);
                    WORD(register,T_REGISTER); WORD(restrict,T_RESTRICT); WORD(volatile,T_VOLATILE);
                    WORD(_Alignas,T_ALIGNAS); WORD(_Alignof,T_ALIGNOF); WORD(_Complex,hosted_language?T_COMPLEX:T_END);
                    WORD(_Generic,T_GENERIC);
                    WORD(__func__,T_FUNC_NAME))
        KEYWORDS(9, WORD(_Noreturn,T_NORETURN))
        KEYWORDS(10, RESERVED(_Imaginary))
        KEYWORDS(13, WORD(_Thread_local,T_THREAD_LOCAL); WORD(__attribute__,hosted_language?T_GNU_ATTRIBUTE:T_END))
        KEYWORDS(14, WORD(_Static_assert,T_STATIC_ASSERT))
        KEYWORDS(17, WORD(__builtin_va_list,T_VA_LIST))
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
#include "floating-constant.inc"

static inline int append_token(U32 a,U32 width,U32 kind,U32 value,U32 len){
    if(width>65535||nt+1>=(hosted_language?LIM_TOKENS:COMPACT_TOKENS)){fail(a,"token capacity exceeded");return 0;}
    tok[nt++]=(Tok){a,value,(U16)len,(U16)kind};
    return 1;
}
static U32 real_token(U32 start){
    RealSpelling spelling;
    const U32 end=real_spelling(start,&spelling);
    if(end&&spelling.imaginary&&!hosted_language){fail(start,"invalid floating constant spelling");return 0;}
    if(end&&spelling.imaginary)complex_values=1;
    const U32 type=end?spelling.type+(spelling.imaginary?TY_FLOAT_COMPLEX-TY_FLOAT:0u):0;
    return end&&append_token(start,spelling.bytes,T_REAL_NUMBER,type,spelling.bytes)?end:0;
}
static int full_integer(U32 kind){return (kind&T_FULL_INTEGER)!=0;}
static U64 full_magnitude(const Tok *t){
    const U64 high=(U64)((t->kind>>3)&TOKEN_VALUE_KIND_MASK)<<TOKEN_VALUE_HIGH_BITS|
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
static const char *character_error(CharLiteral literal,U32 prefix){
    switch(literal.error){
    case CHAR_NO_UNIT:return "unterminated character";
    case CHAR_NO_ESCAPE:return "unterminated escape";
    case CHAR_EMPTY:return "invalid unescaped character";
    case CHAR_RAW_RANGE:return literal.unit<128?"invalid unescaped character":"expected one ASCII character";
    case CHAR_BAD_ESCAPE:return "unsupported character escape";
    case CHAR_BAD_UNIVERSAL:return "invalid universal character in character constant";
    case CHAR_NO_HEX_DIGIT:return "hexadecimal character escape requires a digit";
    case CHAR_UNIT_OVERFLOW:return prefix?"character escape exceeds its code unit":"character escape exceeds one byte";
    default:return "expected one ASCII character";
    }
}
static U32 character_token(U32 start,U32 open,U32 prefix,U32 *cursor,U32 *kind){
    const CharLiteral literal=read_character(source,open+1u,source_len,prefix);
    if(literal.error){fail(start,character_error(literal,prefix));return 0;}
    *cursor=literal.cursor;
    *kind=prefix=='u'?T_U16_NUMBER:prefix=='U'?T_UNSIGNED_NUMBER:T_NUMBER;
    return literal.unit;
}
enum StringEncoding { STRING_BYTE, STRING_UTF8, STRING_UTF16, STRING_UTF32, STRING_WIDE };
static int string_token(U32 kind){return kind-T_STRING<=STRING_WIDE;}
static U32 string_open(U32 at,enum StringEncoding encoding){
    return at+(encoding==STRING_BYTE?1u:encoding==STRING_UTF8?3u:2u);
}
static U32 string_unit(U32 *at,U32 end,enum StringEncoding encoding,U32 *count){
    U32 a=*at;
    const U32 c=source[a];
    *count=1;
    if(c!='\\'&&c&&c<128&&c!='\n'&&c!='\r'&&c!='"'){
        *at=a+1u;return c;
    }
    if(c>=128||(a+1u<end&&c=='\\'&&(source[a+1]=='u'||source[a+1]=='U'))){
        U32 code;
        if(c>=128){
            const Utf8Character utf8=decode_utf8(source+a,end-a);
            if(!utf8.width)return 0;
            code=utf8.value;a+=utf8.width;
        }else{
            if(!pp_ucn_size(source,a,end))return 0;
            code=pp_name_code(source,&a,end);
            if(!universal_character(code))return 0;
        }
        *at=a;
        if(encoding<=STRING_UTF8)return utf8_unit(code,count);
        if(encoding==STRING_UTF16&&code>=0x10000){
            const U32 offset=code-0x10000u;
            *count=2;return ((0xd800u+(offset>>10))<<16)|(0xdc00u+(offset&1023u));
        }
        return code;
    }
    const U32 max=encoding<=STRING_UTF8?UINT8_MAX:encoding==STRING_UTF16?UINT16_MAX:UINT32_MAX;
    const CharLiteral unit=read_literal_unit(source,a,end,max,1,0x7f,'"');
    if(unit.error)return 0;
    *at=unit.cursor;return unit.unit;
}
static U32 string_end(U32 a,enum StringEncoding encoding,U32 *length){
    *length=0;
    while(a<source_len){
        if(source[a]=='"')return a+1;
        const U32 before=a;
        U32 count;
        string_unit(&a,source_len,encoding,&count);
        if(a==before)return 0;
        *length+=count;
    }
    return 0;
}
static enum StringEncoding string_sequence(U32 first,U32 *end){
    enum StringEncoding encoding=STRING_BYTE;
    U32 at=first;
    while(string_token(tok[at].kind)){
        const enum StringEncoding next=(enum StringEncoding)(tok[at].kind-T_STRING);
        if(next!=STRING_BYTE){
            if(encoding!=STRING_BYTE&&encoding!=next){
                fail(tok[at].offset,"incompatible prefixes on adjacent string literals");break;
            }
            encoding=next;
        }
        ++at;
    }
    *end=at;
    return encoding;
}
static U32 string_element(enum StringEncoding encoding){
    return encoding<=STRING_UTF8?TY_CHAR:encoding==STRING_UTF16?TY_U16:encoding==STRING_UTF32?TY_UINT:TY_INT;
}
static U32 string_units(U32 first,U32 end,enum StringEncoding encoding){
    U32 units=1; /* the terminating zero */
    for(U32 at=first;at<end&&!errmsg;++at){
        const Tok *segment=tok+at;
        const enum StringEncoding original=(enum StringEncoding)(segment->kind-T_STRING);
        if(encoding==original||encoding<=STRING_UTF8)units+=segment->value;
        else{
            /* An unprefixed neighbor participates in the wide sequence.
             * Its UCNs can have different widths after concatenation. */
            const U32 stop=segment->offset+segment->len;
            U32 source_at=string_open(segment->offset,original);
            while(source_at+1u<stop){
                const U32 before=source_at;
                U32 count;
                string_unit(&source_at,stop,encoding,&count);
                if(source_at==before){fail(before,"invalid string conversion");break;}
                units+=count;
            }
        }
    }
    return units;
}
static U32 finish_name_hash(U32 hash){return (hash^(hash>>16))|1u<<31;}
HOST_COLD static U32 encode_identifier(const U8 *p,U32 n,Buf *out,U32 *hash){
    U32 length=0;
    for(U32 i=0;i<n;){
        U32 width;
        const U32 code=utf8_unit(pp_name_code(p,&i,n),&width);
        length+=width;
        while((out||hash)&&width){
            const U8 byte=(U8)(code>>(8u*--width));
            if(out)put(out,byte);
            if(hash)*hash=(*hash^byte)*16777619u;
        }
    }
    return length;
}
HOST_COLD static U32 extended_name(U32 a,U32 tail){
    const U32 end=a==tail?name_end(source,a,source_len):name_tail(source,tail,source_len);
    if(end==tail){fail(tail,outside_token);return end;}
    if(!pp_valid_name(source+a,end-a)){fail(a,"invalid extended identifier");return end;}
    U32 first=a;
    while(first<end&&source[first]!='\\')++first;
    U32 hash=0;
    if(first<end){
        ucn_names=1;
        hash=2166136261u;
        (void)encode_identifier(source+a,end-a,0,&hash);
        hash=finish_name_hash(hash);
    }
    append_token(a,end-a,T_ID,hash,end-a);
    return end;
}
HOST_COLD static U32 comment_extension(U32 at){
    const Utf8Character utf8=decode_utf8(source+at,source_len-at);
    if(!utf8.width){fail(at,"non-ASCII source byte");return at+1u;}
    return at+utf8.width;
}
static void lex(void){
    U32 s=0;nt=0;ucn_names=0;
    while(s<source_len&&!errmsg){
        const U32 a=s;U32 c=source[s++],k=c,v=0;
        if(ws(c))continue;
        if(c=='/'&&source[s]=='/'){
            while(s<source_len&&source[s]!='\n')if(source[s++]>=128)s=comment_extension(s-1u);
            continue;
        }
        if(c=='/'&&source[s]=='*'){
            ++s;while(s<source_len&&!(source[s]=='*'&&source[s+1]=='/'))
                if(source[s++]>=128)s=comment_extension(s-1u);
            if(s==source_len){fail(a,"unterminated comment");break;}
            s+=2;continue;
        }
        const U32 head=source_class[c];
        if(head==NAME_LETTER){
            U32 tail=source_class[source[s]];
            while(tail&(NAME_LETTER|NAME_DIGIT))tail=source_class[source[++s]];
            if(HOST_UNLIKELY(tail==NAME_EXTENDED)){
                s=extended_name(a,s);continue;
            }
            if(tail==NAME_SUFFIX&&source[s]=='"'&&literal_prefix(source+a,s-a,'"')){
                const enum StringEncoding encoding=s==a+2?STRING_UTF8:c=='u'?STRING_UTF16:c=='U'?STRING_UTF32:STRING_WIDE;
                const U32 end=string_end(s+1u,encoding,&v);
                if(!end){fail(a,"unsupported or unterminated string literal");break;}
                s=end;k=T_STRING+(U32)encoding;
            }else if(source[s]=='\''&&s==a+1&&(c=='u'||c=='U'||c=='L'))
                v=character_token(a,s,c,&s,&k);
            else{
                k=word(source+a,s-a);
                if(k==T_END)fail(a,"C keyword outside the implemented grammar");
            }
        }else if(head==NAME_DIGIT){
            U64 bits;
            const U32 ty=integer_literal(a,&s,&bits);
            if(errmsg){
                const char *integer_error=errmsg;
                const U32 prior=at_error;
                errmsg=0;
                const U32 end=real_token(a);
                if(end){s=end;continue;}
                if(!errmsg){errmsg=integer_error;at_error=prior;}
                break;
            }
            if(bits>0xffffffffULL){
                const U32 site=a|((U32)(bits>>48)<<TOKEN_SITE_BITS);
                k=T_FULL_INTEGER|((U32)(bits>>(48+TOKEN_VALUE_HIGH_BITS))<<3)|ty;
                if(!append_token(site,0,k,(U32)bits,(U32)(bits>>32)))break;
                continue;
            }
            k=ty==TY_INT?T_NUMBER:ty==TY_UINT?T_UNSIGNED_NUMBER:T_LONG_NUMBER+ty-TY_LONG;
            if(!append_token(a,0,k,(U32)bits,0))break;
            continue;
        }else if(c=='\''){
            v=character_token(a,a,0,&s,&k);
        }else if(c=='"'){
            const U32 end=string_end(s,STRING_BYTE,&v);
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
                case ':':if(d=='>')k=']';break;
                case '<':if(d=='<')k=T_SHL;else if(d=='=')k=T_LE;else if(d==':')k='[';else if(d=='%')k='{';break;
                case '+':if(d=='+')k=T_INC;else if(d=='=')k=T_ADD_EQ;break;
                case '-':if(d=='-')k=T_DEC;else if(d=='=')k=T_SUB_EQ;else if(d=='>')k=T_ARROW;break;
                case '*':if(d=='=')k=T_MUL_EQ;break;
                case '/':if(d=='=')k=T_DIV_EQ;break;
                case '%':if(d=='=')k=T_REM_EQ;else if(d=='>')k='}';break;
                case '^':if(d=='=')k=T_XOR_EQ;break;
                case '(' :case ')' :case '{' :case '}' :case '[' :case ']' :
                case '.':
                    if(digit(d)){
                        const U32 end=real_token(a);
                        if(end){s=end;continue;}
                    }else if(d=='.'&&source[s+1]=='.'){++s;k=T_ELLIPSIS;}
                    break;
                case ';' :case ',' :case '~' : case '?':break;
                default:
                    if(c>=128||c=='\\'){s=extended_name(a,a);continue;}
                    fail(a,outside_token);break;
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
typedef struct Switch Switch;
typedef struct { U32 name,type; } TypeAlias;
_Static_assert(sizeof(TypeAlias)==8,"type identities fit the existing alias row");
enum { MEMBER_BIT_FIELD=1u, MEMBER_ANONYMOUS=2u, MEMBER_FLEXIBLE=4u };
typedef struct {
    U64 offset;
    TokenIndex name; U16 type,next;
    U8 width,shift,flags;
} Member;
enum { RECORD_UNION=1u, RECORD_FLEXIBLE=2u, RECORD_CONST=4u, RECORD_WORD_PAIR=8u, RECORD_ABI_CACHED=16u,
       RECORD_PACKED=32u, RECORD_PACKED_MEMBER=64u, RECORD_ATOMIC_FORWARD=128u };
typedef struct {
    U64 size;
    U32 alignment,complete_at;
    U16 first,last,count;
    U8 flags;
} Record;
static Record records[LIM_RECORDS];
static Member members[LIM_MEMBERS];
static U32 nrecords,nmembers,va_record;
static TypeAlias aliases[LIM_TYPE_ALIASES];
typedef struct { U32 name,type,parameters; } Tag;
static Tag tags[LIM_TAGS];
/* A parameter scope ends with its declarator, or with the body when
 * that declarator belongs to a definition. Token order remains valid
 * in the second pass after all file declarations have been parsed. */
enum { PARAMETER_RANGES=LIM_TAGS+LIM_FILE_ENUMERATORS+1u };
_Static_assert(PARAMETER_RANGES<=UINT16_MAX+1u,"parameter range identity fits the low halfword");
typedef struct { TokenIndex begin,end; } ParameterRange;
static ParameterRange parameter_ranges[PARAMETER_RANGES];
static U32 nparameter_ranges;
static int in_parameter_scope(U32 scope,U32 use){
    return !scope||(use>=parameter_ranges[scope].begin&&use<parameter_ranges[scope].end);
}
static U32 naliases,ntags,nenum_types;
static U8 enum_rep[LIM_ENUM_TYPES];
_Static_assert(TY_ENUM+LIM_ENUM_TYPES==TY_DERIVED,"enum identities fit the type code");
#define NO_TYPE ((U32)-1)
#define TYPE_KEYWORD ((U32)-2)
enum { QUAL_ATOMIC=1u<<12, QUAL_CONST=1u<<13, QUAL_VOLATILE=1u<<14, QUAL_RESTRICT=1u<<15,
       QUALIFIERS=QUAL_ATOMIC|QUAL_CONST|QUAL_VOLATILE|QUAL_RESTRICT };
static U32 unqualified(U32 type){return type&~QUALIFIERS;}
static int narrow_integer(U32 ty){return ty-TY_S8<=TY_BOOL-TY_S8;}
static int enum_type(U32 ty){return ty-TY_ENUM<LIM_ENUM_TYPES;}
static U32 representation(U32 ty){return enum_type(ty)?enum_rep[ty-TY_ENUM]:ty;}
static int compatible_type(U32 a,U32 b);
static int complete_enum(U32 ty){return enum_type(ty)&&representation(ty)!=TY_VOID;}
static int value_integer(U32 ty){return ty<=TY_ULLONG||narrow_integer(ty)||complete_enum(ty);}
static int wide_integer(U32 ty){return ty-TY_LONG<WIDE_TYPES;}
static int unsigned_integer(U32 ty){
    ty=representation(ty);
    return ty<=TY_ULLONG?(int)(ty&1u):ty==TY_U8||ty==TY_U16||ty==TY_BOOL;
}
static U32 promote(U32 ty){return narrow_integer(ty)?TY_INT:representation(ty);}
static int opaque_pointer(U32 type){return type-TY_PCONST_CHAR<=TY_PULONG-TY_PCONST_CHAR;}
/* Intern derived types in dense arrays. Buckets index the full type key,
 * so repeating a declarator does not walk earlier declarations. */
/* These native-large budgets share one type identity space; base IDs
 * below DERIVED_BASE and the three half-open ranges must not use
 * any qualifier bit. Derived/signature buckets stay at most half full. */
enum { DERIVED_BASE=TY_DERIVED, COMPACT_DERIVED=1024,
       DERIVED_CAP=COZAIC_LARGE_HOST?1536:COMPACT_DERIVED,
       DERIVED_BUCKETS=COZAIC_LARGE_HOST?4096:2048,
       SIGNATURE_BASE=DERIVED_BASE+DERIVED_CAP,
       COMPACT_SIGNATURES=256,
       SIGNATURE_CAP=COZAIC_LARGE_HOST?2048:COZAIC_WIDE_HOST?512:COMPACT_SIGNATURES,
       SIGNATURE_BUCKETS=2*SIGNATURE_CAP,
       RECORD_BASE=SIGNATURE_BASE+SIGNATURE_CAP };
typedef struct { U64 extent; U16 element,bucket; } DerivedType; /* zero extent denotes a pointer */
enum SignatureStyle { SIG_PROTOTYPE, SIG_UNPROTOTYPED, SIG_VARIADIC };
typedef struct { U16 result,count,bucket,first_param; U8 style,abi_plan; } Signature;
_Static_assert((unsigned)(RECORD_BASE+LIM_RECORDS)<=QUAL_ATOMIC&&LIM_MEMBERS<=UINT16_MAX,
               "half-open type and member indices fit their lanes");
_Static_assert(DERIVED_CAP*2<=DERIVED_BUCKETS&&!(DERIVED_BUCKETS&(DERIVED_BUCKETS-1))&&
               SIGNATURE_CAP*2<=SIGNATURE_BUCKETS&&!(SIGNATURE_BUCKETS&(SIGNATURE_BUCKETS-1))&&
               DERIVED_BUCKETS<=UINT16_MAX+1u&&SIGNATURE_BUCKETS<=UINT16_MAX+1u,
               "type interning keeps a power-of-two table at most half full");
#define ARRAY_UNSIZED (~0ull)
#define ARRAY_RUNTIME (1ull<<63)
#define ARRAY_PROTOTYPE (ARRAY_RUNTIME|(1ull<<62))
enum { RUNTIME_EXTENT_CAP=384 };
typedef struct { U64 count; U32 node,element,site,home,group; } RuntimeExtent;
static RuntimeExtent runtime_extents[RUNTIME_EXTENT_CAP];
static U32 nruntime_extents,nprototype_extents,nextent_groups;
static int capture_parameters;
static DerivedType derived[DERIVED_CAP];
static Signature signatures[SIGNATURE_CAP];
/* Each interned signature owns only its actual parameter types. */
enum { SIGNATURE_PARAMETER_CAP=COZAIC_LARGE_HOST?UINT16_MAX:SIGNATURE_CAP*LIM_ARGS };
static U16 signature_parameters[SIGNATURE_PARAMETER_CAP];
static U32 nsignature_parameters;
_Static_assert(SIGNATURE_PARAMETER_CAP<=UINT16_MAX,"signature parameter offsets fit one halfword");
static const U16 *signature_params(const Signature *sig){
    return signature_parameters+sig->first_param;
}
static U16 derived_buckets[DERIVED_BUCKETS],signature_buckets[SIGNATURE_BUCKETS];
static U32 nderived,nsignatures;
static int agg(U32 type){return type-RECORD_BASE<LIM_RECORDS;}
static int word_pair(U32 type){return agg(type)&&(records[type-RECORD_BASE].flags&RECORD_WORD_PAIR);}
/* This describes expression values, not the ABI memory class. */
static int floating_type(U32 type){return type-TY_FLOAT<=TY_LDOUBLE-TY_FLOAT;}
static int complex_type(U32 type){return type-TY_FLOAT_COMPLEX<=TY_LDOUBLE_COMPLEX-TY_FLOAT_COMPLEX;}
static int floating_or_complex(U32 type){return type-TY_FLOAT<=TY_LDOUBLE_COMPLEX-TY_FLOAT;}
static U32 complex_component(U32 type){return type-(TY_FLOAT_COMPLEX-TY_FLOAT);}
static int composite_value(U32 type){return complex_type(type)||(agg(type)&&!word_pair(type));}
static U32 default_argument_type(U32 type){
    if(type==TY_FLOAT)return TY_DOUBLE;
    return value_integer(type)?promote(type):type;
}
static int floating_operands(U32 a,U32 b){
    return (a|b)>=TY_FLOAT&&(floating_or_complex(a)||floating_or_complex(b));
}
static int needs_abi_plan(U32 type){return floating_or_complex(type)||(agg(type)&&!word_pair(type));}
static int complete_record(U32 type,U32 use){
    return records[type-RECORD_BASE].complete_at<=use;
}
static int derived_type(U32 type){return type-DERIVED_BASE<DERIVED_CAP;}
static int function_type(U32 type){return type-SIGNATURE_BASE<SIGNATURE_CAP;}
static int array_type(U32 type){return derived_type(type)&&derived[type-DERIVED_BASE].extent!=0;}
static int pointer_type(U32 type){
    return opaque_pointer(type)||(derived_type(type)&&!derived[type-DERIVED_BASE].extent);
}
static U32 derived_type_id(U32 element,U64 extent){
    const U32 key=(element*0x9e3779b9u)^((U32)extent*0x85ebca6bu)^((U32)(extent>>32)*0xc2b2ae35u);
    U32 bucket=(key^(key>>16))&(DERIVED_BUCKETS-1u);
    for(;;){
        const U32 i=derived_buckets[bucket]-1u;
        if(i>=nderived||derived[i].bucket!=bucket)break;
        const DerivedType *entry=derived+i;
        if(entry->element==element&&entry->extent==extent)return DERIVED_BASE+i;
        bucket=(bucket+1u)&(DERIVED_BUCKETS-1u);
    }
    if(nderived==(hosted_language?DERIVED_CAP:COMPACT_DERIVED)){
        fail(tok[pos].offset,"too many derived types");return TY_INT;
    }
    derived[nderived]=(DerivedType){.extent=extent,.element=(U16)element,.bucket=(U16)bucket};
    derived_buckets[bucket]=(U16)(nderived+1u);
    return DERIVED_BASE+nderived++;
}
static U32 signature_type(U32 result,const U32 *params,U32 count,U32 style){
    U32 key=(result+count*0x9e3779b9u)^(style<<18);
    for(U32 i=0;i<count;i++)key=(key^params[i])*16777619u;
    U32 bucket=(key^(key>>16))&(SIGNATURE_BUCKETS-1u);
    for(;;){
        const U32 i=signature_buckets[bucket]-1u;
        if(i>=nsignatures||signatures[i].bucket!=bucket)break;
        const Signature *sig=signatures+i;
        if(sig->result==result&&sig->count==count&&sig->style==style){
            const U16 *existing=signature_params(sig);
            U32 j=0;
            while(j<count&&params[j]==existing[j])++j;
            if(j==count)return SIGNATURE_BASE+i;
        }
        bucket=(bucket+1u)&(SIGNATURE_BUCKETS-1u);
    }
    if(nsignatures==(hosted_language?SIGNATURE_CAP:COMPACT_SIGNATURES)){fail(tok[pos].offset,"too many function types");return TY_INT;}
#if COZAIC_LARGE_HOST
    if(count>SIGNATURE_PARAMETER_CAP-nsignature_parameters){
        fail(tok[pos].offset,"too many function type parameters");return TY_INT;
    }
#endif
    Signature *sig=signatures+nsignatures;
    sig->result=(U16)result;sig->count=(U16)count;
    sig->style=(U8)style;sig->bucket=(U16)bucket;
    sig->first_param=(U16)nsignature_parameters;
    sig->abi_plan=(U8)(style==SIG_VARIADIC||needs_abi_plan(result));
    for(U32 i=0;i<count;i++){
        signature_parameters[nsignature_parameters++]=(U16)params[i];
        sig->abi_plan|=(U8)needs_abi_plan(params[i]);
    }
    signature_buckets[bucket]=(U16)(nsignatures+1u);
    return SIGNATURE_BASE+nsignatures++;
}
static U32 pointer_to(U32 type){
    switch(type){
    case TY_CHAR|QUAL_CONST:return TY_PCONST_CHAR;
    case TY_U8|QUAL_CONST:return TY_PCONST_UCHAR;
    case TY_U8:return TY_PUCHAR;
    case TY_ULONG:return TY_PULONG;
    default:return derived_type_id(type,0);
    }
}
static U32 pointed_type(U32 type){
    switch(type){
    case TY_PCONST_CHAR:return TY_CHAR|QUAL_CONST;
    case TY_PCONST_UCHAR:return TY_U8|QUAL_CONST;
    case TY_PUCHAR:return TY_U8;
    case TY_PULONG:return TY_ULONG;
    default:
        if(derived_type(type))return derived[type-DERIVED_BASE].element;
        return NO_TYPE;
    }
}
/* In C17, qualifying an array typedef qualifies its element type.
 * Keep that rule in type construction so decay never drops it. */
static U32 qualify(U32 type,U32 qualifiers){
    if(!qualifiers)return type;
    const U32 plain=unqualified(type);
    if(array_type(plain)){
        const DerivedType *array=derived+plain-DERIVED_BASE;
        const U32 element=qualify(array->element,qualifiers);
        return derived_type_id(element,array->extent);
    }
    return type|qualifiers;
}
static U64 array_extent(U32 type){return derived[unqualified(type)-DERIVED_BASE].extent;}
static int variable_extent(U64 extent){return extent>=ARRAY_RUNTIME&&extent!=ARRAY_UNSIZED;}
static int runtime_array(U32 type){return array_type(type)&&variable_extent(array_extent(type));}
static int variably_modified(U32 type){
    for(;;){
        type=unqualified(type);
        if(type<TY_DERIVED)return 0;
        if(runtime_array(type))return 1;
        if(!array_type(type)&&!pointer_type(type))return 0;
        type=pointed_type(type);
    }
}
static int compatible_type(U32 a,U32 b){
    if(a==b)return 1;
    if((a&QUALIFIERS)!=(b&QUALIFIERS))return 0;
    a=unqualified(a);b=unqualified(b);
    if(pointer_type(a)&&pointer_type(b))return compatible_type(pointed_type(a),pointed_type(b));
    if(array_type(a)&&array_type(b)){
        const DerivedType *l=derived+a-DERIVED_BASE,*r=derived+b-DERIVED_BASE;
        return (l->extent==r->extent||l->extent==ARRAY_UNSIZED||r->extent==ARRAY_UNSIZED||
                variable_extent(l->extent)||variable_extent(r->extent))&&
               compatible_type(l->element,r->element);
    }
    if(function_type(a)&&function_type(b)){
        const Signature *l=signatures+a-SIGNATURE_BASE,*r=signatures+b-SIGNATURE_BASE;
        if(!compatible_type(l->result,r->result))return 0;
        if((l->style==SIG_VARIADIC)!=(r->style==SIG_VARIADIC))return 0;
        if(l->style==SIG_UNPROTOTYPED||r->style==SIG_UNPROTOTYPED){
            const Signature *prototype=l->style==SIG_UNPROTOTYPED?r:l;
            const U16 *params=signature_params(prototype);
            for(U32 i=0;i<prototype->count;i++)
                if(narrow_integer(params[i])||params[i]==TY_FLOAT)return 0;
            return 1;
        }
        if(l->count!=r->count)return 0;
        const U16 *left=signature_params(l),*right=signature_params(r);
        for(U32 i=0;i<l->count;i++)if(!compatible_type(left[i],right[i]))return 0;
        return 1;
    }
    return !(enum_type(a)&&enum_type(b))&&representation(a)==representation(b);
}
/* Called only after compatibility has been established. In particular,
 * an incomplete array inherits the bound of its complete counterpart. */
static U32 composite_type(U32 a,U32 b){
    if(a==b)return a;
    const U32 qualifiers=a&QUALIFIERS;
    a=unqualified(a);b=unqualified(b);
    if(pointer_type(a))return pointer_to(composite_type(pointed_type(a),pointed_type(b)))|qualifiers;
    if(array_type(a)){
        U64 extent=array_extent(a),right=array_extent(b);
        if(extent==ARRAY_UNSIZED||extent==ARRAY_PROTOTYPE||
           (variable_extent(extent)&&right<ARRAY_RUNTIME))extent=right;
        return derived_type_id(composite_type(pointed_type(a),pointed_type(b)),extent);
    }
    if(function_type(a)){
        const Signature *left=signatures+a-SIGNATURE_BASE,*right=signatures+b-SIGNATURE_BASE;
        const Signature *prototype=left->style==SIG_UNPROTOTYPED?right:left;
        const U16 *lp=signature_params(left),*rp=signature_params(right);
        U32 params[prototype->count?prototype->count:1u];
        for(U32 i=0;i<prototype->count;i++)
            params[i]=left->style==SIG_UNPROTOTYPED?rp[i]:right->style==SIG_UNPROTOTYPED?lp[i]:
                      composite_type(lp[i],rp[i]);
        return signature_type(composite_type(left->result,right->result),params,prototype->count,
                              prototype->style)|qualifiers;
    }
    return a|qualifiers;
}
/* SysV carrier width does not give a pointer integer rank or operations. */
static int qword_scalar(U32 type){return wide_integer(type)||pointer_type(type);}
static U32 object_bytes(U32 type){
    const U32 ty=unqualified(type);
    if(ty<=TY_ULLONG)return 4u<<(ty>=TY_LONG);
    if(narrow_integer(ty))return ty==TY_S16||ty==TY_U16?2u:1u;
    if(floating_type(ty))return 4u<<(ty-TY_FLOAT);
    if(complex_type(ty))return 8u<<(ty-TY_FLOAT_COMPLEX);
    return 4u<<(word_pair(ty)||pointer_type(ty));
}
static U64 object_size(U32 ty){
    ty=unqualified(ty);
    if(ty<TY_DERIVED)return object_bytes(ty);
    if(agg(ty))return records[ty-RECORD_BASE].size;
    if(!array_type(ty))return object_bytes(ty);
    const DerivedType *t=derived+ty-DERIVED_BASE;
    if(variable_extent(t->extent))return 0;
    return t->extent*object_size(t->element);
}
static U32 object_alignment(U32 ty){
    ty=unqualified(ty);
    while(array_type(ty))ty=unqualified(pointed_type(ty));
    if(complex_type(ty))return object_bytes(complex_component(ty));
    return agg(ty)?records[ty-RECORD_BASE].alignment:object_bytes(ty);
}
#include "x86-64/sysv-carriers.inc"

static U32 integer_width(U32 ty){return object_bytes(ty)*8u;}
static U64 integer_mask(U32 ty){return ~0ull>>(64u-integer_width(ty));}
static U64 integer_bits(U64 value,U32 ty){
    if(ty==TY_BOOL)return value!=0;
    const U64 mask=integer_mask(ty),sign=(mask>>1)+1;
    const U64 low=value&mask;
    return low|(!unsigned_integer(ty)&&(low&sign)?~mask:0ull);
}
HOST_COLD static int same_extended_name(const Tok *a,const Tok *b){
    return pp_same_name(source+a->offset,a->len,source+b->offset,b->len);
}
static int names(U32 a,U32 b){
    const Tok *left=tok+a,*right=tok+b;
    return same(left->offset,left->len,right->offset,right->len)||
           (HOST_UNLIKELY(ucn_names)&&same_extended_name(left,right));
}
static U32 identifier_length(U32 name){
    const Tok *t=tok+name;
    return HOST_UNLIKELY(ucn_names)?encode_identifier(source+t->offset,t->len,0,0):t->len;
}
static void write_identifier(Buf *b,U32 name){
    const Tok *t=tok+name;
    if(HOST_UNLIKELY(ucn_names))encode_identifier(source+t->offset,t->len,b,0);
    else bytes(b,source+t->offset,t->len);
}
/* Small scopes use their existing scan. Populated scopes share the
 * identifier's cached hash from the otherwise unused token value.
 * See test/perf/preprocessing.md for the paired lookup benchmarks. */
enum { NAME_BUCKETS=256, NAME_INDEX_MIN=8 };
enum { LOCAL_BUCKETS=512 };
_Static_assert(LIM_LOCAL<=UINT16_MAX&&!(LOCAL_BUCKETS&(LOCAL_BUCKETS-1u)),
               "one-based local slots fit the bucket heads");
static U32 name_hash(U32 name){
    Tok *t=tok+name;
    if(t->value)return t->value;
    U32 h=2166136261u;
    const U32 end=t->offset+t->len;
    for(U32 i=t->offset;i<end;i++)h=(h^source[i])*16777619u;
    return t->value=finish_name_hash(h);
}
static int main_name(U32 name){
    return tok[name].len==4&&word_equal(source+tok[name].offset,"main",4);
}
static U32 tag_type(U32 use){
    for(U32 i=ntags;i;--i){
        const U32 tag=tags[i-1].name;
        if(tag<use&&in_parameter_scope(tags[i-1].parameters,use)&&names(use,tag))return tags[i-1].type;
    }
    return NO_TYPE;
}
static U32 alias_type(U32 use);
static int scalar_head(U32 k){
    return k==T_INT||k==T_UNSIGNED||k==T_LONG||k==T_SIGNED||k==T_SHORT||k==T_CHAR||k==T_BOOL||k==T_FLOAT||k==T_DOUBLE||k==T_COMPLEX;
}
/* Type specifiers are order independent. Only long may appear twice;
 * signedness and int can accompany the permitted width specifiers. */
static U32 type_qualifier(U32 kind){
    return kind==T_CONST?QUAL_CONST:kind==T_VOLATILE?QUAL_VOLATILE:
           kind==T_RESTRICT?QUAL_RESTRICT:kind==T_ATOMIC?QUAL_ATOMIC:0;
}
static U32 take_qualifiers(void){
    U32 qualifiers=0,flag;
    while((flag=type_qualifier(cur()))!=0){qualifiers|=flag;++pos;}
    return qualifiers;
}
/* The enclosing declaration needs the parsed form, not the first raw token. */
enum { SPEC_OTHER, SPEC_TAG, SPEC_TAGLESS_RECORD };
/* The low two flag bits keep a symbol's explicitly selected visibility.
 * Untouched declarations preserve ordinary linkage and layout. */
enum { VISIBILITY_UNSPECIFIED, VISIBILITY_DEFAULT, VISIBILITY_HIDDEN };
enum { GNU_VISIBILITY_MASK=3u, GNU_MALLOC=4u, GNU_NOINLINE=8u, GNU_PACKED=16u };
enum GnuAttributeContext { GNU_DECLARATION, GNU_RECORD };
typedef struct { U8 flags,size_arg,count_arg; } GnuAttributes;
typedef struct {
    U32 storage,alignment;
    U8 inline_specifier,noreturn_specifier,aligned,thread_storage,form;
    GnuAttributes gnu;
} DeclarationSpecifiers;
static U8 gnu_visibility(const GnuAttributes *attr){return attr->flags&GNU_VISIBILITY_MASK;}
static int gnu_function_hints(const GnuAttributes *attr){
    return (attr->flags&(GNU_MALLOC|GNU_NOINLINE))||attr->size_arg;
}
static int gnu_declaration_attributes(const GnuAttributes *attr){
    return gnu_visibility(attr)||gnu_function_hints(attr);
}
static void merge_visibility(U8 *current,U8 visibility,U32 site){
    if(*current&&*current!=visibility)
        fail(tok[site].offset,"conflicting symbol visibility");
    else *current=visibility;
}
static U8 visibility_value(void){
    const U32 start=pos;
    U32 end;
    if(string_sequence(start,&end)!=STRING_BYTE||end==start){
        fail(tok[start].offset,"visibility requires a plain string literal");return 0;
    }
    const U32 units=string_units(start,end,STRING_BYTE);
    const char *expected=units==7u?"hidden":units==8u?"default":0;
    if(expected){
        U32 i=0;
        for(U32 part=start;part<end;++part){
            const Tok *segment=tok+part;
            U32 a=segment->offset+1u,stop=segment->offset+segment->len;
            while(a+1u<stop){
                U32 count;
                if(string_unit(&a,stop,STRING_BYTE,&count)!=(U8)expected[i]||count!=1u)goto unsupported;
                ++i;
            }
        }
        pos=end;
        return units==7u?VISIBILITY_HIDDEN:VISIBILITY_DEFAULT;
    }
unsupported:
    fail(tok[start].offset,"only hidden and default symbol visibility are supported");return 0;
}
static U8 gnu_parameter_index(void){
    const Tok *t=tok+pos;
    if(t->kind!=T_NUMBER||!digit(source[t->offset])||!t->value||t->value>LIM_ARGS){
        fail(t->offset,"alloc_size requires a positive parameter index");return 0;
    }
    ++pos;return (U8)t->value;
}
static void gnu_attribute(GnuAttributes *attr,enum GnuAttributeContext context){
    const U32 site=need(T_ID,"expected GNU attribute name");
    if(errmsg)return;
    const Tok *token=tok+site;
    const U8 *name=source+token->offset;
    U32 length=token->len;
    if(length>4u&&name[0]=='_'&&name[1]=='_'&&name[length-2u]=='_'&&name[length-1u]=='_'){
        name+=2u;length-=4u;
    }
#define ATTRIBUTE(word) (length==sizeof(word)-1u&&word_equal(name,word,length))
    if(context==GNU_RECORD){
        if(ATTRIBUTE("packed"))attr->flags|=GNU_PACKED;
        else fail(token->offset,"unsupported GNU record attribute");
    }else if(ATTRIBUTE("visibility")){
        need('(',"expected ( after visibility");
        if(errmsg)return;
        const U8 value=visibility_value();
        need(')',"expected ) after visibility value");
        if(errmsg)return;
        U8 previous=gnu_visibility(attr);
        merge_visibility(&previous,value,site);
        attr->flags=(attr->flags&~GNU_VISIBILITY_MASK)|previous;
    }else if(ATTRIBUTE("noinline"))attr->flags|=GNU_NOINLINE;
    else if(ATTRIBUTE("malloc"))attr->flags|=GNU_MALLOC;
    else if(ATTRIBUTE("alloc_size")){
        if(attr->size_arg){fail(token->offset,"duplicate alloc_size attribute");return;}
        need('(',"expected ( after alloc_size");
        if(errmsg)return;
        attr->size_arg=gnu_parameter_index();
        if(!errmsg&&take(','))attr->count_arg=gnu_parameter_index();
        need(')',"expected ) after alloc_size");
    }else fail(token->offset,"unsupported GNU declaration attribute");
#undef ATTRIBUTE
}
static void gnu_attributes(GnuAttributes *attr,enum GnuAttributeContext context){
    ++pos; /* __attribute__ */
    need('(',"expected ( after __attribute__");
    need('(',"expected another ( after __attribute__");
    while(cur()!=')'&&!errmsg){
        gnu_attribute(attr,context);
        if(errmsg||!take(','))break;
    }
    need(')',"expected ) after GNU attributes");
    need(')',"expected ) after GNU attribute list");
}
static void check_gnu_function_hints(const GnuAttributes *attr,U32 type,U32 name){
    if(!function_type(type)){
        fail(tok[name].offset,"GNU function attributes require a function declaration");return;
    }
    const Signature *sig=signatures+type-SIGNATURE_BASE;
    if(((attr->flags&GNU_MALLOC)||attr->size_arg)&&!pointer_type(sig->result)){
        fail(tok[name].offset,"allocation attributes require a pointer return type");return;
    }
    if(attr->size_arg){
        const U16 *params=signature_params(sig);
        if(attr->size_arg>sig->count||!value_integer(unqualified(params[attr->size_arg-1u]))||
           (attr->count_arg&&(attr->count_arg>sig->count||!value_integer(unqualified(params[attr->count_arg-1u])))))
            fail(tok[name].offset,"alloc_size must name integer parameters");
    }
}
static void alignment_specifiers(Build *x,U32 *alignment);
static int declaration_attribute(U32 kind){
    return kind-T_EXTERN<=T_TYPEDEF-T_EXTERN||kind-T_STATIC<=T_INLINE-T_STATIC||
           kind-T_AUTO<=T_NORETURN-T_AUTO||kind==T_GNU_ATTRIBUTE;
}
static int take_declaration_attribute(Build *x,DeclarationSpecifiers *spec,U32 kind){
    if(!spec||!declaration_attribute(kind))return 0;
    if(kind==T_GNU_ATTRIBUTE){gnu_attributes(&spec->gnu,GNU_DECLARATION);return 1;}
    if(kind==T_ALIGNAS){
        spec->aligned=1;alignment_specifiers(x,&spec->alignment);return 1;
    }
    const U32 site=pos++;
    if(kind==T_INLINE)spec->inline_specifier=1;
    else if(kind==T_NORETURN)spec->noreturn_specifier=1;
    else if(kind==T_THREAD_LOCAL){
        if(spec->thread_storage)fail(tok[site].offset,"duplicate _Thread_local specifier");
        spec->thread_storage=1;
    }else if(spec->storage)fail(tok[site].offset,"multiple storage-class specifiers");
    else spec->storage=kind;
    return 1;
}
static U32 declaration_qualifiers(Build *x,DeclarationSpecifiers *spec){
    U32 qualifiers=0;
    while(!errmsg){
        const U32 kind=cur(),flag=type_qualifier(kind);
        if(kind==T_ATOMIC&&tok[pos+1u].kind=='(')break;
        if(flag){qualifiers|=flag;++pos;}
        else if(!take_declaration_attribute(x,spec,kind))break;
    }
    return qualifiers;
}
static U32 scalar_type(Build *x,U32 *qualified,DeclarationSpecifiers *attributes){
    enum { SPEC_INT=1,SPEC_SHORT=2,SPEC_CHAR=4,SPEC_BOOL=8,SPEC_SIGNED=16,SPEC_UNSIGNED=32,
           SPEC_FLOAT=64,SPEC_DOUBLE=128,SPEC_COMPLEX=256 };
    const U32 start=pos;
    const U32 next=tok[start+1u].kind;
    if(!scalar_head(next)&&!type_qualifier(next)&&(!attributes||!declaration_attribute(next))){
        const U32 k=tok[pos++].kind;
        switch(k){
        case T_INT:case T_SIGNED:return TY_INT;
        case T_UNSIGNED:return TY_UINT;
        case T_LONG:return TY_LONG;
        case T_CHAR:return TY_CHAR;
        case T_SHORT:return TY_S16;
        case T_FLOAT:return TY_FLOAT;
        case T_DOUBLE:return TY_DOUBLE;
        case T_COMPLEX:fail(tok[start].offset,"_Complex requires a real floating type");return TY_INT;
        default:return TY_BOOL; /* scalar_head bounds this call. */
        }
    }
    U32 spec=0,longs=0;
    while(!errmsg){
        const U32 site=pos,k=cur(),flag=type_qualifier(k);
        if(flag){*qualified|=flag;++pos;continue;}
        if(!scalar_head(k)){
            if(take_declaration_attribute(x,attributes,k))continue;
            break;
        }
        ++pos;
        if(k==T_LONG&&++longs<=2)continue;
        const U32 bit=k==T_INT?SPEC_INT:k==T_SHORT?SPEC_SHORT:k==T_CHAR?SPEC_CHAR:
                      k==T_BOOL?SPEC_BOOL:k==T_SIGNED?SPEC_SIGNED:k==T_UNSIGNED?SPEC_UNSIGNED:
                      k==T_FLOAT?SPEC_FLOAT:k==T_DOUBLE?SPEC_DOUBLE:k==T_COMPLEX?SPEC_COMPLEX:0;
        if(!bit||(spec&bit)){fail(tok[site].offset,"repeated integer type specifier");return TY_INT;}
        spec|=bit;
    }
    const U32 domain=(spec&SPEC_COMPLEX)?TY_FLOAT_COMPLEX-TY_FLOAT:0u;
    if(domain)complex_values=1;
    spec&=~SPEC_COMPLEX;
    if(spec==SPEC_FLOAT&&!longs)return TY_FLOAT+domain;
    if(spec==SPEC_DOUBLE&&longs<2)return (longs?TY_LDOUBLE:TY_DOUBLE)+domain;
    const U32 sign=spec&(SPEC_SIGNED|SPEC_UNSIGNED);
    const U32 uns=(spec&SPEC_UNSIGNED)!=0;
    const U32 width=spec&(SPEC_SHORT|SPEC_CHAR|SPEC_BOOL);
    if(!domain&&!(spec&(SPEC_FLOAT|SPEC_DOUBLE))&&sign!=(SPEC_SIGNED|SPEC_UNSIGNED)){
        if(width==SPEC_BOOL&&!longs&&spec==SPEC_BOOL)return TY_BOOL;
        if(width==SPEC_CHAR&&!longs&&!(spec&SPEC_INT))return sign?TY_S8+uns:TY_CHAR;
        if(width==SPEC_SHORT&&!longs)return TY_S16+uns;
        if(!width)return (longs==2?TY_LLONG:longs?TY_LONG:TY_INT)+uns;
    }
    fail(tok[start].offset,"invalid combination of integer type specifiers");
    return TY_INT;
}
static const char narrow_main[]="narrow integer types are outside the main entry-point subset";
static const char narrow_visible[]="narrow integer transport requires a visible function declaration";
static U32 enum_specifier(Build *x);
static U32 record_specifier(Build *x,U8 *form);
static U32 type_name(Build *x,U32 hint);
static void static_assertion(Build *x);
static int integer_constant_expression(Build *x,U64 *value,U32 *type,const char *required);
static U32 visible_alias(Build *x,U32 use);
/* The platform va_list is an array of one cursor record. Keep the record
 * private and intern the ordinary array and pointer identities on demand. */
static U32 va_list_type(void){
    if(!va_record){
        if(nrecords==(hosted_language?LIM_RECORDS:COMPACT_RECORDS)){fail(tok[pos].offset,"too many record types");return TY_INT;}
        va_record=RECORD_BASE+nrecords;
        records[nrecords++]=(Record){.size=24,.alignment=8};
    }
    return derived_type_id(va_record,1);
}
static U32 type_hint(Build *x){
    const U32 k=cur();
    if(k==T_ID)return visible_alias(x,pos);
    if(scalar_head(k)||type_qualifier(k)||k==T_VOID||k==T_STRUCT||k==T_UNION||k==T_ENUM||k==T_VA_LIST)return TYPE_KEYWORD;
    return NO_TYPE;
}
static U32 declaration_specifiers(Build *x,U32 hint,DeclarationSpecifiers *spec){
    const U32 start=pos,head=cur();
    if(head==T_INT||head==T_UNSIGNED){
        const U32 next=tok[pos+1u].kind;
        if(next==T_ID||next==')'||next==','||next=='*'||next=='['||next=='('){
            ++pos;return head==T_INT?TY_INT:TY_UINT;
        }
    }
    U32 qualifiers=declaration_qualifiers(x,spec);
    U32 type=pos!=start||hint==NO_TYPE?type_hint(x):hint;
    if(type==TYPE_KEYWORD){
        const U32 k=cur();
        if(scalar_head(k))type=scalar_type(x,&qualifiers,spec);
        else if(take(T_ATOMIC)){
            need('(',"expected ( after _Atomic");
            type=type_name(x,NO_TYPE);
            need(')',"expected ) after atomic type");
            if(type&QUALIFIERS)fail(tok[start].offset,"_Atomic type specifier requires an unqualified type");
            qualifiers|=QUAL_ATOMIC;
        }
        else if(take(T_VOID))type=TY_VOID;
        else if(take(T_VA_LIST))type=va_list_type();
        else if(k==T_ENUM){
            if(spec)spec->form=SPEC_TAG;
            type=enum_specifier(x);
        }else if(k==T_STRUCT||k==T_UNION)type=record_specifier(x,spec?&spec->form:0);
    }else if(type!=NO_TYPE)++pos;
    if(type==NO_TYPE||type==TYPE_KEYWORD){
        fail(tok[pos].offset,"expected int, unsigned int, or declared type name");return TY_INT;
    }
    qualifiers|=declaration_qualifiers(x,spec);
    if(qualifiers&QUAL_ATOMIC){
        const U32 plain=unqualified(type);
        if(plain==TY_VOID||array_type(plain)||function_type(plain))
            fail(tok[start].offset,"_Atomic requires a non-array object type");
        if(agg(plain)){
            Record *record=records+plain-RECORD_BASE;
            if(record->flags&(RECORD_PACKED|RECORD_PACKED_MEMBER))
                fail(tok[start].offset,"atomic objects with packed layout are not supported");
            else if(record->complete_at==NO_TYPE)record->flags|=RECORD_ATOMIC_FORWARD;
        }
    }
    return qualify(type,qualifiers&~QUAL_RESTRICT)|(qualifiers&QUAL_RESTRICT);
}
static U32 declaration_type(Build *x,U32 hint){return declaration_specifiers(x,hint,0);}

enum { DECL_POINTER, DECL_ARRAY, DECL_FUNCTION, DECL_IDENTIFIER_FUNCTION };
enum { DECL_CAP=96, DECL_PARAM_CAP=512, DECLARATOR_DEPTH=96, RECORD_DEPTH=64, AGGREGATE_DEPTH=48 };
enum { DECL_ARRAY_STATIC=1u };
typedef struct { U64 extent; U16 kind,detail,qualifiers,count; } DeclPart;
typedef struct { U32 type,name; int register_object; } DeclParameter;
typedef struct { DeclParameter params[LIM_ARGS]; U32 identifiers,scope,begin; } DeclFormals;
typedef struct ParameterScope {
    struct ParameterScope *outer;
    DeclParameter params[LIM_ARGS];
    U32 count,begin,first_enum,range;
} ParameterScope;
static ParameterScope *parameter_scope;
static U32 parameter_range(void){
    if(!parameter_scope)return 0;
    if(!parameter_scope->range){
        if(nparameter_ranges+1u==PARAMETER_RANGES){
            fail(tok[pos].offset,"too many parameter type scopes");return 0;
        }
        parameter_scope->range=++nparameter_ranges;
        parameter_ranges[nparameter_ranges]=(ParameterRange){(TokenIndex)parameter_scope->begin,(TokenIndex)LIM_TOKENS};
    }
    return parameter_scope->range;
}
static U32 parameter_tag_scope(void){
    return parameter_scope?(parameter_scope->range?parameter_scope->range:NO_TYPE):0;
}
typedef struct { U32 bits; TokenIndex name; U16 scope; } ParameterEnumerator;
static ParameterEnumerator parameter_enums[LIM_FILE_ENUMERATORS];
static U32 nparameter_enums;
static int parameter_enum_value(U32 use,U32 *bits){
    for(U32 i=nparameter_enums;i;){
        const ParameterEnumerator *entry=parameter_enums+--i;
        if(entry->name<use&&in_parameter_scope(entry->scope,use)&&names(entry->name,use)){
            if(bits)*bits=entry->bits;
            return 1;
        }
    }
    return 0;
}
static int array_bound(Build *x,U64 *extent,U32 *node);
static U32 variable_array_type(Build *x,U32 element,U64 extent,U32 node,U32 site);
static DeclPart decl_parts[DECL_CAP];
static DeclParameter decl_parameters[DECL_PARAM_CAP];
static U32 ndecl_parts,ndecl_parameters,decl_depth;
enum NameRequirement { DECL_ABSTRACT, DECL_PARAMETER, DECL_NEEDS_NAME };
static U32 declarator(Build*,U32,enum NameRequirement,U32*,DeclFormals*);
static void declarator_part(DeclPart part){
    if(ndecl_parts==DECL_CAP)fail(tok[pos].offset,"declarator is too complex");
    else decl_parts[ndecl_parts++]=part;
}
static U32 parameter_type(Build *x,DeclarationSpecifiers *spec){
    const U32 base=declaration_specifiers(x,NO_TYPE,spec);
    if((spec->storage&&spec->storage!=T_REGISTER)||spec->aligned||spec->inline_specifier||spec->noreturn_specifier||spec->thread_storage||gnu_declaration_attributes(&spec->gnu))
        fail(tok[pos].offset,"invalid parameter declaration specifier");
    return base;
}
static DeclParameter parameter_declarator(Build *x,U32 base,int register_object){
    U32 name=0;
    U32 type=declarator(x,base,DECL_PARAMETER,&name,0);
    if(unqualified(type)==TY_VOID)fail(tok[pos].offset,"parameter requires an object type");
    else if(function_type(unqualified(type)))type=pointer_to(type);
    else if(array_type(unqualified(type)))type=pointer_to(pointed_type(unqualified(type)));
    return (DeclParameter){type,name,register_object};
}
static void declarator_parameters(Build *x){
    ParameterScope scope;
    scope.outer=parameter_scope;scope.count=0;
    scope.begin=pos;scope.first_enum=nparameter_enums;scope.range=0;
    parameter_scope=&scope;
    const int identifiers=cur()==T_ID&&visible_alias(x,pos)==NO_TYPE;
    U32 style=cur()==')'?SIG_UNPROTOTYPED:SIG_PROTOTYPE;
    if(cur()==T_VOID&&tok[pos+1].kind==')')++pos;
    else if(style==SIG_PROTOTYPE)do{
        if(!identifiers&&scope.count&&take(T_ELLIPSIS)){style=SIG_VARIADIC;break;}
        if(scope.count==LIM_ARGS){fail(tok[pos].offset,"too many parameters");break;}
        DeclParameter param;
        if(identifiers){
            if(cur()!=T_ID){fail(tok[pos].offset,"expected parameter identifier");break;}
            param=(DeclParameter){.name=pos++,.type=NO_TYPE};
        }else{
            DeclarationSpecifiers spec={0};
            const U32 base=parameter_type(x,&spec);
            param=parameter_declarator(x,base,spec.storage==T_REGISTER);
        }
        const U32 name=param.name;
        for(U32 i=0;!errmsg&&name&&i<scope.count;i++)
            if(scope.params[i].name&&names(name,scope.params[i].name))
                fail(tok[name].offset,"duplicate parameter name");
        scope.params[scope.count++]=param;
    }while(!errmsg&&take(','));
    parameter_scope=scope.outer;
    need(')',"expected closing parenthesis");
    if(scope.range)parameter_ranges[scope.range].end=(TokenIndex)pos;
    if(errmsg)return;
    const U32 count=scope.count;
    if(count>DECL_PARAM_CAP-ndecl_parameters){
        fail(tok[pos].offset,"too many parameters in declarator");return;
    }
    U32 first=ndecl_parameters;
    for(U32 i=0;i<count;i++)decl_parameters[ndecl_parameters++]=scope.params[i];
    declarator_part((DeclPart){.kind=identifiers?DECL_IDENTIFIER_FUNCTION:DECL_FUNCTION,.detail=(U16)first,
                               .extent=((U64)scope.begin<<16)|scope.range,
                               .count=(U16)count,.qualifiers=(U16)style});
}
static void declarator_shape(Build *x,enum NameRequirement requirement,U32 *name){
    if(errmsg)return;
    if(++decl_depth>DECLARATOR_DEPTH){
        fail(tok[pos].offset,"declarator nesting too deep");--decl_depth;return;
    }
    if(take('*')){
        U32 qualifiers=take_qualifiers();
        declarator_shape(x,requirement,name);
        if(!errmsg)declarator_part((DeclPart){.kind=DECL_POINTER,.qualifiers=(U16)qualifiers});
        --decl_depth;return;
    }
    const U32 next=cur()=='('?tok[pos+1].kind:T_END;
    if(next=='*'||next=='('||(next==T_ID&&requirement!=DECL_ABSTRACT&&
                            (requirement==DECL_NEEDS_NAME||visible_alias(x,pos+1)==NO_TYPE))){
        ++pos;
        declarator_shape(x,requirement,name);
        need(')',"expected ) after nested declarator");
    }else if(requirement!=DECL_ABSTRACT&&cur()==T_ID)*name=pos++;
    else if(requirement==DECL_NEEDS_NAME)fail(tok[pos].offset,"expected declaration name");
    while(!errmsg){
        if(take('('))declarator_parameters(x);
        else if(take('[')){
            const U32 site=pos;
            U32 qualifiers=take_qualifiers();
            if(take(T_STATIC))qualifiers|=DECL_ARRAY_STATIC|take_qualifiers();
            U64 extent=ARRAY_UNSIZED;
            U32 bound=0;
            if(cur()=='*'&&tok[pos+1u].kind==']'){
                if(!parameter_scope||capture_parameters){
                    fail(tok[site].offset,"[*] requires function prototype scope");break;
                }
                ++pos;extent=ARRAY_PROTOTYPE;++nprototype_extents;
            }else if(cur()!=']'){
                if(!array_bound(x,&extent,&bound))break;
                if(!extent)fail(tok[site].offset,"zero-length arrays are not supported");
                else if(extent>0x7fffffffffffffffULL&&extent!=ARRAY_PROTOTYPE)
                    fail(tok[site].offset,"array type exceeds the target object size");
            }else if(qualifiers&DECL_ARRAY_STATIC)fail(tok[site].offset,"static array parameter requires a bound");
            need(']',"expected ] after array length");
            if(!errmsg)declarator_part((DeclPart){.kind=DECL_ARRAY,.extent=extent,.detail=(U16)bound,
                                                 .qualifiers=(U16)qualifiers});
        }else break;
    }
    --decl_depth;
}
static U32 declarator(Build *x,U32 base,enum NameRequirement requirement,U32 *name,DeclFormals *formals){
    const U32 k=cur();
    /* A plain name or an omitted formal has no declarator operations.
     * Skip the scratch stack for the common scalar declaration. */
    if(!(base&QUAL_RESTRICT)){
        if(k==T_ID&&requirement!=DECL_ABSTRACT&&tok[pos+1].kind!='('&&tok[pos+1].kind!='['){
            *name=pos++;return base;
        }
        if(requirement!=DECL_NEEDS_NAME&&(k==','||k==')')){
            *name=0;return base;
        }
    }
    const U32 part_start=ndecl_parts,param_start=ndecl_parameters;
    *name=0;
    declarator_shape(x,requirement,name);
    if(!errmsg&&(base&QUAL_RESTRICT)){
        const U32 plain=unqualified(base);
        if(!pointer_type(plain))fail(tok[pos].offset,"restrict requires a pointer type");
        else if(function_type(unqualified(pointed_type(plain))))
            fail(tok[pos].offset,"restrict requires a pointer to an object");
    }
    U32 type=base;
    for(U32 i=ndecl_parts;i>part_start&&!errmsg;){
        const DeclPart *part=decl_parts+--i;
        const U32 plain=unqualified(type);
        if(part->kind==DECL_POINTER){
            if((part->qualifiers&QUAL_RESTRICT)&&function_type(plain))
                fail(tok[pos].offset,"restrict requires a pointer to an object");
            type=pointer_to(type)|part->qualifiers;
        }else if(part->kind==DECL_ARRAY){
            const int adjusts=requirement==DECL_PARAMETER&&i==part_start;
            if(part->qualifiers&&!adjusts){
                fail(tok[pos].offset,"array qualifiers require the outer parameter bound");break;
            }
            if(plain==TY_VOID||function_type(plain)||(enum_type(plain)&&!complete_enum(plain))||
               (agg(plain)&&(!complete_record(plain,pos)||(records[plain-RECORD_BASE].flags&RECORD_FLEXIBLE)))||
               (array_type(plain)&&array_extent(plain)==ARRAY_UNSIZED)){
                fail(tok[pos].offset,"array element must have a complete object type");break;
            }
            if(adjusts){
                if(part->detail)(void)variable_array_type(x,type,part->extent,part->detail,pos);
                type=pointer_to(type)|(part->qualifiers&QUALIFIERS);
            }else if(part->extent!=ARRAY_UNSIZED&&(part->extent==ARRAY_PROTOTYPE||runtime_array(plain))){
                type=variable_array_type(x,type,part->extent,part->detail,pos);
            }else{
                if(part->extent!=ARRAY_UNSIZED&&part->extent>0x7fffffffffffffffULL/object_size(type)){
                    fail(tok[pos].offset,"array type exceeds the target object size");break;
                }
                type=derived_type_id(type,part->extent);
            }
        }else{
            if(array_type(plain)||function_type(plain)){
                fail(tok[pos].offset,"function cannot return an array or function");break;
            }
            if(formals&&i==part_start){
                formals->scope=(U16)part->extent;
                formals->begin=(U32)(part->extent>>16);
            }
            if(part->kind==DECL_IDENTIFIER_FUNCTION){
                if(!formals||i!=part_start){
                    fail(tok[pos].offset,"identifier lists require a function definition");break;
                }
                formals->identifiers=part->count;
                for(U32 j=0;j<part->count;j++)formals->params[j]=decl_parameters[part->detail+j];
                type=signature_type(plain,0,0,SIG_UNPROTOTYPED);
                continue;
            }
            U32 params[part->count?part->count:1u];
            for(U32 j=0;j<part->count;j++){
                const DeclParameter *p=decl_parameters+part->detail+j;
                if(formals&&i==part_start)formals->params[j]=*p;
                params[j]=unqualified(p->type);
            }
            type=signature_type(plain,params,part->count,part->qualifiers);
        }
    }
    ndecl_parts=part_start;ndecl_parameters=param_start;
    return type;
}
static U32 type_name(Build *x,U32 hint){
    U32 unused,base=declaration_type(x,hint);
    return declarator(x,base,DECL_ABSTRACT,&unused,0);
}

static void alignment_specifiers(Build *x,U32 *alignment){
    while(take(T_ALIGNAS)&&!errmsg){
        const U32 site=pos-1u;
        need('(',"expected ( after _Alignas");
        const U32 hint=type_hint(x);
        U64 bound;
        if(hint==NO_TYPE){
            if(!integer_constant_expression(x,&bound,0,"expected constant alignment"))return;
        }else{
            const U32 type=unqualified(type_name(x,hint));
            if(type==TY_VOID||function_type(type)||(agg(type)&&!complete_record(type,site))||
               (array_type(type)&&array_extent(type)==ARRAY_UNSIZED)){
                fail(tok[site].offset,"alignment requires a complete object type");return;
            }
            bound=object_alignment(type);
        }
        need(')',"expected ) after alignment");
        if(bound>32768u||(bound&&(bound&(bound-1u)))){
            fail(tok[site].offset,"unsupported alignment");return;
        }
        if(bound>*alignment)*alignment=(U32)bound;
    }
}
static int validate_alignment(U32 type,U32 requested,U32 site){
    if(requested&&requested<object_alignment(type)){
        fail(tok[site].offset,"alignment would weaken the object type");return 0;
    }
    return 1;
}

enum { FN_DECL_ONLY, FN_PUBLIC_DEF, FN_LOCAL_DEF, FN_INLINE_DEF };
enum { OBJECT_REGISTER=1u<<16, FORMAL_REGISTER=1u<<11 };
#if COZAIC_LARGE_HOST
/* Bit 11 belongs to type identities in the large profile. The wider
 * name already leaves tail padding for the register flag. */
typedef struct { TokenIndex name; U16 type; U8 register_object; } Formal;
_Static_assert(sizeof(Formal)==8,"register flag fits native formal padding");
static U32 formal_object(const Formal *formal){
    return formal->type|(formal->register_object?OBJECT_REGISTER:0);
}
#else
typedef struct { TokenIndex name; U16 type; } Formal;
_Static_assert(RECORD_BASE+LIM_RECORDS<FORMAL_REGISTER&&(unsigned)FORMAL_REGISTER<QUAL_ATOMIC,
               "the compact formal flag does not overlap a type bit");
static U32 formal_object(const Formal *formal){
    const U32 bits=formal->type;
    return (bits&~FORMAL_REGISTER)|(bits&FORMAL_REGISTER?OBJECT_REGISTER:0);
}
#endif
/* Each named formal uses distinct type, name and delimiter tokens.
 * For large inputs the halfword slice index, not the token bound,
 * limits this otherwise packed array. */
enum { FORMAL_CAP=COZAIC_LARGE_HOST?UINT16_MAX:LIM_TOKENS/3u };
_Static_assert(LIM_TOKENS<=TOKEN_INDEX_MAX&&FORMAL_CAP<=UINT16_MAX,
               "formal names and their separate halfword slice indices fit");
static Formal formals[FORMAL_CAP];
static U32 nformals;
typedef struct {
    U32 start,code_end;
    TokenIndex name; U16 first_param,ty; TokenIndex begin,end;
    U16 signature; TokenIndex first_file_decl,first_prototype; U16 unprototyped;
    TokenIndex declarator_at; U16 result_base,entry_signature,formal_scope;
    U8 nparam,definition,used,internal,inline_declared;
    U8 external_definition:1,visibility:2;
} Fn;
_Static_assert((COZAIC_WIDE_HOST||sizeof(Fn)==40)&&LIM_ARGS<=UINT8_MAX&&LIM_TOKENS<=TOKEN_INDEX_MAX,
               "source-side function indices fit; preserve the compact symbol row");
static Fn fn[LIM_FN];
static U32 function_limit=ORDINARY_FN;
enum { DATA_DECLARED, DATA_TENTATIVE, DATA_DEFINED, DATA_LOCAL_ZERO, DATA_LOCAL_VALUE };
typedef struct {
    U64 value;
    U32 offset,payload;
    TokenIndex name; U16 ty,qualifiers,first_ref,ref_count,previous_type,alignment;
    U8 defined:3,used:1,block_only:1,thread_storage:1,visibility:2;
} Data;
_Static_assert(COZAIC_WIDE_HOST||sizeof(Data)==32,"object names, type identities and flags fit compact rows");
static Data data[LIM_DATA];
static U32 data_limit=ORDINARY_DATA;
static U32 nd,nblock_static;
enum { DATA_TYPE_CHANGES_CAP=1024 };
typedef struct { U32 at; U16 previous,type; } DataTypeChange;
static DataTypeChange data_type_changes[DATA_TYPE_CHANGES_CAP];
static U32 ndata_type_changes;
/* ELF needs the final type. A body parsed after all declarations still
 * uses the type that was visible at the source occurrence. */
static void complete_data_type(Data *d,U32 type,U32 at){
    if(type==d->ty)return;
    if(ndata_type_changes==DATA_TYPE_CHANGES_CAP){
        fail(tok[at].offset,"too many object type redeclarations");return;
    }
    data_type_changes[ndata_type_changes]=(DataTypeChange){at,d->previous_type,(U16)d->ty};
    d->previous_type=(U16)++ndata_type_changes;
    d->ty=type;
}
static U32 visible_data_type(const Data *d,U32 use){
    U32 type=d->ty;
    for(U32 i=d->previous_type;i;){
        const DataTypeChange *change=data_type_changes+i-1u;
        if(change->at<=use)break;
        type=change->type;i=change->previous;
    }
    return type;
}
static int readonly_data(const Data *d){
    U32 type=d->ty;
    while(array_type(type))type=pointed_type(type);
    return ((type|d->qualifiers)&QUAL_CONST)!=0;
}
static int ordinary_writable_data(const Data *d){
    return !d->thread_storage&&!readonly_data(d);
}
static int zero_fill_data(const Data *d){
    return d->payload==NO_TYPE&&!d->value&&!d->ref_count&&ordinary_writable_data(d);
}
static int local_data(const Data*d){return d->defined>=DATA_LOCAL_ZERO;}
static int later_local_data(const Data*d,U32 at){return local_data(d)&&d->name>=at;}

typedef struct {U32 bits; TokenIndex name; U16 bucket;} Enumerator;
static Enumerator enumerators[LIM_FILE_ENUMERATORS];
static U16 enum_indices[ENUM_BUCKETS];
static U32 nenum;
_Static_assert((COZAIC_WIDE_HOST||sizeof(Enumerator)==8)&&LIM_TOKENS<=TOKEN_INDEX_MAX&&
               ENUM_BUCKETS<=UINT16_MAX+1u&&2u*LIM_FILE_ENUMERATORS<ENUM_BUCKETS&&
               !(ENUM_BUCKETS&(ENUM_BUCKETS-1u)),
               "enum name indices fit and hashes stay below half full");
/* One-based bucket index plus the current entry's backpointer. Stale
 * buckets are vacant without clearing a table or carrying a generation. */
static U32 enum_slot(U32 name,const Enumerator **found){
    const U32 hash=name_hash(name);
    for(U32 slot=hash&(ENUM_BUCKETS-1u);;slot=(slot+1u)&(ENUM_BUCKETS-1u)){
        const U32 index=enum_indices[slot];
        if(!index||index>nenum){*found=0;return slot;}
        const Enumerator *e=&enumerators[index-1u];
        if(e->bucket!=slot){*found=0;return slot;}
        if(name_hash(e->name)==hash&&names(name,e->name)){*found=e;return slot;}
    }
}
static int enum_value(U32 name,U32 *bits){
    if(nparameter_enums&&parameter_enum_value(name,bits))return 1;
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
    if(a==b)return promote(a);
    a=promote(a);b=promote(b);
    const U32 hi=a>b?a:b,lo=a>b?b:a;
    return hi|(unsigned_integer(lo)&&wide_integer(hi)==wide_integer(lo));
}
/* File-scope function and object names use the same bounded index.
 * The dense name row also permits symbols with no file-scope name. */
enum { SYMBOL_NAME_CAP=LIM_FN>LIM_DATA?LIM_FN:LIM_DATA, SYMBOL_BUCKETS=8192 };
_Static_assert((U32)SYMBOL_NAME_CAP*2u<=SYMBOL_BUCKETS&&LIM_TOKENS<=TOKEN_INDEX_MAX&&LIM_DATA<UINT16_MAX,
               "one-based symbol and token indices fit");
typedef struct {
    TokenIndex tokens[SYMBOL_NAME_CAP];
    U16 symbols[SYMBOL_NAME_CAP],buckets[SYMBOL_BUCKETS];
    U32 count,bucket_mask;
} SymbolNames;
static SymbolNames function_names,data_names,alias_names;
enum { DATA_NAME_CACHE=256 };
typedef struct { U32 first,last; U16 slot,length; } DataName;
static DataName recent_data[DATA_NAME_CACHE];
static U32 symbol_bucket(const SymbolNames *index,U32 name){
    const U32 hash=name_hash(name);
    U32 slot=hash&index->bucket_mask;
    while(index->buckets[slot]){
        const U32 candidate=index->tokens[index->buckets[slot]-1u];
        if(name_hash(candidate)==hash&&names(name,candidate))break;
        slot=(slot+1u)&index->bucket_mask;
    }
    return slot;
}
static int find_symbol(const SymbolNames *index,U32 name){
    if(index->count<NAME_INDEX_MIN){
        for(U32 i=0;i<index->count;i++)
            if(names(name,index->tokens[i]))return index->symbols[i];
        return -1;
    }
    const U32 row=index->buckets[symbol_bucket(index,name)];
    return row?index->symbols[row-1u]:-1;
}
static void index_symbol(SymbolNames *index,U32 symbol,U32 name){
    const U32 row=index->count++;
    index->tokens[row]=(TokenIndex)name;
    index->symbols[row]=(U16)symbol;
    if(index->count<NAME_INDEX_MIN)return;
    U32 first=row;
    const U32 buckets=index->bucket_mask+1u;
    if(index->count==NAME_INDEX_MIN||index->count>buckets/2u){
        if(index->count>buckets/2u)index->bucket_mask=2u*buckets-1u;
        HOST_FILL(index->buckets,0,(index->bucket_mask+1u)*sizeof *index->buckets);
        first=0;
    }
    for(U32 i=first;i<=row;i++){
        U32 slot=name_hash(index->tokens[i])&index->bucket_mask;
        while(index->buckets[slot])slot=(slot+1u)&index->bucket_mask;
        index->buckets[slot]=(U16)(i+1u);
    }
}
static int findfn(U32 name){return find_symbol(&function_names,name);}
static int finddata(U32 name){return find_symbol(&data_names,name);}
static U32 alias_type(U32 use){
    if(!naliases)return NO_TYPE;
    /* Bodies are parsed after file declarations. Preserve visibility at
     * the original token even though the finished index is searchable. */
    const int index=find_symbol(&alias_names,use);
    return index>=0&&aliases[index].name<use?aliases[index].type:NO_TYPE;
}
static int find_data_reference(U32 name){
    const Tok *t=tok+name;
    if(data_names.count<NAME_INDEX_MIN||t->len-4u>4u)return finddata(name);
    /* Repeated external references avoid hashing the same spelling.
     * These two bounded reads cover the entire 4- to 8-byte spelling.
     * The caller resolves visibility. See test/perf/elf.md. */
    const U8 *p=source+t->offset;
    U32 first,last;
    HOST_COPY(&first,p,4);
    HOST_COPY(&last,p+t->len-4u,4);
    const U32 mixed=(first^(last>>16|last<<16))*0x9e3779b1u;
    DataName *entry=recent_data+(mixed>>24);
    if(entry->slot&&entry->length==t->len&&entry->first==first&&entry->last==last)
        return (int)entry->slot-1;
    const int slot=finddata(name);
    if(slot>=0)*entry=(DataName){first,last,(U16)(slot+1),t->len};
    return slot;
}
enum { STATIC_VALUES_CAP=160*1024 };
static U8 static_values[STATIC_VALUES_CAP];
static void static_initializer(Build *x,Data *d);
static U64 file_integer_initializer(U32 type);
static void reset_static_initializers(void);
static void data_decl(U32 name,U32 qualified,U32 alignment,int ext,int local,U8 thread,U8 visibility,U32 *nlocal){
    const U32 ty=unqualified(qualified),qualifiers=qualified&QUALIFIERS;
    if(variably_modified(ty)){
        fail(tok[name].offset,"file scope requires a fixed object type");return;
    }
    if(agg(ty)&&!complete_record(ty,name)&&(local||cur()=='=')){
        fail(tok[name].offset,"definition requires a complete record type");return;
    }
    if(alias_type(name)!=NO_TYPE){fail(tok[name].offset,"typedef conflicts with an ordinary declaration");return;}
    if(enum_value(name,0)){fail(tok[name].offset,"enumerator conflicts with an ordinary declaration");return;}
    if(!(value_integer(ty)||floating_or_complex(ty)||pointer_type(ty)||array_type(ty)||agg(ty))||findfn(name)>=0){
        fail(tok[name].offset,"global data requires a supported object type");return;
    }
    int prior=finddata(name);
    if(prior<0){
        if(nd>=data_limit){fail(tok[name].offset,"too many global data symbols");return;}
        prior=(int)nd++;
        index_symbol(&data_names,(U32)prior,name);
        data[prior]=(Data){.name=name,.ty=ty,.qualifiers=qualifiers,.payload=NO_TYPE,
                           .defined=local?DATA_LOCAL_ZERO:DATA_DECLARED,.thread_storage=thread};
        *nlocal+=(U32)local;
    }
    Data *d=data+prior;
    if(local!=local_data(d)&&!(ext&&local_data(d))){
        fail(tok[name].offset,"conflicting scalar data linkage");return;
    }
    if(!compatible_type(d->ty,ty)||d->qualifiers!=qualifiers||d->thread_storage!=thread){
        fail(tok[name].offset,"conflicting scalar data type");return;
    }
    if(visibility){
        if(local_data(d)){fail(tok[name].offset,"visibility requires external linkage");return;}
        U8 previous=d->visibility;
        merge_visibility(&previous,visibility,name);
        d->visibility=previous;
        if(errmsg)return;
    }
    if(d->ty!=ty)complete_data_type(d,composite_type(d->ty,ty),name);
    if(alignment){
        if((d->alignment&&d->alignment!=alignment)||!validate_alignment(ty,alignment,name)){
            fail(tok[name].offset,"conflicting object alignment");return;
        }
        d->alignment=(U16)alignment;
    }
    if(cur()==';'||cur()==','){
        if(!ext&&d->defined==DATA_DECLARED)d->defined=DATA_TENTATIVE;
        return;
    }
    if(d->defined==DATA_DEFINED||d->defined==DATA_LOCAL_VALUE){
        fail(tok[name].offset,"duplicate scalar data definition");return;
    }
    need('=',"expected integer data initializer");
    if(errmsg)return;
    if(value_integer(ty)&&ty!=TY_BOOL&&cur()!='{'){
        d->value=file_integer_initializer(ty);
    }else static_initializer(0,d);
    if(cur()!=','&&cur()!=';'){fail(tok[pos].offset,"expected , or ; after scalar data");return;}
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
    index_symbol(&alias_names,naliases,name);
    aliases[naliases++]=(TypeAlias){name,ty};
}
static void declare_typedef(U32 base){
    do{
        U32 name;
        const U32 ty=declarator(0,base,DECL_NEEDS_NAME,&name,0);
        if(errmsg)return;
        bind_alias(name,ty);
    }while(!errmsg&&take(','));
    need(';',"expected ; after typedef");
}
/* Resolve declarations in source order so an array bound can use an
 * earlier declaration, even when argument order is different. */
static void identifier_parameters(Build *x,DeclFormals *formals_out){
    ParameterScope scope;
    scope.outer=parameter_scope;scope.count=0;
    scope.begin=formals_out->begin;scope.first_enum=nparameter_enums;scope.range=formals_out->scope;
    if(scope.range)parameter_ranges[scope.range].end=(TokenIndex)LIM_TOKENS;
    parameter_scope=&scope;
    while(cur()!='{'&&!errmsg){
        DeclarationSpecifiers spec={0};
        const U32 base=parameter_type(x,&spec);
        do{
            const DeclParameter param=parameter_declarator(x,base,spec.storage==T_REGISTER);
            if(errmsg)break;
            U32 i=0;
            while(param.name&&i<formals_out->identifiers&&
                  !names(formals_out->params[i].name,param.name))++i;
            if(!param.name||i==formals_out->identifiers){
                fail(tok[param.name?param.name:pos].offset,"declaration does not name an identifier-list parameter");break;
            }
            if(formals_out->params[i].type!=NO_TYPE){
                fail(tok[param.name].offset,"duplicate parameter declaration");break;
            }
            formals_out->params[i]=param;
            scope.params[scope.count++]=param;
        }while(!errmsg&&take(','));
        need(';',"expected ; after parameter declaration");
    }
    parameter_scope=scope.outer;
    formals_out->scope=scope.range;
    if(scope.range)parameter_ranges[scope.range].end=(TokenIndex)pos;
    for(U32 i=0;i<formals_out->identifiers&&!errmsg;i++)
        if(formals_out->params[i].type==NO_TYPE)
            fail(tok[formals_out->params[i].name].offset,"identifier-list parameter needs a declaration");
}
static int function_symbol(U32 name,U32 type,int internal,int file_scope){
    const Signature *sig=signatures+type-SIGNATURE_BASE;
    if(finddata(name)>=0){
        fail(tok[name].offset,"invalid or conflicting function declaration");return -1;
    }
    int i=findfn(name);
    if(i<0){
        if(nf==function_limit){fail(tok[name].offset,"too many functions");return -1;}
        i=(int)nf++;
        fn[i]=(Fn){.name=name,.ty=sig->result,.signature=type,.internal=internal};
        index_symbol(&function_names,(U32)i,name);
    }else if((internal&&!fn[i].internal)||!compatible_type(fn[i].signature,type)||
             (fn[i].entry_signature&&sig->style!=SIG_UNPROTOTYPED&&
              !compatible_type(fn[i].entry_signature,type))){
        const Signature *old=signatures+fn[i].signature-SIGNATURE_BASE;
        const char *reason=!compatible_type(old->result,sig->result)||old->count!=sig->count||
                           internal!=fn[i].internal?"conflicting function declaration":"conflicting parameter type";
        fail(tok[name].offset,reason);return -1;
    }
    Fn *f=fn+i;
    if(!file_scope)return i;
    if(sig->style!=SIG_UNPROTOTYPED){
        if(f->definition&&f->nparam!=sig->count){
            fail(tok[name].offset,"conflicting function declaration");return -1;
        }
        if(!f->first_prototype||f->first_prototype>name)f->first_prototype=name;
        if(f->signature!=type)f->signature=composite_type(f->signature,type);
    }else if(!f->unprototyped)f->unprototyped=type;
    if(!f->first_file_decl)f->first_file_decl=name;
    return i;
}
static void function_decl(U32 name,U32 type,const DeclFormals *parameters,int local,U32 *nlocal,
                          U32 declarator_at,U32 result_base,int inlined,int external,U8 visibility){
    const Signature *sig=signatures+type-SIGNATURE_BASE;
    const DeclParameter *params=parameters->params;
    const U32 ty=sig->result,n=parameters->identifiers?parameters->identifiers:sig->count;
    U32 entry=0;
    if(parameters->identifiers){
        U32 promoted[LIM_ARGS];
        for(U32 i=0;i<n;i++)promoted[i]=default_argument_type(unqualified(params[i].type));
        entry=signature_type(ty,promoted,n,SIG_PROTOTYPE);
        if(errmsg)return;
    }
    if(alias_type(name)!=NO_TYPE||enum_value(name,0)){
        fail(tok[name].offset,"invalid or conflicting function declaration");return;
    }
    if(main_name(name)){
        const U16 *types=signature_params(parameters->identifiers?signatures+entry-SIGNATURE_BASE:sig);
        if(local){fail(tok[name].offset,"static inline main is outside subset");return;}
        if(narrow_integer(ty)){fail(tok[name].offset,narrow_main);return;}
        if(ty!=TY_INT){fail(tok[name].offset,"main requires an int return type");return;}
        for(U32 i=0;i<n;i++){
            const U32 formal=parameters->identifiers?unqualified(params[i].type):types[i];
            if(narrow_integer(formal)){fail(tok[name].offset,narrow_main);return;}
            if(pointer_type(formal)&&!(i==1&&n==2&&types[0]==TY_INT&&
               pointer_type(pointed_type(formal))&&pointed_type(pointed_type(formal))==TY_CHAR)){
                fail(tok[name].offset,"main supports char ** as its second parameter");return;
            }
        }
    }
    const int index=function_symbol(name,type,local,1);
    if(index<0)return;
    Fn *f=fn+index;
    if(visibility){
        if(f->internal){fail(tok[name].offset,"visibility requires external linkage");return;}
        U8 previous=f->visibility;
        merge_visibility(&previous,visibility,name);
        f->visibility=previous;
        if(errmsg)return;
    }
    if(inlined)f->inline_declared=1;
    if(!inlined||external)f->external_definition=1;
    if(cur()==';'||cur()==',')return;
    if(f->definition){fail(tok[name].offset,"duplicate function definition");return;}
    if(cur()!='{'){fail(tok[pos].offset,"expected function body");return;}
    if(agg(ty)&&!complete_record(ty,name)){
        fail(tok[name].offset,"definition requires a complete result type");return;
    }
    if(sig->style==SIG_UNPROTOTYPED&&
       (entry?(signatures[f->signature-SIGNATURE_BASE].style!=SIG_UNPROTOTYPED&&
               !compatible_type(entry,f->signature)):signatures[f->signature-SIGNATURE_BASE].count!=0)){
        fail(tok[name].offset,"conflicting function declaration");return;
    }
    f->nparam=n;f->first_param=nformals;
    if(n>sizeof formals/sizeof *formals-nformals){fail(tok[name].offset,"too many function formals");return;}
    for(U32 i=0;i<n;i++){
        if(!params[i].name){fail(tok[pos].offset,"parameter of a definition needs a name");return;}
        const U32 param=unqualified(params[i].type);
        if(agg(param)&&!complete_record(param,params[i].name)){
            fail(tok[params[i].name].offset,"definition requires a complete argument type");return;
        }
#if COZAIC_LARGE_HOST
        formals[nformals++]=(Formal){(TokenIndex)params[i].name,(U16)params[i].type,
                                     (U8)params[i].register_object};
#else
        formals[nformals++]=(Formal){(TokenIndex)params[i].name,
                                   (U16)(params[i].type|(params[i].register_object?FORMAL_REGISTER:0))};
#endif
    }
    f->declarator_at=declarator_at;
    f->result_base=result_base;
    f->entry_signature=(U16)entry;f->formal_scope=(U16)parameters->scope;
    f->definition=f->internal?FN_LOCAL_DEF:FN_PUBLIC_DEF;f->begin=pos++;
    *nlocal+=(U32)f->internal;
    /* This pass only finds the matching brace. Braces in initializers
     * and type declarations do not consume statement nesting. */
    U32 depth=1;
    for(U32 next=pos;;++next){
        const U32 k=tok[next].kind;
        if(k=='}'){
            if(!--depth){
                f->end=pos=next+1u;
                if(f->formal_scope)parameter_ranges[f->formal_scope].end=(TokenIndex)pos;
                return;
            }
        }else if(k=='{')++depth;
        else if(k==T_END){
            f->end=pos=next;
            fail(tok[next].offset,"unclosed function body");return;
        }
    }
}
static U32 declarations(void){
    U32 nlocal=0;
    /* An index is live only while its type row points to that bucket.
     * Reset the dense counts, as for the enumerator table. */
    nderived=nsignatures=nsignature_parameters=ndecl_parts=ndecl_parameters=decl_depth=nformals=0;
    reset_static_initializers();
    if(data_names.count>=NAME_INDEX_MIN)HOST_FILL(recent_data,0,sizeof recent_data);
    function_names.count=data_names.count=alias_names.count=0;
    function_names.bucket_mask=function_limit==ORDINARY_FN?2u*ORDINARY_FN-1u:1023u;
    data_names.bucket_mask=2u*ORDINARY_DATA-1u;
    alias_names.bucket_mask=NAME_BUCKETS-1u;
    nruntime_extents=nprototype_extents=0;capture_parameters=0;
    pos=nf=nd=nblock_static=naliases=nenum=nparameter_enums=nparameter_ranges=ntags=nenum_types=ndata_type_changes=nrecords=nmembers=va_record=0;
    while(cur()!=T_END&&!errmsg){
        if(cur()==T_STATIC_ASSERT){static_assertion(0);continue;}
        const U32 start=pos;
        DeclarationSpecifiers spec={0};
        const U32 base=declaration_specifiers(0,NO_TYPE,&spec);
        if(errmsg)break;
        if(spec.storage==T_TYPEDEF){
            if(gnu_function_hints(&spec.gnu)){fail(tok[start].offset,"GNU function attributes require a function declaration");break;}
            if(spec.aligned||spec.inline_specifier||spec.noreturn_specifier||spec.thread_storage||gnu_visibility(&spec.gnu))fail(tok[start].offset,"invalid typedef declaration specifier");
            else declare_typedef(base);
            continue;
        }
        if(spec.storage==T_AUTO||spec.storage==T_REGISTER){
            fail(tok[start].offset,"invalid file-scope storage class");break;
        }
        const int local=spec.storage==T_STATIC,ext=spec.storage==T_EXTERN;
        if(spec.form!=SPEC_OTHER&&take(';')){
            if(gnu_visibility(&spec.gnu))fail(tok[start].offset,"visibility requires a file-scope object or function declaration");
            if(gnu_function_hints(&spec.gnu))fail(tok[start].offset,"GNU function attributes require a function declaration");
            if(spec.thread_storage)fail(tok[start].offset,"_Thread_local requires an object declaration");
            if(spec.noreturn_specifier)fail(tok[start].offset,"_Noreturn requires a function declaration");
            continue;
        }
        int definition=0;
        do{
            DeclFormals params;
            params.identifiers=params.scope=params.begin=0;
            U32 name;
            const U32 head=pos,prior=nprototype_extents;
            const U32 qualified=declarator(0,base,DECL_NEEDS_NAME,&name,&params);
            const U32 ty=unqualified(qualified);
            GnuAttributes attributes=spec.gnu;
            while(cur()==T_GNU_ATTRIBUTE&&!errmsg)gnu_attributes(&attributes,GNU_DECLARATION);
            if(errmsg)break;
            if(gnu_function_hints(&attributes))check_gnu_function_hints(&attributes,ty,name);
            if(errmsg)break;
            const U8 visibility=gnu_visibility(&attributes);
            if(function_type(ty)){
                if(spec.aligned){fail(tok[name].offset,"alignment requires an object");break;}
                if(spec.thread_storage){fail(tok[name].offset,"_Thread_local requires an object declaration");break;}
                if(params.identifiers){
                    if(cur()==';'||cur()==','){
                        fail(tok[pos].offset,"identifier lists require a function definition");break;
                    }
                    identifier_parameters(0,&params);
                }
                if(errmsg)break;
                definition=cur()=='{';
                if(definition&&ty==unqualified(base)){
                    fail(tok[name].offset,"function definition requires a function declarator");break;
                }
                function_decl(name,ty,&params,local,&nlocal,nprototype_extents==prior?0:head,base,
                              spec.inline_specifier,ext,visibility);
            }else if(spec.noreturn_specifier){
                fail(tok[start].offset,"_Noreturn requires a function declaration");
            }else if(spec.inline_specifier||(local&&main_name(name))){
                fail(tok[start].offset,"inline requires a function declaration");
            }else data_decl(name,qualified,spec.alignment,ext,local,spec.thread_storage,visibility,&nlocal);
        }while(!errmsg&&!definition&&take(','));
        if(!definition)need(';',"expected ; after declaration");
    }
    for(U32 i=0;i<nf&&!errmsg;i++){
        Fn *f=fn+i;
        if(f->definition==FN_PUBLIC_DEF&&f->inline_declared&&!f->external_definition)
            f->definition=FN_INLINE_DEF;
    }
    for(U32 i=0;i<nd&&!errmsg;i++){
        Data *d=data+i;
        if(!d->defined)continue;
        if(array_type(d->ty)&&array_extent(d->ty)==ARRAY_UNSIZED){
            if(local_data(d)){fail(tok[d->name].offset,"internal tentative array requires a bound");break;}
            complete_data_type(d,derived_type_id(pointed_type(d->ty),1),pos);
        }
        if(agg(d->ty)&&!complete_record(d->ty,pos))
            fail(tok[d->name].offset,"definition requires a complete record type");
        else if(object_size(d->ty)>OUTPUT_CAPACITY&&!zero_fill_data(d))
            fail(tok[d->name].offset,"global object exceeds output capacity");
    }
    if(!nt&&!errmsg)fail(0,"empty translation unit");
    return nlocal;
}

enum { A_CONST=1,A_VAR,A_INDEX,A_DATA,A_CALL,A_BINARY,A_UNARY,A_ASSIGN,A_CHANGE,A_CHOICE,A_MEMBER,A_PAIR,A_CAST,A_CONST64,
       A_WIDTH_CAST,A_CTZ,A_BYTE_INDEX,A_COPY_FIXED,A_BYTE_OFFSET,A_CLZLL,A_BYTE_STEP,A_CTZLL,A_STRING,A_INDIRECT_CALL,A_MUTABLE_ASSIGN,A_ADDRESS,A_DEREF,A_FUNCTION,A_POINTER_OP,A_BIT_FIELD,A_COMPOUND,A_RUNTIME_SIZE,A_RUNTIME_CAST,A_FORMAL_BOUND,A_REAL,A_VA_START,A_VA_ARG,A_VA_COPY,A_VA_END,A_TLS_DATA,A_COMPLEX,A_ATOMIC };
enum { UNSIGNED_BIT_FIELD=1u<<16 };
#define CALL_ABI_PLAN (1u<<31)
_Static_assert(!(TOKEN_SITE_MASK&CALL_ABI_PLAN),"source sites do not use the call-plan bit");
typedef struct {
    U32 kind,ty,op,ast1,ast2,ast3,value;
    union { U32 narg,site; };
    U32 next_argument;
} N;
static N ast[LIM_AST];
static U32 na;
enum VarMode { VAR_OBJECT, VAR_ENUM, VAR_TYPEDEF, VAR_FUNCTION_DECL, VAR_DATA, VAR_ALIGNED, VAR_DYNAMIC };
typedef struct { U32 name,ty,mode,offset,qualifiers,alignment,area; } Var;
struct Build {
    Fn *f;
    Switch *selection;
    Var v[LIM_LOCAL];
    U32 vn,frame,sp,controls,name_scope,tag_scope,local_aliases,dynamic_scope;
    U32 return_buffer,x87_scratch,va_registers;
    AbiArguments named_args;
    int indexed_names,abi_plan;
    /* Each active loop or switch occupies one statement frame. */
    U32 break_patch[LIM_STATEMENT_DEPTH],continue_patch[LIM_STATEMENT_DEPTH],control_scope[LIM_STATEMENT_DEPTH];
    U8 loop_control[LIM_STATEMENT_DEPTH];
    U32 function_name_object;
};
/* Fill the live arena row in place. These constructors run for each
 * expression node, including ordinary references and integer leaves. */
static inline U32 add_node(U32 kind,U32 type,U32 op,U32 a,U32 b,U32 c,U32 value,U32 site){
    const U32 id=++na;
    if(id>=LIM_AST){fail(tok[pos].offset,"expression too complex");return 0;}
    N *node=ast+id;
    node->kind=kind;
    node->ty=type;
    node->op=op;
    node->ast1=a;
    node->ast2=b;
    node->ast3=c;
    node->value=value;
    node->site=site;
    node->next_argument=0;
    return id;
}
static U32 leaf_at(U32 kind,U32 type,U32 value,U32 qualifiers,U32 site){
    return add_node(kind,type,qualifiers,0,0,0,value,site);
}
static U32 leaf(U32 kind,U32 ty,U32 value){
    return leaf_at(kind,ty,value,0,tok[pos].offset&TOKEN_SITE_MASK);
}
static U32 integer_leaf(U32 ty,U64 bits,U32 at){
    const U32 high=(U32)(bits>>32);
    return add_node(wide_integer(ty)&&high?A_CONST64:A_CONST,ty,0,high,0,0,(U32)bits,at&TOKEN_SITE_MASK);
}
static U32 operator_ast(U32 kind,U32 op,U32 ty,U32 a,U32 b,U32 c,U32 site){
    return add_node(kind,ty,op,a,b,c,0,tok[site].offset&TOKEN_SITE_MASK);
}
static U32 op_ast(U32 kind,U32 op,U32 ty,U32 a,U32 b,U32 c){
    return operator_ast(kind,op,ty,a,b,c,pos);
}
/* Insertion pushes a live slot onto its bucket. Lexical teardown pops
 * slots in reverse; completing a body, including a failed one, leaves
 * an empty index without touching buckets the function never used. */
static U16 local_heads[LOCAL_BUCKETS],local_links[LIM_LOCAL];
static int varno(Build *x,U32 name){
    if(!x)return -1;
    if(!x->indexed_names){
        for(U32 j=x->vn;j>0;--j)if(names(x->v[j-1].name,name))return (int)(j-1);
        return -1;
    }
    const U32 hash=name_hash(name);
    for(U32 entry=local_heads[hash&(LOCAL_BUCKETS-1u)];entry;entry=local_links[entry-1u]){
        const U32 candidate=x->v[entry-1u].name;
        if(name_hash(candidate)==hash&&names(name,candidate))return (int)(entry-1u);
    }
    return -1;
}
static U32 visible_alias(Build *x,U32 use){
    for(const ParameterScope *scope=parameter_scope;scope;scope=scope->outer)
        for(U32 i=0;i<scope->count;i++)
            if(scope->params[i].name&&names(scope->params[i].name,use))return NO_TYPE;
    if(!x)return parameter_enum_value(use,0)?NO_TYPE:alias_type(use);
    if(!x->local_aliases){
        const U32 global=alias_type(use);
        return global==NO_TYPE||(varno(x,use)<0&&!parameter_enum_value(use,0))?global:NO_TYPE;
    }
    const int slot=varno(x,use);
    if(slot<0)return parameter_enum_value(use,0)?NO_TYPE:alias_type(use);
    return x->v[slot].mode==VAR_TYPEDEF?x->v[slot].ty:NO_TYPE;
}
static int bind_local(Build*x,U32 name,U32 base){
    if(x->vn>=x->f->nparam+LIM_BODY_BINDINGS){fail(tok[name].offset,"too many live variables");return 0;}
    if(base<x->vn&&varno(x,name)>=(int)base){
        fail(tok[name].offset,"duplicate variable");return 0;
    }
    return 1;
}
static void index_local(Build *x,U32 index){
    U32 first=index;
    if(!x->indexed_names){
        if(x->vn<NAME_INDEX_MIN)return;
        x->indexed_names=1;first=0;
    }
    for(U32 i=first;i<=index;i++){
        const U32 bucket=name_hash(x->v[i].name)&(LOCAL_BUCKETS-1u);
        local_links[i]=local_heads[bucket];
        local_heads[bucket]=(U16)(i+1u);
    }
}
static void restore_locals(Build *x,U32 count){
    if(x->indexed_names){
        for(U32 i=x->vn;i>count;){
            --i;
            const U32 bucket=name_hash(x->v[i].name)&(LOCAL_BUCKETS-1u);
            local_heads[bucket]=local_links[i];
        }
    }
    x->vn=count;
}
static U32 reserve_frame(Build *x,U64 width,U32 alignment,U32 name){
    const U32 limit=COZAIC_WIDE_HOST&&hosted_language?256u*1024u:32768u;
    if(width>limit||layout_align(x->frame+width,alignment)>limit){
        fail(tok[name].offset,"automatic array frame exceeds capacity");return 0;
    }
    x->frame=(U32)layout_align(x->frame+width,alignment);
    return 0u-x->frame;
}
static U32 variable_array_type(Build *x,U32 element,U64 extent,U32 node,U32 site){
    if(!x||(parameter_scope&&!capture_parameters))return derived_type_id(element,ARRAY_PROTOTYPE);
    if(nruntime_extents==RUNTIME_EXTENT_CAP){
        fail(tok[site].offset,"too many variable array bounds");return TY_INT;
    }
    const U32 id=nruntime_extents++;
    runtime_extents[id]=(RuntimeExtent){.count=extent,.node=node,.element=element,.site=site,
                                        .home=reserve_frame(x,8,8,site)};
    return derived_type_id(element,ARRAY_RUNTIME|id);
}
static U32 delimit_runtime_bounds(U32 first,U32 last){
    const U32 group=++nextent_groups;
    for(U32 i=first;i<last;i++)if(!runtime_extents[i].group)runtime_extents[i].group=group;
    return group;
}
static int indirect_storage(const Var *v){return v->mode==VAR_ALIGNED||v->mode==VAR_DYNAMIC;}
static void place_object(Build *x,Var *v){
    const U64 width=object_size(v->ty);
    const U32 alignment=v->alignment?v->alignment:object_alignment(v->ty);
    if(runtime_array(v->ty)){
        v->mode=VAR_DYNAMIC;
        v->offset=reserve_frame(x,8,8,v->name);
        v->area=reserve_frame(x,8,8,v->name);
    }else if(alignment<=16u)v->offset=reserve_frame(x,width,alignment,v->name);
    else{
        v->mode=VAR_ALIGNED;
        v->alignment=alignment;
        v->offset=reserve_frame(x,8,8,v->name);
        if(!errmsg)v->area=reserve_frame(x,width+alignment-1u,1,v->name);
    }
}
static void place_automatic(Build *x,U32 slot){place_object(x,x->v+slot);}
static U32 bind_automatic(Build *x,U32 name,U32 type,U32 qualifiers,U32 alignment){
    const U32 index=x->vn++;
    x->v[index]=(Var){.name=name,.ty=type,.mode=VAR_OBJECT,.qualifiers=qualifiers,.alignment=alignment};
    if(!array_type(type)||array_extent(type)!=ARRAY_UNSIZED)place_automatic(x,index);
    index_local(x,index);
    return index;
}
static U32 define(Build *x,U32 name,U32 ty,U32 base,U32 qualifiers,U32 alignment){
    if(!bind_local(x,name,base))return 0;
    return bind_automatic(x,name,ty,qualifiers,alignment);
}
static void integer_scalar(U32 n){
    if(n&&!value_integer(ast[n].ty)){
        if(ast[n].kind==A_DEREF&&ast[n].ty==TY_VOID)
            fail(ast[n].site,"void indirection has no integer value");
        else fail(tok[pos].offset,"expected an integer value");
    }
}
static U32 value_type(U32 n){
    const U32 type=ast[n].ty;
    if(type<TY_DERIVED)return type;
    if(array_type(type))return pointer_to(pointed_type(type));
    if(function_type(type))return pointer_to(type);
    return type;
}
static int scalar_value(U32 n){
    const U32 type=value_type(n);
    if(n&&!value_integer(type)&&!floating_or_complex(type)&&!pointer_type(type))
        fail(tok[pos].offset,"expected a scalar value");
    return n&&!errmsg;
}
static U64 evaluate_constant(U32 root,U32 count,const char *required);
static int null_pointer_constant(U32 n){
    const N *value=ast+n;
    if(!n||errmsg)return 0;
    if((value->kind==A_CAST||value->kind==A_WIDTH_CAST)&&pointer_type(value->ty)&&pointed_type(value->ty)==TY_VOID)
        return null_pointer_constant(value->ast1);
    if(!value_integer(value->ty))return 0;
    if(value->kind==A_CONST)return value->value==0;
    if(value->kind!=A_CAST&&value->kind!=A_WIDTH_CAST&&value->kind!=A_UNARY&&
       value->kind!=A_BINARY&&value->kind!=A_CHOICE)return 0;
    const U32 prior=at_error;
    const U64 bits=evaluate_constant(n,na,"expected integer constant");
    const int null=!errmsg&&!bits;
    errmsg=0;at_error=prior;
    return null;
}
/* Only the first pointed-to level can gain qualifiers implicitly. */
static int compatible_pointees(U32 a,U32 b,int allow_void){
    const U32 left=unqualified(a),right=unqualified(b);
    if(!((a^b)&QUAL_ATOMIC)&&compatible_type(left,right))return 1;
    return allow_void&&(left==TY_VOID||right==TY_VOID)&&!function_type(left)&&!function_type(right);
}
static int pointer_conversion(U32 n,U32 to){
    const U32 from=value_type(n);
    if(pointer_type(from)){
        const U32 a=pointed_type(from),b=pointed_type(to);
        if(!(a&(QUALIFIERS&~QUAL_ATOMIC)&~b)&&compatible_pointees(a,b,1))return 1;
    }
    return null_pointer_constant(n);
}
static void matches(U32 n,U32 ty){
    if(!n||errmsg)return;
    const U32 from=ast[n].ty;
    if(ty<=TY_ULLONG){
        if(from>TY_ULLONG&&!floating_or_complex(from))integer_scalar(n);
        return;
    }
    if(pointer_type(ty)){
        if(!pointer_conversion(n,ty))fail(tok[pos].offset,"incompatible pointer value");
    }else if(ty==TY_BOOL&&pointer_type(value_type(n))){
        return;
    }else if(agg(ty)){
        if(from!=ty)fail(tok[pos].offset,"expected matching pair type");
    }else if(floating_or_complex(ty)){
        if(!floating_or_complex(from))integer_scalar(n);
    }else if(!floating_or_complex(from))integer_scalar(n);
}
static void matches_argument(U32 n,U32 ty,int visible,U32 call_site){
    if(!n||errmsg)return;
    if(!visible){
        if(narrow_integer(ty)||narrow_integer(ast[n].ty)){
            fail(tok[call_site].offset,narrow_visible);return;
        }
        if(pointer_type(ty)){
            fail(tok[call_site].offset,"pointer forwarding requires a visible function declaration");return;
        }
    }
    matches(n,ty);
}
static int member_place(U32 kind){return kind==A_MEMBER||kind==A_BIT_FIELD;}
static int object_place(U32 kind){
    switch(kind){
    case A_VAR:case A_INDEX:case A_DATA:case A_TLS_DATA:case A_DEREF:case A_BYTE_INDEX:case A_STRING:case A_COMPOUND:return 1;
    default:return 0;
    }
}
static int lvalue(U32 n){
    const N *place=ast+n;
    while(member_place(place->kind))place=ast+place->ast1;
    return object_place(place->kind);
}
static int register_place(Build *x,U32 id){
    const N *place=ast+id;
    while(member_place(place->kind))place=ast+place->ast1;
    return (place->kind==A_VAR&&(place->op&OBJECT_REGISTER))||
           (place->kind==A_INDEX&&x&&(x->v[place->value].qualifiers&OBJECT_REGISTER));
}
static int writable(U32 n){
    const N *place=ast+n;
    if(!n||place->ty==TY_VOID||
       (place->ty>=TY_DERIVED&&(array_type(place->ty)||function_type(place->ty))))return 0;
    if(agg(place->ty)&&(records[place->ty-RECORD_BASE].flags&RECORD_CONST))return 0;
    while(member_place(place->kind)&&!(place->op&QUAL_CONST))place=ast+place->ast1;
    return !(place->op&QUAL_CONST)&&object_place(place->kind);
}
static U32 lvalue_type(U32 n){
    const N *place=ast+n;
    U32 qualifiers=place->op&QUALIFIERS;
    while(member_place(place->kind)){
        place=ast+place->ast1;
        qualifiers|=place->op&(QUAL_CONST|QUAL_VOLATILE);
    }
    return qualify(ast[n].ty,qualifiers);
}
static U64 pointer_stride(U32 type,U32 site){
    const U32 target=unqualified(pointed_type(type));
    if(!pointer_type(type)||target==TY_VOID||
       function_type(target)||(enum_type(target)&&!complete_enum(target))||
       (agg(target)&&!complete_record(target,site))||
       (array_type(target)&&array_extent(target)==ARRAY_UNSIZED)){
        fail(tok[site].offset,"pointer arithmetic requires a complete object type");return 1;
    }
    return object_size(target);
}
/* These contexts are disjoint from types and never inherited by operands. */
#define FOR_UPDATE_ROOT ((U32)-4)
#define STATEMENT_ROOT ((U32)-5)
#define IF_CONDITION_ROOT ((U32)-7)
static U32 expression_in(Build*,U32,U32);
static U32 expression(Build*x,U32 min){return expression_in(x,min,NO_TYPE);}
static U32 comma_expression(Build*,U32);
static inline U32 unary_in(Build*,U32);
static U32 unary(Build*x){return unary_in(x,NO_TYPE);}
static int plain_char_param(Build*x,U32 slot){
    return !x->abi_plan&&slot<x->f->nparam&&x->v[slot].ty==TY_PCONST_CHAR;
}
static int automatic_byte_cursor(Build*x,const N*n){
    return n->kind==A_VAR&&!n->op&&n->ty==TY_PCONST_UCHAR&&
           n->value>=x->f->nparam&&n->value<x->vn&&x->v[n->value].mode==VAR_OBJECT;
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
    case A_WIDTH_CAST:case A_CTZ:case A_CLZLL:case A_CTZLL:case A_CONST:case A_VAR:case A_INDEX:case A_DATA:case A_TLS_DATA:case A_MEMBER:
    case A_UNARY:case A_BINARY:case A_CHANGE:case A_BYTE_INDEX:case A_DEREF:case A_BIT_FIELD:return 1;
    default:return 0;
    }
}
static U32 value_cast(Build*x,U32 ty,U32 at){
    const U32 operand=unary(x);
    if(errmsg||!operand)return 0;
    N *n=ast+operand;
    const U32 from=value_type(operand);
    if(ty==TY_VOID)return op_ast(A_CAST,0,ty,operand,0,0);
    if(pointer_type(ty)){
        if(pointer_type(from))return op_ast(A_CAST,0,ty,operand,0,0);
        if(value_integer(from))return op_ast(A_WIDTH_CAST,0,ty,operand,0,0);
        fail(at,"pointer cast requires an integer or pointer operand");return 0;
    }
    if(pointer_type(from)){
        if(value_integer(ty))return op_ast(ty==TY_ULONG?A_CAST:A_WIDTH_CAST,0,ty,operand,0,0);
        fail(at,"pointer cast requires an integer or pointer result");return 0;
    }
    if(!value_integer(from)&&!floating_or_complex(from)){fail(at,"cast requires an arithmetic operand");return 0;}
    if(floating_operands(ty,from))return op_ast(A_WIDTH_CAST,0,ty,operand,0,0);
    if(ty==n->ty||(!narrow_integer(ty)&&!narrow_integer(n->ty)&&
                   object_bytes(ty)==object_bytes(n->ty))){
        if(n->kind==A_CAST){n->ty=ty;return operand;}
        return op_ast(A_CAST,0,ty,operand,0,0);
    }
    return op_ast(A_WIDTH_CAST,0,ty,operand,0,0);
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
    if(i<0||((U32)i>=x->f->nparam)!=local||x->v[i].mode!=VAR_OBJECT)return -1;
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
static U32 call_arguments(Build *x,U32 site,U32 kind,U32 target,U32 type,int visible){
    const Signature *sig=signatures+type-SIGNATURE_BASE;
    const U16 *params=signature_params(sig);
    U32 first=0,last=0,count=0;
    U32 plan=sig->abi_plan?CALL_ABI_PLAN:0;
    if(agg(sig->result)&&!complete_record(sig->result,site)){
        fail(tok[site].offset,"call requires a complete result type");return 0;
    }
    if(!take(')')){
        do{
            if(count==LIM_ARGS){fail(tok[site].offset,"too many call arguments");break;}
            const U32 formal=count<sig->count?params[count]:NO_TYPE;
            const U32 arg=expression_in(x,1,visible?formal:NO_TYPE);
            if(formal!=NO_TYPE)matches_argument(arg,formal,visible,site);
            else if(sig->style!=SIG_PROTOTYPE&&!agg(ast[arg].ty))(void)scalar_value(arg);
            const U32 carrier=formal==NO_TYPE?value_type(arg):formal;
            if(formal==NO_TYPE&&needs_abi_plan(carrier))plan=CALL_ABI_PLAN;
            if(agg(carrier)&&!complete_record(carrier,site))
                fail(tok[site].offset,"call requires a complete argument type");
            if(last)ast[last].next_argument=arg;else first=arg;
            last=arg;
            ++count;
        }while(!errmsg&&take(','));
        need(')',"expected ) after arguments");
    }
    if((sig->style==SIG_PROTOTYPE&&count!=sig->count)||(sig->style==SIG_VARIADIC&&count<sig->count))
        fail(tok[site].offset,"wrong number of call arguments");
    if(errmsg)return 0;
    const U32 n=leaf(kind,sig->result,target);
    ast[n].op=tok[site].offset|plan;
    ast[n].narg=count;
    ast[n].ast2=first;
    ast[n].ast3=type;
    return n;
}
static U32 visible_signature(const Fn *target,U32 use){
    return target->unprototyped&&target->first_prototype>use?
           target->unprototyped:target->signature;
}
static U32 offsetof_expression(Build *x,U32 name);
static U32 variadic_builtin(Build *x,U32 name,U32 op);
#include "atomic-builtins.inc"
static U32 complex_constructor(Build *x,U32 site){
    complex_values=1;
    const U32 real=expression(x,2);
    need(',',"expected imaginary component");
    const U32 imag=expression(x,2);
    need(')',"expected ) after complex components");
    const U32 type=value_type(real);
    if(!floating_type(type)||type!=value_type(imag))
        fail(tok[site].offset,"complex components require the same real floating type");
    return errmsg?0:operator_ast(A_COMPLEX,0,type+TY_FLOAT_COMPLEX-TY_FLOAT,real,imag,0,site);
}
static U32 direct_call(Build *x,U32 name,int function){
    if(function>=0){
        const Fn *target=fn+function;
        const int visible=target->first_file_decl&&target->first_file_decl<=name;
        if(!visible){
            if(target->definition==FN_LOCAL_DEF){
                fail(tok[name].offset,"static inline function is not yet visible");return 0;
            }
            if(narrow_integer(target->ty)){fail(tok[name].offset,narrow_visible);return 0;}
            if(pointer_type(target->ty)){
                fail(tok[name].offset,"pointer result requires a visible function declaration");return 0;
            }
        }
        return call_arguments(x,name,A_CALL,(U32)function,visible_signature(target,name),visible);
    }
    const Tok *token=tok+name;
    const U8 *text=source+token->offset;
    if(token->len==sizeof "__builtin_offsetof"-1u&&word_equal(text,"__builtin_offsetof",token->len)&&
       alias_type(name)==NO_TYPE&&!enum_value(name,0))return offsetof_expression(x,name);
    if(hosted_language&&token->len==sizeof "__builtin_complex"-1u&&word_equal(text,"__builtin_complex",token->len)&&
       alias_type(name)==NO_TYPE&&!enum_value(name,0))return complex_constructor(x,name);
    const U32 atomic_op=hosted_language?atomic_builtin_name(text,token->len):ATOMIC_INVALID;
    if(atomic_op&&alias_type(name)==NO_TYPE&&!enum_value(name,0))return atomic_builtin(x,name,atomic_op);
    if(token->len>=sizeof "__builtin_va_end"-1u&&token->len<=sizeof "__builtin_va_start"-1u&&
       word_equal(text,"__builtin_va_",sizeof "__builtin_va_"-1u)&&
       alias_type(name)==NO_TYPE&&!enum_value(name,0)){
        const U32 offset=sizeof "__builtin_va_"-1u,length=token->len-offset;
        const U8 *tail=text+offset;
        const U32 op=length==3&&word_equal(tail,"arg",3)?A_VA_ARG:
                     length==3&&word_equal(tail,"end",3)?A_VA_END:
                     length==4&&word_equal(tail,"copy",4)?A_VA_COPY:
                     length==5&&word_equal(tail,"start",5)?A_VA_START:0;
        if(op)return variadic_builtin(x,name,op);
    }
    const U32 intrinsic=
        token->len==sizeof "__builtin_ctz"-1u&&word_equal(text,"__builtin_ctz",token->len)?A_CTZ:
        token->len==sizeof "__builtin_memcpy"-1u&&word_equal(text,"__builtin_memcpy",token->len)?A_COPY_FIXED:
        long_bit_count(token->len,text);
    if(!intrinsic||alias_type(name)!=NO_TYPE||enum_value(name,0)){
        fail(token->offset,"unknown function");return 0;
    }
    return intrinsic==A_COPY_FIXED?copy_arguments(x,name):bit_count_argument(x,name,intrinsic);
}
static U32 object_name(Build *x,U32 name,int local,int global){
    const U32 site=tok[name].offset;
    if(parameter_scope&&!capture_parameters){
        for(const ParameterScope *scope=parameter_scope;scope;scope=scope->outer)
            for(U32 i=0;i<scope->count;i++)if(scope->params[i].name&&names(name,scope->params[i].name))
                return leaf(A_FORMAL_BOUND,unqualified(scope->params[i].type),0);
    }
    if(local>=0){
        const Var *v=x->v+local;
        if(v->mode==VAR_ENUM)return integer_leaf(TY_INT,v->offset,site);
        if(v->mode==VAR_TYPEDEF){fail(site,"typedef name is not an expression");return 0;}
        if(v->mode==VAR_FUNCTION_DECL)return leaf(A_FUNCTION,v->ty,v->offset);
        if(v->mode==VAR_DATA){
            const U32 kind=data[v->offset].thread_storage?A_TLS_DATA:A_DATA;
            return leaf_at(kind,v->ty,v->offset,v->qualifiers,site);
        }
        return leaf_at(A_VAR,v->ty,(U32)local,v->qualifiers,site);
    }
    U32 bits;
    if(enum_value(name,&bits))return integer_leaf(TY_INT,bits,site);
    if(global>=0&&!data[global].block_only&&!later_local_data(data+global,name)){
        const Data *d=data+global;
        const U32 kind=d->thread_storage?A_TLS_DATA:A_DATA;
        return leaf_at(kind,visible_data_type(d,name),(U32)global,d->qualifiers,site);
    }
    const int function=findfn(name);
    if(function>=0&&fn[function].first_file_decl&&fn[function].first_file_decl<=name)
        return leaf(A_FUNCTION,visible_signature(fn+function,name),(U32)function);
    fail(site,global>=0?"static scalar data is not yet visible":"unknown variable");
    return 0;
}
static int va_list_operand(U32 node,U32 site){
    const U32 type=value_type(node);
    if(va_record&&pointer_type(type)&&pointed_type(type)==va_record)return 1;
    fail(tok[site].offset,"variadic builtin requires a va_list operand");return 0;
}
static U32 variadic_builtin(Build *x,U32 name,U32 op){
    const U32 list=expression(x,1);
    if(errmsg||!va_list_operand(list,name))return 0;
    U32 type=TY_VOID,source_list=0;
    if(op!=A_VA_END)need(',',"expected second variadic builtin operand");
    if(op==A_VA_ARG){
        type=unqualified(type_name(x,NO_TYPE));
        if((!value_integer(type)&&!floating_or_complex(type)&&!pointer_type(type)&&!agg(type))||
           (agg(type)&&!complete_record(type,name)))
            fail(tok[name].offset,"va_arg requires a complete object type after promotion");
    }else if(op==A_VA_COPY){
        source_list=expression(x,1);
        (void)va_list_operand(source_list,name);
    }else if(op==A_VA_START){
        const U32 last=need(T_ID,"va_start requires the last named parameter");
        if(!x||signatures[x->f->signature-SIGNATURE_BASE].style!=SIG_VARIADIC||
           varno(x,last)!=(int)x->f->nparam-1)
            fail(tok[name].offset,"va_start requires the last named parameter of a variadic function");
    }
    need(')',"expected ) after variadic builtin");
    return errmsg?0:operator_ast(op,0,type,list,source_list,0,name);
}
static U32 dereference(U32 pointer,U32 site){
    const U32 type=value_type(pointer);
    if(!pointer_type(type)){fail(tok[site].offset,"indirection requires a pointer");return 0;}
    const U32 pointed=pointed_type(type),target=unqualified(pointed);
    return operator_ast(A_DEREF,pointed&QUALIFIERS,target,pointer,0,0,site);
}
static U32 subscript(Build *x,U32 a,U32 site){
    U32 b=comma_expression(x,expression(x,1));
    need(']',"expected ]");
    if(errmsg)return 0;
    const U32 atype=value_type(a),btype=value_type(b);
    const int normal=pointer_type(atype)&&value_integer(btype);
    if(!normal&&(!pointer_type(btype)||!value_integer(atype))){
        fail(tok[site].offset,"subscript requires a pointer and an integer");return 0;
    }
    if(!normal){const U32 swap=a;a=b;b=swap;}
    const U32 type=value_type(a),pointed=pointed_type(type);
    const U32 target=unqualified(pointed),qualifiers=pointed&QUALIFIERS;
    const U64 stride=pointer_stride(type,site);
    const N *base=ast+a;
    if(base->kind==A_VAR&&x->v[base->value].mode==VAR_OBJECT&&array_type(base->ty)&&
       !array_type(target)&&!composite_value(target)){
        U32 n=operator_ast(A_INDEX,qualifiers,target,b,0,0,site);
        ast[n].value=base->value;
        return n;
    }
    if(base->kind==A_VAR&&x->v[base->value].mode==VAR_OBJECT&&((type==TY_PCONST_UCHAR&&base->value<x->f->nparam&&ast[b].ty==TY_UINT)||
                          (type==TY_PUCHAR&&base->value>=x->f->nparam&&ast[b].ty==TY_ULONG))){
        U32 n=operator_ast(A_BYTE_INDEX,qualifiers,target,b,0,0,site);
        ast[n].value=base->value;
        return n;
    }
    const U32 offset=operator_ast(A_POINTER_OP,'+',type,a,b,0,site);
    ast[offset].value=(U32)stride;ast[offset].ast3=(U32)(stride>>32);
    return dereference(offset,site);
}
static U32 update_value(U32 n,U32 op,int postfix,U32 site){
    if(!writable(n)||agg(ast[n].ty)){
        fail(tok[postfix?site:pos].offset,"increment needs a writable scalar lvalue");return 0;
    }
    const U32 ty=ast[n].ty;
    U64 stride=1;
    if(pointer_type(ty))stride=pointer_stride(ty,site);
    else if(!floating_type(ty))integer_scalar(n);
    const U32 change=operator_ast(A_CHANGE,op,ty,n,(U32)stride,(U32)(stride>>32),site);
    ast[change].value=(U32)postfix;
    return change;
}
#include "record-declaration.inc"

static U32 offsetof_expression(Build *x,U32 name){
    U32 type=unqualified(type_name(x,NO_TYPE));
    need(',',"expected , in offsetof");
    U64 offset=0;
    do{
        const U32 field=need(T_ID,"expected member name in offsetof");
        MemberPath path;
        if(errmsg)return 0;
        if(!agg(type)||!complete_record(type,field)||!find_member(type,field,&path)){
            fail(tok[field].offset,"offsetof requires a member of a complete record");return 0;
        }
        if(members[path.member-1u].flags&MEMBER_BIT_FIELD){
            fail(tok[field].offset,"offsetof cannot name a bit-field");return 0;
        }
        offset+=path.offset;
        type=unqualified(path.type);
        while(take('[')){
            const U32 site=pos;
            U64 index;
            if(!array_type(type)){
                fail(tok[site].offset,"offsetof index requires an array");return 0;
            }
            if(!integer_constant_expression(x,&index,0,"expected constant offsetof index"))return 0;
            need(']',"expected ] after offsetof index");
            type=unqualified(pointed_type(type));
            offset+=index*object_size(type);
        }
    }while(!errmsg&&take('.'));
    need(')',"expected ) after offsetof");
    return integer_leaf(TY_ULONG,offset,tok[name].offset);
}

HOST_NOINLINE static U32 generic_selection(Build *x,U32 site){
    need('(',"expected ( after _Generic");
    const U32 control=expression(x,1);
    const U32 type=value_type(control);
    need(',',"expected , after generic controlling expression");
    U32 types[DECL_CAP],count=0,selected=0,fallback=0;
    do{
        const U32 item=pos;
        if(take(T_DEFAULT)){
            if(fallback){fail(tok[item].offset,"duplicate default generic association");return 0;}
            need(':',"expected : after default");
            fallback=expression(x,1);
        }else{
            const U32 association=type_name(x,NO_TYPE);
            const U32 plain=unqualified(association);
            if(plain==TY_VOID||function_type(plain)||variably_modified(plain)||(agg(plain)&&!complete_record(plain,item))||
               (array_type(plain)&&array_extent(plain)==ARRAY_UNSIZED)){
                fail(tok[item].offset,"generic association requires a complete object type");return 0;
            }
            if(count==DECL_CAP){fail(tok[item].offset,"too many generic associations");return 0;}
            for(U32 i=0;i<count;i++)if(compatible_type(association,types[i])){
                fail(tok[item].offset,"compatible duplicate generic association");return 0;
            }
            types[count++]=association;
            need(':',"expected : after generic type");
            const U32 value=expression(x,1);
            if(compatible_type(type,association)){
                if(selected){fail(tok[item].offset,"multiple matching generic associations");return 0;}
                selected=value;
            }
        }
    }while(!errmsg&&take(','));
    need(')',"expected ) after generic associations");
    if(!selected)selected=fallback;
    if(!selected)fail(tok[site].offset,"no matching generic association");
    return selected;
}

static U32 compound_literal(Build *x,U32 qualified,U32 site);
/* Keep temporary spelling and member-path storage in the forms
 * that need it. Identifier and integer operands need no stack frame. */
HOST_NOINLINE static U32 real_primary(U32 site){
    const Tok *t=tok+site;
    RealSpelling spelling;
    if(!real_spelling(t->offset,&spelling))return 0;
    const RealBits bits=floating_constant(&spelling);
    const U32 real=add_node(A_REAL,spelling.type,0,(U32)(bits.bits>>32),bits.exponent,0,(U32)bits.bits,t->offset);
    return spelling.imaginary?operator_ast(A_COMPLEX,0,t->value,0,real,0,site):real;
}
HOST_NOINLINE static U32 string_primary(U32 origin){
    U32 end;
    const enum StringEncoding encoding=string_sequence(pos,&end);
    const U32 length=string_units(pos,end,encoding);
    if(errmsg)return 0;
    pos=end;
    return leaf(A_STRING,derived_type_id(string_element(encoding),length),origin);
}
HOST_NOINLINE static U32 member_primary(U32 n,U32 site){
    const U32 name=need(T_ID,"expected pair member name");
    const U32 parent=ast[n].ty;
    if(!agg(parent)||!complete_record(parent,site)){
        fail(tok[name].offset,"member access requires a complete record");return 0;
    }
    MemberPath path;
    if(!find_member(parent,name,&path)){fail(tok[name].offset,"unknown record member");return 0;}
    const U32 qualified=qualify(path.type,lvalue_type(n)&(QUAL_CONST|QUAL_VOLATILE));
    const Member *member=members+path.member-1u;
    U32 type=unqualified(qualified);
    if(member->flags&MEMBER_BIT_FIELD){
        const U32 sign=unsigned_integer(type)?UNSIGNED_BIT_FIELD:0;
        if(type!=TY_BOOL&&member->width<32u&&integer_width(type)>=32u)type=TY_INT;
        n=operator_ast(A_BIT_FIELD,qualified&QUALIFIERS,type,n,(U32)(path.offset>>32),
                       sign|(U32)member->width<<8|member->shift,site);
    }else n=operator_ast(A_MEMBER,qualified&QUALIFIERS,type,n,(U32)(path.offset>>32),0,site);
    ast[n].value=(U32)path.offset;
    return n;
}
#ifdef __wasm__
HOST_ALWAYS_INLINE
#endif
static inline U32 ordinary_operand(Build *x,U32 site,U32 kind){
    ++pos;
    if(kind!=T_ID){
        const Tok *t=tok+site;
        return leaf_at(A_CONST,kind==T_NUMBER?TY_INT:TY_UINT,t->value,0,t->offset);
    }
    const int local=varno(x,site);
    return object_name(x,site,local,local<0?find_data_reference(site):-1);
}
static U32 predefined_function_name(Build *x,U32 site);
static U32 primary(Build *x,U32 context){
    const U32 kind=cur(),origin=pos;
    const int statement_root=context==STATEMENT_ROOT;
    U32 n=0;
    if(kind==T_ID&&tok[origin+1u].kind=='('){
        ++pos;
        const int local=varno(x,origin);
        if(local>=0&&x->v[local].mode==VAR_FUNCTION_DECL){
            const Var *v=x->v+local;
            ++pos;n=call_arguments(x,origin,A_CALL,v->offset,v->ty,1);
        }else if(local<0){
            const int function=findfn(origin);
            if(function>=0&&fn[function].first_file_decl){++pos;n=direct_call(x,origin,function);}
            else{
                const int global=finddata(origin);
                if(global>=0&&!data[global].block_only&&!later_local_data(data+global,origin))
                    n=object_name(x,origin,local,global);
                else{++pos;n=direct_call(x,origin,-1);}
            }
        }else n=object_name(x,origin,local,-1);
    }else if(kind==T_ID||number_kind(kind)){
        n=ordinary_operand(x,origin,kind);
    }else if(kind==T_FUNC_NAME){
        ++pos;n=predefined_function_name(x,origin);
    }else if(kind=='('){
        ++pos;
        const U32 hint=type_hint(x);
        if(hint!=NO_TYPE){
            const U32 first=nruntime_extents;
            const U32 qualified=type_name(x,hint),ty=unqualified(qualified);
            const U32 last=nruntime_extents;
            need(')',agg(ty)?"expected ) after pair type":"expected ) after type");
            if(errmsg)return 0;
            if(cur()=='{')n=compound_literal(x,qualified,origin);
            else if(value_integer(ty)||floating_or_complex(ty)||pointer_type(ty)||ty==TY_VOID){
                n=value_cast(x,ty,tok[origin].offset);
                if(first!=last&&!errmsg)
                    n=operator_ast(A_RUNTIME_CAST,delimit_runtime_bounds(first,last),ty,n,first,last,origin);
                return n;
            }
            else{fail(tok[origin].offset,"cast requires a scalar type");return 0;}
        }else{n=comma_expression(x,expression(x,1));need(')',"expected )");}
    }else if(kind==T_GENERIC){++pos;n=generic_selection(x,origin);}
    else if(integer_token_type(kind)!=NO_TYPE){
        const Tok *t=tok+pos++;
        n=integer_leaf(integer_token_type(kind),full_integer(kind)?full_magnitude(t):t->value,t->offset);
    }else if(kind==T_REAL_NUMBER){
        ++pos;
        n=real_primary(origin);
        if(!n)return 0;
    }else if(string_token(kind)){
        n=string_primary(origin);
    }else{fail(tok[pos].offset,"unsupported or missing expression");return 0;}
    while(!errmsg){
        const U32 site=pos,post=cur();
        if(post=='['){++pos;n=subscript(x,n,site);}
        else if(post=='('){
            ++pos;
            const U32 type=value_type(n);
            const U32 target=pointer_type(type)?unqualified(pointed_type(type)):NO_TYPE;
            if(!function_type(target)){fail(tok[site].offset,"call requires a function pointer");return 0;}
            n=call_arguments(x,site,A_INDIRECT_CALL,n,target,1);
        }else if(post=='.'||post==T_ARROW){
            ++pos;
            if(post==T_ARROW)n=dereference(n,site);
            n=member_primary(n,site);
        }else if(post==T_INC||post==T_DEC){
            ++pos;
            const int update_root=context==FOR_UPDATE_ROOT;
            const int bare=(statement_root||update_root)&&kind==T_ID&&post==T_INC&&
                ast[n].kind==A_VAR&&!ast[n].op&&x->v[ast[n].value].mode==VAR_OBJECT;
            if(statement_root&&bare&&plain_char_param(x,ast[n].value)&&(cur()==','||cur()==';'))
                return byte_step(n,0);
            if(bare&&ast[n].ty==TY_ULONG&&ast[n].value>=x->f->nparam){
                if(update_root?(cur()==')'||cur()==','):(cur()==';'&&site>=2u&&tok[site-2].kind!=','))
                    return byte_step(n,STEP_ULONG_INC);
            }
            n=update_value(n,post,1,site);
        }else break;
    }
    return n;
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
    if(base<0||(U32)base<x->f->nparam||x->v[base].ty!=TY_PUCHAR||x->v[base].mode!=VAR_OBJECT)goto other;
    if(!offset){pos=end;return leaf(A_VAR,TY_PCONST_CHAR,(U32)base);}
    const int index=varno(x,end-1);
    if(index<0||x->v[index].ty!=TY_ULONG||x->v[index].mode!=VAR_OBJECT)goto other;
    pos=end;
    /* Only two independent homes are needed. Reuse A_BYTE_OFFSET's
     * full-width index load and add from the base home; no cast IR.
     * An exhausted arena is a real failure, never a grammar retry. */
    const U32 idx=leaf(A_VAR,TY_ULONG,(U32)index);
    if(!idx)return 0;
    return add_node(A_BYTE_OFFSET,TY_PCONST_CHAR,0,idx,0,0,(U32)base,tok[pos].offset&TOKEN_SITE_MASK);
other:
    return primary(x,NO_TYPE);
}
HOST_NOINLINE static U32 size_operand(Build *x,U32 site){
    const U32 first=nruntime_extents;
    U32 evaluated=0;
    const int alignment=tok[pos++].kind==T_ALIGNOF;
    const U32 operand=pos;
    U32 type=NO_TYPE;
    if(take('(')){
        const U32 hint=type_hint(x);
        if(hint!=NO_TYPE){
            type=unqualified(type_name(x,hint));
            need(')',"expected ) after type name");
        }else pos=operand;
    }
    if(type==NO_TYPE){
        if(alignment){fail(tok[operand].offset,"_Alignof requires a parenthesized type name");return 0;}
        const U32 checkpoint=na,child=unary(x);
        if(errmsg||!child)return 0;
        if(ast[child].kind==A_BIT_FIELD){
            fail(tok[site].offset,"sizeof cannot be applied to a bit-field");return 0;
        }
        type=ast[child].ty;
        if(!alignment&&runtime_array(type))evaluated=child;
        else na=checkpoint;
    }
    if(errmsg)return 0;
    if(type==TY_VOID||function_type(type)||(enum_type(type)&&!complete_enum(type))||
       (agg(type)&&!complete_record(type,pos))||
       (array_type(type)&&derived[type-DERIVED_BASE].extent==ARRAY_UNSIZED)){
        fail(tok[site].offset,"size or alignment requires a complete object type");return 0;
    }
    if(!alignment&&runtime_array(type)){
        if(!x||array_extent(type)==ARRAY_PROTOTYPE){
            fail(tok[site].offset,"variable size needs an evaluated bound");return 0;
        }
        const U32 group=delimit_runtime_bounds(first,nruntime_extents);
        const U32 n=operator_ast(A_RUNTIME_SIZE,group,TY_ULONG,evaluated,first,nruntime_extents,site);
        if(n)ast[n].value=(U32)array_extent(type);
        return n;
    }
    if(first!=nruntime_extents)(void)delimit_runtime_bounds(first,nruntime_extents);
    return integer_leaf(TY_ULONG,alignment?object_alignment(type):object_size(type),tok[site].offset);
}
HOST_NOINLINE static U32 unary_expression(Build *x,U32 context,U32 site,U32 k){
    ++count_depth;
    U32 n=0;
    if(k==T_SIZEOF||k==T_ALIGNOF)n=size_operand(x,site);
    else if(k=='+'||k=='-'||k=='!'||k=='~'||k==T_INC||k==T_DEC){
        const U32 operand=++pos,a=unary(x);
        if(k==T_INC||k==T_DEC)n=update_value(a,k,0,site);
        else if(context==IF_CONDITION_ROOT&&k=='!'&&!errmsg&&a&&
                 pos==operand+1u&&cur()==')'&&ast[a].kind==A_VAR&&!ast[a].op&&
                 ast[a].ty==TY_PUCHAR&&ast[a].value>=x->f->nparam&&x->v[ast[a].value].mode==VAR_OBJECT){
            ast[a].op='!';n=a;
        }else{
            if(k=='!')(void)scalar_value(a);
            else if(k=='~'||!floating_or_complex(ast[a].ty))integer_scalar(a);
            if(k=='+'){
                n=op_ast(A_CAST,0,promote(ast[a].ty),a,0,0);
            }else n=operator_ast(A_UNARY,k,k=='!'?TY_INT:promote(ast[a].ty),a,0,0,site);
        }
    }else if(take('*')){
        const U32 a=unary(x);
        if(!errmsg)n=dereference(a,site);
    }else if(take('&')){
        const U32 a=unary(x);
        if(!errmsg){
            if(ast[a].kind==A_DEREF)n=op_ast(A_CAST,0,value_type(ast[a].ast1),ast[a].ast1,0,0);
            else if(ast[a].kind==A_BIT_FIELD)
                fail(tok[site].offset,"cannot take the address of a bit-field");
            else if(register_place(x,a))
                fail(tok[site].offset,"cannot take the address of a register object");
            else if(lvalue(a)||function_type(ast[a].ty))
                n=operator_ast(A_ADDRESS,0,pointer_to(lvalue_type(a)),a,0,0,site);
            else fail(tok[site].offset,"address-of requires an lvalue or function");
        }
    }else if(k=='('&&context==TY_PCONST_CHAR)n=char_view_argument(x);
    else n=primary(x,context);
    --count_depth;return n;
}
HOST_ALWAYS_INLINE static inline U32 unary_in(Build*x,U32 context){
    const U32 site=pos,k=cur();
    if(count_depth>=EXPRESSION_PARSE_DEPTH){
        fail(tok[site].offset,"expression nesting too deep");return 0;
    }
    /* These tokens do not recurse unless followed by a postfix
     * operator. The depth check still accounts for this unary level. */
    if(k==T_ID||number_kind(k)){
        const U32 next=tok[site+1u].kind;
        if(next!='('&&next!='['&&next!='.'&&next!=T_ARROW&&next!=T_INC&&next!=T_DEC)
            return ordinary_operand(x,site,k);
    }
    return unary_expression(x,context,site,k);
}
static U32 precedence_of(U32 k){
    static const U8 precedence[T_SHR_EQ+1]={
        ['=']=1,[T_ADD_EQ]=1,[T_SUB_EQ]=1,[T_MUL_EQ]=1,[T_DIV_EQ]=1,[T_REM_EQ]=1,
        [T_AND_EQ]=1,[T_OR_EQ]=1,[T_XOR_EQ]=1,[T_SHL_EQ]=1,[T_SHR_EQ]=1,
        ['?']=2,[T_LOG_OR]=3,[T_LOG_AND]=4,['|']=5,['^']=6,['&']=7,[T_EQ]=8,[T_NE]=8,
        ['<']=9,['>']=9,[T_LE]=9,[T_GE]=9,[T_SHL]=10,[T_SHR]=10,['+']=11,['-']=11,
        ['*']=12,['/']=12,['%']=12,
    };
    return k<sizeof precedence?precedence[k]:0;
}
static int integer_atom(const N *n){return n->kind==A_CONST||n->kind==A_CONST64;}
static U64 atom_value(const N *n){
    return integer_bits((n->kind==A_CONST64?(U64)n->ast1<<32:0u)|n->value,n->ty);
}
static U32 conditional_pointer(U32 a,U32 b,U32 at){
    const U32 left=value_type(a),right=value_type(b);
    if(pointer_type(left)&&null_pointer_constant(b))return left;
    if(pointer_type(right)&&null_pointer_constant(a))return right;
    if(pointer_type(left)&&pointer_type(right)){
        const U32 l=pointed_type(left),r=pointed_type(right);
        if(compatible_pointees(l,r,1)){
            const U32 plain_left=unqualified(l),plain_right=unqualified(r);
            const U32 base=plain_left==TY_VOID||plain_right==TY_VOID?TY_VOID:
                           composite_type(plain_left,plain_right);
            const U32 quals=base==TY_VOID?QUALIFIERS&~QUAL_ATOMIC:QUALIFIERS;
            return pointer_to(base|((l|r)&quals));
        }
    }
    fail(tok[at].offset,"incompatible pointer operands in conditional");return TY_INT;
}
static U32 pointer_operation(U32 k,U32 a,U32 b,U32 site){
    U32 left=value_type(a),right=value_type(b);
    int left_pointer=pointer_type(left),right_pointer=pointer_type(right);
    if(k=='+'&&!left_pointer&&right_pointer){
        const U32 operand=a;a=b;b=operand;
        left=right;right=ast[b].ty;left_pointer=1;right_pointer=0;
    }
    U32 type=TY_INT;
    U64 stride=0;
    if(left_pointer&&value_integer(right)&&(k=='+'||k=='-')){
        type=left;stride=pointer_stride(left,site);
    }else if(k=='-'&&left_pointer&&right_pointer&&
             compatible_pointees(pointed_type(left),pointed_type(right),0)){
        type=TY_LONG;stride=pointer_stride(left,site);
    }else{
        const int equal=k==T_EQ||k==T_NE;
        const int relation=k=='<'||k=='>'||k==T_LE||k==T_GE;
        const int compatible=left_pointer&&right_pointer&&
            compatible_pointees(pointed_type(left),pointed_type(right),equal);
        if(!((equal&&(compatible||(left_pointer&&null_pointer_constant(b))||
                      (right_pointer&&null_pointer_constant(a))))||
             (relation&&compatible&&!function_type(unqualified(pointed_type(left))))))
            fail(tok[site].offset,"incompatible operands for pointer operation");
    }
    const U32 n=operator_ast(A_POINTER_OP,k,type,a,b,0,site);
    ast[n].value=(U32)stride;ast[n].ast3=(U32)(stride>>32);
    return n;
}
static U32 real_arithmetic_type(U32 a,U32 b){
    if(a==TY_LDOUBLE||b==TY_LDOUBLE)return TY_LDOUBLE;
    return a==TY_DOUBLE||b==TY_DOUBLE?TY_DOUBLE:TY_FLOAT;
}
static U32 floating_arithmetic(U32 op,U32 left,U32 right,U32 site){
    if((!floating_or_complex(left)&&!value_integer(left))||(!floating_or_complex(right)&&!value_integer(right)))
        fail(tok[site].offset,"arithmetic requires arithmetic operands");
    const int lc=complex_type(left),rc=complex_type(right);
    if((lc||rc)&&(op=='<'||op=='>'||op==T_LE||op==T_GE))
        fail(tok[site].offset,"ordered comparison requires real operands");
    switch(op){
    case '+':case '-':case '*':case '/':case T_EQ:case T_NE:case '<':case '>':case T_LE:case T_GE:
    case T_ADD_EQ:case T_SUB_EQ:case T_MUL_EQ:case T_DIV_EQ:case '?':break;
    default:fail(tok[site].offset,"operator requires integer operands");break;
    }
    const U32 real=real_arithmetic_type(lc?complex_component(left):left,rc?complex_component(right):right);
    return real+(lc||rc?TY_FLOAT_COMPLEX-TY_FLOAT:0u);
}

#ifdef __wasm__
static inline int ends_expression(U32 kind){
    return kind==';'||kind==')'||kind==','||kind==']'||kind==':';
}
#endif
static U32 expression_in(Build*x,U32 min,U32 context){
    if(errmsg)return 0;
    if(++count_depth>EXPRESSION_PARSE_DEPTH){fail(tok[pos].offset,"expression nesting too deep");--count_depth;return 0;}
    U32 n=unary_in(x,context);
    while(!errmsg){
        U32 k=cur(),p=precedence_of(k);if(!p||p<min)break;
        const U32 site=pos++;
        if(k=='?'){
            (void)scalar_value(n);
            U32 a=comma_expression(x,expression(x,1));
            need(':',"expected : in conditional");
            U32 b=expression(x,p);
            const U32 left=value_type(a),right=value_type(b);
            if(pointer_type(left)||pointer_type(right)){
                n=operator_ast(A_CHOICE,k,conditional_pointer(a,b,site),n,a,b,site);continue;
            }
            if(left==TY_VOID&&right==TY_VOID){
                n=operator_ast(A_CHOICE,k,TY_VOID,n,a,b,site);continue;
            }
            if(left==right&&agg(left)){
                n=operator_ast(A_CHOICE,k,left,n,a,b,site);continue;
            }
            /* The selected value uses the common type of both
             * arms, not the width or signedness of the control.
             * LOWER-BOUND.md, Backward byte search and scalar operations. */
            if(floating_operands(left,right))
                n=operator_ast(A_CHOICE,k,floating_arithmetic(k,left,right,site),n,a,b,site);
            else{
                integer_scalar(a);integer_scalar(b);
                n=operator_ast(A_CHOICE,k,errmsg?TY_INT:usual_integer_type(left,right),n,a,b,site);
            }
            continue;
        }
#ifdef __wasm__
        /* A delimiter rules out both a postfix operator and another
         * infix operator. Account for the skipped expression and unary
         * levels before using the same operand constructor. */
        const U32 right_site=pos,right_kind=cur();
        U32 b;
        if((right_kind==T_ID||number_kind(right_kind))&&
           ends_expression(tok[right_site+1u].kind)&&count_depth+2u<=EXPRESSION_PARSE_DEPTH)
            b=ordinary_operand(x,right_site,right_kind);
        else b=expression(x,p+(p!=1));
#else
        U32 b=expression(x,p+(p!=1));
#endif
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
               x->v[lhs->value].mode==VAR_OBJECT&&
               cur()==';'&&site>=2u&&tok[site-1].kind==T_ID&&tok[site-2].kind!=','){
                /* The resolved leaf is live. Its ID ends a bare target;
                 * a preceding comma means the old char-step item. Reuse
                 * this unattached row without making an assignment value.
                 * LOWER-BOUND.md, Discarded mutable byte local rebinding. */
                lhs->kind=A_MUTABLE_ASSIGN;lhs->ty=TY_VOID;lhs->ast1=b;break;
            }
            if(!writable(n))fail(tok[pos].offset,"assignment needs a writable lvalue");
            if(agg(ty)&&k!='=')fail(tok[pos].offset,"compound assignment only for integers");
            const U32 right=ast[b].ty;
            const int shift=k==T_SHL_EQ||k==T_SHR_EQ;
            U64 stride=0;
            U32 common=ty;
            if(k=='=')matches(b,ty);
            else if(ty<=TY_ULLONG&&right<=TY_ULLONG)
                common=shift?ty:usual_integer_type(ty,right);
            else if(pointer_type(ty)){
                if(k!=T_ADD_EQ&&k!=T_SUB_EQ)fail(tok[site].offset,"invalid compound operation on a pointer");
                integer_scalar(b);
                stride=pointer_stride(ty,site);
                common=(U32)stride;
            }else{
                matches(b,ty);
                if(!errmsg){
                    if(floating_operands(ty,right))common=floating_arithmetic(k,ty,right,site);
                    else{
                        integer_scalar(n);
                        if(!errmsg)common=shift?promote(ty):usual_integer_type(ty,right);
                    }
                }
            }
            n=operator_ast(A_ASSIGN,k,ty,n,b,(U32)(stride>>32),site);
            if(n)ast[n].value=common;
        }else{
            const U32 left=value_type(n),right=value_type(b);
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
            if(p==3||p==4){
                (void)scalar_value(n);(void)scalar_value(b);
                n=operator_ast(A_BINARY,k,TY_INT,n,b,0,site);continue;
            }
            if(left>TY_ULLONG||right>TY_ULLONG){
                if(!errmsg&&(pointer_type(left)||pointer_type(right))){
                    n=pointer_operation(k,n,b,site);continue;
                }
                if(floating_operands(left,right)){
                    const U32 common=floating_arithmetic(k,left,right,site);
                    n=operator_ast(A_BINARY,k,p==8||p==9?TY_INT:common,n,b,0,site);
                    if(n)ast[n].value=common;
                    continue;
                }
                integer_scalar(n);integer_scalar(b);
            }
            if(p==10){
                /* Independently promoted operands. The count's type
                 * never participates in choosing the shifted type. */
                n=operator_ast(A_BINARY,k,promote(left),n,b,0,site);
            }else{
                const U32 common=errmsg?TY_INT:usual_integer_type(left,right);
                /* Pure bitwise constants have no arithmetic errors in
                 * a dead branch. Retain one node for formerly flat enum
                 * chains even when the source exceeds the tree capacity. */
                if(!errmsg&&const_context&&(k=='|'||k=='&'||k=='^')&&
                   integer_atom(ast+n)&&integer_atom(ast+b)){
                    const U64 left_bits=integer_bits(atom_value(ast+n),common);
                    const U64 right_bits=integer_bits(atom_value(ast+b),common);
                    const U64 v=k=='|'?left_bits|right_bits:k=='&'?left_bits&right_bits:left_bits^right_bits;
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
static U32 comma_expression(Build *x,U32 left){
    while(!errmsg&&cur()==','){
        const U32 site=pos++;
        const U32 right=expression(x,1);
        left=operator_ast(A_BINARY,',',value_type(right),left,right,0,site);
    }
    return left;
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
#include "constant-expression.inc"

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
/* An int or unsigned int token followed by the closing
 * bracket needs neither an expression tree nor constant evaluation. */
static int array_designator(Build *x,U64 *index){
    const Tok *t=tok+pos;
    if(!errmsg&&number_kind(t->kind)&&tok[pos+1u].kind==']'&&
       na+1u<LIM_AST&&count_depth+2u<=EXPRESSION_PARSE_DEPTH){
        U64 value=t->value;
        if(t->kind==T_NUMBER&&(value>>31))value|=~0ull<<32;
        *index=value;
        ++pos;return 1;
    }
    return integer_constant_expression(x,index,0,"expected constant array designator");
}
static int array_bound(Build *x,U64 *extent,U32 *node){
    static const char required[]="expected constant array length";
    const U32 mark=na,previous_error=at_error;
    ++const_context;
    const U32 expression=expression_in(x,2,NO_TYPE);
    --const_context;
    if(errmsg)return 0;
    integer_scalar(expression);
    if(errmsg)return 0;
    *extent=evaluate_constant(expression,na-mark,required);
    if(errmsg==required&&(x||parameter_scope)){
        errmsg=0;at_error=previous_error;*extent=ARRAY_PROTOTYPE;
        if(parameter_scope&&!capture_parameters){++nprototype_extents;na=mark;}
        else *node=expression;
        return 1;
    }
    na=mark;
    return !errmsg;
}
static int declare_parameter_enum(U32 name,U32 bits){
    const ParameterScope *scope=parameter_scope;
    for(U32 i=scope->first_enum;i<nparameter_enums;i++)
        if(parameter_enums[i].scope==scope->range&&names(parameter_enums[i].name,name)){
            fail(tok[name].offset,"duplicate enumerator in parameter scope");return 0;
        }
    for(U32 i=0;i<scope->count;i++)if(scope->params[i].name&&names(scope->params[i].name,name)){
        fail(tok[name].offset,"enumerator conflicts with a parameter");return 0;
    }
    if(nparameter_enums==LIM_FILE_ENUMERATORS){
        fail(tok[name].offset,"too many enumerators in parameter lists");return 0;
    }
    const U32 range=parameter_range();
    if(!range)return 0;
    parameter_enums[nparameter_enums++]=(ParameterEnumerator){bits,(TokenIndex)name,(U16)range};
    return 1;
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
    const U32 parameters=parameter_tag_scope();
    U32 type=NO_TYPE;
    if(tag){
        for(U32 i=scope;i<ntags;i++)if(tags[i].parameters==parameters&&tags[i].name<tag&&names(tag,tags[i].name)){
            fail(tok[tag].offset,"enum tag conflicts with an existing tag");return TY_INT;
        }
        if(ntags==(hosted_language?LIM_TAGS:COMPACT_TAGS)){fail(tok[tag].offset,"too many file-scope tags");return TY_INT;}
        if(nenum_types==LIM_ENUM_TYPES){fail(tok[tag].offset,"too many live enum types");return TY_INT;}
        /* Register the tag at its declaration point. C17 permits
         * a tag-only enum specifier after the type is complete. */
        type=TY_ENUM+nenum_types;
        enum_rep[nenum_types++]=TY_VOID;
        tags[ntags++]=(Tag){tag,type,parameter_range()};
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
        if(parameter_scope){
            if(!declare_parameter_enum(name,bits))return TY_INT;
        }else if(x){
            if(!bind_local(x,name,x->name_scope))return TY_INT;
            const U32 index=x->vn++;
            x->v[index]=(Var){.name=name,.ty=TY_INT,.mode=VAR_ENUM,.offset=bits};
            index_local(x,index);
        }else{
            const Enumerator *existing;
            bucket=enum_slot(name,&existing);
            if(existing||alias_type(name)!=NO_TYPE||findfn(name)>=0||finddata(name)>=0){
                fail(tok[name].offset,"enumerator conflicts with an ordinary declaration");return TY_INT;
            }
            if(nenum==LIM_FILE_ENUMERATORS){fail(tok[name].offset,"too many enumerators");return TY_INT;}
            enumerators[nenum]=(Enumerator){.bits=bits,.name=(TokenIndex)name,.bucket=(U16)bucket};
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
    if(!string_token(cur()))fail(tok[pos].offset,"expected static assertion message");
    else{
        U32 end;
        (void)string_sequence(pos,&end);
        pos=end;
    }
    need(')',"expected ) after static assertion");
    need(';',"expected ; after static assertion");
    if(!value)fail(tok[at].offset,"static assertion failed");
}

#include "object-initializer.inc"

/* Machine bytes emitted here are target x86-64, not compiler-host instructions.
 * Temporaries are words on the run-time stack, counted separately from fixed
 * frame bytes. Scalars use EAX or RAX by width; RDX is an lvalue address. */
enum { REF_LOCAL_CALL=0, REF_STATIC_DATA=1, REL_PC32_LITERAL=2, REF_FUNCTION_ADDRESS=3,
       REL_PLT32=4, REL_GOTPCREL=9, REL_TLSGD=19, REL_TLSLD=20, REL_DTPOFF32=21,
       REL_GOTTPOFF=22, REL_TPOFF32=23, REF_RUNTIME_CALL=24 };
enum RuntimeSymbol {
    RUNTIME_TLS, RUNTIME_MULSC3, RUNTIME_MULDC3, RUNTIME_MULXC3,
    RUNTIME_DIVSC3, RUNTIME_DIVDC3, RUNTIME_DIVXC3,
    RUNTIME_ATOMIC_LOAD, RUNTIME_ATOMIC_STORE, RUNTIME_ATOMIC_EXCHANGE, RUNTIME_ATOMIC_COMPARE,
    RUNTIME_SYMBOLS
};
static const struct { const U8 *text; U32 length; } runtime_names[RUNTIME_SYMBOLS]={
#define RUNTIME_NAME(name) {(const U8 *)#name,sizeof #name}
    RUNTIME_NAME(__tls_get_addr),
    RUNTIME_NAME(__mulsc3),RUNTIME_NAME(__muldc3),RUNTIME_NAME(__mulxc3),
    RUNTIME_NAME(__divsc3),RUNTIME_NAME(__divdc3),RUNTIME_NAME(__divxc3),
    RUNTIME_NAME(__atomic_load),RUNTIME_NAME(__atomic_store),
    RUNTIME_NAME(__atomic_exchange),RUNTIME_NAME(__atomic_compare_exchange)
#undef RUNTIME_NAME
};
_Static_assert(RUNTIME_SYMBOLS<=32,"runtime symbol use fits one word");
static U32 tls_model,runtime_called;
typedef struct { U16 address_lo; TokenIndex index; U8 address_hi,kind; } Rel;
_Static_assert((COZAIC_WIDE_HOST||sizeof(Rel)==6)&&LIM_TOKENS<=TOKEN_INDEX_MAX&&LIM_CODE<(1u<<24),
               "ELF relocation rows fit the bounded symbol and literal identities");
static U32 relocation_address(const Rel *r){return r->address_lo|((U32)r->address_hi<<16);}
static Rel rel[LIM_RELOC];
static U32 nr,local_tail,literal_head;
/* Reserve a whole little-endian field or publish its short prefix.
 * See test/perf/elf.md for the artifact and resident timings. */
static inline void write32(U8 *p,U32 x){
    p[0]=(U8)x;p[1]=(U8)(x>>8);p[2]=(U8)(x>>16);p[3]=(U8)(x>>24);
}
static void short_field(Buf *b,U64 word){
    while(b->n<b->cap){b->p[b->n++]=(U8)word;word>>=8;}
    fail(0,"module exceeds output capacity");
}
static void le16(Buf *b,U32 word){
    if(b->cap-b->n<2u){short_field(b,word);return;}
    U8 *p=b->p+b->n;
    p[0]=(U8)word;p[1]=(U8)(word>>8);b->n+=2;
}
static void le32(Buf *b,U32 word){
    if(b->cap-b->n<4u){short_field(b,word);return;}
    write32(b->p+b->n,word);b->n+=4;
}
static void le64(Buf *b,U64 word){
    if(b->cap-b->n<8u){short_field(b,word);return;}
    U8 *p=b->p+b->n;
    write32(p,(U32)word);write32(p+4,(U32)(word>>32));b->n+=8;
}
static void op2(Buf *b,U32 a,U32 c){le16(b,(a&255u)|(c<<8));}
static void op3(Buf *b,U32 a,U32 c,U32 d){
    const U32 word=(a&255u)|((c&255u)<<8)|(d<<16);
    if(b->cap-b->n<3u){short_field(b,word);return;}
    U8 *p=b->p+b->n;
    p[0]=(U8)word;p[1]=(U8)(word>>8);p[2]=(U8)(word>>16);b->n+=3;
}
static void op4(Buf *b,U32 a,U32 c,U32 d,U32 e){le32(b,(a&255u)|((c&255u)<<8)|((d&255u)<<16)|(e<<24));}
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
static void align(Buf *b,U32 alignment){
    if(errmsg)return;
    const U32 padding=(0u-b->n)&(alignment-1u),available=b->cap-b->n;
    const U32 fill=padding<available?padding:available;
    HOST_FILL(b->p+b->n,0,fill);b->n+=fill;
    if(fill!=padding)fail(0,"module exceeds output capacity");
}
static U32 hole(Buf*b){U32 at=b->n;le32(b,0);return at;}
static void branch_to(Buf*b,U32 at,U32 target){patch32(b,at,target-(at+4u));}
static U32 jump(Buf*b){put(b,0xe9);return hole(b);}
/* Truth observes the operand's own width, not a common arithmetic type. */
static void complex_test_zero(Buf*,U32);
static void test_zero(Buf*b,U32 ty){
    if(complex_type(ty)){complex_test_zero(b,ty);return;}
    if(!floating_type(ty)){word_op(b,0x85,0xc0,wide_integer(ty)||opaque_pointer(ty)||ty>=TY_DERIVED);return;}
    if(ty==TY_FLOAT){put(b,0xa9);le32(b,0x7fffffffu);}
    else if(ty==TY_DOUBLE){op3(b,0x48,0x89,0xc1);op3(b,0x48,0xd1,0xe1);}
    else{
        op4(b,0x0f,0xb7,0x48,8);op2(b,0x81,0xe1);le32(b,0x7fffu);
        op3(b,0x48,0x0b,0x08);
    }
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
/* A home beyond the sign-extended disp8 range uses disp32. */
static int compact_frame_home(U32 disp){return disp>=0u-128u;}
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
static void convert_real(Build*,Buf*,U32,U32,int);
static void convert_complex(Build*,Buf*,U32,U32,int);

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
    const U32 from=value_type(id);
    if(from==to&&!narrow_integer(to)){emit(x,b,id,depth);return;}
    if(floating_operands(from,to)){
        emit(x,b,id,depth);
        if(!errmsg){
            if(complex_type(from)||complex_type(to))convert_complex(x,b,from,to,want_value);
            else convert_real(x,b,from,to,want_value);
        }
        return;
    }
    const int from_integer=value_integer(from),to_integer=value_integer(to);
    if(!from_integer||!to_integer){
        if(from_integer&&pointer_type(to)){
            emit_as(x,b,id,TY_ULONG,depth,want_value);return;
        }
        emit(x,b,id,depth);
        if(to_integer&&pointer_type(from)){
            if(to==TY_BOOL){test_zero(b,from);boolcc(b,0x95);}
            else if(want_value&&narrow_integer(to))canonical_narrow(b,to);
            else if(want_value&&!wide_integer(to))op2(b,0x89,0xc0);
        }
        return;
    }
    if(!want_value&&from==to&&narrow_integer(to)&&(n->kind==A_CALL||n->kind==A_INDIRECT_CALL)){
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
    const Rel row={(U16)b->n,(TokenIndex)index,(U8)(b->n>>16),(U8)kind};
    if(kind==REF_LOCAL_CALL)rel[--local_tail]=row;
    else rel[nr++]=row;
    le32(b,0);
}
static void runtime_call_site(Buf *b,U32 symbol){
    emit_ref(b,symbol,REF_RUNTIME_CALL);
    runtime_called=1;
}
static void register_literal(U32 index){
    tok[index].value=literal_head;
    literal_head=index;
}
static void literal_address(Buf*b,U32 index){
    if(b->cap-b->n<7u){fail(0,"module exceeds output capacity");return;}
    op3(b,0x48,0x8d,0x05);
    emit_ref(b,index,REL_PC32_LITERAL);
    if(!errmsg)register_literal(index);
}
static void frame_address(Buf*b,U32 reg,U32 offset){
    op3(b,0x48,0x8d,0x85|(reg<<3));le32(b,offset); /* LEA reg,[rbp+disp32] */
}
static void function_address(Buf *b,U32 index){
    Fn *target=fn+index;
    op3(b,0x48,target->definition==FN_LOCAL_DEF?0x8d:0x8b,0x05);
    emit_ref(b,index,REF_FUNCTION_ADDRESS);
    target->used=1;
}
#include "x86-64/record-access.inc"

static void compound_address(Build *x,Buf *b,U32 id);
static void tls_address(Build *x,Buf *b,U32 symbol);
static void address(Build*x,Buf*b,U32 id,U32 depth){
    const N*n=&ast[id];
    if(depth>LIM_DEPTH){fail(n->site,"lvalue nesting too deep");return;}
    if(n->kind==A_COMPOUND){compound_address(x,b,id);return;}
    if(n->kind==A_DEREF||n->kind==A_STRING){
        emit(x,b,n->kind==A_DEREF?n->ast1:id,depth+1);
        op3(b,0x48,0x89,0xc2);
        return;
    }
    if(n->kind==A_BYTE_INDEX){
        emit_as(x,b,n->ast1,TY_ULONG,depth+1,0);
        op3(b,0x48,0x8b,0x95);le32(b,x->v[n->value].offset);
        op4(b,0x48,0x8d,0x14,0x02); /* lea rdx,[rdx+rax] */
        return;
    }
    if(member_place(n->kind)){
        U64 offset=0;
        U32 base=id;
        do{
            offset+=member_offset(ast+base);
            base=ast[base].ast1;
        }while(member_place(ast[base].kind));
        if(object_place(ast[base].kind))address(x,b,base,depth+1);
        else{emit(x,b,base,depth+1);op3(b,0x48,0x89,0xc2);}
        add_member_offset(b,offset);
        return;
    }
    if(n->kind==A_TLS_DATA){tls_address(x,b,n->value);return;}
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
    if(indirect_storage(v)){
        op3(b,0x48,0x8b,0x95);le32(b,v->offset);
    }else if(n->kind==A_INDEX){
        const U32 width=object_bytes(n->ty);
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
#include "x86-64/thread-local-address.inc"
#include "x86-64/sysv-call.inc"
#include "x86-64/floating-point.inc"
#include "x86-64/complex-values.inc"
#include "x86-64/variadic-arguments.inc"

static void call(Build*x,Buf*b,const N*n,U32 depth){
    if(n->op&CALL_ABI_PLAN){sysv_call(x,b,n,depth);return;}
    const int indirect=n->kind==A_INDIRECT_CALL;
    const N *callee=indirect?ast+n->value:0;
    const int home=callee&&callee->kind==A_VAR&&x->v[callee->value].mode==VAR_OBJECT;
    const Signature *sig=signatures+n->ast3-SIGNATURE_BASE;
    const int unprototyped=sig->style==SIG_UNPROTOTYPED;
    const U16 *params=signature_params(sig);
    const U32 saved=x->sp;
    if(indirect&&!home){
        emit(x,b,n->value,depth+1);
        push(x,b,0);
    }
    const U32 in_reg=n->narg<ABI_GP_ARGS?n->narg:ABI_GP_ARGS;
    const U32 on_stack=n->narg-in_reg;
    const U32 pad=(x->sp+on_stack)&1u;
    call_stack(x,b,n->narg+pad,1);
    U32 arg=n->ast2;
    for(U32 i=0;i<n->narg;i++,arg=ast[arg].next_argument){
        U32 type=unprototyped?value_type(arg):params[i];
        if(unprototyped&&value_integer(type))type=promote(type);
        emit_as(x,b,arg,type,depth+1,0);
        const U32 offset=8u*i;
        if(!offset)op4(b,0x48,0x89,0x04,0x24);  /* mov [rsp],rax */
        else if(offset<=127u){op4(b,0x48,0x89,0x44,0x24);put(b,offset);}
        else stack_store(b,offset,8);
    }
    for(U32 i=0;i<in_reg;i++)pop(x,b,abi_reg(i));
    if(unprototyped)op2(b,0x31,0xc0); /* This call packet contains only integer registers. */
    if(home){
        const U32 offset=x->v[callee->value].offset;
        if(compact_frame_home(offset))op3(b,0xff,0x55,offset);
        else{op2(b,0xff,0x95);le32(b,offset);}
    }else if(indirect){
        const U32 offset=8u*(on_stack+pad);
        if(!offset)op3(b,0xff,0x14,0x24);
        else if(offset<=127u)op4(b,0xff,0x54,0x24,offset);
        else{op3(b,0xff,0x94,0x24);le32(b,offset);}
    }else named_call(b,n->value);
    call_stack(x,b,on_stack+pad+(indirect&&!home),0);
    if(x->sp!=saved)fail(0,"incorrect outgoing call frame");
}
static void step_accumulator(Buf *b,U64 bytes,int subtract){
    if(bytes<=127u)op4(b,0x48,0x83,subtract?0xe8:0xc0,(U32)bytes);
    else if(bytes<=INT32_MAX){
        op2(b,0x48,subtract?0x2d:0x05);le32(b,(U32)bytes);
    }else{
        op2(b,0x49,0xb8);le64(b,bytes);
        op3(b,0x4c,subtract?0x29:0x01,0xc0); /* r8 is a temporary */
    }
}
static void scale_index(Buf *b,U64 stride){
    if(stride==1)return;
    if(stride<=127u)op4(b,0x48,0x6b,0xc0,(U32)stride);
    else if(stride<=INT32_MAX){op3(b,0x48,0x69,0xc0);le32(b,(U32)stride);}
    else{
        op2(b,0x49,0xb8);le64(b,stride);
        op4(b,0x49,0x0f,0xaf,0xc0);
    }
}
static void divide_pointer_distance(Buf *b,U64 stride){
    if(stride==1)return;
    if(!(stride&(stride-1))){
        U32 shift=0;
        for(;stride>1;stride>>=1)++shift;
        op4(b,0x48,0xc1,0xf8,shift);
    }else{
        op2(b,0x48,0xb9);le64(b,stride);
        op2(b,0x48,0x99);
        op3(b,0x48,0xf7,0xf9);
    }
}
#include "x86-64/variable-array.inc"

static void emit_pointer_operation(Build *x,Buf *b,const N *n,U32 depth){
    const U32 left=n->ast1,right=n->ast2;
    const U64 stride=(U64)n->ast3<<32|n->value;
    if(pointer_type(n->ty)){
        emit(x,b,left,depth+1);
        if(stride&&integer_atom(ast+right)){
            const U64 offset=atom_value(ast+right)*stride;
            if(offset){
                const U64 delta=n->op=='-'?0ull-offset:offset;
                const int negative=(delta>>63)!=0;
                step_accumulator(b,negative?0ull-delta:delta,negative);
            }
            return;
        }
        push(x,b,0);
        emit_as(x,b,right,TY_LONG,depth+1,0);
        if(n->op=='+'&&(stride==1||stride==2||stride==4||stride==8)){
            pop(x,b,1);
            const U32 scale=stride==8?3u:stride==4?2u:stride==2?1u:0u;
            op4(b,0x48,0x8d,0x04,1u+(scale<<6)); /* lea rax,[rcx+rax*scale] */
        }else{
            if(stride)scale_index(b,stride);
            else multiply_runtime_stride(b,n->ty,pos);
            pop(x,b,1);
            binop(b,n->op,0,1);
        }
    }else{
        /* Equality can compare a pointer with an integer null constant.
         * All comparisons and differences observe full-width addresses. */
        emit_as(x,b,left,TY_ULONG,depth+1,0);push(x,b,0);
        emit_as(x,b,right,TY_ULONG,depth+1,0);pop(x,b,1);
        binop(b,n->op,1,1);
        if(n->op=='-'){
            if(stride)divide_pointer_distance(b,stride);
            else{
                op2(b,0x48,0x99);
                op3(b,0x48,0xf7,0xbd);
                le32(b,runtime_home(unqualified(pointed_type(value_type(left))),pos));
            }
        }
    }
}
#include "x86-64/atomic-objects.inc"
static void emit(Build*x,Buf*b,U32 id,U32 depth){
    if(errmsg)return;
    if(!id||depth>LIM_DEPTH){fail(tok[pos].offset,"empty or too deep expression");return;}
    const N*n=&ast[id];const U32 a=n->ast1,c=n->ast2,k=n->op;
    if(HOST_UNLIKELY(k&(QUAL_ATOMIC|QUAL_VOLATILE))&&object_place(n->kind)){
        if(k&QUAL_ATOMIC){
            address(x,b,id,depth);
            if(!errmsg)atomic_load_value(x,b,n->ty);
            return;
        }
        if(composite_value(n->ty)||n->ty==TY_LDOUBLE){
            const Var snapshot=reserve_return_object(x,b,n->ty);
            address(x,b,id,depth);
            op3(b,0x48,0x89,0xd0);
            automatic_address(b,&snapshot,2,0);
            copy_record(b,object_size(n->ty));
            return;
        }
    }
    switch(n->kind){
    case A_CONST:imm(b,n->value);return;
    case A_REAL:
        real_immediate(x,b,n->ty,(RealBits){(U64)a<<32|n->value,(U16)c});return;
    case A_COMPLEX:emit_complex_literal(x,b,n,depth);return;
    case A_ATOMIC:emit_atomic_builtin(x,b,n,depth);return;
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
        if(indirect_storage(x->v+n->value)){
            frame_load(b,x->v[n->value].offset,8,0);
            if(!address_value(n->ty))
                accumulator_load(b,0x00,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        }else if(address_value(n->ty))frame_address(b,0,x->v[n->value].offset);
        else frame_load(b,x->v[n->value].offset,object_bytes(n->ty),
                        narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        return;
    case A_ADDRESS:
        if(ast[a].kind==A_VAR&&x->v[ast[a].value].mode==VAR_OBJECT)
            frame_address(b,0,x->v[ast[a].value].offset);
        else if(ast[a].kind==A_FUNCTION)function_address(b,ast[a].value);
        else if(ast[a].kind==A_STRING)literal_address(b,ast[a].value);
        else{address(x,b,a,depth+1);op3(b,0x48,0x89,0xd0);}
        return;
    case A_FUNCTION:function_address(b,n->value);return;
    case A_RUNTIME_SIZE:
        runtime_bounds(x,b,n->ast2,n->ast3,n->op);
        if(a)emit(x,b,a,depth+1u);
        frame_load(b,runtime_extents[n->value].home,8,0);
        return;
    case A_RUNTIME_CAST:
        runtime_bounds(x,b,n->ast2,n->ast3,n->op);
        emit(x,b,a,depth+1u);
        return;
    case A_COMPOUND:
        if(word_pair(n->ty)&&n->ast1){
            const Initializer *v=initializers+n->ast1-1u;
            if(!v->next&&ast[v->node].kind==A_PAIR){emit(x,b,v->node,depth+1u);return;}
        }
        compound_address(x,b,id);
        if(address_value(n->ty))op3(b,0x48,0x89,0xd0);
        else accumulator_load(b,0x02,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        return;
    case A_DEREF:
        if(n->ty==TY_CHAR&&ast[a].kind==A_VAR&&plain_char_param(x,ast[a].value)){
            const U32 disp=x->v[ast[a].value].offset;
            if(compact_frame_home(disp))op4(b,0x48,0x8b,0x45,disp);
            else frame_load(b,disp,8,0);
        }else emit(x,b,a,depth+1);
        if(n->ty!=TY_VOID&&!address_value(n->ty)&&!function_type(n->ty))
            accumulator_load(b,0x00,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        return;
    case A_POINTER_OP:emit_pointer_operation(x,b,n,depth);return;
    case A_MEMBER:
        if(!lvalue(a)&&word_pair(ast[a].ty)){
            emit(x,b,a,depth+1);
            if(n->value)op4(b,0x48,0xc1,0xe8,32);
            else op2(b,0x89,0xc0);
        }else{
            address(x,b,id,depth);
            if(address_value(n->ty))op3(b,0x48,0x89,0xd0);
            else accumulator_load(b,0x02,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        }
        return;
    case A_BIT_FIELD:
        address(x,b,id,depth);
        load_field(b,n);return;
    case A_PAIR:
        emit(x,b,a,depth+1);op2(b,0x89,0xc0);push(x,b,0);
        emit(x,b,c,depth+1);op4(b,0x48,0xc1,0xe0,32);
        pop(x,b,1);op3(b,0x48,0x09,0xc8);return;
    case A_TLS_DATA:
        tls_address(x,b,n->value);
        if(address_value(n->ty))op3(b,0x48,0x89,0xd0);
        else accumulator_load(b,0x02,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        return;
    case A_DATA:
        if(address_value(n->ty)){
            address(x,b,id,depth);op3(b,0x48,0x89,0xd0);return;
        }
        if(local_data(data+n->value)){
            accumulator_load(b,0x05,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
            emit_ref(b,n->value,REF_STATIC_DATA);return;
        }
        /* fall through */
    case A_INDEX:
        address(x,b,id,depth);
        if(n->ty==TY_LDOUBLE)op3(b,0x48,0x89,0xd0);
        else accumulator_load(b,0x02,object_bytes(n->ty),narrow_integer(n->ty)&&!unsigned_integer(n->ty));
        return;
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
    case A_VA_START:case A_VA_ARG:case A_VA_COPY:case A_VA_END:
        emit_variadic(x,b,n,depth);return;
    case A_COPY_FIXED:fail(tok[c].offset,copy_discard);return;
    case A_CALL:case A_INDIRECT_CALL:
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
        else if(floating_type(n->ty))real_negate(x,b,n->ty);
        else if(complex_type(n->ty))negate_complex(x,b,n->ty);
        else word_op(b,0xf7,k=='-'?0xd8:0xd0,wide_integer(n->ty));
        return;
    case A_CHOICE:{
        const int wide=qword_scalar(n->ty)||floating_or_complex(n->ty);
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
        if(k==','){emit(x,b,a,depth+1);emit(x,b,c,depth+1);return;}
        const U32 common=n->value;
        if(floating_type(common)){
            emit_as(x,b,a,common,depth+1,0);push(x,b,0);
            emit_as(x,b,c,common,depth+1,0);pop(x,b,1);
            real_binary(x,b,common,k);return;
        }
        if(complex_type(common)){
            emit_as(x,b,a,common,depth+1,0);push(x,b,0);
            emit_as(x,b,c,common,depth+1,0);pop(x,b,1);
            complex_binary(x,b,common,k,complex_type(ast[a].ty),complex_type(ast[c].ty));return;
        }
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
        const N *place=ast+a;
        address(x,b,a,depth);
        if(place->op&QUAL_ATOMIC){
            if(k=='='){
                push(x,b,2);emit_as(x,b,c,ty,depth+1u,1);pop(x,b,2);
                atomic_store_value(x,b,ty,0,1);
            }else atomic_modify(x,b,ty,pointer_type(ty)?ty:common,c,compound(k),0,depth);
            return;
        }
        push(x,b,2);
        if(k!='='&&floating_type(common)){emit_real_assignment(x,b,n,depth);return;}
        if(k!='='&&complex_type(common)){emit_complex_assignment(x,b,n,depth);return;}
        if(composite_value(ty)||ty==TY_LDOUBLE){
            emit_as(x,b,c,ty,depth+1,0);pop(x,b,2);copy_record(b,object_size(ty));return;
        }
        if(k=='=')emit_as(x,b,c,ty,depth+1,1);
        else if(pointer_type(ty)){
            accumulator_load(b,0x02,8,0);push(x,b,0);
            emit_as(x,b,c,TY_LONG,depth+1,0);
            const U64 stride=(U64)n->ast3<<32|common;
            if(stride)scale_index(b,stride);else multiply_runtime_stride(b,ty,pos);
            pop(x,b,1);binop(b,compound(k),0,1);
        }else{
            const U32 op=compound(k);
            const int wide=wide_integer(common);
            const int signed_load=!unsigned_integer(ty)&&(width<4u||(width==4u&&wide));
            if(place->kind==A_BIT_FIELD){
                load_field(b,place);
                if(wide&&!wide_integer(ty)&&signed_load)op3(b,0x48,0x63,0xc0);
            }else{
                accumulator_load(b,0x02,width,signed_load);
                if(wide&&width<4u&&signed_load)op3(b,0x48,0x63,0xc0);
            }
            push(x,b,0);
            if(wide&&op!=T_SHL&&op!=T_SHR)emit_as(x,b,c,common,depth+1,0);
            else emit(x,b,c,depth+1);
            pop(x,b,1);
            binop(b,op,unsigned_integer(common),wide);
            project_integer(b,common,ty,1);
        }
        pop(x,b,2);
        if(place->kind==A_BIT_FIELD)store_field(b,place);
        else scalar_store(b,0,0x02,width);
        return;
    }
    case A_CHANGE:{
        const U32 ty=n->ty,width=object_bytes(ty);
        const int wide=qword_scalar(ty);
        if(ast[a].op&QUAL_ATOMIC){
            address(x,b,a,depth);
            atomic_modify(x,b,ty,promote(ty),0,k==T_INC?'+':'-',n->value!=0,depth);
            return;
        }
        const N *place=ast+a;
        address(x,b,a,depth);
        if(floating_type(ty)){emit_real_change(x,b,n);return;}
        if(place->kind==A_BIT_FIELD)load_field(b,place);
        else accumulator_load(b,0x02,width,narrow_integer(ty)&&!unsigned_integer(ty));
        if(n->value)word_op(b,0x89,0xc1,wide); /* postfix: save old value */
        if(pointer_type(ty)){
            const U64 stride=(U64)n->ast3<<32|c;
            if(stride)step_accumulator(b,stride,k==T_DEC);
            else{
                op3(b,0x48,k==T_DEC?0x2b:0x03,0x85);
                le32(b,runtime_home(unqualified(pointed_type(ty)),pos));
            }
        }else{
            word_op(b,0x83,k==T_INC?0xc0:0xe8,wide);put(b,1);
            project_integer(b,promote(ty),ty,1);
        }
        if(place->kind==A_BIT_FIELD)store_field(b,place);
        else scalar_store(b,0,0x02,width);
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
static void local_typedef(Build *x,Buf *b,U32 scope,U32 base){
    do{
        U32 name;
        const U32 first=nruntime_extents;
        const U32 type=declarator(x,base,DECL_NEEDS_NAME,&name,0);
        if(errmsg)return;
        runtime_bounds(x,b,first,nruntime_extents,0);
        if(variably_modified(type))enter_dynamic_scope(x,0,name);
        const int previous=varno(x,name);
        if(previous>=(int)scope){
            const Var *old=x->v+previous;
            if(old->mode!=VAR_TYPEDEF||!compatible_type(old->ty,type)){
                fail(tok[name].offset,"conflicting local typedef");return;
            }
        }else{
            if(!bind_local(x,name,scope))return;
            const U32 index=x->vn++;
            x->v[index]=(Var){.name=name,.ty=type,.mode=VAR_TYPEDEF};
            ++x->local_aliases;index_local(x,index);
        }
    }while(!errmsg&&take(','));
    need(';',"expected ; after typedef");
}
static void frame_zero(Buf *b,U32 offset,U32 bytes){
    if(bytes<=8u){
        /* Short runs cost a single zero carrier and at most four stores. */
        op2(b,0x31,0xc0);
        for(U32 width=8;bytes;width>>=1)if(bytes>=width){
            frame_store(b,0,offset,width);
            offset+=width;bytes-=width;
        }
    }else{
        frame_address(b,7,offset);
        op2(b,0x31,0xc0);
        put(b,0xb9);le32(b,bytes);
        op2(b,0xf3,0xaa); /* rep stosb */
    }
}
static void automatic_address(Buf *b,const Var *v,U32 reg,U32 offset){
    if(v->mode!=VAR_ALIGNED){frame_address(b,reg,v->offset+offset);return;}
    op3(b,0x48,0x8b,0x85|(reg<<3));le32(b,v->offset);
    if(offset){op3(b,0x48,0x81,0xc0|reg);le32(b,offset);}
}
static void align_automatic(Buf *b,const Var *v){
    if(v->mode!=VAR_ALIGNED)return;
    frame_address(b,0,v->area);
    op2(b,0x48,0x05);le32(b,v->alignment-1u);
    op2(b,0x48,0x25);le32(b,0u-v->alignment);
    frame_store(b,0,v->offset,8);
}
static void zero_initializer_range(Buf *b,const Var *v,U32 offset,U32 bytes){
    if(v->mode!=VAR_ALIGNED){frame_zero(b,v->offset+offset,bytes);return;}
    automatic_address(b,v,7,offset);
    op2(b,0x31,0xc0);
    put(b,0xb9);le32(b,bytes);
    op2(b,0xf3,0xaa);
}
static void emit_initializer(Build *x,Buf *b,const Var *v,U32 first){
    if(array_type(v->ty)||agg(v->ty)){
        const U32 bytes=(U32)object_size(v->ty);
        U32 covered=0;
        for(U32 i=first;i&&initializers[i-1u].offset==covered;i=initializers[i-1u].next)
            covered+=initializers[i-1u].bytes;
        if(covered!=bytes)zero_initializer_range(b,v,0,bytes);
    }
    for(U32 i=first;i&&!errmsg;i=initializers[i-1u].next){
        const Initializer *entry=initializers+i-1u;
        const U32 offset=entry->offset;
        if(entry->kind==INIT_EXPRESSION){
            emit_as(x,b,entry->node,entry->ty,0,0);
            if(composite_value(entry->ty)||entry->ty==TY_LDOUBLE){
                automatic_address(b,v,2,offset);
                copy_record(b,entry->bytes);
            }else if(v->mode==VAR_ALIGNED){
                automatic_address(b,v,2,offset);
                scalar_store(b,0,0x02,entry->bytes);
            }else frame_store(b,0,v->offset+offset,entry->bytes);
        }else if(entry->kind==INIT_BIT_FIELD){
            const Member *member=members+entry->member-1u;
            emit_as(x,b,entry->node,entry->ty,0,0);
            automatic_address(b,v,2,offset);
            const N field={.ty=entry->ty,.ast3=(unsigned_integer(entry->ty)?UNSIGNED_BIT_FIELD:0)|
                                        (U32)member->width<<8|member->shift};
            store_field(b,&field);
        }else if(entry->kind==INIT_CLEAR)zero_initializer_range(b,v,offset,entry->bytes);
        else{
            literal_address(b,entry->node);
            op3(b,0x48,0x89,0xc6);
            automatic_address(b,v,7,offset);
            put(b,0xb9);le32(b,entry->bytes);
            op2(b,0xf3,0xa4); /* rep movsb */
        }
    }
}
static void compound_address(Build *x,Buf *b,U32 id){
    N *n=ast+id;
    const U32 alignment=object_alignment(n->ty);
    Var v={.name=n->ast3,.ty=n->ty,.mode=alignment>16u?VAR_ALIGNED:VAR_OBJECT,
           .offset=n->value,.alignment=alignment,.area=n->ast2};
    if(!v.offset){
        place_object(x,&v);n->value=v.offset;n->ast2=v.area;
    }
    if(errmsg)return;
    align_automatic(b,&v);
    emit_initializer(x,b,&v,n->ast1);
    automatic_address(b,&v,2,0);
}
static void block_function(Build *x,U32 name,U32 type,U32 scope){
    const int prior=varno(x,name);
    if(prior>=(int)scope){
        const Var *v=x->v+prior;
        if(v->mode!=VAR_FUNCTION_DECL||!compatible_type(type,v->ty))
            fail(tok[name].offset,"conflicting local function declaration");
        else if(signatures[type-SIGNATURE_BASE].style!=SIG_UNPROTOTYPED)x->v[prior].ty=type;
        return;
    }
    if(!bind_local(x,name,scope))return;
    const int symbol=function_symbol(name,type,0,0);
    if(symbol<0)return;
    const U32 index=x->vn++;
    x->v[index]=(Var){.name=name,.ty=type,.mode=VAR_FUNCTION_DECL,.offset=(U32)symbol};
    index_local(x,index);
}
static U32 reserve_data(U32 name,U32 type,U32 qualifiers,U32 alignment,U32 state){
    if(nd==data_limit){fail(tok[name].offset,"too many global data symbols");return 0;}
    const U32 slot=nd++;
    data[slot]=(Data){.name=name,.ty=type,.qualifiers=qualifiers,.payload=NO_TYPE,
                      .alignment=(U16)alignment,.defined=(U8)state,.block_only=1};
    return slot;
}
static void bind_block_data(Build *x,U32 name,U32 type,U32 qualifiers,U32 slot){
    const U32 i=x->vn++;
    x->v[i]=(Var){.name=name,.ty=type,.mode=VAR_DATA,.offset=slot,.qualifiers=qualifiers};
    index_local(x,i);
}
static void block_external(Build *x,U32 name,U32 type,U32 qualifiers,U32 alignment,U32 scope,U8 thread){
    if(cur()=='='){fail(tok[name].offset,"block extern cannot have an initializer");return;}
    const int previous=varno(x,name);
    int symbol=finddata(name);
    if(symbol>=0){
        const Data *d=data+symbol;
        if(!compatible_type(d->ty,type)||d->qualifiers!=qualifiers||d->thread_storage!=thread||
           (local_data(d)&&(d->name>=name||(previous>=0&&
                (x->v[previous].mode!=VAR_DATA||x->v[previous].offset!=(U32)symbol))))){
            fail(tok[name].offset,"conflicting external object declaration");return;
        }
        type=composite_type(visible_data_type(d,name),type);
    }else{
        if(findfn(name)>=0){fail(tok[name].offset,"external object conflicts with a function");return;}
        symbol=(int)reserve_data(name,type,qualifiers,alignment,DATA_DECLARED);
        if(errmsg)return;
        data[symbol].thread_storage=thread;
        index_symbol(&data_names,(U32)symbol,name);
    }
    if(previous>=(int)scope){
        Var *binding=x->v+previous;
        if(binding->mode!=VAR_DATA||binding->offset!=(U32)symbol){
            fail(tok[name].offset,"conflicting local declaration");return;
        }
        binding->ty=composite_type(binding->ty,type);
    }else if(bind_local(x,name,scope))bind_block_data(x,name,type,qualifiers,(U32)symbol);
}
static void block_static(Build *x,U32 name,U32 type,U32 qualifiers,U32 alignment,U32 scope,U8 thread){
    if(!bind_local(x,name,scope))return;
    const U32 slot=reserve_data(name,type,qualifiers,alignment,DATA_LOCAL_ZERO);
    if(errmsg)return;
    bind_block_data(x,name,type,qualifiers,slot);
    ++nblock_static;
    Data *d=data+slot;
    d->thread_storage=thread;
    if(take('=')){
        static_initializer(x,d);
        d->defined=DATA_LOCAL_VALUE;
        x->v[x->vn-1u].ty=d->ty;
    }else if(array_type(type)&&array_extent(type)==ARRAY_UNSIZED){
        fail(tok[name].offset,"incomplete static array requires an initializer");return;
    }
    if(!errmsg&&object_size(d->ty)>OUTPUT_CAPACITY&&!zero_fill_data(d))
        fail(tok[name].offset,"static object exceeds output capacity");
}
static void decl_stmt(Build *x,Buf *b,U32 scope,U32 hint,int for_init){
    reset_expression();
    const U32 start=pos;
    DeclarationSpecifiers spec={0};
    const U32 base=declaration_specifiers(x,hint,&spec);
    if(gnu_visibility(&spec.gnu)){fail(tok[start].offset,"visibility requires a file-scope object or function declaration");return;}
    if(gnu_function_hints(&spec.gnu)){fail(tok[start].offset,"GNU function attributes require file scope");return;}
    const U32 storage=spec.storage,alignment=spec.alignment;
    if(for_init&&(spec.thread_storage||(storage&&storage!=T_AUTO&&storage!=T_REGISTER))){
        fail(tok[start].offset,"for declaration requires automatic storage");return;
    }
    if(spec.thread_storage&&storage!=T_EXTERN&&storage!=T_STATIC){
        fail(tok[start].offset,"block _Thread_local requires static or extern");return;
    }
    if(errmsg)return;
    if(spec.form!=SPEC_OTHER&&take(';')){
        if(spec.thread_storage)fail(tok[start].offset,"_Thread_local requires an object declaration");
        if(spec.noreturn_specifier)fail(tok[start].offset,"_Noreturn requires a function declaration");
        return;
    }
    if(storage==T_TYPEDEF){
        if(spec.aligned||spec.inline_specifier||spec.noreturn_specifier)fail(tok[start].offset,"invalid typedef declaration specifier");
        else local_typedef(x,b,scope,base);
        return;
    }
    do{
        U32 name;
        const U32 first=nruntime_extents;
        const U32 qualified=declarator(x,base,DECL_NEEDS_NAME,&name,0);
        const U32 ty=unqualified(qualified),qualifiers=qualified&QUALIFIERS;
        if(errmsg)return;
        if(function_type(ty)){
            if((storage&&storage!=T_EXTERN)||spec.aligned||spec.thread_storage){
                fail(tok[name].offset,"invalid block function declaration");return;
            }
            block_function(x,name,ty,scope);continue;
        }
        if(ty==TY_VOID||(enum_type(ty)&&!complete_enum(ty))||
           (agg(ty)&&!complete_record(ty,name)&&storage!=T_EXTERN)){
            fail(tok[name].offset,"automatic object requires a complete type");return;
        }
        if(spec.noreturn_specifier){
            fail(tok[start].offset,"_Noreturn requires a function declaration");return;
        }
        if(spec.inline_specifier){
            fail(tok[start].offset,"inline requires a function declaration");return;
        }
        if(storage==T_REGISTER&&spec.aligned){
            fail(tok[name].offset,"register object cannot specify an alignment");return;
        }
        if(!validate_alignment(ty,alignment,name))return;
        const int dynamic=variably_modified(ty);
        if(dynamic&&(storage==T_EXTERN||(storage==T_STATIC&&runtime_array(ty)))){
            fail(tok[name].offset,"invalid storage for variably modified object");return;
        }
        if(first!=nruntime_extents)runtime_bounds(x,b,first,nruntime_extents,0);
        if(storage==T_EXTERN){block_external(x,name,ty,qualifiers,alignment,scope,spec.thread_storage);continue;}
        if(storage==T_STATIC){
            if(dynamic)enter_dynamic_scope(x,0,name);
            block_static(x,name,ty,qualifiers,alignment,scope,spec.thread_storage);continue;
        }
        const U32 slot=define(x,name,ty,scope,qualifiers|(storage==T_REGISTER?OBJECT_REGISTER:0),alignment);
        if(errmsg)return;
        Var *object=x->v+slot;
        if(dynamic)enter_dynamic_scope(x,object->mode==VAR_DYNAMIC?object->area:0,name);
        if(object->mode==VAR_DYNAMIC){
            if(cur()=='='){fail(tok[name].offset,"variable length array cannot have an initializer");return;}
            dynamic_object(b,object);continue;
        }
        const int incomplete=array_type(ty)&&array_extent(ty)==ARRAY_UNSIZED;
        if(take('=')){
            reset_expression();
            InitPlan plan;
            const U32 complete=build_initializer(x,(InitTarget){.type=ty},&plan);
            if(errmsg)return;
            if(incomplete){object->ty=complete;place_automatic(x,slot);}
            if(!errmsg){
                align_automatic(b,object);
                emit_initializer(x,b,object,plan.first);
            }
        }else if(incomplete){
            fail(tok[name].offset,"incomplete automatic array requires an initializer");return;
        }else align_automatic(b,object);
    }while(!errmsg&&take(','));
    need(';',"expected ; after declaration");
}
enum { BRANCH_NONNULL_HOME=0 };
/* subject is an integer type, or one home slot for the if-only sentinel. */
typedef struct {U32 subject,opcode;} BranchTest;
static BranchTest condition(Build*x,Buf*b,U32 context){
    reset_expression();const U32 n=comma_expression(x,expression_in(x,1,context));
    const N *v=&ast[n];
    if(context==IF_CONDITION_ROOT&&!errmsg&&n&&v->kind==A_VAR&&v->op=='!')
        return (BranchTest){v->value,BRANCH_NONNULL_HOME};
    (void)scalar_value(n);
    const int invert=v->kind==A_UNARY&&v->op=='!'&&qword_scalar(ast[v->ast1].ty);
    const U32 operand=invert?v->ast1:n;
    /* The statement consumes only the false edge, not the Boolean:
     * (!x)==0 iff x!=0. Keep the operand at the unary child's depth. */
    emit(x,b,operand,(U32)invert);
    return (BranchTest){ast[operand].ty,invert?0x85u:0x84u};
}
static U32 skip_nonnull_home(Build*x,Buf*b,U32 slot){
    const U32 disp=x->v[slot].offset;
    const int compact=compact_frame_home(disp);
    /* Compare the full initialized home, not the pointee. Only
     * nonnull takes the false edge of the branch-only negation. */
    op3(b,0x48,0x83,compact?0x7d:0xbd);
    if(compact)put(b,disp);else le32(b,disp);
    put(b,0);
    return jump_flags(b,0x85u);
}
static void emit_byte_step(Build*x,Buf*b,U32 slot,U32 stride){
    const U32 disp=x->v[slot].offset;
    /* Both formal and local homes use one RMW at their true offset.
     * LOWER-BOUND.md, Discarded unsigned-long increment. */
    const int increment=!stride||stride==STEP_ULONG_INC;
    const int compact=compact_frame_home(disp);
    op3(b,0x48,increment?0xff:0x83,compact?0x45:0x85);
    if(compact)put(b,disp);else le32(b,disp);
    if(!increment)put(b,stride);
}
enum Discarded { DISCARD_STATEMENT, DISCARD_FOR_INIT, DISCARD_FOR_UPDATE };
static void discarded_expression(Build *x,Buf *b,U32 n,int statement_end){
    const N *effect=ast+n;
    if(effect->kind==A_MUTABLE_ASSIGN){
        emit_as(x,b,effect->ast1,TY_PUCHAR,1,0);
        if(!errmsg)frame_store(b,0,x->v[effect->value].offset,8u);
    }else if(effect->kind==A_BYTE_STEP){
        emit_byte_step(x,b,effect->value,effect->op);
    }else if(effect->kind==A_COPY_FIXED){
        if(!statement_end||cur()!=';'){fail(tok[effect->ast2].offset,copy_discard);return;}
        /* The fixed copy retains one access at the declared width. */
        const Var *dst=x->v+effect->value,*src=x->v+effect->ast1;
        const int store=dst->ty==TY_PUCHAR;
        const U32 width=object_bytes((store?src:dst)->ty);
        frame_load(b,src->offset,store?width:8u,0);
        if(store){
            op3(b,0x48,0x8b,0x95);le32(b,dst->offset);
            scalar_store(b,0,0x02,width);
        }else{
            accumulator_load(b,0x00,width,0);
            frame_store(b,0,dst->offset,width);
        }
    }else emit(x,b,n,0);
}
static void expr_stmt(Build *x,Buf *b,enum Discarded mode){
    const int statement_end=mode==DISCARD_STATEMENT;
    const U32 root=statement_end?STATEMENT_ROOT:mode==DISCARD_FOR_UPDATE?FOR_UPDATE_ROOT:NO_TYPE;
    do{
        reset_expression();
        const U32 n=expression_in(x,1,root);
        if(errmsg)return;
        discarded_expression(x,b,n,statement_end);
    }while(!errmsg&&mode!=DISCARD_FOR_UPDATE&&take(','));
    if(statement_end)need(';',"expected ; after expression");
}
#include "statement-flow.inc"

static void statement(Build*x,Buf*b,U32 depth,int allow_decl,U32 scope_base){
    if(errmsg)return;
    if(depth>=LIM_STATEMENT_DEPTH){fail(tok[pos].offset,"statement nesting too deep");return;}
    if(take('{')){
        const U32 restore=x->vn,base=depth==0?0:x->vn,tags_before=ntags,enums_before=nenum_types;
        const U32 dynamic=x->dynamic_scope;
        const U32 old_name_scope=x->name_scope,old_tag_scope=x->tag_scope,old_aliases=x->local_aliases;
        x->name_scope=base;x->tag_scope=ntags;
        while(cur()!='}'&&cur()!=T_END&&!errmsg)statement(x,b,depth+1,1,base);
        need('}',"expected }");
        leave_dynamic_scope(x,b,dynamic);
        restore_locals(x,restore);x->name_scope=old_name_scope;x->tag_scope=old_tag_scope;x->local_aliases=old_aliases;
        ntags=tags_before;nenum_types=enums_before;
        return;
    }
    const U32 first=cur();
    if(first>=T_DO&&first<=T_GOTO){
        ++pos;
        switch(first){
        case T_CASE:case T_DEFAULT:
            switch_label(x,b,pos-1u);
            statement(x,b,depth+1u,0,0);return;
        case T_GOTO:goto_statement(x,b);return;
        case T_SWITCH:switch_statement(x,b,depth);return;
        case T_DO:do_statement(x,b,depth);return;
        }
    }
    if(first==T_ID&&tok[pos+1u].kind==':'){
        const U32 name=pos;pos+=2;
        StatementLabel *label=labels+statement_label(name);
        if(label->address!=NO_PATCH)fail(tok[name].offset,"duplicate statement label");
        else{label->address=b->n;label->scope=x->dynamic_scope;}
        statement(x,b,depth+1u,0,0);return;
    }
    const U32 hint=type_hint(x);
    if(hint!=NO_TYPE||declaration_attribute(cur())){
        if(!allow_decl){fail(tok[pos].offset,"use a block for declarations");return;}
        decl_stmt(x,b,scope_base,hint,0);return;
    }
    if(cur()==T_STATIC_ASSERT){
        if(allow_decl)static_assertion(x);
        else fail(tok[pos].offset,"use a block for declarations");
        return;
    }
    if(take(T_RETURN)){
        const U32 ty=x->f->ty;
        if(ty!=TY_VOID){
            reset_expression();const U32 n=comma_expression(x,expression(x,1));
            matches(n,ty);
            emit_as(x,b,n,ty,0,!narrow_integer(ty));
            if(!errmsg&&needs_abi_plan(ty))sysv_return(x,b,ty);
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
        const U32 dynamic=x->dynamic_scope;
        const U32 old_name_scope=x->name_scope,old_tag_scope=x->tag_scope,old_aliases=x->local_aliases;
        if(for_loop){x->name_scope=restore;x->tag_scope=ntags;}
        need('(',"expected loop header");
        if(for_loop){
            const U32 init=type_hint(x);
            if(init!=NO_TYPE||declaration_attribute(cur()))
                decl_stmt(x,b,restore,init,1);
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
        const U32 level=open_control(x,1);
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
        leave_dynamic_scope(x,b,dynamic);
        --x->controls;restore_locals(x,restore);x->name_scope=old_name_scope;x->tag_scope=old_tag_scope;x->local_aliases=old_aliases;
        ntags=tags_before;nenum_types=enums_before;
        return;
    }
    if(take(T_BREAK)||take(T_CONTINUE)){
        const int cont=tok[pos-1].kind==T_CONTINUE;
        U32 level=x->controls;
        if(cont)while(level&&!x->loop_control[level-1u])--level;
        if(!level){fail(tok[pos-1].offset,"loop jump outside loop");return;}
        U32 *head=cont?x->continue_patch:x->break_patch;
        restore_dynamic_stack(b,unwind_checkpoint(x->dynamic_scope,x->control_scope[level-1u],pos-1u));
        need(';',"expected ; after loop jump");pend(b,head+level-1u);return;
    }
    if(take(';'))return;
    expr_stmt(x,b,DISCARD_STATEMENT);
}
static void body(Fn*f){
    Build x;
    const U32 tags_before=ntags,enums_before=nparameter_enums,ranges_before=nparameter_ranges;
    /* Bindings and loop patches are written before entering their scope. */
    x.f=f;x.selection=0;
    x.vn=x.frame=x.sp=x.controls=x.name_scope=x.tag_scope=x.local_aliases=x.dynamic_scope=0;
    nlabels=ngotos=ncases=nruntime_extents=ndynamic_scopes=nextent_groups=0;
    x.indexed_names=0;x.return_buffer=x.x87_scratch=x.va_registers=x.function_name_object=0;
    const Signature *sig=signatures+(f->entry_signature?f->entry_signature:f->signature)-SIGNATURE_BASE;
    x.abi_plan=sig->abi_plan;
    pos=f->begin;
    Buf*b=&compiled_code;f->start=b->n;
    op4(b,0x55,0x48,0x89,0xe5);op3(b,0x48,0x81,0xec);U32 frame=hole(b);
    if(sig->abi_plan){
        x.named_args=sysv_formals(&x,b,f->entry_signature?signature_params(sig):0);
        if(sig->style==SIG_VARIADIC)
            save_variadic_registers(&x,b);
    }else for(U32 i=0;i<f->nparam;i++){
        const Formal *formal=formals+f->first_param+i;
        const U32 object=formal_object(formal),ty=object&~(QUALIFIERS|OBJECT_REGISTER);
        /* The declarator already validated the type and unique formal name. */
        const U32 v=bind_automatic(&x,formal->name,ty,object&(QUALIFIERS|OBJECT_REGISTER),0);
        if(errmsg)goto retire;
        const U32 width=object_bytes(ty);
        if(i<ABI_GP_ARGS)frame_store(b,abi_reg(i),x.v[v].offset,width);
        else {
            frame_load(b,16u+8u*(i-ABI_GP_ARGS),width,0);
            frame_store(b,0,x.v[v].offset,width);
        }
    }
    if(f->declarator_at){
        const U32 body_at=pos;
        pos=f->declarator_at;capture_parameters=1;reset_expression();
        U32 name;
        DeclFormals parameters;
        parameters.identifiers=parameters.scope=parameters.begin=0;
        const U32 type=declarator(&x,f->result_base,DECL_NEEDS_NAME,&name,&parameters);
        if(parameters.identifiers&&!errmsg)identifier_parameters(&x,&parameters);
        if(parameters.scope)parameter_ranges[parameters.scope].end=(TokenIndex)f->end;
        capture_parameters=0;pos=body_at;
        if(errmsg||!function_type(type))goto retire;
        for(U32 i=0;i<f->nparam;i++)x.v[i].ty=unqualified(parameters.params[i].type);
        runtime_bounds(&x,b,0,nruntime_extents,0);
    }
    statement(&x,b,0,0,0);
    if(pos!=f->end||x.sp)fail(tok[pos].offset,"incomplete function body");
    if(f->ty==TY_VOID)end_function(b);
    else if(main_name(f->name)){imm(b,0);end_function(b);}
    else op2(b,0x0f,0x0b); /* Missing required value, if executed, is outside contract. */
    resolve_gotos(b);
    patch32(b,frame,(x.frame+15u)&~15u);
    f->code_end=b->n;
retire:
    ntags=tags_before;nparameter_enums=enums_before;nparameter_ranges=ranges_before;
    restore_locals(&x,0);
}

enum { SH_NULL, SH_TEXT, SH_RELA, SH_SYM, SH_STR, SH_DATA, SH_RODATA, SH_STACK, SH_SHSTR,
       SH_COUNT, SH_RELDATA=SH_COUNT, SH_RELRO, SH_RELRELRO, SH_ADDRESS_COUNT,
       SH_TDATA=SH_ADDRESS_COUNT, SH_TBSS, SH_RELTDATA, SH_TLS_COUNT,
       SH_BSS=SH_TLS_COUNT };
typedef struct {U32 name,type,flags,offset,size,link,info,align,stride;} Section;
enum { N_TEXT=1, N_RELA=N_TEXT+sizeof ".text", N_SYM=N_RELA+sizeof ".rela.text",
       N_STR=N_SYM+sizeof ".symtab", N_DATA=N_STR+sizeof ".strtab",
       N_RODATA=N_DATA+sizeof ".data", N_STACK=N_RODATA+sizeof ".rodata",
       N_SHSTR=N_STACK+sizeof ".note.GNU-stack" };
static const U8 shstr[]="\0.text\0.rela.text\0.symtab\0.strtab\0.data\0.rodata\0.note.GNU-stack\0.shstrtab";
enum { N_RELDATA=sizeof shstr,N_RELRO=N_RELDATA+sizeof ".rela.data",
       N_RELRELRO=N_RELRO+sizeof ".data.rel.ro" };
static const U8 address_shstr[]=".rela.data\0.data.rel.ro\0.rela.data.rel.ro";
enum { N_TDATA=sizeof shstr+sizeof address_shstr,N_TBSS=N_TDATA+sizeof ".tdata",
       N_RELTDATA=N_TBSS+sizeof ".tbss" };
static const U8 tls_shstr[]=".tdata\0.tbss\0.rela.tdata";
static const U8 bss_shstr[]=".bss";
/* Reserve the section table once, not once per byte or record: same
 * bounded publication, lower resident compile wall on the matched native
 * and Worker fixtures. Keep the observable short prefix (test/perf/elf.md). */
enum { SH_BYTES=64 };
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
static void section_headers(Buf *b,const Section *s,U32 count){
    const U32 available=b->cap-b->n;
    const U32 whole=available<SH_BYTES*count?available/SH_BYTES:count;
    U8 *out=b->p+b->n;
    for(U32 i=0;i<whole;i++)pack_shdr(out+i*SH_BYTES,s+i);
    b->n+=whole*SH_BYTES;
    if(whole!=count)short_shdr(b,s+whole,available%SH_BYTES);
}
static void symbol_with_visibility(Buf*b,U32 name,U32 info,U32 sh,U32 val,U32 sz,U8 visibility){
    le32(b,name);op2(b,info,visibility==VISIBILITY_HIDDEN?2u:0u);
    le16(b,sh);le64(b,val);le64(b,sz);
}
static void symbol(Buf*b,U32 name,U32 info,U32 sh,U32 val,U32 sz){
    symbol_with_visibility(b,name,info,sh,val,sz,VISIBILITY_UNSPECIFIED);
}
static U32 data_section_id(const Data *d){
    if(d->thread_storage)
        return d->defined==DATA_DEFINED||d->defined==DATA_LOCAL_VALUE?SH_TDATA:SH_TBSS;
    if(zero_fill_data(d))return SH_BSS;
    if(!readonly_data(d))return SH_DATA;
    return d->ref_count?SH_RELRO:SH_RODATA;
}
static U32 data_section_index(const Data *d,U32 bss_index){
    const U32 section=data_section_id(d);
    return section==SH_BSS?bss_index:section;
}
static void data_section(Buf *b,Section *s,U32 section){
    for(U32 i=0;i<nd;i++)if(data[i].defined&&data_section_id(data+i)==section){
        const U32 natural=data[i].alignment?data[i].alignment:object_alignment(data[i].ty);
        if(natural>s->align)s->align=natural;
    }
    /* The .bss offset is conceptual; its alignment only consumes virtual
     * space. Keep the existing TLS section layout independently. */
    if(section!=SH_BSS)align(b,s->align);
    s->offset=b->n;
    for(U32 i=0;i<nd&&!errmsg;i++)if(data[i].defined&&data_section_id(data+i)==section){
        Data *d=data+i;
        const U64 size=object_size(d->ty);
        const U32 alignment=d->alignment?d->alignment:object_alignment(d->ty);
        if(section==SH_TBSS||section==SH_BSS){
            const U64 start=layout_align(s->size,alignment);
            if(start>UINT32_MAX||size>UINT32_MAX-start){
                fail(tok[d->name].offset,"zero-fill section exceeds 32-bit layout capacity");return;
            }
            d->offset=(U32)start;s->size=(U32)(start+size);continue;
        }
        align(b,alignment);
        d->offset=b->n-s->offset;
        if(d->payload!=NO_TYPE)bytes(b,static_values+d->payload,(U32)size);
        else if(size>8u||array_type(d->ty))for(U32 j=0;j<size&&!errmsg;j++)put(b,0);
        else for(U32 j=0;j<size;j++)put(b,(U32)(d->value>>(8u*j)));
    }
    if(section!=SH_TBSS&&section!=SH_BSS)s->size=b->n-s->offset;
}
static void string_bytes(Buf *b,U32 first,U32 units,enum StringEncoding encoding){
    const U32 width=object_bytes(string_element(encoding));
    for(U32 at=first;units&&string_token(tok[at].kind)&&!errmsg;++at){
        const Tok *segment=tok+at;
        const U32 end=segment->offset+segment->len;
        U32 cursor=string_open(segment->offset,(enum StringEncoding)(segment->kind-T_STRING));
        while(units&&cursor+1u<end&&!errmsg){
            U32 count;
            const U32 value=string_unit(&cursor,end,encoding,&count);
            /* A multi-unit scalar is packed in source order. Each
             * individual target code unit is stored little-endian. */
            while(count&&units){
                const U32 unit=value>>((--count)*8u*width);
                for(U32 j=0;j<width;j++)put(b,unit>>(8u*j));
                --units;
            }
        }
    }
    if(units)for(U32 j=0;j<width;j++)put(b,0);
}
/* The initializer has already checked the array bound. At most the
 * implicit terminator is omitted, so every explicit unit matters. */
static int nonzero_string(U32 first,enum StringEncoding encoding){
    for(U32 at=first;string_token(tok[at].kind);++at){
        const Tok *segment=tok+at;
        const U32 end=segment->offset+segment->len;
        U32 cursor=string_open(segment->offset,(enum StringEncoding)(segment->kind-T_STRING));
        while(cursor+1u<end&&!errmsg){
            U32 count;
            if(string_unit(&cursor,end,encoding,&count))return 1;
        }
    }
    return 0;
}
enum { ADDRESS_INTEGER, ADDRESS_DATA, ADDRESS_FUNCTION, ADDRESS_LITERAL };
typedef struct { U64 addend; U32 symbol,kind; } StaticAddress;
typedef struct { StaticAddress address; U32 offset; } DataReference;
enum { DATA_REFERENCE_CAP=2048 };
static DataReference data_references[DATA_REFERENCE_CAP];
/* A pointer field occupies an aligned eight-byte slot. A live ledger
 * row points back to its slot, so a new object needs no index clear.
 * See test/perf/elf.md for the reordered-initializer comparison. */
static U16 reference_slots[STATIC_VALUES_CAP/8];
static U32 ndata_references,nstatic_values;
static void overwrite_addresses(U32 first,U32 offset,U32 end){
    for(U32 slot=offset/8;slot<(end+7u)/8;slot++){
        const U32 row=reference_slots[slot]-1u;
        if(row>=first&&row<ndata_references&&data_references[row].offset/8==slot)
            data_references[row].address.kind=ADDRESS_INTEGER;
    }
}
static void reset_static_initializers(void){ndata_references=nstatic_values=0;}
static U8 *reserve_static_values(Data *d,U64 size){
    if(size>STATIC_VALUES_CAP-nstatic_values){
        fail(tok[d->name].offset,"initialized global objects exceed storage capacity");return 0;
    }
    d->payload=nstatic_values;
    nstatic_values+=(U32)size;
    return static_values+d->payload;
}
static U8 *materialize_static_values(Data *d,U64 size){
    U8 *values=reserve_static_values(d,size);
    if(values)HOST_FILL(values,0,(U32)size);
    return values;
}
static U32 predefined_function_name(Build *x,U32 site){
    if(!x){fail(tok[site].offset,"__func__ requires a function body");return 0;}
    if(!x->function_name_object){
        const U32 name=x->f->name,length=identifier_length(name);
        const U32 type=derived_type_id(TY_CHAR|QUAL_CONST,length+1u);
        const U32 slot=reserve_data(site,type,0,0,DATA_LOCAL_VALUE);
        if(errmsg)return 0;
        U8 *value=reserve_static_values(data+slot,length+1u);
        if(!value)return 0;
        Buf text={0,length,value};
        write_identifier(&text,name);
        value[length]=0;
        x->function_name_object=slot+1u;
        ++nblock_static;
    }
    const U32 slot=x->function_name_object-1u;
    return leaf_at(A_DATA,data[slot].ty,slot,0,tok[site].offset);
}

static int constant_address(U32 id,StaticAddress *result,U32 depth);
static int constant_place(U32 id,StaticAddress *result,U32 depth){
    const N *n=ast+id;
    if(depth>EXPRESSION_PARSE_DEPTH)return 0;
    switch(n->kind){
    case A_DATA:*result=(StaticAddress){.symbol=n->value,.kind=ADDRESS_DATA};return 1;
    case A_FUNCTION:*result=(StaticAddress){.symbol=n->value,.kind=ADDRESS_FUNCTION};return 1;
    case A_STRING:*result=(StaticAddress){.symbol=n->value,.kind=ADDRESS_LITERAL};return 1;
    case A_DEREF:return constant_address(n->ast1,result,depth+1u);
    case A_MEMBER:
        if(!constant_place(n->ast1,result,depth+1u))return 0;
        result->addend+=member_offset(n);return 1;
    default:return 0;
    }
}
static int constant_address(U32 id,StaticAddress *result,U32 depth){
    if(!id||errmsg||depth>EXPRESSION_PARSE_DEPTH)return 0;
    const N *n=ast+id;
    if(value_integer(n->ty)){
        result->addend=evaluate_constant(id,na,"expected an integer constant in address initializer");
        return !errmsg;
    }
    if(n->kind==A_ADDRESS)return constant_place(n->ast1,result,depth+1u);
    if(n->kind==A_CAST||n->kind==A_WIDTH_CAST)return constant_address(n->ast1,result,depth+1u);
    if(n->kind==A_CHOICE){
        const U64 cond=evaluate_constant(n->ast1,na,"expected constant address condition");
        return constant_address(cond?n->ast2:n->ast3,result,depth+1u);
    }
    if(n->kind==A_POINTER_OP&&pointer_type(n->ty)){
        if(!constant_address(n->ast1,result,depth+1u))return 0;
        const U64 count=evaluate_constant(n->ast2,na,"expected constant pointer offset");
        const U64 stride=(U64)n->ast3<<32|n->value,delta=count*stride;
        result->addend+=n->op=='-'?0ull-delta:delta;
        return !errmsg;
    }
    return (array_type(n->ty)||function_type(n->ty))&&constant_place(id,result,depth+1u);
}
static int constant_pointer_difference(const N *n,U64 *value){
    /* musl's portable offsetof spelling subtracts addresses relative
     * to the same base. No address relocation survives the subtraction. */
    if(n->op!='-'||n->ty!=TY_LONG)return 0;
    StaticAddress a={0},b={0};
    if(!constant_address(n->ast1,&a,0)||!constant_address(n->ast2,&b,0)||
       a.kind!=b.kind||a.symbol!=b.symbol)return 0;
    const U64 stride=(U64)n->ast3<<32|n->value;
    if(!stride)return 0;
    const U64 delta=a.addend-b.addend;
    *value=delta>>63?0ull-(0ull-delta)/stride:delta/stride;
    return 1;
}
static RealBits static_scalar(U32 id,U32 ty,StaticAddress *address){
    if(pointer_type(ty)||((ty==TY_BOOL)&&pointer_type(value_type(id)))){
        if(!constant_address(id,address,0)){
            fail(ast[id].site,"expected an address constant initializer");return (RealBits){0};
        }
        if(ty==TY_BOOL){
            const int truth=address->kind!=ADDRESS_INTEGER||address->addend!=0;
            address->kind=ADDRESS_INTEGER;
            return (RealBits){(U64)truth,0};
        }
        return (RealBits){address->kind==ADDRESS_INTEGER?address->addend:0,0};
    }
    if(agg(ty)&&ast[id].kind==A_PAIR){
        const N *n=ast+id;
        const U32 a=(U32)evaluate_constant(n->ast1,na,"expected constant pair initializer");
        const U32 b=(U32)evaluate_constant(n->ast2,na,"expected constant pair initializer");
        return (RealBits){(U64)b<<32|a,0};
    }
    return arithmetic_initializer(id,na,ty);
}
static void static_initializer_plan(Build *x,Data *d){
    InitPlan plan;
    const int virtual_storage=ordinary_writable_data(d);
    ++const_context;
    const U32 type=build_initializer_with_limit(x,(InitTarget){.type=d->ty},&plan,
                                                virtual_storage?UINT32_MAX:OUTPUT_CAPACITY);
    --const_context;
    if(errmsg)return;
    complete_data_type(d,type,pos);
    if(errmsg)return;
    d->first_ref=(U16)ndata_references;
    const int buffered=array_type(type)||agg(type)||type==TY_LDOUBLE||complex_type(type);
    const int zero_storage=buffered&&virtual_storage;
    const U64 size=buffered?object_size(type):0;
    U8 *object=buffered&&!zero_storage?materialize_static_values(d,size):0;
    if(errmsg)return;
    U32 high=0;
    int overwrite=0;
    for(U32 i=plan.first;i&&!errmsg;i=initializers[i-1u].next){
        const Initializer *entry=initializers+i-1u;
        const U32 end=entry->offset+entry->bytes;
        if(entry->offset<high){
            overwrite=1;
            if(d->first_ref!=ndata_references)
                overwrite_addresses(d->first_ref,entry->offset,end);
        }
        if(end>high)high=end;
        if(entry->kind==INIT_CLEAR){
            if(object)for(U32 j=entry->offset;j<end;j++)object[j]=0;
        }else if(entry->kind==INIT_STRING){
            U32 end_token;
            const enum StringEncoding encoding=string_sequence(entry->node,&end_token);
            if(!object&&nonzero_string(entry->node,encoding))object=materialize_static_values(d,size);
            if(object&&!errmsg){
                Buf payload={0,entry->bytes,object+entry->offset};
                string_bytes(&payload,entry->node,entry->bytes/object_bytes(string_element(encoding)),encoding);
            }
        }else if(complex_type(entry->ty)){
            const ComplexBits value=complex_initializer(entry->node,na,entry->ty);
            const U32 real=complex_component(entry->ty),width=object_bytes(real);
            if(!object&&!errmsg&&(value.real.bits||value.imag.bits||
                                  (width==16&&(value.real.exponent||value.imag.exponent))))
                object=materialize_static_values(d,size);
            for(U32 j=0;j<2&&object&&!errmsg;j++){
                U8 *dest=object+entry->offset+j*width;
                const RealBits part=j?value.imag:value.real;
                const U32 bytes=width==16?8u:width;
                for(U32 k=0;k<bytes;k++)dest[k]=(U8)(part.bits>>(8u*k));
                if(width==16){
                    dest[8]=(U8)part.exponent;dest[9]=(U8)(part.exponent>>8);
                    for(U32 k=10;k<16;k++)dest[k]=0;
                }
            }
        }else{
            StaticAddress address={0};
            const RealBits value=static_scalar(entry->node,entry->ty,&address);
            const U64 bits=value.bits;
            if(!buffered)d->value=bits;
            else if(entry->kind==INIT_BIT_FIELD){
                const Member *m=members+entry->member-1u;
                const U64 mask=(~0ull>>(64u-m->width))<<m->shift;
                const U64 value=(bits<<m->shift)&mask;
                if(!object&&!errmsg&&value)object=materialize_static_values(d,size);
                for(U32 j=0;j<entry->bytes&&object&&!errmsg;j++){
                    const U8 touched=(U8)(mask>>(8u*j));
                    U8 *byte=object+entry->offset+j;
                    *byte=(U8)((*byte&~touched)|((value>>(8u*j))&touched));
                }
            }else if(!errmsg){
                const U64 stored=entry->bytes>=8u?bits:bits&((1ull<<(entry->bytes*8u))-1u);
                if(!object&&(stored||address.kind!=ADDRESS_INTEGER||
                              (entry->ty==TY_LDOUBLE&&value.exponent)))
                    object=materialize_static_values(d,size);
                if(errmsg)return;
                if(object){
                    U8 *dest=object+entry->offset;
                    if(entry->ty==TY_LDOUBLE){
                        for(U32 j=0;j<8;j++)dest[j]=(U8)(bits>>(8u*j));
                        dest[8]=(U8)value.exponent;dest[9]=(U8)(value.exponent>>8);
                        for(U32 j=10;j<16;j++)dest[j]=0;
                    }else for(U32 j=0;j<entry->bytes;j++)dest[j]=(U8)(bits>>(8u*j));
                }
            }
            if(address.kind!=ADDRESS_INTEGER){
                if(ndata_references==DATA_REFERENCE_CAP){
                    fail(tok[d->name].offset,"too many static address initializers");return;
                }
                data_references[ndata_references]=(DataReference){address,entry->offset};
                reference_slots[entry->offset/8]=(U16)++ndata_references;
            }
        }
    }
    U32 keep=d->first_ref;
    for(U32 i=d->first_ref;i<ndata_references&&!errmsg;i++){
        const DataReference ref=data_references[i];
        const StaticAddress *address=&ref.address;
        switch(address->kind){
        case ADDRESS_INTEGER:continue;
        case ADDRESS_LITERAL:register_literal(address->symbol);break;
        case ADDRESS_DATA:data[address->symbol].used=1;break;
        case ADDRESS_FUNCTION:fn[address->symbol].used=1;break;
        }
        data_references[keep++]=ref;
    }
    d->ref_count=(U16)(keep-d->first_ref);
    ndata_references=keep;
    if(zero_storage&&object&&overwrite&&!d->ref_count&&!errmsg){
        /* Only a later overlapping entry can remove the last nonzero
         * byte or relocation from an already materialized object. */
        U32 i=0;
        while(i<(U32)size&&!object[i])++i;
        if(i==(U32)size){
            if(nstatic_values==d->payload+i)nstatic_values=d->payload;
            d->payload=NO_TYPE;
        }
    }
}
static void static_initializer(Build *x,Data *d){
    reset_expression();
    static_initializer_plan(x,d);
}
static U32 compound_literal(Build *x,U32 qualified,U32 site){
    const U32 type=unqualified(qualified);
    if(type==TY_VOID||function_type(type)||variably_modified(type)||(agg(type)&&!complete_record(type,pos))){
        fail(tok[site].offset,"compound literal requires a fixed object type");return 0;
    }
    if(!x){
        const U32 slot=reserve_data(site,type,qualified&QUALIFIERS,0,DATA_LOCAL_VALUE);
        if(errmsg)return 0;
        ++nblock_static;
        static_initializer_plan(0,data+slot);
        const U32 n=operator_ast(A_DATA,qualified&QUALIFIERS,data[slot].ty,0,0,0,site);
        if(n)ast[n].value=slot;
        return n;
    }
    InitPlan plan;
    const U32 completed=build_initializer(x,(InitTarget){.type=type},&plan);
    if(errmsg)return 0;
    return operator_ast(A_COMPOUND,qualified&QUALIFIERS,completed,plan.first,0,site,site);
}
static void literal_data(Buf*b,Section*s){
    for(U32 i=literal_head;i!=NO_TYPE&&!errmsg;){
        Tok *t=tok+i;
        const U32 next=t->value;
        U32 end;
        const enum StringEncoding encoding=string_sequence(i,&end);
        align(b,object_alignment(string_element(encoding)));
        const U32 offset=b->n-s->offset;
        string_bytes(b,i,UINT32_MAX,encoding);
        if(errmsg)return;
        t->value=offset;
        i=next;
    }
    s->size=b->n-s->offset;
}
static void string_symbol(Buf*b,U32 name){
    write_identifier(b,name);
    put(b,0);
}
static void data_relocations(Buf *b,Section *relocations,U32 section,
                             const U32 *functions,const U32 *objects,U32 literal_symbol){
    align(b,8);relocations->offset=b->n;
    for(U32 i=0;i<nd&&!errmsg;i++){
        const Data *d=data+i;
        if(!d->ref_count||data_section_id(d)!=section)continue;
        const U32 end=d->first_ref+d->ref_count;
        for(U32 j=d->first_ref;j<end&&!errmsg;j++){
            const DataReference *ref=data_references+j;
            const StaticAddress *address=&ref->address;
            U64 addend=address->addend;
            U32 symbol;
            if(address->kind==ADDRESS_FUNCTION)symbol=functions[address->symbol];
            else if(address->kind==ADDRESS_DATA)symbol=objects[address->symbol];
            else{symbol=literal_symbol;addend+=tok[address->symbol].value;}
            le64(b,d->offset+ref->offset);
            le64(b,((U64)symbol<<32)|1u); /* R_X86_64_64 */
            le64(b,addend);
        }
    }
    relocations->size=b->n-relocations->offset;
}
static const Section elf_base_sections[SH_COUNT]={
    {0,0,0,0,0,0,0,0,0},
    {N_TEXT,1,6,0,0,0,0,16,0},
    {N_RELA,4,0,0,0,SH_SYM,SH_TEXT,8,24},
    {N_SYM,2,0,0,0,SH_STR,0,8,24},
    {N_STR,3,0,0,0,0,0,1,0},
    {N_DATA,1,3,0,0,0,0,4,0},
    {N_RODATA,1,2,0,0,0,0,4,0},
    {N_STACK,1,0,0,0,0,0,1,0},
    {N_SHSTR,3,0,0,0,0,0,1,0},
};
static const Section elf_address_sections[SH_ADDRESS_COUNT-SH_COUNT]={
    {N_RELDATA,4,0,0,0,SH_SYM,SH_DATA,8,24},
    {N_RELRO,1,3,0,0,0,0,8,0},
    {N_RELRELRO,4,0,0,0,SH_SYM,SH_RELRO,8,24},
};
static const Section elf_tls_sections[SH_TLS_COUNT-SH_ADDRESS_COUNT]={
    {N_TDATA,1,0x403,0,0,0,0,1,0},
    {N_TBSS,8,0x403,0,0,0,0,1,0},
    {N_RELTDATA,4,0,0,0,SH_SYM,SH_TDATA,8,24},
};
static U32 build_elf(U32 nlocal){
    Buf b={0,OUTPUT_CAPACITY,output};
    const int has_literals=literal_head!=NO_TYPE;
    const U32 literal_sym=2u+nlocal,first_global=literal_sym+has_literals;
    Section s[SH_TLS_COUNT+1];
    HOST_COPY(s,elf_base_sections,sizeof elf_base_sections);
    s[SH_SYM].info=first_global;
    U32 fi[LIM_FN],fo[LIM_FN],di[LIM_DATA],dso[LIM_DATA],nsym=first_global,ns=1;
    U32 local=2;
    for(U32 i=0;i<nf;i++){
        if((fn[i].definition&&fn[i].definition!=FN_INLINE_DEF)||fn[i].used){
            fi[i]=fn[i].definition==FN_LOCAL_DEF?local++:nsym++;
            fo[i]=ns;ns+=identifier_length(fn[i].name)+1u;
        }else fi[i]=0;
    }
    const U32 file_objects=local;
    int has_tls=0,has_bss=0;
    for(U32 i=0;i<nd;i++){
        if(data[i].defined||data[i].used){
            di[i]=local_data(data+i)?local++:nsym++;
            dso[i]=ns;ns+=identifier_length(data[i].name)+1u;
            has_tls|=data[i].thread_storage&&data[i].defined;
            has_bss|=data[i].defined&&zero_fill_data(data+i);
        }else di[i]=0;
    }
    U32 runtime_used=0,runtime_indices[RUNTIME_SYMBOLS];
    if(runtime_called){
        for(U32 i=0;i<nr;i++)if(rel[i].kind==REF_RUNTIME_CALL)runtime_used|=1u<<rel[i].index;
        U32 next=nsym;
        for(U32 uses=runtime_used;uses;uses&=uses-1u)runtime_indices[__builtin_ctz(uses)]=next++;
    }
    const U32 bss_index=has_tls?SH_TLS_COUNT:ndata_references?SH_ADDRESS_COUNT:SH_COUNT;
    const U32 section_count=bss_index+(U32)has_bss;
    if(bss_index>=SH_ADDRESS_COUNT)
        HOST_COPY(s+SH_COUNT,elf_address_sections,sizeof elf_address_sections);
    if(has_tls)HOST_COPY(s+SH_ADDRESS_COUNT,elf_tls_sections,sizeof elf_tls_sections);
    if(has_bss)s[bss_index]=(Section){.type=8,.flags=3,.align=1};
    bytes(&b,(const U8[]){0x7f,'E','L','F',2,1,1,0,0,0,0,0,0,0,0,0},16);
    le16(&b,1);le16(&b,62);le32(&b,1);le64(&b,0);le64(&b,0);
    U32 shoff=b.n;le64(&b,0);
    le32(&b,0);le16(&b,64);le16(&b,0);le16(&b,0);le16(&b,64);le16(&b,section_count);le16(&b,SH_SHSTR);
    align(&b,16u);s[SH_TEXT].offset=b.n;s[SH_TEXT].size=compiled_code.n;
    bytes(&b,cozaic_scratch.code,compiled_code.n);
    data_section(&b,s+SH_DATA,SH_DATA);data_section(&b,s+SH_RODATA,SH_RODATA);
    if(has_literals&&!errmsg)literal_data(&b,s+SH_RODATA);
    if(has_tls&&!errmsg){
        data_section(&b,s+SH_TDATA,SH_TDATA);data_section(&b,s+SH_TBSS,SH_TBSS);
        data_relocations(&b,s+SH_RELTDATA,SH_TDATA,fi,di,literal_sym);
    }
    if((ndata_references||has_tls)&&!errmsg){
        data_section(&b,s+SH_RELRO,SH_RELRO);
        data_relocations(&b,s+SH_RELDATA,SH_DATA,fi,di,literal_sym);
        data_relocations(&b,s+SH_RELRELRO,SH_RELRO,fi,di,literal_sym);
    }
    if(has_bss&&!errmsg)data_section(&b,s+bss_index,SH_BSS);
    align(&b,8u);s[SH_RELA].offset=b.n;
    for(U32 i=0;i<nr&&!errmsg;i++){
        const Rel*r=rel+i;
        const int literal=r->kind==REL_PC32_LITERAL;
        const int function=r->kind==REL_PLT32||r->kind==REF_FUNCTION_ADDRESS;
        const U32 index=literal?literal_sym:function?fi[r->index]:
                        r->kind==REF_RUNTIME_CALL?runtime_indices[r->index]:di[r->index];
        const U32 kind=r->kind==REF_STATIC_DATA?REL_PC32_LITERAL:
            r->kind==REF_FUNCTION_ADDRESS?(fn[r->index].definition==FN_LOCAL_DEF?REL_PC32_LITERAL:REL_GOTPCREL):
            r->kind==REF_RUNTIME_CALL?REL_PLT32:r->kind;
        le64(&b,relocation_address(r));le64(&b,(U64)index<<32|kind);
        /* A=d-4 is a section-relative literal, A=-4 a named object. */
        const U32 bias=kind==REL_TPOFF32||kind==REL_DTPOFF32?0u:4u;
        le64(&b,(literal?(U64)tok[r->index].value:0u)-bias);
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
        symbol(&b,dso[i],d->thread_storage?0x06:0x01,data_section_index(d,bss_index),d->offset,(U32)object_size(d->ty));
    }
    if(has_literals&&!errmsg)symbol(&b,0,3,SH_RODATA,0,0);
    for(U32 i=0;i<nf&&!errmsg;i++)if(fi[i]>=first_global){
        const Fn*f=fn+i;
        const int defined=f->definition==FN_PUBLIC_DEF;
        symbol_with_visibility(&b,fo[i],0x12,defined?SH_TEXT:SH_NULL,
                               defined?f->start:0,defined?f->code_end-f->start:0,f->visibility);
    }
    for(U32 i=0;i<nd&&!errmsg;i++)if(di[i]>=first_global){
        const Data*d=data+i;
        symbol_with_visibility(&b,dso[i],d->thread_storage?0x16:0x11,d->defined?data_section_index(d,bss_index):SH_NULL,
                               d->defined?d->offset:0,d->defined?(U32)object_size(d->ty):0,d->visibility);
    }
    for(U32 uses=runtime_used;uses;uses&=uses-1u){
        const U32 index=(U32)__builtin_ctz(uses);
        symbol(&b,ns,0x10,SH_NULL,0,0);
        ns+=runtime_names[index].length;
    }
    s[SH_SYM].size=b.n-s[SH_SYM].offset;
    s[SH_STR].offset=b.n;put(&b,0);
    for(U32 i=0;i<nf&&!errmsg;i++)if(fi[i])string_symbol(&b,fn[i].name);
    for(U32 i=0;i<nd&&!errmsg;i++)if(di[i])string_symbol(&b,data[i].name);
    for(U32 uses=runtime_used;uses;uses&=uses-1u){
        const U32 index=(U32)__builtin_ctz(uses);
        bytes(&b,runtime_names[index].text,runtime_names[index].length);
    }
    s[SH_STR].size=b.n-s[SH_STR].offset;
    s[SH_STACK].offset=b.n;
    s[SH_SHSTR].offset=b.n;bytes(&b,shstr,sizeof shstr);
    if((ndata_references||has_tls)&&!errmsg)bytes(&b,address_shstr,sizeof address_shstr);
    if(has_tls&&!errmsg)bytes(&b,tls_shstr,sizeof tls_shstr);
    if(has_bss&&!errmsg){
        s[bss_index].name=b.n-s[SH_SHSTR].offset;
        bytes(&b,bss_shstr,sizeof bss_shstr);
    }
    s[SH_SHSTR].size=b.n-s[SH_SHSTR].offset;
    align(&b,8u);patch32(&b,shoff,b.n);
    if(!errmsg)section_headers(&b,s,section_count);
    return b.n;
}

U8 *compiler_input(void){return source;}
const U8 *compiler_output(void){return output;}
const char *compiler_error(void){return errmsg;}
U32 compiler_error_at(void){return at_error;}
U32 compiler_set_tls_model(U32 model){
    if(model>COZAIC_TLS_LOCAL_EXEC)return 0;
    tls_model=model;return 1;
}
U32 compiler_run(U32 n){
    errmsg=0;complex_values=0;at_error=count_depth=na=const_context=runtime_called=0;
    const U32 input_cap=hosted_language?COZAIC_HOSTED_INPUT_CAP:COZAIC_INPUT_CAP;
    if(n>input_cap){
        fail(0,hosted_language?"source exceeds " COZAIC_HOSTED_INPUT_SIZE:"source exceeds 128 KiB");
        return 0;
    }
    source_len=n;source[n]=0;lex();if(errmsg)return 0;
    literal_head=NO_TYPE;
    const U32 nlocal=declarations();if(errmsg)return 0;
    compiled_code=(Buf){0,hosted_language?LIM_CODE:COZAIC_COMPACT_CODE_BYTES,cozaic_scratch.code};nr=0;local_tail=LIM_RELOC;
    for(U32 i=0;i<nf&&!errmsg;i++)if(fn[i].definition){
        if(fn[i].definition!=FN_INLINE_DEF)body(&fn[i]);
        else{
            const U32 code_mark=compiled_code.n,rel_mark=nr,call_mark=local_tail;
            body(&fn[i]);
            /* External inline calls use the linked definition. */
            compiled_code.n=code_mark;nr=rel_mark;local_tail=call_mark;
        }
    }
    for(U32 i=0;i<nf&&!errmsg;i++)
        if(fn[i].internal&&fn[i].used&&!fn[i].definition)
            fail(tok[fn[i].name].offset,"missing definition of internal function");
    if(errmsg)return 0;
    /* An early prototype can order the caller's body before a visible
     * callee. Only here are all starts known, including offset zero. */
    for(U32 i=local_tail;i<LIM_RELOC&&!errmsg;i++)
        branch_to(&compiled_code,relocation_address(rel+i),fn[rel[i].index].start);
    if(errmsg)return 0;
    U32 out=build_elf(nlocal+nblock_static);return errmsg?0:out;
}
U32 compiler_run_hosted(U32 n){
    /* The hosted call selects translation budgets. The ordinary
     * entry remains the compilation body in the native build. */
    function_limit=LIM_FN;
    data_limit=LIM_DATA;
    hosted_language=1;
    const U32 size=compiler_run(n);
    hosted_language=0;
    function_limit=ORDINARY_FN;
    data_limit=ORDINARY_DATA;
    return size;
}
#ifdef __wasm__
void *memset(void *dst,int x,__SIZE_TYPE__ n){U8 *p=dst;for(__SIZE_TYPE__ i=0;i<n;i++)p[i]=(U8)x;return dst;}
void *memcpy(void *dst,const void *src,__SIZE_TYPE__ n){
    U8 *p=dst;const U8 *q=src;for(__SIZE_TYPE__ i=0;i<n;i++)p[i]=q[i];return dst;
}
#endif
