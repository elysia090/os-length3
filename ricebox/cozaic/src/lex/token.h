#ifndef COZAIC_PP_LEX_H
#define COZAIC_PP_LEX_H
/* Token primitives shared by file directives and the condition grammar. */
#include "unicode.h"
#include "../host-compiler.h"
typedef unsigned U32;
typedef unsigned char U8;
/* Classify the head and continuation with the same lookup that detects
 * an identifier escape or the quote of a prefixed literal. */
enum { NAME_LETTER=1, NAME_DIGIT=2, NAME_SUFFIX=4, NAME_EXTENDED=8 };
#define LETTERS NAME_LETTER,NAME_LETTER,NAME_LETTER,NAME_LETTER,NAME_LETTER,NAME_LETTER,NAME_LETTER,NAME_LETTER
#define DIGITS NAME_DIGIT,NAME_DIGIT,NAME_DIGIT,NAME_DIGIT,NAME_DIGIT
#define EXTENDED NAME_EXTENDED,NAME_EXTENDED,NAME_EXTENDED,NAME_EXTENDED,NAME_EXTENDED,NAME_EXTENDED,NAME_EXTENDED,NAME_EXTENDED
#define EXTENDED_ROW EXTENDED,EXTENDED,EXTENDED,EXTENDED
static const U8 source_class[256]={
    ['0']=DIGITS,DIGITS,
    ['A']=LETTERS,LETTERS,LETTERS,NAME_LETTER,NAME_LETTER,
    ['a']=LETTERS,LETTERS,LETTERS,NAME_LETTER,NAME_LETTER,
    ['_']=NAME_LETTER,
    ['"']=NAME_SUFFIX,['\'']=NAME_SUFFIX,['\\']=NAME_EXTENDED,
    [128]=EXTENDED_ROW,EXTENDED_ROW,EXTENDED_ROW,EXTENDED_ROW
};
#undef EXTENDED_ROW
#undef EXTENDED
#undef DIGITS
#undef LETTERS
static inline int ident(U32 c){return c=='_'||((c|32u)-'a'<=25u);}
static inline int dec(U32 c){return c-'0'<=9u;}
/* A sign after e/E/p/P continues the preprocessing number even when
 * the preceding bytes would form an integer on their own. */
static inline int pp_number_tail(U32 prior,U32 next){
    return ident(next)||dec(next)||next=='.'||
           ((next=='+'||next=='-')&&((prior|32u)=='e'||(prior|32u)=='p'));
}
/* Spelling only. The context owns integer range, type and token-boundary
 * checks. The two bytes of a long-long suffix must have the same case. */
typedef struct { U32 end; U8 uns,longs; } PpIntegerSuffix;
static inline PpIntegerSuffix pp_integer_suffix(const U8 *p,U32 a,U32 end,int allow_long){
    U8 uns=0,longs=0;
    for(U32 i=0;i<(allow_long?2u:1u)&&a<end;i++){
        const U32 c=p[a];
        if(!uns&&(c|32u)=='u'){uns=1;++a;}
        else if(allow_long&&!longs&&(c|32u)=='l'){
            longs=1;++a;
            if(a<end&&p[a]==c){longs=2;++a;}
        }else break;
    }
    return (PpIntegerSuffix){a,uns,longs};
}
static inline int name_byte(U32 c){return ident(c)||dec(c);}
static inline U32 char_hex(U32 c){
    const U32 d=c-'0',h=(c|32u)-'a';
    return d<=9?d:h<=5?h+10:16;
}
/* Recognize and optionally decode a universal character name in one
 * pass. Inlining keeps the width-only callers free of value work.
 * The owner decides whether the decoded value is admissible. */
HOST_ALWAYS_INLINE static inline U32 pp_read_ucn_suffix(const U8*p,U32 a,U32 end,U32 *value){
    if(end-a<5)return 0;
    const U32 kind=p[a],n=kind=='u'?5:kind=='U'?9:0;
    if(!n||end-a<n)return 0;
    U32 code=0;
    for(U32 i=1;i<n;++i){
        const U32 digit=char_hex(p[a+i]);
        if(digit>=16)return 0;
        if(value)code=(code<<4)|digit;
    }
    if(value)*value=code;
    return n;
}
static inline U32 pp_ucn_suffix_size(const U8*p,U32 a,U32 end){
    return pp_read_ucn_suffix(p,a,end,0);
}
HOST_ALWAYS_INLINE static inline U32 pp_read_ucn(const U8*p,U32 a,U32 end,U32 *value){
    if(end-a<6||p[a]!='\\')return 0;
    const U32 n=pp_read_ucn_suffix(p,a+1,end,value);
    return n?n+1:0;
}
static inline U32 pp_ucn_size(const U8*p,U32 a,U32 end){
    return pp_read_ucn(p,a,end,0);
}
static inline U32 name_tail(const U8*p,U32 a,U32 end){
    while(a<end){
        if(name_byte(p[a])){++a;continue;}
        const U32 n=p[a]>=128?decode_utf8(p+a,end-a).width:pp_ucn_size(p,a,end);
        if(!n)break;
        a+=n;
    }
    return a;
}
static inline U32 name_end(const U8*p,U32 a,U32 end){
    if(a==end)return a;
    const U32 n=ident(p[a])?1:p[a]>=128?decode_utf8(p+a,end-a).width:pp_ucn_size(p,a,end);
    return n?name_tail(p,a+n,end):a;
}
static inline U32 pp_name_code(const U8 *p,U32 *at,U32 end){
    U32 a=*at,c=p[a];
    const U32 n=c=='\\'?pp_read_ucn(p,a,end,&c):0;
    if(n)*at=a+n;
    else if(c>=128){
        const Utf8Character utf8=decode_utf8(p+a,end-a);
        *at=a+(utf8.width?utf8.width:1u);
        if(utf8.width)c=utf8.value;
    }else *at=a+1;
    return c;
}
static inline int pp_same_name(const U8 *p,U32 n,const U8 *q,U32 m){
    U32 a=0,b=0;
    while(a<n&&b<m)if(pp_name_code(p,&a,n)!=pp_name_code(q,&b,m))return 0;
    return a==n&&b==m;
}
static inline int pp_valid_name(const U8 *p,U32 n){
    for(U32 at=0;at<n;){
        const U32 start=at,code=pp_name_code(p,&at,n);
        if(p[start]<128&&p[start]!='\\'){
            if(!ident(code)&&(!start||!dec(code)))return 0;
        }else if(at==start+1u||!extended_identifier_character(code,start==0))return 0;
    }
    return n!=0;
}
static inline U32 pp_number_step(const U8*p,U32 a,U32 end){
    if(a==end)return 0;
    return pp_number_tail(p[a-1],p[a])?1:p[a]>=128?
           decode_utf8(p+a,end-a).width:pp_ucn_size(p,a,end);
}
static inline int literal_prefix_bytes(U32 first,U32 second,U32 n,U8 quote){
    return (n==1&&(first=='L'||first=='u'||first=='U'))||
           (n==2&&first=='u'&&second=='8'&&quote=='"');
}
static inline int literal_prefix(const U8 *p,U32 n,U8 quote){
    return n&&n<=2&&literal_prefix_bytes(p[0],n==2?p[1]:0,n,quote);
}
static inline U32 pp_punct_size(const U8 *p,U32 a,U32 end){
    const U32 c=p[a];
    if(end-a<2)return 1;
    const U32 d=p[a+1],f=end-a>=3?p[a+2]:0;
    if((c=='<'||c=='>')&&c==d)return f=='='?3:2;
    if(c=='.'&&d=='.'&&f=='.')return 3;
    if(c=='%'&&d==':')return f=='%'&&end-a>=4&&p[a+3]==':'?4:2;
    if((c=='+'&&d=='+')||(c=='-'&&(d=='-'||d=='>'))||
       (c=='&'&&d=='&')||(c=='|'&&d=='|')||(c=='#'&&d=='#')||
       (c=='<'&&(d==':'||d=='%'))||(c==':'&&d=='>')||(c=='%'&&d=='>'))
        return 2;
    if(d=='=')switch(c){
        case '<':case '>':case '!':case '=':case '+':case '-':case '*':
        case '/':case '%':case '&':case '|':case '^':return 2;
    }
    return 1;
}
enum PpAtomKind { PP_ATOM_NAME, PP_ATOM_NUMBER, PP_ATOM_QUOTE, PP_ATOM_PUNCT, PP_ATOM_BAD_NAME };
typedef struct { U32 end; enum PpAtomKind kind; } PpAtom;
/* The caller has already handled gaps and comments. A quote atom
 * points to the opening quote so each owner can keep its delimiter
 * and diagnostic policy. Other atoms give a token end. */
static inline PpAtom pp_raw_atom(const U8 *p,U32 a,U32 end){
    const U32 ch=p[a];
    const U32 head=source_class[ch];
    if(head==NAME_LETTER){
        U32 stop=a+1;
        U32 tail=stop<end?source_class[p[stop]]:0;
        while(tail&(NAME_LETTER|NAME_DIGIT)){
            ++stop;tail=stop<end?source_class[p[stop]]:0;
        }
        if(HOST_UNLIKELY(tail==NAME_EXTENDED)){
            const U32 extended=name_tail(p,stop,end);
            if(extended!=stop&&!pp_valid_name(p+a,extended-a))
                return (PpAtom){extended,PP_ATOM_BAD_NAME};
            return (PpAtom){extended,PP_ATOM_NAME};
        }
        if(tail==NAME_SUFFIX&&literal_prefix(p+a,stop-a,p[stop]))return (PpAtom){stop,PP_ATOM_QUOTE};
        return (PpAtom){stop,PP_ATOM_NAME};
    }
    if(head==NAME_EXTENDED){
        const U32 stop=name_end(p,a,end);
        if(stop!=a)return (PpAtom){stop,pp_valid_name(p+a,stop-a)?PP_ATOM_NAME:PP_ATOM_BAD_NAME};
    }
    if(head==NAME_SUFFIX)return (PpAtom){a,PP_ATOM_QUOTE};
    if(head==NAME_DIGIT||(ch=='.'&&a+1<end&&dec(p[a+1]))){
        U32 stop=a+1,prior=ch;
        while(stop<end){
            const U32 c=p[stop];
            if(pp_number_tail(prior,c)){prior=c;++stop;continue;}
            const U32 n=c>=128?decode_utf8(p+stop,end-stop).width:pp_ucn_size(p,stop,end);
            if(!n)break;
            stop+=n;
            /* A hex byte inside the UCN spelling is not an exponent marker. */
            prior=0;
        }
        return (PpAtom){stop,PP_ATOM_NUMBER};
    }
    return (PpAtom){a+pp_punct_size(p,a,end),PP_ATOM_PUNCT};
}
/* Return the exclusive end of the quoted preprocessing token. */
static inline U32 quoted_end(const U8*p,U32 a,U32 end){
    const U32 q=p[a++];
    while(a<end){
        const U32 c=p[a++];
        if(c==q)return a;
        if(c=='\n')return 0;
        if(c=='\\'&&a<end){
            if(p[a]=='\n')return 0;
            ++a;
        }
    }
    return 0;
}
static inline int horizontal(U32 c){return c==' '||c=='\t'||c=='\r'||c=='\f'||c=='\v';}
static inline U32 space(const U8*p,U32 at,U32 end){while(at<end&&horizontal(p[at]))at++;return at;}
static inline int line_comment(const U8*p,U32 at,U32 end){
    return at<end&&p[at]=='/'&&at+1<end&&p[at+1]=='/';
}
static inline int block_comment(const U8*p,U32 at,U32 end){
    return at+1<end&&p[at]=='/'&&p[at+1]=='*';
}
/* Called after an opener. The opener's '*' is not itself a closing
 * candidate. Zero denotes no terminator in the admitted input span. */
static inline U32 comment_end(const U8*p,U32 at,U32 end){
    U32 a=at+2;
    /* Probe eight possible starts at a time. Only a full span including
     * the final start's following byte is read. The zero-byte detector
     * may mark extra lanes, so hits are always checked in source order. */
    const uint64_t ones=UINT64_C(0x0101010101010101), highs=ones<<7;
    while(end-a>sizeof(uint64_t)){
        uint64_t stars,slashes;
        HOST_COPY(&stars,p+a,sizeof stars);
        HOST_COPY(&slashes,p+a+1,sizeof slashes);
        stars^=ones*'*';
        slashes^=ones*'/';
        const U32 next=a+sizeof stars;
        if((stars-ones)&(slashes-ones)&~(stars|slashes)&highs)
            for(;a<next;a++)if(p[a]=='*'&&p[a+1]=='/')return a+2;
        a=next;
    }
    for(;end-a>=2;a++)if(p[a]=='*'&&p[a+1]=='/')return a+2;
    return 0;
}
/* A comment is a gap even when its spelling contains newlines. The
 * caller supplies an extent ending outside comments and string tokens. */
static inline U32 pp_trivia_end(const U8*p,U32 a,U32 end){
    for(;;){
        a=space(p,a,end);
        if(!block_comment(p,a,end))break;
        const U32 next=comment_end(p,a,end);
        if(!next)break;
        a=next;
    }
    return line_comment(p,a,end)?end:a;
}
/* Only __VA_ARGS__ in a variadic replacement is admitted. __VA_OPT__
 * needs a separate C23 contract; do not leave it as an ordinary token. */
enum PpVa { PP_NOT_VA, PP_VA_ARGS, PP_VA_OPT };
static inline enum PpVa pp_va_sized(U32 n){
    return n==11?PP_VA_ARGS:n==10?PP_VA_OPT:PP_NOT_VA;
}
static inline const U8 *pp_va_spelling(enum PpVa v){
    return (const U8*)(v==PP_VA_ARGS?"__VA_ARGS__":"__VA_OPT__");
}
static inline enum PpVa pp_va_word(const U8*p,U32 n){
    const enum PpVa v=pp_va_sized(n);
    if(v==PP_NOT_VA||p[0]!='_'||p[1]!='_')return PP_NOT_VA;
    const U8 *s=pp_va_spelling(v);
    for(U32 i=2;i<n;i++)if(p[i]!=s[i])return PP_NOT_VA;
    return v;
}
static inline const char *pp_va_error(enum PpVa v){
    return v==PP_VA_ARGS?"__VA_ARGS__ requires a variadic macro replacement":
        v==PP_VA_OPT?"__VA_OPT__ is unsupported in C11 mode":0;
}
#endif
