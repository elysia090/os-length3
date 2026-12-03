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
/* Recognize the source spelling of a universal character name. Its
 * meaning and admissibility belong to the consuming token context. */
static inline U32 pp_ucn_suffix_size(const U8*p,U32 a,U32 end){
    if(end-a<5)return 0;
    const U32 kind=p[a],n=kind=='u'?5:kind=='U'?9:0;
    if(!n||end-a<n)return 0;
    for(U32 i=1;i<n;++i){
        const U32 c=p[a+i];
        if(!dec(c)&&(c|32u)-'a'>5u)return 0;
    }
    return n;
}
static inline U32 pp_ucn_size(const U8*p,U32 a,U32 end){
    if(end-a<6||p[a]!='\\')return 0;
    const U32 n=pp_ucn_suffix_size(p,a+1,end);
    return n?n+1:0;
}
static inline U32 name_tail(const U8*p,U32 a,U32 end){
    while(a<end){
        if(name_byte(p[a])){++a;continue;}
        const U32 n=pp_ucn_size(p,a,end);
        if(!n)break;
        a+=n;
    }
    return a;
}
static inline U32 name_end(const U8*p,U32 a,U32 end){
    if(a==end)return a;
    const U32 n=ident(p[a])?1:pp_ucn_size(p,a,end);
    return n?name_tail(p,a+n,end):a;
}
static inline U32 pp_number_step(const U8*p,U32 a,U32 end){
    if(a==end)return 0;
    return pp_number_tail(p[a-1],p[a])?1:pp_ucn_size(p,a,end);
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
 * and diagnostic policy. Other atoms give a token end. */
static inline PpAtom pp_raw_atom(const U8 *p,U32 a,U32 end){
    const U32 ch=p[a];
    if(ident(ch)||ch=='\\'){
        const U32 stop=name_end(p,a,end);
        if(stop!=a){
            if(stop<end&&(p[stop]=='\''||p[stop]=='"')&&literal_prefix(p+a,stop-a,p[stop]))
                return (PpAtom){stop,PP_ATOM_QUOTE};
            return (PpAtom){stop,PP_ATOM_NAME};
        }
    }
    if(ch=='"'||ch=='\'')return (PpAtom){a,PP_ATOM_QUOTE};
    if(dec(ch)||(ch=='.'&&a+1<end&&dec(p[a+1]))){
        U32 stop=a+1,prior=ch;
        while(stop<end){
            const U32 c=p[stop];
            if(pp_number_tail(prior,c)){prior=c;++stop;continue;}
            const U32 n=pp_ucn_size(p,stop,end);
            if(!n)break;
            stop+=n;
            /* A hex byte inside the UCN spelling is not an exponent marker. */
            prior=0;
        }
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
        if(c=='\n'||(plain&&(c-0x20u>0x5eu||c=='\\')))return 0;
        if(!plain&&c=='\\'&&a<end){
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
    for(U32 a=at+2,star=0;a<end;a++){
        const U32 c=p[a];
        if(star&&c=='/')return a+1;
        star=c=='*';
    }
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
