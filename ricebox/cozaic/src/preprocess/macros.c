/* Argument prescan and replacement rescan over token references.
 * Ordinary uses consume expanded tokens; # and ## see unexpanded tokens. */
#include "macros.h"
enum { NAMED_PARAMS=PP_NAMED_PARAMS, ARG_SLOTS=NAMED_PARAMS+1, COMPACT_BODY_TOKENS=160,
       BODY_TOKENS=COZAIC_WIDE_HOST?1024:COMPACT_BODY_TOKENS,
       PLAN_TOKENS=COZAIC_PLAN_TOKENS, TAPE_TOKENS=COZAIC_MACRO_TOKENS, EXP_DEPTH=32, RESCAN_DEPTH=1024 };
enum Kind {
    IDENTIFIER=PP_ATOM_NAME, NUMBER=PP_ATOM_NUMBER, LITERAL=PP_ATOM_QUOTE,
    PUNCT=PP_ATOM_PUNCT, STRINGIFIED=PP_ATOM_BAD_NAME+1, FREE_HEAD, FREE_END
};
/* NO_LOOKUP belongs to this token when it encounters a disabled macro.
 * A real paste creates a fresh token and drops the flag. */
enum Flag { VERBATIM=1, NO_LOOKUP=2, SPACE=4, PASTE_LEFT=8, PASTE_RIGHT=16, JOINED=32 };

typedef struct Quote Quote;
typedef MacroToken Token;
typedef struct {
    union {
        const U8 *text;
        struct { uint16_t previous,next; } free;
    };
    U32 length;
    U8 kind,param,flags,argument_lo;
} Plan;
typedef MacroTokenLink Node;
typedef struct { U32 head,tail; } List;
typedef struct { U32 head; U8 trailing; } Expanded;
typedef struct { U32 head; U8 leading,trailing; uint16_t operands; } Paste;
/* A cursor with both source and body replays a validated replacement
 * extent. An ordinary source cursor has no body; a Plan cursor no source. */
typedef struct {
    const Replacement *body;
    const Expanded *expanded;
    Quote *quotes;
    const Paste *pastes;
    const U8 *source;
    U32 pos,end,node,origin;
    U8 pads,after_arg,multiline;
} Cursor;
typedef struct { List raw; } Argument;
struct Quote { U32 raw; const U8 *text; U32 length; };
typedef struct Input {
    Cursor cursor;
    struct Input *parent;
    U32 level;
    unsigned short slot;
} Input;
typedef struct {
    Input *top;
    U32 disabled[PP_MACRO_CAP/32];
    U32 words;
    U8 pads;
} Stream;
typedef struct { List tape; Token last; U32 count; U8 final,pads,alias_head,padded; } Sink;
typedef struct { U8 *p; U32 room; } Writer;
typedef struct { const U8 *text; U32 length; } Formal;
enum PragmaPart { NO_PRAGMA, PRAGMA_OPEN, PRAGMA_LITERAL, PRAGMA_CLOSE };
typedef struct {
    U32 file,bad,end,pragma_at,pragma_length;
    const char *reason;
    const U8 *pragma_text;
    int condition;
    enum PragmaPart pragma;
} Context;
typedef struct { U32 all,complex; } Depth;

static Plan plans[PLAN_TOKENS];
static U32 nplans,live_plans,first_free;
enum { FREE_WORDS=(BODY_TOKENS+63)/64 };
static uint16_t free_heads[BODY_TOKENS];
static uint64_t free_sizes[FREE_WORDS];
#define macro_tape (cozaic_scratch.macros.tape)
static U32 ntape;
#define generated_bytes (cozaic_scratch.macros.generated)
static U32 ngenerated;

_Static_assert(ARG_SLOTS<=128&&PLAN_TOKENS<=65535&&PP_MACRO_CAP%32==0,
               "fixed template and active-set representation");
_Static_assert(sizeof(Token)<=2*sizeof(void*)+8&&sizeof(Plan)==sizeof(void*)+8,
               "argument uses occupy existing plan bytes");

/* Definitions stay fixed during one expansion and its argument prescans. */
static void stream_start(Stream *s,Input *input,U32 live_macros){
    s->top=input;
    s->pads=0;
    s->words=(live_macros+31u)/32u;
    HOST_FILL(s->disabled,0,s->words*sizeof *s->disabled);
}

/* A boundary can select a gap, or release a selected no-gap.
 * The selected gap is absorbing. The two other outputs XOR with
 * their input states to encode the identity map by zero. */
enum { NO_PAD, NO_GAP, GAP, PAD_FENCE=4 };
static U8 pad(U8 gap){return gap?GAP:NO_GAP;}
static U8 apply_pad(U8 map,U8 state){
    return state==GAP?GAP:state^((map>>(2u*state))&3u);
}
static U8 then_pad(U8 a,U8 b){
    if(!a)return b;
    if(!b)return a;
    return apply_pad(b,apply_pad(a,NO_PAD))|
           ((apply_pad(b,apply_pad(a,NO_GAP))^NO_GAP)<<2);
}

static void fail(Context *c,U32 at,const char *why){
    if(!c->reason){c->bad=at;c->reason=why;}
}
static int equal(const U8 *a,const U8 *b,U32 n){
    for(U32 i=0;i<n;i++)if(a[i]!=b[i])return 0;
    return 1;
}
static inline int formal_matches(Formal name,const U8 *text,U32 n){
    return pp_same_name(name.text,name.length,text,n);
}
static int punct(Token t,U32 p){return t.kind==PUNCT&&t.length==1&&t.text[0]==p;}
static int ellipsis(Token t){
    return t.kind==PUNCT&&t.length==3&&t.text[0]=='.'&&t.text[1]=='.'&&t.text[2]=='.';
}
static U32 named_count(const Replacement *f){return f->named;}
static int variadic(const Replacement *f){return (f->flags&PP_VARIADIC)!=0;}
static U32 argument_slots(const Replacement *f){return named_count(f)+variadic(f);}
static int raw_token(Context *c,const U8*p,U32*pos,U32 end,Token*out){
    const U32 start=*pos;
    const U32 a=pp_trivia_end(p,start,end);
    if(a==end){*pos=end;return 0;}
    if(block_comment(p,a,end)){fail(c,a,"unterminated comment in macro tokens");return 0;}
    const PpAtom atom=pp_raw_atom(p,a,end);
    if(atom.kind==PP_ATOM_BAD_NAME){fail(c,a,"invalid extended identifier");return 0;}
    const U32 stop=atom.kind==PP_ATOM_QUOTE?quoted_end(p,atom.end,end):atom.end;
    if(!stop){
        fail(c,a,c->condition&&p[atom.end]=='\''?"unterminated conditional character constant":
                                                "unterminated literal in macro tokens");
        return 0;
    }
    *pos=stop;
    *out=(Token){.text=p+a,.length=stop-a,.origin=a,.kind=(U8)atom.kind,
                 .flags=VERBATIM|(a!=start?SPACE:0)};
    return 1;
}
static int paste_operator(Token t){
    return t.kind==PUNCT&&((t.length==2&&t.text[0]=='#')||
                           (t.length==4&&t.text[0]=='%'&&t.text[1]==':'));
}
/* The planned prefix already passed the ordinary lexer. Finish its
 * validation without admitting a name or a paste operator. A borrowed
 * extent needs no parameters, lookup, paste plan or independent arena. */
static int long_literal_tail(const U8 *p,U32 at,U32 end,U32 count){
    Context c={0};
    Token t;
    while(raw_token(&c,p,&at,end,&t)){
        if(t.kind==IDENTIFIER||paste_operator(t))return 0;
        ++count;
    }
    return !c.reason&&count>COMPACT_BODY_TOKENS;
}
int pp_macro_same(const Replacement *r,const U8 *p,U32 n,int function_like){
    if(((r->flags&PP_FUNCTION)!=0)!=function_like)return 0;
    if(r->definition==p&&r->length==n)return 1;
    Context c={0};
    U32 a=0,b=0;
    Token x,y;
    int signature=function_like,first=1;
    while(raw_token(&c,p,&a,n,&x)){
        if(!raw_token(&c,r->definition,&b,r->length,&y)||
           x.length!=y.length||!equal(x.text,y.text,x.length)||
           (!signature&&!first&&(x.flags&SPACE)!=(y.flags&SPACE)))return 0;
        first=0;
        if(signature&&punct(x,')')){signature=0;first=1;}
    }
    return !c.reason&&!raw_token(&c,r->definition,&b,r->length,&y)&&!c.reason;
}
/* A pack is __VA_ARGS__, or by GNU's older form the name before '...'. */
static int read_signature(Context *c,const U8*p,U32 *cursor,U32 end,
                          Formal *params,Formal *pack,Replacement *f){
    U32 a=*cursor+1,named=0;
    int variadic_mode=0;
    Token t;
    if(!raw_token(c,p,&a,end,&t)){
        fail(c,a,"expected ')' after function macro parameters");return 0;
    }
    if(!punct(t,')'))for(;;){
        if(ellipsis(t)){
            if(!raw_token(c,p,&a,end,&t)){
                fail(c,a,"expected ')' after variadic macro ellipsis");return 0;
            }
            if(!punct(t,')')){
                fail(c,t.origin,"expected ')' after variadic macro ellipsis");return 0;
            }
            variadic_mode=PP_VARIADIC;break;
        }
        if(named==NAMED_PARAMS){
            fail(c,t.origin,"function macro admits at most 127 named parameters");return 0;
        }
        if(t.kind!=IDENTIFIER){
            fail(c,t.origin,"expected function macro parameter name");return 0;
        }
        const char *why=pp_va_error(pp_va_word(t.text,t.length));
        if(why){fail(c,t.origin,why);return 0;}
        for(U32 i=0;i<named;i++)if(formal_matches(params[i],t.text,t.length)){
            fail(c,t.origin,"duplicate function macro parameter");return 0;
        }
        const Formal name={t.text,t.length};
        if(!raw_token(c,p,&a,end,&t)){
            fail(c,a,"expected ')' after function macro parameters");return 0;
        }
        if(ellipsis(t)){*pack=name;continue;}
        params[named++]=name;
        if(punct(t,')'))break;
        if(!punct(t,',')){
            fail(c,t.origin,"expected ',' or ')' after function macro parameter");return 0;
        }
        if(!raw_token(c,p,&a,end,&t)){
            fail(c,a,"expected function macro parameter name");return 0;
        }
    }
    f->named=(U8)named;f->flags=PP_FUNCTION|variadic_mode;
    *cursor=a;
    return 1;
}
static void clear_free_ranges(void){
    first_free=PLAN_TOKENS;
    for(U32 i=0;i<FREE_WORDS;i++)free_sizes[i]=0;
}
void pp_macro_reset(void){nplans=live_plans=0;clear_free_ranges();}

/* Cache only plans built from the target's immutable literals, before any
 * user option or source. Later edits/compaction always use the private copy
 * in plans. A larger future target can still use the ordinary planner. */
static Plan target_plans[64];
static U32 target_count;
int pp_macro_save_target(void){
    if(live_plans!=nplans||nplans>sizeof target_plans/sizeof *target_plans)return 0;
    target_count=nplans;
    HOST_COPY(target_plans,plans,nplans*sizeof *plans);
    return 1;
}
int pp_macro_restore_target(void){
    if(!target_count)return 0;
    HOST_COPY(plans,target_plans,target_count*sizeof *plans);
    nplans=live_plans=target_count;
    clear_free_ranges();
    return 1;
}
/* Adjacent free ranges coalesce. Their two boundary rows carry the size;
 * only the head is linked in its size class (saturated at BODY_TOKENS).
 * Links are offset + 1, and the bitset identifies initialized heads. */
static U32 size_class(U32 length){return (length<BODY_TOKENS?length:BODY_TOKENS)-1u;}
static uint64_t size_bit(U32 bin){return UINT64_C(1)<<(bin&63u);}
static void unlink_free(U32 start){
    const Plan *p=plans+start;
    const uint16_t previous=p->free.previous,next=p->free.next;
    if(previous)plans[previous-1u].free.next=next;
    else{
        const U32 bin=size_class(p->length);
        free_heads[bin]=next;
        if(!next)free_sizes[bin>>6]&=~size_bit(bin);
    }
    if(next)plans[next-1u].free.previous=previous;
}
static void link_free(U32 start,U32 length){
    const U32 bin=size_class(length);
    uint64_t *const bits=free_sizes+(bin>>6);
    const uint64_t bit=size_bit(bin);
    const uint16_t next=(*bits&bit)?free_heads[bin]:0;
    plans[start]=(Plan){.free={.next=next},.length=length,.kind=FREE_HEAD};
    if(length>1u)plans[start+length-1u]=(Plan){.length=length,.kind=FREE_END};
    if(next)plans[next-1u].free.previous=(uint16_t)(start+1u);
    free_heads[bin]=(uint16_t)(start+1u);
    *bits|=bit;
    if(start<first_free)first_free=start;
}
void pp_macro_forget(U32 first,U32 count){
    if(!count)return;
    live_plans-=count;
    U32 end=first+count;
    if(first){
        const Plan *left=plans+first-1u;
        if(left->kind==FREE_END||(left->kind==FREE_HEAD&&left->length==1u)){
            first-=left->length;
            unlink_free(first);
        }
    }
    if(end<nplans&&plans[end].kind==FREE_HEAD){
        const U32 right=end;
        end+=plans[right].length;
        unlink_free(right);
    }
    if(end==nplans)nplans=first;
    else link_free(first,end-first);
}
static U32 reuse_plan_range(U32 count){
    const U32 bin=count-1u;
    U32 word=bin>>6;
    uint64_t fits=free_sizes[word]&(~UINT64_C(0)<<(bin&63u));
    while(!fits&&++word<FREE_WORDS)fits=free_sizes[word];
    if(!fits)return PLAN_TOKENS;
    const U32 start=free_heads[(word<<6)+(U32)__builtin_ctzll(fits)]-1u;
    const U32 length=plans[start].length;
    unlink_free(start);
    if(count<length)link_free(start+count,length-count);
    return start;
}
static void pack_plans(void){
    uint16_t *const offsets=cozaic_scratch.plan_offsets;
    U32 i=first_free,out=i;
    while(i<nplans){
        if(plans[i].kind==FREE_HEAD)i+=plans[i].length;
        else{
            offsets[i]=(uint16_t)out;
            /* A survivor never moves right, so later reads are intact. */
            if(out!=i)plans[out]=plans[i];
            ++out;++i;
        }
    }
    pp_macro_rebase(first_free,offsets);
    nplans=out;
    clear_free_ranges();
}
static U32 reserve_plan(U32 count){
    if(count>PLAN_TOKENS-nplans){
        const U32 reused=reuse_plan_range(count);
        if(reused!=PLAN_TOKENS)return reused;
        pack_plans();
    }
    const U32 start=nplans;
    nplans+=count;
    return start;
}
enum { ARG_RAW=1, ARG_QUOTE=2, ARG_EXPAND=4, ARG_SHIFT=3, ARG_HI=0xc0 };
_Static_assert(!(ARG_HI&(SPACE|PASTE_LEFT|PASTE_RIGHT)),
               "use rows leave template gap and paste flags intact");
static U32 use_row(const Plan *plan){
    return plan->argument_lo|((U32)(plan->flags&ARG_HI)<<2);
}
static void classify_use(U8 *uses,const Plan *p){
    if(!p->param)return;
    uses[p->param-1u]|=p->kind==STRINGIFIED?ARG_QUOTE:
        p->flags&(PASTE_LEFT|PASTE_RIGHT)?ARG_RAW:ARG_EXPAND;
}
/* One live use requires at least one plan token. Store the ordered
 * (argument ordinal, demands) rows in that plan's existing spare bits.
 * Deleting or relocating the plan relocates these rows with it. */
static void seal_uses(Replacement *f,Plan *body,U8 *uses){
    const U32 slots=argument_slots(f);
    for(U32 i=0;i<slots;i++)if(uses[i]){
        const U32 row=(i<<ARG_SHIFT)|uses[i];
        Plan *const entry=body+f->uses++;
        entry->argument_lo=(U8)row;
        entry->flags|=(U8)(row>>2)&ARG_HI;
        uses[i]=f->uses;
    }
    if(f->uses)for(U32 i=0;i<f->count;i++)if(body[i].param)
        body[i].param=uses[body[i].param-1u];
}
/* Preserve the source layout of literal parenthesized replacements in
 * -E, including comments. The original compact integer forms are dense.
 * Both modes carry the same token plans into arguments and directives. */
static void literal_group(Replacement *r,const Plan *p){
    const U32 n=r->count;
    if(r->flags||n<4||p[0].text[0]!='('||p[n-1].text[0]!=')')return;
    if(p[1].length==1&&p[1].text[0]=='-'&&p[2].kind==NUMBER&&
       (n==4||(n==6&&p[3].length==1&&p[3].text[0]=='-'&&p[4].kind==NUMBER)))return;
    for(U32 i=0;i<n;i++)if(p[i].kind==IDENTIFIER)return;
    r->flags|=PP_LITERAL_GROUP;
}
const char *pp_macro_define(const U8 *p,U32 a,U32 end,Replacement *out,U32 *bad,
                           int function_like,int hosted){
    Replacement f={.definition=p+a,.length=end-a};
    Formal params[NAMED_PARAMS],pack={(const U8 *)"__VA_ARGS__",sizeof "__VA_ARGS__"-1u};
    const U32 first=a;
    Context c={0};
    Token t;
    if(function_like&&!read_signature(&c,p,&a,end,params,&pack,&f)){
        *bad=c.bad;return c.reason;
    }
    /* Normally build in the untouched tail. Near physical pressure,
     * stage one complete body to choose an extent after validation. */
    const U32 body_limit=hosted?BODY_TOKENS:COMPACT_BODY_TOKENS;
    const int staged=PLAN_TOKENS-nplans<body_limit;
    Plan trial[staged?body_limit:1u];
    Plan *const body=staged?trial:plans+nplans;
    const U32 slots=argument_slots(&f);
    U8 uses[slots?slots:1u];
    for(U32 i=0;i<slots;i++)uses[i]=0;
    U32 pending=0;
    int paste=0,literal=COZAIC_WIDE_HOST&&hosted&&!function_like;
    const U32 named=named_count(&f);
    while(raw_token(&c,p,&a,end,&t)){
        const U32 op=t.origin;
        const int digraph=t.kind==PUNCT&&t.text[0]=='%'&&t.length>=2&&t.text[1]==':';
        if(paste_operator(t)){
            if(!f.count||paste){fail(&c,op,"macro '##' requires an operand on each side");break;}
            body[f.count-1u].flags|=PASTE_LEFT;
            pending=op;paste=1;f.flags|=PP_PASTE;literal=0;
            continue;
        }
        const U8 before=f.count?(t.flags&SPACE):0;
        const int quote=function_like&&(punct(t,'#')||digraph);
        if(quote&&!raw_token(&c,p,&a,end,&t)){
            fail(&c,op,"macro '#' must precede a parameter");break;
        }
        const int full=f.count==body_limit||live_plans+f.count==PLAN_TOKENS;
        if(literal&&(full||f.count==COMPACT_BODY_TOKENS)&&t.kind!=IDENTIFIER&&
           long_literal_tail(p,a,end,f.count+1u)){
            /* Do not retire, publish or allocate a Plan row. The
             * whole normalized definition outlives the macro map. */
            *out=(Replacement){.definition=f.definition,.length=f.length,.flags=PP_LITERAL_EXTENT};
            return 0;
        }
        if(full){
            fail(&c,first,function_like?"function macro template capacity exceeded":
                                       "object macro template capacity exceeded");break;
        }
        U32 param=0;
        if(t.kind==IDENTIFIER){
            literal=0;
            const enum PpVa special=pp_va_word(t.text,t.length);
            if(variadic(&f)&&formal_matches(pack,t.text,t.length))param=argument_slots(&f);
            else if(special!=PP_NOT_VA){fail(&c,t.origin,pp_va_error(special));break;}
            else for(U32 i=0;i<named;i++)if(formal_matches(params[i],t.text,t.length)){
                param=i+1u;break;
            }
        }
        if(quote&&!param){fail(&c,op,"macro '#' must precede a parameter");break;}
        if(paste&&!quote&&variadic(&f)&&param==argument_slots(&f)){
            const Plan *left=body+f.count-1u;
            if(left->kind==PUNCT&&left->length==1&&left->text[0]==','){
                fail(&c,pending,"GNU comma-swallow token pasting is unsupported");break;
            }
        }
        if(f.count)classify_use(uses,body+f.count-1u);
        body[f.count]=(Plan){.text=t.text,.length=t.length,.kind=quote?STRINGIFIED:t.kind,
                             .param=(U8)param,.flags=before|(paste?PASTE_RIGHT:0)};
        paste=0;
        f.count++;
    }
    if(paste)fail(&c,pending,"macro '##' requires an operand on each side");
    if(c.reason){*bad=c.bad;return c.reason;}
    if(f.count)classify_use(uses,body+f.count-1u);
    if(slots)seal_uses(&f,body,uses);
    literal_group(&f,body);
    f.first=(uint16_t)reserve_plan(f.count);
    if(staged)for(U32 i=0;i<f.count;i++)plans[f.first+i]=body[i];
    live_plans+=f.count;
    *out=f;
    return 0;
}
static U32 push(Context *c,List *list,Token t){
    if(ntape==TAPE_TOKENS){fail(c,t.origin,"function macro token capacity exceeded");return 0;}
    U32 x=++ntape;
    macro_tape[x-1]=(Node){.tok=t};
    if(list->tail)macro_tape[list->tail-1].next=x;
    else list->head=x;
    list->tail=x;
    return x;
}
/* Only the ordinary source cursor can continue across a newline. Stop
 * at a directive boundary without consuming it. Directive operands and
 * prescanned arguments have their own finite token extents. */
static int read_source(Context *c,Cursor *r,Token *out){
    const U8 *p=r->source;
    const U32 start=r->pos,end=r->end;
    U32 a=start;
    int new_line=0;
    if(r->multiline){
        while(a<end){
            if(horizontal(p[a])){++a;continue;}
            if(p[a]=='\n'){++a;new_line=1;continue;}
            if(line_comment(p,a,end)){
                while(a<end&&p[a]!='\n')++a;
                continue;
            }
            if(block_comment(p,a,end)){
                const U32 stop=comment_end(p,a,end);
                if(!stop)break;
                a=stop;continue;
            }
            break;
        }
        if(new_line&&a<end&&((p[a]=='#'&&pp_punct_size(p,a,end)==1)||
           (p[a]=='%'&&pp_punct_size(p,a,end)==2&&p[a+1]==':')))return 0;
    }
    if(!raw_token(c,p,&a,end,out))return 0;
    if(out->origin!=start)out->flags|=SPACE;
    r->pos=a;
    return 1;
}
static Token planned(const Plan *p,Quote *quotes,U32 origin){
    if(p->kind==STRINGIFIED)return (Token){.quote=quotes+p->param-1,.origin=origin,
                                         .kind=STRINGIFIED,.flags=p->flags&SPACE};
    return (Token){.text=p->text,.length=p->length,.origin=origin,.kind=p->kind,.flags=p->flags&SPACE};
}
static int read(Context *c,Cursor *r,Token *out){
    if(r->source){
        const U32 start=r->pos;
        if(!read_source(c,r,out))return 0;
        if(COZAIC_WIDE_HOST&&r->body){
            /* Source of the spelling is not source of the origin.
             * Match a Plan token, including the discarded leading gap. */
            out->origin=r->origin;
            out->flags=start?out->flags&SPACE:0;
            out->pads=r->pads;r->pads=0;
        }
        return 1;
    }
    for(;;){
        if(r->node){
            const Node *n=macro_tape+r->node-1;
            *out=n->tok;
            r->node=n->next;
            out->pads=then_pad(r->pads,out->pads);
            r->pads=r->node?0:r->after_arg;
            return 1;
        }
        if(!r->body||r->pos==r->body->count)return 0;
        const Plan *p=plans+r->body->first+r->pos++;
        if(p->flags&PASTE_LEFT){
            const Paste *join=r->pastes++;
            r->pos+=join->operands-1;
            r->pads=then_pad(r->pads,join->leading);
            r->node=join->head;r->after_arg=join->trailing;
        }else if(p->param&&p->kind!=STRINGIFIED){
            const Expanded *arg=r->expanded+p->param-1;
            r->pads=then_pad(r->pads,pad(p->flags&SPACE));
            r->node=arg->head;r->after_arg=then_pad(arg->trailing,PAD_FENCE);
        }else {
            *out=planned(p,r->quotes,r->origin);
            out->pads=r->pads;r->pads=0;
            return 1;
        }
        if(!r->node)r->pads=then_pad(r->pads,r->after_arg);
    }
}
static void pop(Stream *s){
    Input *top=s->top;
    s->pads=then_pad(s->pads,top->cursor.pads);
    if(top->level){
        s->disabled[top->slot>>5]&=~(1u<<(top->slot&31u));
        s->pads=then_pad(s->pads,PAD_FENCE);
    }
    s->top=top->parent;
}
static int next(Context *c,Stream *s,U32 level,Token *out){
    while(s->top&&s->top->level>=level){
        if(read(c,&s->top->cursor,out)){
            out->pads=then_pad(s->pads,out->pads);
            s->pads=0;
            return 1;
        }
        if(c->reason)return 0;
        pop(s);
    }
    return 0;
}
static int consume_open(Stream *s){
    /* A failed lookahead cannot consume a token or re-enable its owner.
     * Test the name against the active set before doing this lookahead. */
    Context peek={0};
    for(Input *i=s->top;i;i=i->parent){
        Cursor r=i->cursor;
        Token t;
        if(read(&peek,&r,&t)){
            if(!punct(t,'('))return 0;
            while(s->top!=i)pop(s);
            i->cursor=r;s->pads=0;
            return 1;
        }
        if(peek.reason)return 0;
    }
    return 0;
}
static int needs_gap(Token a,Token b){
    const U32 u=a.text[a.length-1],v=b.kind==STRINGIFIED?'"':b.text[0];
    const int extended=b.kind==IDENTIFIER&&(v=='\\'||v>=128);
    if(a.kind==IDENTIFIER){
        return ident(v)||dec(v)||extended||
               ((v=='"'||v=='\'')&&literal_prefix(a.text,a.length,(U8)v));
    }
    if(a.kind==NUMBER)return pp_number_tail(u,v)||extended;
    if(a.kind!=PUNCT)return 0;
    if(a.length==1&&u=='.'&&(dec(v)||v=='.'))return 1; /* decimal or ellipsis */
    if(a.length==1&&u=='\\'&&b.kind==IDENTIFIER&&pp_ucn_suffix_size(b.text,0,b.length))return 1;
    if(b.kind!=PUNCT)return 0;
    if(a.length==1&&u=='/'&&(v=='*'||v=='/'))return 1;
    if(a.length==2&&a.text[0]=='%'&&u==':'&&v=='%')return 1; /* %:%: */
    /* Every C11 punctuator is at most four bytes. Check whether two
     * spellings would extend the left token without staging either token. */
    U8 sample[4];U32 n=0;
    while(n<a.length&&n<sizeof(sample)){sample[n]=a.text[n];n++;}
    for(U32 i=0;i<b.length&&n<sizeof(sample);i++)sample[n++]=b.text[i];
    return pp_punct_size(sample,0,n)>a.length;
}
static int write_span(Writer *w,const U8 *p,U32 n){
    if(n>w->room)return 0;
    for(U32 i=0;i<n;i++)w->p[i]=p[i];
    w->p+=n;w->room-=n;
    return 1;
}
static int write_byte(Writer *w,U8 c,U32 layers){
    /* A quote or backslash gains 2^k-1 backslashes after k layers.
     * Write the composed escapes without intermediate text. */
    if(!w->room||layers>=32)return 0;
    const U32 n=c=='\\'||c=='"'?1u<<layers:1;
    if(n>w->room)return 0;
    U8 *p=w->p;
    for(U32 i=1;i<n;i++)p[i-1]='\\';
    p[n-1]=c;
    w->p=p+n;w->room-=n;
    return 1;
}
static int write_literal(Writer *w,const U8 *p,U32 n,U32 layers){
    for(U32 i=0;i<n;i++)if(!write_byte(w,p[i],layers))return 0;
    return 1;
}
static int write_quote(Writer *w,U32 raw,U32 layers){
    if(!write_byte(w,'"',layers))return 0;
    int first=1;
    for(U32 node=raw;node;node=macro_tape[node-1].next){
        const Token t=macro_tape[node-1].tok;
        const U8 selected=apply_pad(t.pads,NO_PAD);
        if(!first&&(selected==GAP||(selected==NO_PAD&&(t.flags&SPACE)))&&
           !write_byte(w,' ',0))return 0;
        first=0;
        if(t.kind==STRINGIFIED){
            const Quote *nested=t.quote;
            if(nested->text){
                if(!write_literal(w,nested->text,nested->length,layers+1))return 0;
            }else if(!write_quote(w,nested->raw,layers+1))return 0;
        }else if(t.kind==LITERAL){
            if(!write_literal(w,t.text,t.length,layers+1))return 0;
        }else if(!write_span(w,t.text,t.length))return 0;
    }
    return write_byte(w,'"',layers);
}
static int quote_token(Context *c,Token *t,int final){
    Quote *q=t->quote;
    const int fresh=!q->text;
    if(fresh){
        Writer w;
        if(final)w.p=pp_macro_output(&w.room);
        else w=(Writer){generated_bytes+ngenerated,PP_TEXT_CAP-ngenerated};
        U8 *const start=w.p;
        const U32 room=w.room;
        if(!write_quote(&w,q->raw,0)){
            fail(c,t->origin,final?"expanded source exceeds 128 KiB":"intermediate stringification exceeds 128 KiB");
            return 0;
        }
        const U32 length=room-w.room;
        if(quoted_end(start,0,length)!=length){
            fail(c,t->origin,"stringification must form a string literal");return 0;
        }
        q->text=start;q->length=length;
        if(!final)ngenerated+=q->length;
    }
    t->text=q->text;t->length=q->length;t->kind=LITERAL;
    if(!final)return 1;
    return fresh?pp_macro_commit(t->length,c->file,t->origin):
                 pp_macro_emit(t->text,t->length,c->file,t->origin,0);
}
static int write_operand(Writer *w,Token t){
    if(t.kind!=STRINGIFIED)return write_span(w,t.text,t.length);
    const Quote *q=t.quote;
    return q->text?write_span(w,q->text,q->length):write_quote(w,q->raw,0);
}
static int lex_join(Context *c,const U8 *p,U32 length,U32 origin,Token *out){
    U32 pos=0;
    Context lexer={0}; /* arena offsets are not source offsets */
    if(!raw_token(&lexer,p,&pos,length,out)||out->origin||pos!=length){
        fail(c,origin,"macro token paste must form exactly one preprocessing token");return 0;
    }
    if(out->kind==IDENTIFIER){
        const char *why=pp_va_error(pp_va_word(out->text,out->length));
        if(why){fail(c,origin,why);return 0;}
    }
    out->origin=origin;
    return 1;
}
static int has_token(Token t){return t.length||t.kind==STRINGIFIED;}
static int join_tokens(Context *c,Token left,Token right,U32 origin,Token *out){
    /* Reuse the end of the arena while reducing a long chain. Each
     * nonempty intermediate has to be one preprocessing token. */
    const int extend=(left.flags&JOINED)&&left.text+left.length==generated_bytes+ngenerated;
    const U32 mark=ngenerated-(extend?left.length:0);
    U8 *const start=generated_bytes+mark;
    Writer w={generated_bytes+ngenerated,PP_TEXT_CAP-ngenerated};
    if((!extend&&!write_operand(&w,left))||!write_operand(&w,right)){
        fail(c,origin,"intermediate token paste exceeds 128 KiB");return 0;
    }
    const U32 length=(U32)(w.p-start);
    if(!lex_join(c,start,length,origin,out))return 0;
    out->flags=(left.flags&SPACE)|JOINED;out->pads=left.pads;
    ngenerated=mark+length;
    return 1;
}
static int prepare_pastes(Context *c,const Replacement *f,const Argument *args,Quote *quotes,
                          U32 origin,Paste *out){
    const Plan *body=plans+f->first;
    for(U32 i=0;i<f->count;i++){
        const Plan *p=body+i;
        if(!(p->flags&PASTE_LEFT))continue;
        const Plan *first=p;
        const U8 leading=p->param?pad(p->flags&SPACE):0;
        List list={0};
        Token edge={0};
        for(;;){
            const int arg=p->param&&p->kind!=STRINGIFIED;
            const List raw=arg?args[p->param-1].raw:(List){0};
            Token next_token=arg?(raw.head?macro_tape[raw.head-1].tok:(Token){0}):planned(p,quotes,origin);
            if(has_token(next_token)){
                if(!has_token(edge)){
                    edge=next_token;
                    edge.flags=(edge.flags&~SPACE)|(first->flags&SPACE);
                    edge.pads=0;
                }else if(!join_tokens(c,edge,next_token,origin,&edge))return 0;
                for(U32 n=raw.head?macro_tape[raw.head-1].next:0;n;n=macro_tape[n-1].next){
                    if(!push(c,&list,edge))return 0;
                    edge=macro_tape[n-1].tok;
                }
            }
            if(!(p->flags&PASTE_LEFT))break;
            p=body+ ++i;
        }
        if(has_token(edge)&&!push(c,&list,edge))return 0;
        *out++=(Paste){.head=list.head,.leading=leading,.trailing=p->param?PAD_FENCE:0,
                       .operands=(uint16_t)(p-first+1)};
    }
    return 1;
}
static int pragma_operand(Context *c,Token t){
    if(c->pragma==PRAGMA_OPEN&&punct(t,'(')){
        c->pragma=PRAGMA_LITERAL;
        return 1;
    }
    if(c->pragma==PRAGMA_LITERAL){
        if(t.kind==STRINGIFIED&&!quote_token(c,&t,0))return 0;
        if(t.kind==LITERAL){
            const U32 quote=pp_raw_atom(t.text,0,t.length).end;
            if(t.text[quote]=='"'){
                c->pragma_text=t.text+quote+1u;
                c->pragma_length=t.length-quote-2u;
                c->pragma=PRAGMA_CLOSE;
                return 1;
            }
        }
    }
    if(c->pragma==PRAGMA_CLOSE&&punct(t,')')){
        if(c->pragma_length>PP_TEXT_CAP-ngenerated){
            fail(c,c->pragma_at,"_Pragma text exceeds capacity");return 0;
        }
        U8 *const text=generated_bytes+ngenerated;
        U32 length=0;
        for(U32 i=0;i<c->pragma_length;i++){
            U8 ch=c->pragma_text[i];
            if(ch=='\\'&&i+1u<c->pragma_length){
                const U8 next=c->pragma_text[i+1u];
                if(next=='\\'||next=='"'){ch=next;++i;}
            }
            text[length++]=ch;
        }
        const char *why=pp_pragma_text(text,0,length,c->file);
        if(why){fail(c,c->pragma_at,why);return 0;}
        c->pragma=NO_PRAGMA;
        return 1;
    }
    fail(c,c->pragma_at,"_Pragma requires one parenthesized string literal");
    return 0;
}
static int emit(Context*c,Sink*s,Token t){
    static const U8 gap=' ';
    /* An argument may still be stringified or supply just the operator.
     * Execute it only when the surrounding rescan emits ordinary text. */
    if(s->final){
        if(c->pragma)return pragma_operand(c,t);
        if(t.kind==IDENTIFIER&&pp_pragma_operator(t.text,t.length)){
            c->pragma=PRAGMA_OPEN;c->pragma_at=t.origin;s->alias_head=0;
            return 1;
        }
    }
    if(s->final&&s->last.length&&needs_gap(s->last,t)&&!pp_macro_emit(&gap,1,c->file,t.origin,0)){
        fail(c,t.origin,"function macro output exceeds capacity");return 0;
    }
    if(t.kind==STRINGIFIED){
        if(!quote_token(c,&t,s->final)){
            fail(c,t.origin,"function macro output exceeds capacity");return 0;
        }
    }else if(s->final&&!pp_macro_emit(t.text,t.length,c->file,t.origin,(t.flags&VERBATIM)!=0)){
        fail(c,t.origin,"function macro output exceeds capacity");return 0;
    }
    if(!s->final){
        t.pads=then_pad(s->pads,t.pads);
        if(!push(c,&s->tape,t))return 0;
    }
    s->pads=0;
    s->last=t;s->count++;
    return 1;
}
static int expand(Context *c,Stream *s,U32 level,Sink *out,Depth depth);
enum Split { CONTENT, COMMA, CLOSE };
static enum Split split(Token t,U32 *depth,const Replacement *fn,U32 arg){
    if(punct(t,'('))++*depth;
    else if(punct(t,')')){
        if(!*depth)return CLOSE;
        --*depth;
    }else if(!*depth&&punct(t,',')){
        /* Only the first named fields are separated. The pack is one
         * argument including the original comma tokens in its tail. */
        if(!variadic(fn)||arg<named_count(fn))return COMMA;
    }
    return CONTENT;
}
/* -1 rejects, 0 accepts a fixed zero-parameter empty invocation, and 1
 * saves this slot. A named-plus-pack form gets a tail slot only after
 * the delimiter ending its last named argument, even if the tail is empty. */
static int complete(Context*c,const Replacement *fn,U32 arg,U32 n,enum Split event,U32 at){
    const U32 slots=argument_slots(fn);
    if(event==CLOSE&&!slots&&!arg&&!n)return 0;
    if(arg==slots){fail(c,at,"too many function macro arguments");return -1;}
    if(event==CLOSE&&arg+1u!=slots){
        fail(c,at,variadic(fn)&&arg+1u==named_count(fn)?"C11 variadic macro requires an explicit variable argument":
             "too few function macro arguments");
        return -1;
    }
    return 1;
}
static int collect(Context *c,Stream *s,Argument *args,const Replacement *fn,U32 origin){
    const Plan *const demands=plans+fn->first;
    U32 parens=0,n=0,arg=0,live=0;
    int kept=fn->uses&&(use_row(demands)>>ARG_SHIFT)==0;
    List list={0};
    Token t;
    while(next(c,s,0,&t)){
        const enum Split event=split(t,&parens,fn,arg);
        if(event==CONTENT){
            if(t.kind==IDENTIFIER){
                const char *why=pp_va_error(pp_va_word(t.text,t.length));
                if(why){fail(c,t.origin,why);return 0;}
            }
            if(kept){
                if(!n)t.pads=0;
                if(!push(c,&list,t))return 0;
            }
            n++;continue;
        }
        const int save=complete(c,fn,arg,n,event,t.origin);
        if(save<=0)return !save;
        if(kept)args[live++]=(Argument){list};
        if(event==CLOSE)return 1;
        ++arg;n=0;list=(List){0};
        kept=live<fn->uses&&(use_row(demands+live)>>ARG_SHIFT)==arg;
    }
    fail(c,origin,"unterminated function macro invocation");return 0;
}
static int rescan(Context *c,Stream *s,const Replacement *r,Cursor body,Token name,Sink *out,Depth depth){
    const U32 level=s->top?s->top->level+1:1;
    Input input={.cursor=body,.parent=s->top,.level=level,.slot=r->slot};
    s->top=&input;
    s->disabled[r->slot>>5]|=1u<<(r->slot&31u);
    out->pads=then_pad(out->pads,then_pad(name.pads,pad(name.flags&SPACE)));
    return expand(c,s,level,out,depth);
}
HOST_NOINLINE static int substitute_arguments(Context *c,Stream *s,const Replacement *fn,
                                                         Token name,Sink *out,Depth depth){
    const U32 live=fn->uses?fn->uses:1u;
    Expanded expanded[live];
    Quote quotes[live];
    Argument args[live];
    if((fn->flags&PP_FUNCTION)&&!collect(c,s,args,fn,name.origin))return 0;
    /* Prescan is fenced to the argument; the callee is disabled only
     * after its arguments have been expanded. Inherit still-active callers. */
    const Plan *const demands=plans+fn->first;
    for(U32 i=0;i<fn->uses;i++){
        const U32 row=use_row(demands+i);
        if(row&ARG_QUOTE)quotes[i]=(Quote){.raw=args[i].raw.head};
        if(row&ARG_EXPAND){
            Input input={.cursor={.node=args[i].raw.head}};
            Stream argument;
            argument.top=&input;argument.pads=0;argument.words=s->words;
            HOST_COPY(argument.disabled,s->disabled,s->words*sizeof *s->disabled);
            Sink arg={0};
            if(!expand(c,&argument,0,&arg,depth))return 0;
            expanded[i]=(Expanded){arg.tape.head,arg.pads};
        }
    }
    /* Every paste run takes at least two body rows. The wide bound
     * still fits the operand count stored in each prepared paste. */
    Paste pastes[fn->flags&PP_PASTE?fn->count/2u+1u:1u];
    if((fn->flags&PP_PASTE)&&!prepare_pastes(c,fn,args,quotes,name.origin,pastes))return 0;
    const Cursor body={.body=fn,.expanded=expanded,.quotes=quotes,.pastes=pastes,.origin=name.origin};
    return rescan(c,s,fn,body,name,out,depth);
}
static int builtin_token(Context *c,const Replacement *r,Token name,Sink *out){
    U8 *const start=generated_bytes+ngenerated;
    Writer w={start,PP_TEXT_CAP-ngenerated};
    if(r->builtin==PP_BUILTIN_LINE){
        U8 digits[10];
        U32 value=pp_presumed_line(c->file,name.origin),n=0;
        do {digits[n++]=(U8)('0'+value%10);value/=10;} while(value);
        while(n)if(!write_byte(&w,digits[--n],0))goto capacity;
        name.kind=NUMBER;
    }else {
        U32 length;
        const U8 *file=pp_presumed_name(c->file,&length);
        if(length){
            if(!write_span(&w,file,length))goto capacity;
        }else{
            if(!write_byte(&w,'"',0))goto capacity;
            for(;*file;file++)if(!write_byte(&w,*file,1))goto capacity;
            if(!write_byte(&w,'"',0))goto capacity;
        }
        name.kind=LITERAL;
    }
    name.text=start;name.length=(U32)(w.p-start);name.flags&=SPACE;
    ngenerated+=name.length;
    return emit(c,out,name);
capacity:
    fail(c,name.origin,"predefined macro spelling exceeds 128 KiB");
    return 0;
}
static int substitute(Context *c,Stream *s,const Replacement *r,Token name,Sink *out,Depth depth){
    if(out->alias_head){
        /* Retain the established exterior spacing for direct invocations
         * and aliases, while the rescan itself has only one lookup path. */
        static const U8 gap=' ';
        const Plan *p=plans+r->first;
        out->alias_head=!r->flags&&!r->builtin&&r->count==1&&p->kind==IDENTIFIER;
        out->padded=(r->flags&PP_FUNCTION)!=0||(r->count>1&&p->kind==IDENTIFIER&&
            p[1].kind==PUNCT&&p[1].length==1&&p[1].text[0]=='(');
        if(out->padded&&out->last.length){
            if(!pp_macro_emit(&gap,1,c->file,name.origin,0)){
                fail(c,name.origin,"macro output exceeds capacity");return 0;
            }
            out->last.length=0;
        }
    }
    if(r->builtin)return builtin_token(c,r,name,out);
    if(out->final&&(r->flags&PP_LITERAL_GROUP)&&!c->pragma){
        const Plan *first=plans+r->first,*last=first+r->count-1;
        if(!pp_macro_emit(first->text,(U32)(last->text-first->text)+last->length,c->file,name.origin,0)){
            fail(c,name.origin,"macro output exceeds capacity");return 0;
        }
        out->last=planned(last,0,name.origin);
        ++out->count;out->pads=0;
        return 1;
    }
    if(depth.all==RESCAN_DEPTH){
        fail(c,name.origin,"macro expansion nesting exceeds macro capacity");return 0;
    }
    ++depth.all;
    if(r->flags&(PP_FUNCTION|PP_PASTE)){
        if(depth.complex==EXP_DEPTH){
            fail(c,name.origin,"function macro expansion nesting exceeds 32");return 0;
        }
        ++depth.complex;
        return substitute_arguments(c,s,r,name,out,depth);
    }
    if(COZAIC_WIDE_HOST&&(r->flags&PP_LITERAL_EXTENT))
        return rescan(c,s,r,(Cursor){.body=r,.origin=name.origin,.source=r->definition,.end=r->length},name,out,depth);
    return rescan(c,s,r,(Cursor){.body=r,.origin=name.origin},name,out,depth);
}
static int defined_token(Context *c,Stream *s,Token *t){
    static const U8 values[]="01";
    const U32 origin=t->origin;
    if(!(t->flags&VERBATIM)){
        fail(c,origin,"macro expansion produced 'defined' in preprocessing condition");return 0;
    }
    Token name;
    if(!next(c,s,0,&name)){fail(c,c->end,"defined requires a macro name");return 0;}
    const int parens=punct(name,'(');
    if(parens&&!next(c,s,0,&name)){fail(c,c->end,"defined requires a macro name");return 0;}
    if(name.kind!=IDENTIFIER){fail(c,name.origin,"defined requires a macro name");return 0;}
    const char *why=pp_va_error(pp_va_word(name.text,name.length));
    if(why){fail(c,name.origin,why);return 0;}
    const int present=pp_replacement(name.text,name.length)!=0;
    if(parens){
        Token close;
        if(!next(c,s,0,&close)){fail(c,c->end,"expected ')' after defined operand");return 0;}
        if(!punct(close,')')){fail(c,close.origin,"expected ')' after defined operand");return 0;}
    }
    t->text=values+present;t->length=1;t->kind=NUMBER;
    return 1;
}
static int expand(Context *c,Stream *s,U32 level,Sink *out,Depth depth){
    static const U8 defined[]="defined";
    Token t;
    while(!c->reason&&next(c,s,out->final&&c->pragma?0:level,&t)){
        if(t.kind==IDENTIFIER){
            const char *why=pp_va_error(pp_va_word(t.text,t.length));
            if(why){fail(c,t.origin,why);return 0;}
            if(c->condition&&t.length==sizeof(defined)-1&&equal(t.text,defined,t.length)){
                if(!defined_token(c,s,&t))return 0;
            }else if(!(t.flags&NO_LOOKUP)){
                const Replacement *r=pp_replacement(t.text,t.length);
                if(r){
                    if(s->disabled[r->slot>>5]&(1u<<(r->slot&31u)))t.flags|=NO_LOOKUP;
                    else if(!(r->flags&PP_FUNCTION)||consume_open(s)){
                        if(!substitute(c,s,r,t,out,depth))return 0;
                        continue;
                    }
                }
            }
        }
        if(!emit(c,out,t))return 0;
    }
    if(!level)out->pads=then_pad(out->pads,s->pads);
    return !c->reason;
}

int pp_macro_expand(const Replacement *r,const U8 *p,U32 origin,U32 end,U32 limit,
                    U32 file,PpToken previous,U32 live_macros,U32 *after){
    static const U8 gap=' ';
    ntape=ngenerated=0;
    Context c={.file=file};
    Input source={.cursor={.source=p,.pos=*after,.end=limit,.multiline=1}};
    Stream stream;
    stream_start(&stream,&source,live_macros);
    if(r&&(r->flags&PP_FUNCTION)&&!consume_open(&stream))return 0;
    Sink out={.final=1,.alias_head=1,.last={.text=previous.text,.length=previous.length,
                                           .kind=previous.kind}};
    const Token name={.text=p+origin,.length=*after-origin,.origin=origin,.kind=IDENTIFIER,.flags=VERBATIM};
    const int ok=r?substitute(&c,&stream,r,name,&out,(Depth){0}):
                   emit(&c,&out,name)&&expand(&c,&stream,1,&out,(Depth){0});
    if(ok&&c.pragma)fail(&c,c.pragma_at,"unterminated _Pragma operator");
    if(!ok||c.reason){
        pp_macro_error(file,c.bad,c.reason);
        return -1;
    }
    const U32 stop=source.cursor.pos;
    if(stop<limit&&!horizontal(p[stop])&&p[stop]!='\n'){
        Cursor peek=source.cursor;
        Token right;
        const int abuts=read(&c,&peek,&right)&&right.origin==stop;
        if((out.padded&&(stop<end||abuts))||
           (!out.count&&previous.length&&stop<end)||
           (abuts&&out.last.length&&needs_gap(out.last,right))){
            if(!pp_macro_emit(&gap,1,file,origin,0))return -1;
        }
    }
    *after=stop;
    return 1;
}
int pp_macro_tokens(const U8 *p,U32 start,U32 end,U32 file,int condition,U32 live_macros,U32 *head){
    ntape=ngenerated=0;
    Context c={.file=file,.end=end,.condition=condition};
    Input input={.cursor={.source=p,.pos=start,.end=end}};
    Stream stream;
    stream_start(&stream,&input,live_macros);
    Sink out={0};
    if(!expand(&c,&stream,0,&out,(Depth){0})){
        pp_macro_error(file,c.bad,c.reason);
        return 0;
    }
    *head=out.tape.head;
    return 1;
}
int pp_token_next(U32 *head,PpToken *out){
    if(!*head)return 0;
    const Node *node=macro_tape+*head-1;
    const Token t=node->tok;
    /* The computed header spelling uses token whitespace. Substitution
     * padding exists for rendering/stringification, not the header name. */
    *out=(PpToken){.text=t.text,.length=t.length,.origin=t.origin,.kind=t.kind,
                   .space=(t.flags&SPACE)!=0};
    *head=node->next;
    return 1;
}
