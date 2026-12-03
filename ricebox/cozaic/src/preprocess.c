/* Independent restricted file expansion. Owner resolves requests in native
 * rooted FS or an explicit browser map. No implicit I/O or runtime imports. */
#include "compiler.h"
#include "preprocess.h"
#include "condition.h"
#include "character.h"
#include <stdint.h>
enum { CAP=PP_TEXT_CAP, RAW=256*1024, FILES=PP_FILES, DEPTH=16, GROUPS=64, MAP=4096, MAC=PP_MACRO_CAP, MAC_NAME=64 };
_Static_assert(PP_TEXT_CAP <= COZAIC_INPUT_CAP, "expanded text must fit compiler input");
#define NO_FILE ((U32)-1)
enum { SKIP_TAKEN=128, SKIP_LEVEL=127 };
enum { STRUCTURED=1, SPLICED=2 };
enum { WIDE_HEX_DIGITS=16, WIDE_HEX_TEXT=2+WIDE_HEX_DIGITS+3 };
enum Predicate { NO_PREDICATE, TEST_DEFINED, TEST_UNDEFINED, TEST_EXPRESSION };
enum CutProof { NO_CUT_PROOF, MACRO_GAPS, LOGIC_PAIRS };
typedef struct { enum CutProof mode; const PpMacroCutProof *macro; U32 last; } CutCheck;
static const char conditional_gap[]="conditional line splicing requires a continued line and retained whitespace";
static const char macro_gap[]=PP_MACRO_GAP;

typedef struct { U8 name[PP_PATH_CAP]; U32 start,n; int once,structured; } File;
/* Alternate branches need one "else seen" bit per open level. File
 * indices are bounded, so the counters and comment occupy one word.
 * The top skip bit records a previous accepted arm at the first
 * inactive depth, only while that group may still switch branches. */
typedef struct { U32 pos; U8 file,groups,skip,comment,alternate[GROUPS/8]; } Frame;
/* A missing local quote may reuse this spelling in the suspended raw
 * file. A one-based cached index is needed only at the File limit. */
typedef struct { U32 from,length,site; U8 file,cached; } IncludeRetry;
_Static_assert(FILES<=UINT8_MAX&&GROUPS%8==0&&(unsigned)GROUPS<=SKIP_LEVEL,
               "bounded frame indices, one-based cached retries and flags");
_Static_assert(sizeof(Frame)==16,"one frame per included file");
typedef struct { U32 lo,hi,file,off; int literal; } Span;
/* Names borrow immutable bytes from raw or from the native driver's argv.
 * Scratch normalization of an option supplies only its owned value. */
typedef struct { const U8 *name; U32 key; Replacement replacement; } Macro;

_Static_assert(sizeof(Macro)==sizeof(void*)+24,"one borrowed name and tagged replacement");
_Static_assert(MAC_NAME<=256,"bounded name length fits below three prefix bytes");

static U8 raw[RAW], needed[PP_PATH_CAP], user_prefix[PP_PATH_CAP];
static File files[FILES];
static Frame f[DEPTH];
static Span spans[MAP];
static Macro macros[MAC];
static U32 nfile,nraw,nf,ns,nout,nmac,status;
static U32 user_prefix_length;
static IncludeRetry include_retry;
static U32 diag_file,diag_off;
static const char *err;

static U32 slen(const U8*p){U32 n=0;while(p[n])n++;return n;}
static void copy(U8*dst,const U8*src,U32 n){for(U32 i=0;i<n;i++)dst[i]=src[i];}
static int equal(const U8*a,const U8*b,U32 n){for(U32 i=0;i<n;i++)if(a[i]!=b[i])return 0;return 1;}
static int hex(U32 c){return dec(c)||((c|32u)-'a'<=5u);}
static int token(const U8*p,U32 a,U32 b,const char*s){U32 n=slen((const U8*)s);return n==b-a&&equal(p+a,(const U8*)s,n);}
static void error(U32 file,U32 off,const char *msg){
    if(!err){diag_file=file;diag_off=off;err=msg;}
    status=PP_ERROR;
}
static U8 *append(U32 n,U32 file,U32 off,int literal){
    if(!n||err)return 0;
    if(n>CAP-nout){error(file,off,"expanded source exceeds 128 KiB");return 0;}
    Span *s=ns?spans+ns-1:0;
    if(s&&s->file==file&&s->literal==literal&&s->off+(literal?s->hi-s->lo:0)==off)s->hi+=n;
    else {
        if(ns==MAP){error(file,off,"too many source locations");return 0;}
        spans[ns++]=(Span){nout,nout+n,file,off,literal};
    }
    U8 *start=compiler_input()+nout;
    nout+=n;
    return start;
}
static void put(const U8 *p,U32 n,U32 file,U32 off,int literal){
    U8 *start=append(n,file,off,literal);
    if(start)copy(start,p,n);
}
/* Share the checked append/copy with the borrowed group branch. */
__attribute__((noinline)) int pp_macro_emit(const U8 *p,U32 n,U32 file,U32 off,int literal){
    put(p,n,file,off,literal);
    return !err;
}
U8 *pp_macro_output(U32 *room){*room=CAP-nout;return compiler_input()+nout;}
int pp_macro_commit(U32 n,U32 file,U32 off){return append(n,file,off,0)!=0;}
void pp_macro_error(U32 file,U32 off,const char *reason){error(file,off,reason);}
/* The low byte is the length. Each present prefix byte occupies its
 * own lane, so a matching key proves the entire name for n <= 3. */
static inline U32 name_key(const U8 *p,U32 n){
    U32 key=n|((U32)p[0]<<8);
    if(n>1)key|=(U32)p[1]<<16;
    if(n>2)key|=(U32)p[2]<<24;
    return key;
}
/* Share the dense scan between definition and query entry points. */
__attribute__((noinline)) static int by_key(const U8 *p,U32 key,U32 count){
    const U32 n=key&255u;
    for(U32 i=0;i<count;i++){
        const Macro *m=macros+i;
        if(m->key==key&&(n<=3||equal(m->name+3,p+3,n-3)))return (int)i;
    }
    return -1;
}
static int by_name(const U8 *p,U32 n){
    const U32 count=nmac;
    return count&&n&&n<MAC_NAME?by_key(p,name_key(p,n),count):-1;
}
const Replacement *pp_replacement(const U8 *name,U32 length){
    const int hit=by_name(name,length);
    return hit<0?0:&macros[hit].replacement;
}
const U8 *pp_group_number(const Replacement *r,U32 part){return raw+r->compound.offset[part];}
const U8 *pp_source_number(const Replacement *r){return raw+r->number_offset;}
int pp_compound_emit(const Replacement *r,U32 file,U32 origin){
    const U32 source=pp_compound_source_length(r);
    if(source){
        if(pp_source_has_names(r))return pp_source_emit(r,source,file,origin);
        return pp_macro_emit(pp_compound_source(r),source,file,origin,0);
    }
    const U32 n=pp_group_length(r,0),m=pp_group_length(r,1),negative=(r->size&GROUP_NEG)!=0;
    const U8 *left=pp_group_number(r,0);
    /* The validated integer grammar excludes a bare p/P ending.
     * Specialize pp_number_tail for the only possible join here. */
    const int gap=m&&((left[n-1]|32u)=='e');
    U8 *out=append(n+m+2+negative+(m!=0)+gap,file,origin,0);
    if(!out)return 0;
    *out++='(';
    if(negative)*out++='-';
    copy(out,left,n);out+=n;
    if(m){
        if(gap)*out++=' ';
        *out++='-';
        copy(out,pp_group_number(r,1),m);out+=m;
    }
    *out=')';
    return 1;
}
static inline const Replacement *alias_edge(const Replacement *r,const U8 **text,U32 *length){
    *text=raw+r->alias.offset;
    *length=r->size&~PP_ALIAS;
    return pp_replacement(*text,*length);
}
static inline AliasToken object_terminal(const Replacement *r,const U8 *text,U32 length){
    if(!r)return (AliasToken){.text=text,.length=length,.kind=ALIAS_UNBOUND};
    if(r->size&PP_SPECIAL){
        if(pp_is_operator(r))return (AliasToken){.text=r->bytes,
            .length=pp_operator_length(r),.kind=ALIAS_OPERATOR};
        if(pp_is_quoted(r))return (AliasToken){.replacement=r,.kind=ALIAS_QUOTED};
        return (AliasToken){.replacement=r,.kind=pp_is_function(r)?ALIAS_FUNCTION:ALIAS_COMPOUND};
    }
    return (AliasToken){.text=pp_spelling(r),.length=pp_spelling_size(r),.kind=ALIAS_NUMBER};
}
AliasToken pp_alias_token(const Replacement *r){
    const U8 *text;
    U32 length;
    const Replacement *next=alias_edge(r,&text,&length);
    /* A single hop to a terminal token, empty or undefined name needs no
     * stop-set. Definitions cannot run during a token's rescan. */
    if(next&&pp_is_alias(next)){
        U32 seen[(MAC+31)/32]={0};
        const U32 start=r->alias.slot;
        seen[start>>5]=1u<<(start&31u);
        do {
            const U32 slot=next->alias.slot,bit=1u<<(slot&31u);
            U32 *word=seen+(slot>>5);
            if(*word&bit)return (AliasToken){.text=text,.length=length,.kind=ALIAS_CYCLE};
            *word|=bit;
            next=alias_edge(next,&text,&length);
        }while(next&&pp_is_alias(next));
    }
    return object_terminal(next,text,length);
}
AliasToken pp_source_leaf(const U8 *p,U32 n,enum SourceLeaf want){
    const Replacement *r=pp_replacement(p,n);
    AliasToken leaf=r&&pp_is_alias(r)?pp_alias_token(r):object_terminal(r,p,n);
    if(leaf.kind==ALIAS_UNBOUND&&!pp_reserved_name(leaf.text,leaf.length))return leaf;
    if(want==LEAF_INTEGER&&(leaf.kind==ALIAS_NUMBER||
       (leaf.kind==ALIAS_COMPOUND&&!pp_source_has_string_tail(leaf.replacement))))return leaf;
    if(want==LEAF_STRING&&leaf.kind==ALIAS_QUOTED&&pp_is_string(leaf.replacement)){
        leaf.length=pp_quoted_length(leaf.replacement);
        return leaf;
    }
    /* Function calls, alias cycles and quoted tails never enter the
     * closed integer stream. Compound callers check their active edge. */
    return (AliasToken){0};
}
static void forget_macro(const U8*p,U32 n){
    const int hit=by_name(p,n);
    if(hit<0)return;
    const U32 tail=--nmac;
    /* Lookup order is not part of the macro map. The vacated tail is
     * outside the live prefix and is replaced if a name is added. */
    if((U32)hit!=tail){
        macros[hit]=macros[tail];
        if(pp_is_function(&macros[hit].replacement))macros[hit].replacement.fn.slot=(U8)hit;
        else if(pp_is_alias(&macros[hit].replacement))macros[hit].replacement.alias.slot=(U8)hit;
        else if(pp_named_integer_group(&macros[hit].replacement))macros[hit].replacement.compound.offset[1]=(U32)hit;
    }
}
static int is_end(const U8*p,U32 a,U32 end){
    a=space(p,a,end);return a==end||line_comment(p,a,end);
}
static U32 physical_end(const U8 *p,U32 at,U32 n){
    while(at<n&&p[at]!='\n')++at;
    return at;
}
static U32 line_cut(const U8 *p,U32 start,U32 end,U32 n){
    if(end==start||end==n)return end;
    U32 slash=end-(p[end-1]=='\r');
    return slash>start&&p[slash-1]=='\\'?slash-1:end;
}
/* One emitted forward tail scanner. Fixed-line callers bound the close search
 * to end. Single-integer source definitions may cross a line inside
 * a block comment only. Return (physical end, first unconsumed byte)
 * in one word, without an extent out-pointer or mode-specific body. */
__attribute__((noinline)) static uint64_t comment_tail(const U8*p,U32 a,U32 end,U32 limit){
    a=space(p,a,end);
    while(block_comment(p,a,end)){
        const U32 next=comment_end(p,a,limit);
        if(!next)return ((uint64_t)end<<32)|a;
        if(next>end)end=physical_end(p,next,limit);
        a=space(p,next,end);
    }
    return ((uint64_t)end<<32)|(line_comment(p,a,end)?end:a);
}
static U32 closed_comment_tail(const U8*p,U32 a,U32 end){
    return (U32)comment_tail(p,a,end,end);
}
static inline U32 source_string_end(const U8 *p,U32 a,U32 end){
    const U32 cap=a+PP_MACRO_TEXT-1;
    return quoted_end(p,a,end<cap?end:cap,1);
}
static inline U32 macro_integer_digits(const U8*p,U32 a,U32 end,U32 *digits){
    const U32 start=a;
    if(a==end||!dec(p[a]))return start;
    if(p[a]=='0'&&a+1<end&&(p[a+1]|32u)=='x'){
        a+=2;const U32 first=a;
        while(a<end&&hex(p[a]))++a;
        *digits=a-first;
        if(!*digits)return start;
    }else while(++a<end&&dec(p[a])){}
    return a;
}
static U32 macro_integer_end(const U8*p,U32 a,U32 end,U32 *source_number){
    /* Borrow bounded hexadecimal L, LL or ULL spellings after the same
     * maximal-munch check. The source definition records only a span,
     * never a value or rank (LOWER-BOUND.md, Borrowed hex single L). */
    const U32 start=a;
    U32 digits=0;
    a=macro_integer_digits(p,a,end,&digits);
    if(a==start)return start;
    const PpIntegerSuffix suffix=pp_integer_suffix(p,a,end,source_number&&digits&&digits<=WIDE_HEX_DIGITS);
    a=suffix.end;
    if(suffix.longs==1&&suffix.uns)return start;
    if(a<end&&pp_number_tail(p[a-1],p[a]))return start;
    if(suffix.longs)*source_number=PP_SOURCE_NUMBER;
    return a;
}
enum GroupAtomKind { GROUP_BAD_ATOM,GROUP_NUMBER_ATOM,GROUP_LONG_ATOM,GROUP_NAME_ATOM,GROUP_CHAR_ATOM };
typedef struct { U32 end; enum GroupAtomKind kind; } GroupAtom;
static GroupAtom group_atom(const U8*p,U32 a,U32 end){
    if(a==end)return (GroupAtom){0};
    if(dec(p[a])){
        U32 digits=0;
        const U32 after=macro_integer_digits(p,a,end,&digits);
        if(after==a)return (GroupAtom){0};
        const PpIntegerSuffix suffix=pp_integer_suffix(p,after,end,1);
        if(suffix.end-a>GROUP_NUMBER_CAP||
           (suffix.end<end&&pp_number_tail(p[suffix.end-1],p[suffix.end])))return (GroupAtom){0};
        return (GroupAtom){suffix.end,suffix.longs?GROUP_LONG_ATOM:GROUP_NUMBER_ATOM};
    }
    const PpAtom atom=pp_raw_atom(p,a,end);
    if(atom.kind==PP_ATOM_NAME)return (GroupAtom){atom.end,GROUP_NAME_ATOM};
    if(atom.kind!=PP_ATOM_QUOTE||p[atom.end]!='\''||
       (atom.end!=a&&(atom.end!=a+1||p[a]!='L')))return (GroupAtom){0};
    const U32 after=quoted_end(p,atom.end,end,0);
    return after?(GroupAtom){after,GROUP_CHAR_ATOM}:(GroupAtom){0};
}
static int group_name(const U8*p,U32 a,U32 end){
    return end-a<MAC_NAME&&pp_va_word(p+a,end-a)==PP_NOT_VA&&!token(p,a,end,"defined");
}
enum { GROUP_NEEDS_ATOM=1, GROUP_HAS_NAMES=2 };
/* Continue at the first token outside the compact/flat grammar.
 * The prefix is already balanced to the outer opening parenthesis.
 * No precedence or binding information is needed at definition time. */
static U32 shifted_group_tail(const U8*p,U32 open,U32 a,U32 end,U32 flags){
    const U32 limit=open+COMPOUND_SOURCE_CAP<end?open+COMPOUND_SOURCE_CAP:end;
    U32 depth=1;
    int atom=flags&GROUP_NEEDS_ATOM,names=flags&GROUP_HAS_NAMES,minus=0,shift=0;
    while(a<limit){
        const U32 c=p[a];
        if(atom){
            if(c=='('){++a;++depth;minus=0;}
            else if(c=='-'&&!minus&&pp_punct_size(p,a,limit)==1){++a;minus=1;}
            else {
                const GroupAtom t=group_atom(p,a,limit);
                if(t.kind==GROUP_BAD_ATOM)return 0;
                if(t.kind==GROUP_NAME_ATOM){
                    if(!group_name(p,a,t.end))return 0;
                    names=1;
                }
                a=t.end;atom=0;
            }
        }else if(c==')'){
            ++a;
            if(!--depth)
                return shift&&is_end(p,a,end)?
                    PP_COMPOUND|COMPOUND_SOURCE|(names?SOURCE_NAMES:0)|(a-open):0;
        }else{
            const U32 n=pp_punct_size(p,a,limit);
            if(n==2&&(c=='<'||c=='>')&&p[a+1]==c)shift=1;
            else if(n!=1||(c!='+'&&c!='-'&&c!='*'&&c!='&'&&c!='^'&&c!='|'))return 0;
            a+=n;atom=1;minus=0;
        }
        a=space(p,a,limit);
    }
    return 0;
}
static U32 group_definition(const U8*p,U32 open,U32 end,U32 file,Compound *group,int logical){
    U32 a=space(p,open+1,end);
    U32 shape=PP_COMPOUND|(a>open+1?GROUP_OPEN_SPACE:0);
    if(a<end&&p[a]=='-'){
        const U32 after=a+1;
        a=space(p,after,end);
        shape|=GROUP_NEG|(a>after?GROUP_NEG_SPACE:0);
    }
    const U32 first=a,cap=open+COMPOUND_SOURCE_CAP<end?open+COMPOUND_SOURCE_CAP:end;
    U32 extension=first,mode=GROUP_NEEDS_ATOM;
    const GroupAtom lead=group_atom(p,first,end);
    int names=lead.kind==GROUP_NAME_ATOM,named_only=lead.kind==GROUP_LONG_ATOM;
    if(lead.kind==GROUP_BAD_ATOM){
        if(first<cap&&p[first]=='(')goto shifted;
        goto invalid;
    }
    if(lead.kind==GROUP_CHAR_ATOM){
        if(lead.end>=cap)goto invalid;
        extension=space(p,lead.end,cap);mode=0;goto shifted;
    }
    if(names&&!group_name(p,first,lead.end)){
        const char *why=pp_va_error(pp_va_word(p+first,lead.end-first));
        if(why){error(file,first,why);return 0;}
        goto invalid;
    }
    int compact=lead.kind==GROUP_NUMBER_ATOM;
    U32 limit=compact?end:cap,second=first,m=0,terms=0;
    a=lead.end;
    if(a>limit)goto invalid;
    const U32 n=a-first;
    U32 close=space(p,a,limit);
    /* Classify one forward spelling cursor. Compact groups keep their
     * exact format; new names and wide suffixes are lexical facts,
     * not bound values (LOWER-BOUND.md, Late leaves in closed groups). */
    for(;close<limit&&p[close]!=')';++terms){
        const U32 op=p[close],after=close+1,prior=a;
        if(terms==2||(op!='-'&&op!='+'&&op!='*')||pp_punct_size(p,close,limit)!=1){
            extension=close;mode=0;goto shifted;
        }
        compact=compact&&terms==0&&(shape&GROUP_NEG)&&op=='-';
        limit=compact?end:cap;
        if(after>=limit)goto invalid;
        const U32 operand=space(p,after,limit);
        const GroupAtom term=group_atom(p,operand,limit);
        if(term.kind==GROUP_BAD_ATOM){
            if(operand==limit||(p[operand]!='('&&p[operand]!='-'))goto invalid;
            extension=operand;mode=GROUP_NEEDS_ATOM;goto shifted;
        }
        if(term.kind==GROUP_NAME_ATOM){
            if(!group_name(p,operand,term.end))goto invalid;
            names=1;
        }
        named_only|=op=='*'||term.kind==GROUP_LONG_ATOM;
        compact=compact&&term.kind==GROUP_NUMBER_ATOM;
        a=term.end;
        if(compact){
            shape|=(close>prior?GROUP_BEFORE_SUB_SPACE:0)|
                   (operand>after?GROUP_AFTER_SUB_SPACE:0);
            second=operand;m=a-operand;
        }else{
            limit=cap;
            if(a>limit)goto invalid;
        }
        close=space(p,a,limit);
    }
    if(close==limit||!is_end(p,close+1,end))goto invalid;
    const U32 base=(U32)(p-raw);
    if(!compact){
        const int singleton=names&&!(shape&GROUP_NEG);
        if(logical||(!terms&&!singleton)||(named_only&&!names))goto invalid;
        *group=(Compound){.offset={base+open,0}};
        return PP_COMPOUND|COMPOUND_SOURCE|(names?SOURCE_NAMES:0)|(close+1-open);
    }
    *group=(Compound){.offset={base+first,base+second}};
    return shape|(close>a?GROUP_CLOSE_SPACE:0)|n|(m<<GROUP_RHS_SHIFT);
shifted:
    if(!logical){
        const U32 size=shifted_group_tail(p,open,extension,end,mode|(names?GROUP_HAS_NAMES:0));
        if(size){
            *group=(Compound){.offset={(U32)(p-raw)+open,0}};
            return size;
        }
    }
invalid:
    error(file,open,"grouped object macro requires one parenthesized integer or a bounded (-N-M) replacement");
    return 0;
}
static int same_compound(const Replacement *old,const Compound *group,U32 size){
    if(size&COMPOUND_SOURCE){
        const U32 n=pp_compound_source_length(old);
        return n&&!(SOURCE_KIND_MASK&(old->size^size))&&
               pp_source_tokens_equal(pp_compound_source(old),n,
                                      raw+group->offset[0],size&COMPOUND_SOURCE_MASK);
    }
    if(old->size!=size)return 0;
    const U32 n=pp_group_length(old,0),m=pp_group_length(old,1);
    return equal(pp_group_number(old,0),raw+group->offset[0],n)&&
           (!m||equal(pp_group_number(old,1),raw+group->offset[1],m));
}
static void define_function(const U8*p,U32 start,U32 a,U32 end,U32 file,int logical){
    const U32 size=PP_FUNCTION|(end-a);
    const U8 *name=p+start;
    const U32 key=name_key(name,a-start);
    const int prior=by_key(name,key,nmac);
    if(prior>=0){
        const Replacement *r=&macros[prior].replacement;
        if(r->size!=size||!equal(raw+r->fn.definition,p+a,end-a))
            error(file,start,"conflicting macro definition");
        return;
    }
    if(nmac==MAC){error(file,start,"too many macros");return;}
    Function fn;
    U32 bad=a;
    const char *why=pp_macro_define(p,a,end,&fn,&bad,logical);
    if(why){error(file,bad,why);return;}
    fn.definition=(U32)(p-raw)+a;
    fn.slot=(U8)nmac;
    Macro *m=macros+nmac;
    m->name=name;m->key=key;
    m->replacement.fn=fn;m->replacement.size=size;
    ++nmac;
}
static void define_macro(const U8*p,U32 a,U32 end,Frame *q,const U8 *name_source,int logical){
    const U32 file=q?q->file:NO_FILE;
    const U32 start=space(p,a,end);
    a=name_end(p,start,end);
    if(a==start){error(file,a,"expected object-like macro name");return;}
    U32 name_n=a-start;
    const char *why=pp_va_error(pp_va_word(p+start,name_n));
    if(why){error(file,start,why);return;}
    if(token(p,start,a,"defined")){error(file,start,"defined cannot be a macro name");return;}
    if(name_n>=MAC_NAME){error(file,start,"macro name exceeds capacity");return;}
    if(file!=NO_FILE&&a<end&&p[a]=='('){define_function(p,start,a,end,file,logical);return;}
    if(a<end&&!horizontal(p[a])&&!is_end(p,a,end)){
        error(file,a,"only bounded object-like macros are supported in this position");return;
    }
    a=space(p,a,end);const U32 value=a;
    const int grouped=file!=NO_FILE&&a<end&&p[a]=='(';
    Compound compound;
    U32 size,n=0;
    if(grouped){
        size=group_definition(p,value,end,file,&compound,logical);
        if(!size)return;
    }else if(file!=NO_FILE&&a<end&&pp_operator_head(p[a])){
        n=1+(a+1<end&&pp_operator_tail(p[a],p[a+1]));
        if(!is_end(p,a+n,end)){
            error(file,value,"operator macro requires one bounded bitwise or logical punctuator");return;
        }
        size=PP_OPERATOR|n;
    }else if(file!=NO_FILE&&a<end&&(p[a]=='\''||p[a]=='"')){
        const int string=p[a]=='"';
        U32 next,bits;
        if(string){
            next=source_string_end(p,a,end);
            bits=PP_STRING;
        }else{
            const U32 cap=a+PP_MACRO_TEXT-1,limit=end<cap?end:cap;
            const CharLiteral literal=read_char_literal(p,a+1,limit,UINT8_MAX,0x20,0x7e);
            next=literal.error?0:literal.cursor;
            bits=literal.unit<<PP_CHARACTER_VALUE_SHIFT;
        }
        if(!next){
            error(file,value,string?"string macro requires one unescaped ASCII literal of at most 15 bytes":
                 "character macro requires one supported unprefixed byte literal of at most 15 bytes");return;
        }
        const U32 tail=closed_comment_tail(p,next,end);
        if(tail!=end){
            error(file,tail,string?"string macro permits only trivia after the literal":
                 "character macro permits only trivia after the literal");return;
        }
        n=next-value;
        size=PP_QUOTED|bits|n;
    }else{
        const U32 lead=a<end?p[a]:0;
        const int name=ident(lead), number=dec(lead);
        U32 source_number=0;
        if(name){
            a=name_end(p,a,end);
            why=pp_va_error(pp_va_word(p+value,a-value));
            if(why){error(file,value,why);return;}
        }else if(number){
            /* Include one byte past the longest supported spelling to
             * distinguish an exact bound from a continued pp-number. */
            const U32 cap=value+WIDE_HEX_TEXT+1u;
            a=macro_integer_end(p,value,q&&cap<end?cap:end,q?&source_number:0);
        }
        n=a-value;
        const int alias=q&&name;
        const int defined=alias&&token(p,value,a,"defined");
        int bad=name?(!alias||n>=MAC_NAME):number&&(!n||(!source_number&&n>=PP_MACRO_TEXT));
        U32 extent=end,at=value,quoted_tail=0;
        if(!bad){
            if(q&&number){
                const uint64_t state=comment_tail(p,a,end,files[file].n);
                const U32 tail=(U32)state;
                extent=(U32)(state>>32);
                bad=tail!=extent;
                if(bad&&extent!=end)at=tail;
            }else{
                const U32 rest=space(p,a,end);
                bad=rest!=end&&!line_comment(p,rest,end);
                if(bad&&alias&&!defined&&!logical&&p[rest]=='"'&&
                   (rest!=a||!literal_prefix(p+value,n,'"'))){
                    const U32 cap=value+COMPOUND_SOURCE_CAP;
                    const U32 limit=end<cap?end:cap;
                    /* Reuse the name extent and bounded quote scan.
                     * Borrow both atoms, not their current expansion
                     * (LOWER-BOUND.md, Quoted tails in borrowed replacements). */
                    if(rest<limit)quoted_tail=source_string_end(p,rest,limit);
                    if(quoted_tail&&closed_comment_tail(p,quoted_tail,end)==end)bad=0;
                }
            }
        }
        if(bad){
            error(file,at,file==NO_FILE?"macro value must be a single integer token or empty":
                  "macro value must be a single integer or identifier token, or empty");return;
        }
        if(defined){error(file,value,"object alias to defined is unsupported");return;}
        if(extent!=end)q->pos=extent+(extent<files[file].n);
        if(quoted_tail){
            compound=(Compound){.offset={(U32)(p-raw)+value,0}};
            size=PP_COMPOUND|COMPOUND_SOURCE|SOURCE_NAMES|SOURCE_STRING_TAIL|(quoted_tail-value);
        }else size=(alias?PP_ALIAS:source_number)|n;
    }
    const int alias=(size&PP_ALIAS)!=0;
    const int composite=(size&PP_COMPOUND)!=0;
    const U8 *name=name_source+start;
    const U32 key=name_key(name,name_n);
    const int prior=by_key(name,key,nmac);
    if(prior>=0){
        const Replacement *r=&macros[prior].replacement;
        if(composite?!same_compound(r,&compound,size):
           (r->size!=size||!equal(alias?raw+r->alias.offset:pp_spelling(r),p+value,n)))
            error(file,start,"conflicting macro definition");
        return;
    }
    if(nmac==MAC){error(file,start,"too many object-like macros");return;}
    const U32 slot=nmac;
    Macro*m=macros+slot;m->name=name;m->key=key;m->replacement.size=size;
    if(composite){
        /* A source group does not use the compact RHS offset. */
        if(pp_named_integer_group(&m->replacement))compound.offset[1]=slot;
        m->replacement.compound=compound;
    }
    else if(alias)m->replacement.alias=(Alias){(U32)(p-raw)+value,(U8)slot};
    /* The verified [value,a) spelling lies inside this frame's source.
     * Raw bytes persist until pp_begin; the -D normalizer never borrows. */
    else if(size&PP_SOURCE_NUMBER)m->replacement.number_offset=(U32)(p-raw)+value;
    else copy(m->replacement.bytes,p+value,n);
    ++nmac;
}
static void undef_macro(const U8*p,U32 a,U32 end,U32 file){
    const U32 start=space(p,a,end), stop=name_end(p,start,end);
    if(stop==start||stop-start>=MAC_NAME||!is_end(p,stop,end)){
        error(file,start,"#undef requires one bounded macro name");return;
    }
    const char *why=pp_va_error(pp_va_word(p+start,stop-start));
    if(why){error(file,start,why);return;}
    if(token(p,start,stop,"defined")){error(file,start,"defined cannot be a macro name");return;}
    forget_macro(p+start,stop-start);
}
static int condition(Frame *q,const U8 *p,U32 a,U32 end){
    const char *why;
    const int selected=pp_condition(p,a,end,&a,&why);
    if(selected<0)error(q->file,a,why);
    return selected>0;
}
static void open_group(Frame*q,const U8*p,U32 a,U32 end,U32 at,enum Predicate predicate){
    if(q->groups==GROUPS){error(q->file,at,"conditional nesting exceeds 64 groups");return;}
    ++q->groups;
    /* As long as an outer group is inactive, the nested predicate
     * cannot affect future output. Only balance its directive. */
    if(q->skip)return;
    if(predicate==TEST_EXPRESSION){
        if(!condition(q,p,a,end))q->skip=q->groups;
        return;
    }
    const U32 start=space(p,a,end), stop=name_end(p,start,end);
    if(stop==start||stop-start>=MAC_NAME||!is_end(p,stop,end)){
        error(q->file,start,"conditional requires one bounded macro name");return;
    }
    const char *why=pp_va_error(pp_va_word(p+start,stop-start));
    if(why){error(q->file,start,why);return;}
    if((by_name(p+start,stop-start)>=0)!=(predicate==TEST_DEFINED))q->skip=q->groups;
}
static U8 *group_flag(Frame *q,U32 i,U8 *bit){
    *bit=(U8)(1u<<(i&7u));
    return q->alternate+(i>>3);
}
static int alternate_group(Frame*q,const U8*p,U32 a,U32 end,U32 at){
    const U32 d=q->groups;
    if(!d){error(q->file,at,"#else has no matching conditional");return 0;}
    a=closed_comment_tail(p,a,end);
    if(a!=end){error(q->file,a,"#else takes no argument");return 0;}
    U8 bit;U8 *flag=group_flag(q,d-1u,&bit);
    const U8 seen=*flag;
    if(seen&bit){error(q->file,at,"#else after #else");return 0;}
    const U32 s=q->skip;
    *flag=seen|bit;
    if(!s){q->skip=(U8)d;return 1;}
    if((s&SKIP_LEVEL)!=d)return 0; /* an outer group still masks both arms */
    /* After #else no more decisions for this level are possible. */
    if(s&SKIP_TAKEN){q->skip=(U8)d;return 0;}
    q->skip=0;
    return 1;
}
static int close_group(Frame*q,const U8*p,U32 a,U32 end,U32 at){
    const U32 d=q->groups;
    if(!d){error(q->file,at,"#endif has no matching conditional");return 0;}
    a=closed_comment_tail(p,a,end);
    if(a!=end){error(q->file,a,"#endif takes no argument");return 0;}
    const U32 next=d-1u,s=q->skip;
    U8 bit;U8 *flag=group_flag(q,next,&bit);
    const U8 seen=*flag;
    if(seen&bit)*flag=seen^bit;
    q->groups=(U8)next;
    if((s&SKIP_LEVEL)==d){
        q->skip=0;
        return 1;
    }
    return !s;
}
static void frame(U32 file,U32 from,U32 off){
    if(files[file].once)return;
    for(U32 i=0;i<nf;i++)if(f[i].file==file){error(from,off,"quoted include cycle");return;}
    if(nf==DEPTH){error(from,off,"quoted include depth exceeded");return;}
    f[nf++]=(Frame){.file=(U8)file};
}
static int path_byte(U32 c){return name_byte(c)||c=='.'||c=='-';}
static int path_segment(const U8 *p,U32 start,U32 end){
    return end!=start&&!token(p,start,end,".")&&!token(p,start,end,"..");
}
/* Query by the two parts of the canonical name. The alternate lookup
 * at the File limit does not overwrite the current requested string.
 * See LOWER-BOUND.md, "One explicit user include root". */
static int cached_path(const U8 *prefix,U32 plen,const U8 *name,U32 length){
    for(U32 i=0;i<nfile;i++){
        const U8 *p=files[i].name;
        if(slen(p)==plen+length&&(!plen||equal(p,prefix,plen))&&
           equal(p+plen,name,length))return (int)i;
    }
    return -1;
}
static void include_request(const U8 *prefix,U32 plen,U32 file,U32 from,U32 length,
                            U32 site,int retry){
    const U8 *name=raw+files[file].start+from;
    if(plen+length>=PP_PATH_CAP){error(file,from,"include path too long");return;}
    /* Keep the old pp_needed bytes even on a cache hit or count error. */
    copy(needed,prefix,plen);copy(needed+plen,name,length);needed[plen+length]=0;
    const int hit=cached_path(0,0,needed,plen+length);
    if(hit>=0){frame((U32)hit,file,site);return;}
    U32 cached=0;
    if(nfile==FILES){
        /* A first choice can still change the result at capacity, but
         * only if its definite absence permits an already-loaded file. */
        const int second=retry&&user_prefix_length+length<PP_PATH_CAP?
            cached_path(user_prefix,user_prefix_length,name,length):-1;
        if(second<0){error(file,from,"too many included files");return;}
        cached=(U32)second+1;
    }
    if(user_prefix_length)
        include_retry=(IncludeRetry){.from=from,.length=retry?length:0,.site=site,
            .file=(U8)file,.cached=(U8)cached};
    status=PP_NEED;
    diag_file=file;diag_off=site;
}
static void include_file(const U8*p,U32 a,U32 end,U32 file,U32 off){
    a=space(p,a,end);
    const int angle=a<end&&p[a]=='<'&&user_prefix_length;
    if(!angle&&(a==end||p[a]!='"')){
        error(file,a,user_prefix_length?"expected literal quoted or angle include":
                                        "only quoted project-local includes are supported");return;
    }
    const U32 close=angle?'>':'"';
    U32 from=++a,seg=a;
    while(a<end&&p[a]!=close){
        U32 c=p[a];
        if(c=='/'){
            if(!path_segment(p,seg,a)){error(file,a,"include path must stay within the root source directory");return;}
            seg=a+1;
        }else if(!path_byte(c)){
            error(file,a,angle?"unsupported character in angle include path":
                               "unsupported character in quoted include path");return;
        }
        ++a;
    }
    /* Share the bounded directive tail proof before any file request.
     * Keep the delimiter's diagnostic site; see LOWER-BOUND.md. */
    if(a==end||!path_segment(p,seg,a)||closed_comment_tail(p,a+1,end)!=end){
        error(file,a,angle?"invalid angle include path":"invalid quoted include path");return;
    }
    if(angle){include_request(user_prefix,user_prefix_length,file,from,a-from,off,0);return;}
    U32 plen=0;
    const U8 *prefix=files[file].name;
    for(U32 i=0;prefix[i];i++)if(prefix[i]=='/')plen=i+1;
    const int retry=user_prefix_length&&
        (plen!=user_prefix_length||!equal(prefix,user_prefix,plen));
    include_request(prefix,plen,file,from,a-from,off,retry);
}
/* Raw adjacency is only a candidate. The existing inactive traversal
 * must consume its actual pair before reaching this backslash. */
static int possible_logic_cut(const U8*p,U32 cut,U32 next,U32 end){
    return cut&&next<end&&logic_leader(p[cut-1])&&p[next]==p[cut-1];
}
static int unconsumed_logic_cut(const U8*p,U32 cut,U32 end){
    const U32 next=splice_after(p,cut,end);
    return next&&possible_logic_cut(p,cut,next,end);
}
static int possible_name_cut(const U8*p,U32 cut,U32 next,U32 end){
    return cut&&next<end&&name_byte(p[cut-1])&&name_byte(p[next]);
}
static void plain_line(Frame *q,const U8*p,U32 line_start,U32 a,U32 end,int enabled,const CutCheck *check){
    const enum CutProof proof=check?check->mode:NO_CUT_PROOF;
    const PpMacroCutProof *macro=check?check->macro:0;
    /* A proven trivia prefix is still in the literal output span. */
    U32 base=line_start,single_end=~0u,certified=0;
    while(a<end&&!err){
        unsigned c=p[a];
        if(q->comment){
            if(c=='\\'){
                if(proof==MACRO_GAPS&&splice_after(p,a,end))goto hidden_cut;
                if(proof==LOGIC_PAIRS&&unconsumed_logic_cut(p,a,end))goto hidden_logic;
            }
            if(c=='*'&&a+1<end&&p[a+1]=='/'){q->comment=0;a+=2;}else a++;
        }else if(c=='/'&&a+1<end&&p[a+1]=='*'){q->comment=1;a+=2;}
        else if(c=='/'&&a+1<end&&p[a+1]=='/'){
            if(proof==MACRO_GAPS){
                const U32 first=physical_end(p,a,end);
                /* A nonfinal physical line in this frame ends in a cut. */
                if(first<end){a=line_cut(p,a,first,end);goto hidden_cut;}
            }else if(proof==LOGIC_PAIRS)
                for(;a<end;a++)if(p[a]=='\\'&&unconsumed_logic_cut(p,a,end))goto hidden_logic;
            break;
        }else if(c=='\''||c=='"'){
            a++;while(a<end){
                if(p[a]==c){a++;break;}
                if(p[a]=='\\'&&a+1<end){
                    if(proof==MACRO_GAPS){
                        if(splice_after(p,a,end))goto hidden_cut;
                        /* Escape scanning also skips its second byte. */
                        if(p[a+1]=='\\'&&splice_after(p,a+1,end)){++a;goto hidden_cut;}
                    }else if(proof==LOGIC_PAIRS&&unconsumed_logic_cut(p,a,end))goto hidden_logic;
                    a+=2;
                }else a++;
            }
        }else if(!enabled){
            /* A block comment starting in skipped text can cover a
             * directive on a later line; tokens themselves are inert. */
            if(macro&&c=='\\'){
                const U32 next=splice_after(p,a,end);
                if(next&&possible_name_cut(p,a,next,end)){
                    if(certified==macro->declaration.count||macro->declaration.at[certified]!=a)
                        goto hard_macro_cut;
                    ++certified;
                }
            }
            if(macro&&macro->named&&a>=macro->body&&a<=check->last){
                /* In the same forward context walk, share maximal atom
                 * extents with the template reader. A prefixed quote
                 * stops at its quote for the hidden-cut checks above. */
                const PpAtom atom=pp_raw_atom(p,a,end);
                U32 next=atom.end;
                if(atom.kind==PP_ATOM_NAME&&next<end&&p[next]=='\\'){
                    const U32 slot=pp_macro_body_slot(p,a,atom.end,end,macro->names,macro->named,&next);
                    if(slot==PP_BAD_BODY_JOIN){a=atom.end;goto hard_macro_cut;}
                }
                a=next;
                continue;
            }
            if(proof==LOGIC_PAIRS){
                if(c=='\\'&&unconsumed_logic_cut(p,a,end))goto hidden_logic;
                if(logic_leader(c)&&a+1<end){
                    const U32 second=p[a+1];
                    if(second==c){a+=2;continue;}
                    if(second=='\\'){
                        const U32 joined=joined_logic_end(p,a,end,files[q->file].n,c);
                        if(joined){a=joined;continue;}
                    }
                }
            }
            a++;
        }else if(dec(c)){
            /* Do not expand a substring of a preprocessor number. */
            a++;
            while(a<end&&pp_number_tail(p[a-1],p[a]))a++;
        }else if(c=='&'||c=='|'){
            /* Only a single & or | can absorb the start of an
             * operator replacement. Scan a run once, left-to-right. */
            if(a+1<end&&pp_operator_tail(c,p[a+1]))a+=2;
            else single_end=++a;
        }else if(ident(c)){
            U32 id=a++;
            while(a<end&&(ident(p[a])||dec(p[a])))a++;
            const char *why=pp_va_error(pp_va_word(p+id,a-id));
            if(why){error(q->file,id,why);break;}
            int ix=by_name(p+id,a-id);
            if(ix>=0){
                const U8 right=a<end?p[a]:0;
                /* An original double-quote prefix is part of the token,
                 * even when a same-name macro is empty. Preserve it for
                 * the bounded C consumer, without changing single quotes.
                 * LOWER-BOUND.md, Direct ordinary string arguments. */
                if(right=='"'&&literal_prefix(p+id,a-id,right))continue;
                const Replacement *r=&macros[ix].replacement;
                static const U8 gap=' ';
                const U8 *text=pp_spelling(r);
                U32 length=pp_spelling_size(r);
                if(length&PP_SPECIAL){
                    const Replacement *callee=r;
                    if(pp_is_alias(r)){
                        const int quote=right=='\''||right=='"';
                        /* An original literal's prefix was never a standalone
                         * name. An emitted name must not become such a prefix. */
                        if(right=='\''&&literal_prefix(p+id,a-id,right))continue;
                        const AliasToken t=pp_alias_token(r);
                        switch(t.kind){
                        case ALIAS_NUMBER:
                            text=t.text;length=t.length;
                            goto scalar_object;
                        case ALIAS_OPERATOR:
                            text=t.text;length=t.length;
                            goto operator_object;
                        case ALIAS_UNBOUND:
                        case ALIAS_CYCLE:
                            put(p+base,id-base,q->file,base,1);
                            put(t.text,t.length,q->file,id,0);
                            if(quote&&literal_prefix(t.text,t.length,right))put(&gap,1,q->file,id,0);
                            base=a;
                            continue;
                        case ALIAS_FUNCTION:
                            callee=t.replacement;
                            goto function_object;
                        case ALIAS_COMPOUND:
                            callee=t.replacement;
                            goto compound_object;
                        case ALIAS_QUOTED:
                            callee=t.replacement;
                            goto quoted_object;
                        }
                    }
                    if(pp_is_operator(r)){
                        if(right=='\''&&literal_prefix(p+id,a-id,right))continue;
                        length=pp_operator_length(r);
                        goto operator_object;
                    }
                    if(pp_is_quoted(r)){
                        if(right=='\''&&literal_prefix(p+id,a-id,right))continue;
                        goto quoted_object;
                    }
                    if(pp_is_compound(r)){
                        if(pp_compound_source_length(r)&&right=='\''&&literal_prefix(p+id,a-id,right))continue;
                        goto compound_object;
                    }
function_object: {
                        U32 open;
                        const int invocation=pp_macro_open(p,a,end,files[q->file].n,&open);
                        if(!invocation){
                            if(callee==r)continue;
                            error(q->file,id,"object alias to a function macro requires a call in the same token cursor");
                            break;
                        }
                        if(invocation<0){error(q->file,id,"multiline function macro invocation is unsupported");break;}
                        put(p+base,id-base,q->file,base,1);
                        if(id>line_start&&!horizontal(p[id-1]))put(&gap,1,q->file,id,0);
                        if(err||!pp_macro_expand(callee,p,open,end,files[q->file].n,q->file,id,&a))break;
                        if(a<end&&!horizontal(p[a]))put(&gap,1,q->file,id,0);
                        base=a;
                        continue;
                    }
compound_object:
                    /* Both compound shapes have a fenced outer edge:
                     * parentheses, or a quote tail and name/quote head.
                     * The source stream supplies any separator inside. */
                    put(p+base,id-base,q->file,base,1);
                    if(!pp_compound_emit(callee,q->file,id))break;
                    base=a;
                    continue;
quoted_object:
                    /* An adjacent identifier on the left would have been
                     * part of this name. Unlike numbers, quotes do not
                     * need a separator next to '.' or exponent signs. */
                    put(p+base,id-base,q->file,base,1);
                    put(callee->bytes,pp_quoted_length(callee),q->file,id,0);
                    base=a;
                    continue;
operator_object: {
                        const U32 lead=text[0];
                        const int left=single_end==id&&p[id-1]==lead;
                        const int right=length==1&&a<end&&pp_operator_tail(lead,p[a]);
                        put(p+base,id-base,q->file,base,1);
                        U8 *out=append(length+left+right,q->file,id,0);
                        if(!out)break;
                        if(left)*out++=' ';
                        *out++=(U8)lead;
                        if(length==2)*out=text[1];
                        else if(right)*out=' ';
                        base=a;
                        continue;
                    }
                }
scalar_object:
                put(p+base,id-base,q->file,base,1);
                /* Preserve preprocessing token separation at the replacement
                 * boundaries (no token-pasting extension). */
                if(!length){
                    if(id>line_start&&a<end&&!horizontal(p[id-1])&&!horizontal(p[a]))
                        put(&gap,1,q->file,id,0);
                }else{
                    const U8 last=text[length-1];
                    if(id&&p[id-1]=='.')put(&gap,1,q->file,id,0);
                    put(text,length,q->file,id,0);
                    if(a<end&&(p[a]=='.'||((p[a]=='+'||p[a]=='-')&&
                       (last=='e'||last=='E'||last=='p'||last=='P'))))
                        put(&gap,1,q->file,id,0);
                }
                base=a;
            }
        }else a++;
    }
    if(enabled)put(p+base,end-base,q->file,base,1);
    return;
hidden_cut:
    error(q->file,a,"function macro line splicing must stay outside quoted tokens and comments");
    return;
hidden_logic:
    error(q->file,a,conditional_gap);
    return;
hard_macro_cut:
    error(q->file,a,macro_gap);
}
static void check_macro_cuts(Frame *q,const U8 *p,U32 a,U32 end,U32 open,U32 last){
    PpMacroCutProof macro;
    pp_macro_cut_proof(p,open,end,&macro);
    const CutCheck check={.mode=MACRO_GAPS,.macro=&macro,.last=last};
    plain_line(q,p,a,a,end,0,&check);
}
typedef struct { U32 end,cut; } Line;
typedef struct { U32 sharp,name,args,scan; } Directive;
typedef struct { int macro; U32 last; } Candidates;
static Line framed_line(const U8 *p,U32 start,U32 n,Line line,U32 *bad,Candidates *maybe){
    for(U32 cut=line.cut;cut!=line.end;){
        const U32 next=line.end+1;
        /* A raw shape only permits further framing. The condition or
         * signature's contextual proof still needs this exact cut. */
        if(bad&&(next==n||(!horizontal(p[next])&&
                         (cut==start||!horizontal(p[cut-1]))))){
            if(maybe&&cut>start&&(maybe->macro?
                    possible_name_cut(p,cut,next,n):possible_logic_cut(p,cut,next,n)))maybe->last=cut;
            else {
                *bad=cut;
                return line;
            }
        }
        start=next;
        line.end=physical_end(p,start,n);
        cut=line_cut(p,start,line.end,n);
    }
    return line;
}
static inline Directive directive(Frame*q,const U8*p,U32 a,U32 end,int unspliced){
    Directive miss={end,end,end,a};
    if(q->comment)return miss;
    U32 sharp=space(p,a,end);
    while(sharp<end&&p[sharp]!='#'){
        if(!unspliced||!block_comment(p,sharp,end))return miss;
        const U32 next=comment_end(p,sharp,end);
        if(!next){
            /* The remainder is all comment. Preserve the raw bytes
             * and the same open-comment state without walking it twice. */
            q->comment=1;miss.scan=end;return miss;
        }
        /* Phase-3 leading trivia is not the first preprocessing token.
         * Retain its physical origin if this is not a directive, but
         * do not send its payload through the token walk a second time. */
        miss.scan=sharp=space(p,next,end);
    }
    if(sharp==end)return miss;
    U32 name=space(p,sharp+1,end);
    if(unspliced&&block_comment(p,name,end)){
        const U32 first=closed_comment_tail(p,name,end);
        if(first<end&&ident(p[first])){
            /* Completed phase-3 trivia cannot join or be part of the
             * name. The inactive scanner can start at the real token
             * too, with the original physical diagnostic coordinates. */
            name=miss.scan=first;
        }
    }
    U32 args=name;
    while(args<end&&(ident(p[args])||dec(p[args])))++args;
    return (Directive){sharp,name,args,miss.scan};
}
static int check_splices(const U8 *p,U32 n,U32 last,U32 file){
    /* Before any include request, check the affected prefix once.
     * Reuse the inactive lexical traversal, not the expression parser. */
    Frame probe={.file=(U8)file};
    for(U32 a=0;a<=last;){
        U32 bad=n,open=n;
        const U32 first=physical_end(p,a,n);
        const Line head={first,line_cut(p,a,first,n)};
        int macro=0,conditional=0;
        if(head.cut!=first){
            /* Keep the preflight's existing phase-2 admissions. */
            const Directive d=directive(&probe,p,a,first,0);
            if(d.args<=head.cut&&token(p,d.name,d.args,"define")){
                /* The directive, name and immediate '(' are contiguous.
                 * The existing template parser handles everything after it. */
                const U32 name=space(p,d.args,head.cut);
                open=name_end(p,name,head.cut);
                macro=open>name&&open<head.cut&&p[open]=='(';
            }
            conditional=d.args<=head.cut&&(token(p,d.name,d.args,"if")||token(p,d.name,d.args,"elif"));
            if(!macro&&!conditional){
                error(file,head.cut,"line splicing is supported only in #if or #elif expressions");return 0;
            }
        }
        Candidates maybe={.macro=macro,.last=n};
        const Line l=framed_line(p,a,n,head,&bad,macro||conditional?&maybe:0);
        const int seen=maybe.last!=n;
        if(bad!=n&&!macro&&!seen){error(file,bad,conditional_gap);return 0;}
        if(!macro&&!seen&&l.end>last)break; /* no later line needs the comment state */
        /* Include a stopped line's newline for the old hidden macro cut
         * check. Check candidates in order before running any directive. */
        const U32 checked_end=l.end+(bad!=n&&l.end<n);
        if(macro&&seen)check_macro_cuts(&probe,p,a,checked_end,open,maybe.last);
        else {
            const CutCheck check={.mode=macro?MACRO_GAPS:seen?LOGIC_PAIRS:NO_CUT_PROOF};
            plain_line(&probe,p,a,a,checked_end,0,check.mode?&check:0);
        }
        if(err)return 0;
        if(bad!=n){
            error(file,bad,macro?macro_gap:conditional_gap);return 0;
        }
        a=l.end+(l.end<n);
    }
    return 1;
}
static int elif_group(Frame*q,const U8*p,U32 start,U32 a,U32 end,U32 at){
    const U32 d=q->groups,s=q->skip;
    if(!d){error(q->file,at,"#elif has no matching conditional");return 0;}
    U8 bit;const U8 *flag=group_flag(q,d-1u,&bit);
    if(*flag&bit){error(q->file,at,"#elif after #else");return 0;}
    if(s==d){
        /* This is the first inactive level and no earlier arm won. */
        if(!condition(q,p,a,end))return 0;
        q->skip=0;
        return 1;
    }
    if(!s)q->skip=(U8)(d|SKIP_TAKEN);
    /* A skipped test still belongs to the raw/comment traversal, but
     * neither its tokens nor macro expansions need interpretation. */
    plain_line(q,p,start,start,end,0,0);
    return !s;
}
static U32 advance(void){
    static const U8 newline='\n';
    status=PP_READY;
    while(nf&&status==PP_READY&&!err){
        Frame *q=f+nf-1;File *s=files+q->file;
        const U8 *p=raw+s->start;
        if(q->pos>=s->n){
            if(q->comment){error(q->file,s->n,"unterminated block comment in source file");break;}
            if(q->groups){error(q->file,s->n,"unterminated preprocessing conditional");break;}
            /* An inserted file needs a token separator before its includer
             * resumes. The root is already delimited by the lexer sentinel. */
            if(nf>1&&s->n&&p[s->n-1]!='\n')put(&newline,1,q->file,s->n,0);
            --nf;continue;
        }
        /* No directives, substitutions, or multiline comment state.
         * A single literal span coalesces exactly like the individual
         * lines. Keep the detailed path if the fit check fails, because
         * the first overflowing line determines the diagnostic. */
        if(!q->pos&&!s->structured&&!nmac&&s->n<=CAP-nout){
            put(p,s->n,q->file,0,1);
            q->pos=s->n;
            continue;
        }
        const U32 a=q->pos,first=physical_end(p,a,s->n);
        const U32 end=(s->structured&SPLICED)?
            framed_line(p,a,s->n,(Line){first,line_cut(p,a,first,s->n)},0,0).end:first;
        q->pos=end+(end<s->n);
        const Directive d=directive(q,p,a,first,end==first);
        if(d.sharp<first){
            const U32 sharp=d.sharp,ci=d.name;
            U32 x=d.args;
            const int enabled=!q->skip;
            const enum Predicate predicate=token(p,ci,x,"ifdef")?TEST_DEFINED:
                token(p,ci,x,"ifndef")?TEST_UNDEFINED:token(p,ci,x,"if")?TEST_EXPRESSION:NO_PREDICATE;
            if(predicate!=NO_PREDICATE){
                open_group(q,p,x,end,sharp,predicate);
                if(enabled)put(&newline,1,q->file,sharp,0);
                else plain_line(q,p,a,d.scan,end,0,0);
            }else if(token(p,ci,x,"endif")){
                if(close_group(q,p,x,end,sharp))put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"else")){
                if(alternate_group(q,p,x,end,sharp))put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"elif")){
                if(elif_group(q,p,d.scan,x,end,sharp))put(&newline,1,q->file,sharp,0);
            }else if(!enabled){
                /* Other conditional transitions cannot be ignored:
                 * they may select a different arm. Nonconditional
                 * directives do not run at all. */
                if(token(p,ci,x,"elifdef")||token(p,ci,x,"elifndef"))
                    error(q->file,ci,"unsupported preprocessing directive");
                else plain_line(q,p,a,d.scan,end,0,0);
            }else if(token(p,ci,x,"include")){
                put(&newline,1,q->file,sharp,0);
                if(!err)include_file(p,x,end,q->file,sharp);
            }else if(token(p,ci,x,"define")){
                define_macro(p,x,end,q,p,end!=first);put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"undef")){
                undef_macro(p,x,end,q->file);put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"pragma")){
                x=space(p,x,end);U32 w=x;while(x<end&&ident(p[x]))x++;
                if(!token(p,w,x,"once")||!is_end(p,x,end))error(q->file,w,"only #pragma once is supported");
                else{s->once=1;put(&newline,1,q->file,sharp,0);}
            }else error(q->file,ci,"unsupported preprocessing directive");
        }else{
            const int enabled=!q->skip;
            plain_line(q,p,a,d.scan,end,enabled,0);
            if(enabled&&end<s->n)put(p+end,1,q->file,end,1);
        }
    }
    return err?PP_ERROR:status;
}
U8 *pp_root(void){return needed;}
U32 pp_begin(U32 n){
    pp_macro_reset();
    nfile=nraw=nf=ns=nout=nmac=0;err=0;diag_file=NO_FILE;diag_off=0;
    user_prefix_length=include_retry.length=0;
    status=PP_NEED;
    if(!n||n>=PP_PATH_CAP){error(NO_FILE,0,"bad root source name");return status;}
    for(U32 i=0;i<n;i++)if(needed[i]=='/'||needed[i]<32||needed[i]==127){
        error(NO_FILE,0,"root source name must be one leaf");return status;
    }
    if(token(needed,0,n,".")||token(needed,0,n,"..")){
        error(NO_FILE,0,"bad root source name");return status;
    }
    needed[n]=0;return status;
}
int pp_set_user_include(U32 n){
    /* The owner stages the directory before the first raw file; only its
     * checked bytes survive when the root overwrites that scratch. */
    if(status==PP_NEED&&!nfile&&!user_prefix_length&&n&&n<PP_PATH_CAP&&
       (n!=1||raw[0]!='-')){
        U32 seg=0;
        for(U32 i=0;i<n;i++){
            if(raw[i]=='/'&&path_segment(raw,seg,i))seg=i+1;
            else if(!path_byte(raw[i]))goto invalid;
        }
        if(path_segment(raw,seg,n)){
            copy(user_prefix,raw,n);user_prefix[n]='/';user_prefix_length=n+1;
            return 1;
        }
    }
invalid:
    error(NO_FILE,0,"-I requires one nonempty project-relative include directory");
    return 0;
}
U32 pp_miss(void){
    if(status!=PP_NEED||!nfile||!user_prefix_length){
        error(diag_file,diag_off,"no configured include request to miss");return status;
    }
    const IncludeRetry miss=include_retry;
    include_retry.length=0;
    if(!miss.length){error(miss.file,miss.site,"included file was not found");return status;}
    status=PP_READY;
    if(miss.cached){
        const U8 *name=files[miss.cached-1].name;
        copy(needed,name,slen(name)+1);
        frame(miss.cached-1,miss.file,miss.site);
    }
    else include_request(user_prefix,user_prefix_length,miss.file,miss.from,miss.length,miss.site,0);
    return status==PP_READY?advance():status;
}
/* A driver-supplied NAME=INTEGER is the same macro as a source define.
 * Accept it only before the root file is handed to the state machine. */
int pp_define(const char *definition,U32 n){
    U8 input[MAC_NAME+PP_MACRO_TEXT];
    if(status!=PP_NEED||nfile||!n||n>=sizeof input){
        error(NO_FILE,0,"invalid command-line integer macro");return 0;
    }
    U32 equals=n;
    for(U32 i=0;i<n;i++){
        U8 c=(U8)definition[i];
        if(c=='='&&equals==n)equals=i;
        else if(!ident(c)&&!dec(c)){error(NO_FILE,0,"invalid command-line integer macro");return 0;}
        input[i]=c;
    }
    if(equals==n){
        if(n+2>sizeof input){error(NO_FILE,0,"invalid command-line integer macro");return 0;}
        input[n++]=' ';input[n++]='1';
    }else input[equals]=' ';
    define_macro(input,0,n,0,(const U8*)definition,0);
    return !err;
}
int pp_undef(const char *name,U32 n){
    const U8 *p=(const U8*)name;
    if(status!=PP_NEED||nfile||!n||n>=MAC_NAME||name_end(p,0,n)!=n){
        error(NO_FILE,0,"invalid command-line macro name for -U");return 0;
    }
    const char *why=pp_va_error(pp_va_word(p,n));
    if(why){error(NO_FILE,0,why);return 0;}
    if(token(p,0,n,"defined")){error(NO_FILE,0,"defined cannot be a macro name");return 0;}
    forget_macro(p,n);
    return 1;
}
const char *pp_needed(void){return (const char*)needed;}
U8 *pp_dst(void){return raw+nraw;}
U32 pp_limit(void){U32 left=RAW-nraw;return left>CAP?CAP:left;}
/* C17 5.2.1.1: a question pair alone has no phase-1 meaning.
 * This raw guard recognizes but does not translate the nine trigraphs. */
static inline int trigraph_tail(U32 c){
    switch(c){
    case '=':case '/':case '\'':case '(':case ')':
    case '!':case '<':case '>':case '-':return 1;
    default:return 0;
    }
}
U32 pp_feed(U32 n){
    if(status!=PP_NEED||n>pp_limit()||nfile==FILES){
        error(diag_file,diag_off,"source file or combined include bytes exceed limit");return status;
    }
    if(user_prefix_length)include_retry.length=0;
    U32 file=nfile++;
    File*s=files+file;
    copy(s->name,needed,slen(needed)+1);s->start=nraw;s->n=n;s->once=0;nraw+=n;
    const U8*p=raw+s->start;
    int structured=0;
    U32 last_splice=n;
    for(U32 i=0;i<n;i++){
        const U32 c=p[i];
        if(!c||c>=128){error(file,i,"source must be non-NUL ASCII");return status;}
        if(c=='\r'&&(i+1==n||p[i+1]!='\n')){
            error(file,i,"only LF or CRLF source lines are supported");return status;
        }
        if(c=='\\'){
            U32 j=i+1;while(j<n&&horizontal(p[j]))++j;
            if(j<n&&p[j]=='\n'){
                if(!splice_after(p,i,n)){
                    error(file,i,"line splicing with trailing whitespace is not supported");return status;
                }
                last_splice=i;
            }
        }
        /* Here n>0. Bound the existing i+1 by the last index, so
         * the suffix load needs no second loop induction variable. */
        if(c=='?'&&i+1<n-1&&p[i+1]=='?'&&trigraph_tail(p[i+2])){
            error(file,i,"trigraph sequences are not supported");return status;
        }
        /* The next byte is needed only after a slash. False positives in
         * quotes/comments are fine; a missing opening pair is not. */
        /* Possible reserved macro tokens must reach the active scanner. */
        if(c=='#'||(c=='/'&&i+1<n&&p[i+1]=='*')||
           (c=='_'&&i+9<n&&p[i+1]=='_'&&p[i+2]=='V'&&p[i+3]=='A'))structured=STRUCTURED;
    }
    if(last_splice<n){
        if(!check_splices(p,n,last_splice,file))return status;
        structured|=SPLICED;
    }
    s->structured=structured;
    frame(file,diag_file,diag_off);
    return status==PP_ERROR?status:advance();
}
U32 pp_size(void){return nout;}
U32 pp_deps(void){return nfile;}
const char *pp_dep(U32 i){return i<nfile?(const char*)files[i].name:0;}
const char *pp_error(void){return err;}
void pp_locate(U32 at){
    diag_file=nfile?0:NO_FILE;diag_off=nfile?files[0].n:0;
    for(U32 i=0;i<ns;i++){
        const Span*s=spans+i;
        if(at>=s->lo&&at<s->hi){diag_file=s->file;diag_off=s->off+(s->literal?at-s->lo:0);break;}
    }
}
const char *pp_file(void){return diag_file<nfile?(const char*)files[diag_file].name:0;}
U32 pp_line(void){
    U32 line=1;
    if(diag_file<nfile){
        const File*s=files+diag_file;
        for(U32 i=0;i<diag_off&&i<s->n;i++)if(raw[s->start+i]=='\n')line++;
    }
    return line;
}
U32 pp_col(void){
    U32 col=1;
    if(diag_file<nfile){
        const File*s=files+diag_file;
        U32 at=diag_off<s->n?diag_off:s->n;
        while(at&&raw[s->start+at-1]!='\n'){col++;at--;}
    }
    return col;
}
