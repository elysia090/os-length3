#ifndef COZAIC_PP_LEX_H
#define COZAIC_PP_LEX_H
/* ASCII token primitives shared by file directives and the condition grammar. */
typedef unsigned U32;
typedef unsigned char U8;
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
/* Exactly the one- and two-byte bitwise/logical spellings in C11
 * <iso646.h>, not a general object replacement token list. */
static inline int pp_operator_head(U32 c){
    return c=='&'||c=='|'||c=='^'||c=='!'||c=='~';
}
static inline int pp_operator_tail(U32 c,U32 d){
    return (d=='='&&c!='~')||(d==c&&(c=='&'||c=='|'));
}
static inline int name_byte(U32 c){return ident(c)||dec(c);}
static inline U32 name_tail(const U8*p,U32 a,U32 end){
    while(a<end&&name_byte(p[a]))++a;
    return a;
}
static inline U32 name_end(const U8*p,U32 a,U32 end){
    return a<end&&ident(p[a])?name_tail(p,a+1,end):a;
}
static inline int pp_reserved_name(const U8 *p,U32 n){
    return n>1&&p[0]=='_'&&(p[1]=='_'||(U32)p[1]-'A'<=25u);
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
enum PpAtomKind { PP_ATOM_NAME, PP_ATOM_NUMBER, PP_ATOM_QUOTE, PP_ATOM_PUNCT };
typedef struct { U32 end; enum PpAtomKind kind; } PpAtom;
/* The caller has already handled gaps and comments. A quote atom
 * points to the opening quote so each owner can keep its delimiter
 * and hidden-cut diagnostic policy. Other atoms give a raw end. */
static inline PpAtom pp_raw_atom(const U8 *p,U32 a,U32 end){
    const U32 ch=p[a];
    if(ident(ch)){
        const U32 stop=name_end(p,a,end);
        if(stop<end&&(p[stop]=='\''||p[stop]=='"')&&literal_prefix(p+a,stop-a,p[stop]))
            return (PpAtom){stop,PP_ATOM_QUOTE};
        return (PpAtom){stop,PP_ATOM_NAME};
    }
    if(ch=='"'||ch=='\'')return (PpAtom){a,PP_ATOM_QUOTE};
    if(dec(ch)||(ch=='.'&&a+1<end&&dec(p[a+1]))){
        U32 stop=a+1;
        while(stop<end&&pp_number_tail(p[stop-1],p[stop]))++stop;
        return (PpAtom){stop,PP_ATOM_NUMBER};
    }
    return (PpAtom){a+pp_punct_size(p,a,end),PP_ATOM_PUNCT};
}
/* Return the exclusive end of the existing quoted token spelling.
 * The plain source-object corridor refuses escapes and control bytes;
 * function-token scanning keeps its original escape-aware delimiting. */
static inline U32 quoted_end(const U8*p,U32 a,U32 end,int plain){
    const U32 q=p[a++];
    while(a<end){
        const U32 c=p[a++];
        if(c==q)return a;
        if(plain&&(c-0x20u>0x5eu||c=='\\'))return 0;
        if(!plain&&c=='\\'&&a<end)++a;
    }
    return 0;
}
static inline int horizontal(U32 c){return c==' '||c=='\t'||c=='\r'||c=='\f'||c=='\v';}
static inline U32 space(const U8*p,U32 at,U32 end){while(at<end&&horizontal(p[at]))at++;return at;}
/* Caller has read the backslash. Strict phase 2 permits no trailing
 * horizontal space before LF; CRLF is one physical source ending. */
static inline U32 splice_after(const U8*p,U32 at,U32 end){
    if(at+1>=end)return 0;
    if(p[at+1]=='\n')return at+2;
    if(p[at+1]=='\r'&&at+2<end&&p[at+2]=='\n')return at+3;
    return 0;
}
static inline int logic_leader(U32 c){return c=='&'||c=='|';}
/* The caller has read c and its following backslash. Return the raw
 * cursor after one isolated && or ||, without a normalized spelling.
 * Preflight may stop end at a later invalid cut: only the right-neighbor
 * proof can look further, stopping at the first surviving byte in limit. */
static inline U32 joined_logic_end(const U8*p,U32 a,U32 end,U32 limit,U32 c){
    const U32 right=splice_after(p,a+1,end);
    if(!right||right>=end||p[right]!=c||(a&&p[a-1]==c))return 0;
    const U32 next=right+1;
    for(U32 look=next;look<limit;){
        const U32 d=p[look];
        if(d==c)return 0;
        if(d!='\\')break;
        const U32 after=splice_after(p,look,limit);
        if(!after)break;
        look=after;
    }
    return next;
}
/* Only callers with a validated logical line may cross a gap here.
 * The token reader itself consumes any admitted token-internal cut. */
static inline U32 logical_space(const U8*p,U32 a,U32 end){
    for(;;){
        a=space(p,a,end);
        if(a==end||p[a]!='\\')return a;
        const U32 next=splice_after(p,a,end);
        if(!next)return a;
        a=next;
    }
}
static inline int line_comment(const U8*p,U32 at,U32 end){
    return at<end&&p[at]=='/'&&at+1<end&&p[at+1]=='/';
}
static inline int block_comment(const U8*p,U32 at,U32 end){
    return at+1<end&&p[at]=='/'&&p[at+1]=='*';
}
/* Called after an opener. The opener's '*' is not itself a closing
 * candidate. Zero denotes no terminator in the admitted input span. */
static inline U32 comment_end(const U8*p,U32 at,U32 end){
    for(U32 a=at+2,star=0;a<end;a++){
        const U32 c=p[a];
        if(star&&c=='/')return a+1;
        star=c=='*';
    }
    return 0;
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
