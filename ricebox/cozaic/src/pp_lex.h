#ifndef COZAIC_PP_LEX_H
#define COZAIC_PP_LEX_H
/* ASCII token primitives shared by file directives and the condition grammar. */
typedef unsigned U32;
typedef unsigned char U8;
static inline int ident(U32 c){return c=='_'||((c|32u)-'a'<=25u);}
static inline int dec(U32 c){return c-'0'<=9u;}
static inline U32 name_end(const U8*p,U32 a,U32 end){
    if(a==end||!ident(p[a]))return a;
    while(++a<end&&(ident(p[a])||dec(p[a]))){}
    return a;
}
static inline int horizontal(U32 c){return c==' '||c=='\t'||c=='\r'||c=='\f'||c=='\v';}
static inline U32 space(const U8*p,U32 at,U32 end){while(at<end&&horizontal(p[at]))at++;return at;}
static inline int line_comment(const U8*p,U32 at,U32 end){
    return at<end&&p[at]=='/'&&at+1<end&&p[at+1]=='/';
}
#endif
