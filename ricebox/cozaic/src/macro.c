/* Argument prescan and replacement rescan over token references.
 * Ordinary uses consume expanded tokens; # and ## see unexpanded tokens. */
#include "macro.h"
enum { NAMED_PARAMS=PP_NAMED_PARAMS, ARG_SLOTS=NAMED_PARAMS+1, BODY_TOKENS=160,
       PLAN_TOKENS=16384, TAPE_TOKENS=8192, EXP_DEPTH=32, PASTE_SITES=8,
       NAMED_MASK=15, VARIADIC=16 };
enum Kind {
    IDENTIFIER=PP_ATOM_NAME, NUMBER=PP_ATOM_NUMBER, LITERAL=PP_ATOM_QUOTE,
    PUNCT=PP_ATOM_PUNCT, STRINGIFIED
};
/* NO_LOOKUP is a fact about this unchanged spelling, not a new hideset.
 * A disabled name and an alias terminal absent from this invocation's
 * fixed macro table both need no future lookup. Real paste drops it. */
enum Flag { VERBATIM=1, NO_LOOKUP=2, SPACE=4, PASTE_LEFT=8, PASTE_RIGHT=16, PASTE_CHAIN=32 };

typedef struct Quote Quote;
typedef struct {
    union { const U8 *text; Quote *quote; };
    U32 length,origin;
    U8 kind,flags,pads;
} Token;
typedef struct {
    const U8 *text;
    U32 length;
    U8 kind,param,flags,next_paste; /* zero param means an unbound body token */
} Plan;
typedef struct { Token tok; U32 next; } Node;
typedef struct { U32 head,tail; } List; /* indices are one-based */
typedef struct { U32 head; U8 trailing; } Expanded;
typedef struct {
    Token first,last;
    U32 prefix,prefix_stop,interior,interior_stop,suffix;
    U8 edges,operands,leading,trailing;
} Paste;
typedef struct {
    const Function *fn; /* null for a bounded slice of one token tape */
    const Expanded *expanded;
    Quote *quotes;
    const Paste *pastes;
    U32 pos,node,stop,remaining,origin;
    U8 pads,after_arg,trim,joining;
} Cursor;
typedef struct { Cursor raw; List pasted; } Argument;
struct Quote { const Cursor *raw; const U8 *text; U32 length; };
typedef struct { List tape; Token last; U32 count; U8 final,pads; } Sink;
typedef struct { U8 *p; U32 room; } Writer;
typedef PpFormal Formal;
typedef struct { U32 file,bad; const char *reason; } Context;

static Plan plans[PLAN_TOKENS];
static U32 nplans;
static Node tape[TAPE_TOKENS];
static U32 ntape;
static U8 generated_bytes[PP_TEXT_CAP];
static U32 ngenerated;
static U32 disabled[PP_MACRO_CAP/32];

int pp_group_enter(U32 parent,U32 child){
    /* Function and group slots are distinct in the fixed macro table.
     * Only a named group can lead back to a suspended expansion. */
    if(parent==child||(disabled[child>>5]&(1u<<(child&31u))))return 0;
    disabled[parent>>5]|=1u<<(parent&31u);
    return 1;
}
void pp_group_leave(U32 parent){disabled[parent>>5]&=~(1u<<(parent&31u));}

_Static_assert(sizeof(Function)<=PP_MACRO_TEXT&&ARG_SLOTS<=16&&PLAN_TOKENS<=65535&&
               BODY_TOKENS<256&&NAMED_PARAMS<=NAMED_MASK&&PP_MACRO_CAP%32==0,
               "fixed template and active-set representation");
_Static_assert(sizeof(Token)<=2*sizeof(void*)+8&&sizeof(Plan)<=sizeof(void*)+8,
               "gap provenance fits existing token and template records");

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
static inline Formal contiguous_formal(U32 start,U32 n){
    return (Formal){.start=start,.length=n,.head=n};
}
static inline int formal_matches(const U8 *p,Formal a,const U8 *text,U32 n){
    return a.length==n&&equal(p+a.start,text,a.head)&&
           (a.head==n||equal(p+a.tail,text+a.head,n-a.head));
}
static int same_formal(const U8 *p,Formal a,Formal b){
    if(a.length!=b.length)return 0;
    if(a.head>b.head){
        Formal form=a;a=b;b=form;
    }
    /* Partition both spellings at the union of their cut boundaries. */
    const U32 middle=b.head-a.head,tail=a.length-b.head;
    return equal(p+a.start,p+b.start,a.head)&&
           (!middle||equal(p+a.tail,p+b.start+a.head,middle))&&
           (!tail||equal(p+a.tail+middle,p+b.tail,tail));
}
static enum PpVa formal_va(const U8 *p,Formal name){
    if(name.head==name.length)return pp_va_word(p+name.start,name.length);
    const enum PpVa v=pp_va_sized(name.length);
    return v!=PP_NOT_VA&&formal_matches(p,name,pp_va_spelling(v),name.length)?
        v:PP_NOT_VA;
}
static int punct(Token t,U32 p){return t.kind==PUNCT&&t.length==1&&t.text[0]==p;}
static int ellipsis(Token t){
    return t.kind==PUNCT&&t.length==3&&t.text[0]=='.'&&t.text[1]=='.'&&t.text[2]=='.';
}
static U32 named_count(const Function *f){return f->signature&NAMED_MASK;}
static int variadic(const Function *f){return (f->signature&VARIADIC)!=0;}
static U32 argument_slots(const Function *f){return named_count(f)+variadic(f);}
int pp_macro_open(const U8 *p,U32 a,U32 end,U32 limit,U32 *open){
    /* A bare identifier continues to be ordinary C. We still distinguish
     * an opening token over a physical line break instead of silently
     * changing a valid but not yet supported CPP invocation into a call. */
    a=space(p,a,end);
    while(a<limit){
        if(p[a]=='('){*open=a;return a<end?1:-1;}
        if(horizontal(p[a])||p[a]=='\n'){a++;continue;}
        if(line_comment(p,a,limit)){
            while(a<limit&&p[a]!='\n')a++;
            continue;
        }
        if(block_comment(p,a,limit)){
            a=comment_end(p,a,limit);
            if(!a)return 0; /* the original file scanner reports it */
            continue;
        }
        break;
    }
    return 0;
}
static int raw_token(Context *c,const U8*p,U32*pos,U32 end,Token*out,int logical){
    const U32 start=*pos;
    U32 a=start;
    for(;;){
        a=logical?logical_space(p,a,end):space(p,a,end);
        if(a==end||line_comment(p,a,end)){*pos=end;return 0;}
        if(!block_comment(p,a,end))break;
        const U32 stop=comment_end(p,a,end);
        if(!stop){fail(c,a,"multiline comment inside a macro expansion is unsupported");return 0;}
        a=stop;
    }
    const PpAtom atom=pp_raw_atom(p,a,end);
    const U32 stop=atom.kind==PP_ATOM_QUOTE?quoted_end(p,atom.end,end,0):atom.end;
    if(!stop){fail(c,a,"unterminated literal in macro tokens");return 0;}
    *pos=stop;
    *out=(Token){.text=p+a,.length=stop-a,.origin=a,.kind=(U8)atom.kind,
                 .flags=VERBATIM|(a!=start?SPACE:0)};
    return 1;
}
int pp_source_tokens_equal(const U8 *p,U32 n,const U8 *q,U32 m){
    if(p==q&&n==m)return 1; /* same immutable physical extent */
    Context c={0};
    U32 a=0,b=0;
    Token x,y;
    /* Compare the validated views without copying or comparing amounts
     * of horizontal space. A previously absent gap is significant. */
    while(raw_token(&c,p,&a,n,&x,0)){
        if(!raw_token(&c,q,&b,m,&y,0)||(x.flags&SPACE)!=(y.flags&SPACE)||
           x.length!=y.length||!equal(x.text,y.text,x.length))return 0;
    }
    return !c.reason&&b==m;
}
static Formal joined_formal(const U8 *p,U32 a,U32 *end_of_name,U32 end){
    const U32 cut=*end_of_name;
    Formal name=contiguous_formal(a,cut-a);
    const U32 tail=splice_after(p,cut,end);
    if(tail&&tail<end&&name_byte(p[tail])){
        const U32 stop=name_tail(p,tail+1,end);
        name.tail=tail;
        name.length+=stop-tail;
        *end_of_name=stop;
    }
    return name;
}
U32 pp_macro_body_slot(const U8 *p,U32 a,U32 cut,U32 end,const PpFormal *names,U32 named,U32 *after){
    U32 stop=cut;
    const Formal name=joined_formal(p,a,&stop,end);
    if(name.head==name.length)return 0;
    /* A literal backslash may start an out-of-scope universal
     * character name touching either end. Do not certify a suffix
     * of it or silently classify it as a separate token. */
    if(a&&p[a-1]=='\\')return PP_BAD_BODY_JOIN;
    /* The right boundary itself may not rely on another hard cut.
     * Here the left byte is a name byte, so an old gap requires
     * surviving horizontal space on the right. */
    if(stop<end){
        const U8 right=p[stop];
        if(right=='\\'){
            const U32 next=splice_after(p,stop,end);
            if(!next||next>=end||!horizontal(p[next]))return PP_BAD_BODY_JOIN;
        }
        if(name.length==2&&(right=='\''||right=='"')&&
           literal_prefix_bytes(p[a],p[name.tail],2,right))return PP_BAD_BODY_JOIN;
    }
    if(formal_va(p,name)!=PP_NOT_VA)return PP_BAD_BODY_JOIN;
    for(U32 i=0;i<named;i++)if(same_formal(p,names[i],name)){
        *after=stop;
        return i+1;
    }
    return PP_BAD_BODY_JOIN;
}
/* Both owners read the same header, stopping before the body. Ingress
 * only certifies a positioned split with a real following delimiter.
 * Active-only duplicate/reserved checks precede committing the plan. */
static int read_signature(Context *c,const U8*p,U32 *cursor,U32 end,int logical,
                          Formal *params,U8 *signature,PpFormalCuts *cuts){
    U32 a=*cursor+1,named=0;
    int variadic_mode=0;
    Token t;
    if(!raw_token(c,p,&a,end,&t,logical)){
        fail(c,a,"expected ')' after function macro parameters");return 0;
    }
    if(!punct(t,')'))for(;;){
        if(ellipsis(t)){
            if(!raw_token(c,p,&a,end,&t,logical)){
                fail(c,a,"expected ')' after variadic macro ellipsis");return 0;
            }
            if(!punct(t,')')){
                fail(c,t.origin,"expected ')' after variadic macro ellipsis");return 0;
            }
            variadic_mode=VARIADIC;break;
        }
        if(named==NAMED_PARAMS){
            fail(c,t.origin,"function macro admits at most eight named parameters");return 0;
        }
        if(t.kind!=IDENTIFIER){
            fail(c,t.origin,"expected function macro parameter name");return 0;
        }
        const U32 cut=a;
        const Formal name=logical&&a<end&&p[a]=='\\'?
            joined_formal(p,t.origin,&a,end):contiguous_formal(t.origin,t.length);
        if(!cuts){
            const char *why=pp_va_error(formal_va(p,name));
            if(why){fail(c,t.origin,why);return 0;}
            for(U32 i=0;i<named;i++)if(same_formal(p,params[i],name)){
                fail(c,t.origin,"duplicate function macro parameter");return 0;
            }
        }
        params[named]=name;
        ++named;
        if(!raw_token(c,p,&a,end,&t,logical)){
            fail(c,a,"expected ')' after function macro parameters");return 0;
        }
        if(punct(t,')')||punct(t,',')){
            /* Two cuts in the same identifier cannot supply this
             * delimiter after just the first right-hand span. */
            if(cuts&&name.head!=name.length)cuts->at[cuts->count++]=cut;
            if(punct(t,')'))break;
        }else{
            fail(c,t.origin,ellipsis(t)?"GNU named variadic macro parameters are unsupported":
                                      "expected ',' or ')' after function macro parameter");
            return 0;
        }
        if(!raw_token(c,p,&a,end,&t,logical)){
            fail(c,a,"expected function macro parameter name");return 0;
        }
    }
    if(signature)*signature=(U8)(named|variadic_mode);
    *cursor=a;
    return 1;
}
void pp_macro_cut_proof(const U8 *p,U32 open,U32 end,PpMacroCutProof *proof){
    Context c={0};
    U8 signature=0;
    proof->declaration.count=0;
    const int complete=read_signature(&c,p,&open,end,1,proof->names,&signature,&proof->declaration);
    proof->body=complete?open:end;
    proof->named=complete?signature&NAMED_MASK:0;
}
void pp_macro_reset(void){
    nplans=0;
    for(U32 i=0;i<PP_MACRO_CAP/32;i++)disabled[i]=0;
}
static void classify_use(Function *f,const Plan *p){
    if(!p->param)return;
    const U32 bit=1u<<(p->param-1u);
    if(p->flags&(PASTE_LEFT|PASTE_RIGHT))f->pasted|=bit;
    else if(p->kind==STRINGIFIED)f->quoted|=bit;
    else f->used|=bit;
}
static int template_token(Context *c,const U8*p,U32 *a,U32 end,Token *t,int logical,
                          const Formal *params,U32 named,U32 *joined){
    *joined=0;
    if(!raw_token(c,p,a,end,t,logical))return 0;
    if(logical&&t->kind==IDENTIFIER&&*a<end&&p[*a]=='\\'){
        const U32 slot=pp_macro_body_slot(p,t->origin,*a,end,params,named,a);
        if(slot==PP_BAD_BODY_JOIN){fail(c,*a,PP_MACRO_GAP);return 0;}
        *joined=slot;
    }
    return 1;
}
const char *pp_macro_define(const U8 *p,U32 a,U32 end,Function *out,U32 *bad,int logical){
    Function f={.first=nplans};
    Formal params[NAMED_PARAMS];
    const U32 first=a;
    Context c={0};
    Token t;
    if(!read_signature(&c,p,&a,end,logical,params,&f.signature,0)){
        *bad=c.bad;return c.reason;
    }
    U32 pending=0,tail_paste=0,sites=0,joined;
    const U32 named=named_count(&f);
    while(template_token(&c,p,&a,end,&t,logical,params,named,&joined)){
        const U32 op=t.origin;
        const int digraph=t.kind==PUNCT&&t.text[0]=='%'&&t.length>=2&&t.text[1]==':';
        if((t.kind==PUNCT&&t.text[0]=='#'&&t.length==2)||(digraph&&t.length==4)){
            if(!f.count||pending){fail(&c,op,"macro '##' requires an operand on each side");break;}
            Plan *left=plans+nplans-1;
            if(left->kind==STRINGIFIED){fail(&c,op,"direct '#' and '##' composition is unsupported");break;}
            if(left->flags&PASTE_RIGHT){
                Plan *head=plans+f.first+tail_paste-1;
                if(head->flags&PASTE_CHAIN){fail(&c,op,"macro token paste chain admits at most three operands");break;}
                head->flags|=PASTE_CHAIN;pending=op;
                continue;
            }
            if(sites==PASTE_SITES){fail(&c,op,"function macro admits at most eight token paste groups");break;}
            if(tail_paste)plans[f.first+tail_paste-1].next_paste=f.count;
            else f.first_paste=f.count;
            tail_paste=f.count;
            ++sites;pending=op;left->flags|=PASTE_LEFT;
            continue;
        }
        const U8 before=f.count?(t.flags&SPACE):0;
        const int quote=punct(t,'#')||digraph;
        if(quote&&pending){fail(&c,op,"direct '#' and '##' composition is unsupported");break;}
        if(quote&&!template_token(&c,p,&a,end,&t,logical,params,named,&joined)){
            fail(&c,op,"macro '#' must precede a parameter");break;
        }
        if(f.count==BODY_TOKENS||nplans==PLAN_TOKENS){
            fail(&c,first,"function macro template capacity exceeded");break;
        }
        U32 param=joined;
        if(!param&&t.kind==IDENTIFIER){
            const enum PpVa special=pp_va_word(t.text,t.length);
            if(special==PP_VA_ARGS&&variadic(&f))param=argument_slots(&f);
            else if(special!=PP_NOT_VA){fail(&c,t.origin,pp_va_error(special));break;}
            else for(U32 i=0;i<named;i++)if(formal_matches(p,params[i],t.text,t.length)){
                param=i+1u;break;
            }
        }
        if(quote&&!param){fail(&c,op,"macro '#' must precede a parameter");break;}
        if(pending&&variadic(&f)&&param==argument_slots(&f)){
            const Plan *left=plans+nplans-1;
            if(left->kind==PUNCT&&left->length==1&&left->text[0]==','){
                fail(&c,pending,"GNU comma-swallow token pasting is unsupported");break;
            }
        }
        /* Delay use classification until the following token has decided
         * whether this record is a left operand. No second plan pass. */
        if(f.count)classify_use(&f,plans+nplans-1);
        /* A joined reference needs only the existing parameter slot. */
        plans[nplans++]=(Plan){joined?0:t.text,joined?0:t.length,quote?STRINGIFIED:t.kind,(U8)param,
                              before|(pending?PASTE_RIGHT:0),0};
        pending=0;
        f.count++;
    }
    if(pending)fail(&c,pending,"macro '##' requires an operand on each side");
    if(c.reason){nplans=f.first;*bad=c.bad;return c.reason;}
    if(f.count)classify_use(&f,plans+nplans-1);
    *out=f;
    return 0;
}
static U32 push(Context *c,List *list,Token t){
    if(ntape==TAPE_TOKENS){fail(c,t.origin,"function macro token capacity exceeded");return 0;}
    U32 x=++ntape;
    tape[x-1]=(Node){.tok=t};
    if(list->tail)tape[list->tail-1].next=x;
    else list->head=x;
    list->tail=x;
    return x;
}
static int read(Cursor *r,Token *out){
    if(!r->remaining)return 0;
    U8 before;
    for(;;){
        if(r->node){
            const Node *n=tape+r->node-1;
            *out=n->tok;r->node=n->next==r->stop?0:n->next;
            before=r->pads;r->pads=r->node?0:r->after_arg;
            break;
        }
        if(r->joining){
            const Paste *p=r->pastes-1;
            if(r->joining==1&&p->edges==2){
                r->joining=2;
                r->node=p->interior;r->stop=p->interior_stop;r->after_arg=0;
                *out=p->first;before=r->pads;r->pads=0;
                break;
            }
            const int last=r->joining==2;
            r->joining=0;
            r->node=p->suffix;r->stop=0;r->after_arg=p->trailing;
            if(p->edges){
                *out=last?p->last:p->first;
                before=r->pads;r->pads=r->node?0:r->after_arg;
                break;
            }
            r->pads=then_pad(r->pads,r->after_arg);
            continue;
        }
        if(!r->fn||r->pos==r->fn->count)return 0;
        const Plan *p=plans+r->fn->first+r->pos++;
        if(p->flags&PASTE_LEFT){
            const Paste *join=r->pastes++;
            r->pos+=join->operands-1;
            r->pads=then_pad(r->pads,join->leading);
            r->node=join->prefix;r->stop=join->prefix_stop;r->after_arg=0;
            r->joining=1;continue;
        }
        if(p->kind==STRINGIFIED){
            *out=(Token){.quote=r->quotes+p->param-1,.origin=r->origin,
                         .kind=STRINGIFIED,.flags=p->flags&SPACE};
        }else if(p->param){
            const Expanded *arg=r->expanded+p->param-1;
            r->pads=then_pad(r->pads,pad(p->flags&SPACE));
            r->after_arg=then_pad(arg->trailing,PAD_FENCE);
            r->node=arg->head;r->stop=0;
            if(!r->node)r->pads=then_pad(r->pads,r->after_arg);
            continue;
        }else *out=(Token){.text=p->text,.length=p->length,.origin=r->origin,
                          .kind=p->kind,.flags=p->flags&SPACE};
        before=r->pads;r->pads=0;
        break;
    }
    /* Argument windows exclude leading/trailing boundary events. */
    out->pads=r->trim?0:then_pad(before,out->pads);
    r->trim=0;
    r->remaining--;
    return 1;
}
static int consume_open(Cursor *r){
    Cursor next=*r;
    Token t;
    if(!read(&next,&t)||!punct(t,'('))return 0;
    *r=next;
    return 1;
}
static int may_call(Token t){return t.kind==IDENTIFIER&&!(t.flags&NO_LOOKUP);}
static int boundary(Context*c,Token t){
    const Replacement *r=pp_replacement(t.text,t.length);
    if(!r||!pp_is_function(r))return 1;
    fail(c,t.origin,"function macro invocation crossing a replacement boundary is unsupported");
    return 0;
}
static int needs_gap(Token a,Token b){
    const U32 u=a.text[a.length-1],v=b.kind==STRINGIFIED?'"':b.text[0];
    if(a.kind==IDENTIFIER){
        return ident(v)||dec(v)||
               ((v=='"'||v=='\'')&&literal_prefix(a.text,a.length,(U8)v));
    }
    if(a.kind==NUMBER)return pp_number_tail(u,v);
    if(a.kind!=PUNCT)return 0;
    if(a.length==1&&u=='.'&&(dec(v)||v=='.'))return 1; /* decimal or ellipsis */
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
static int write_quote(Context *c,Writer *w,Cursor r,U32 layers){
    if(!write_byte(w,'"',layers))return 0;
    Token t;
    int first=1;
    while(read(&r,&t)){
        const U8 selected=apply_pad(t.pads,NO_PAD);
        if(!first&&(selected==GAP||(selected==NO_PAD&&(t.flags&SPACE)))&&
           !write_byte(w,' ',0))return 0;
        first=0;
        if(t.kind==STRINGIFIED){
            const Quote *nested=t.quote;
            if(nested->text){
                if(!write_literal(w,nested->text,nested->length,layers+1))return 0;
            }else if(!write_quote(c,w,*nested->raw,layers+1))return 0;
        }else if(t.kind==LITERAL){
            if(!write_literal(w,t.text,t.length,layers+1))return 0;
        }else {
            if(punct(t,'\\')){
                fail(c,t.origin,"backslash outside a literal in a stringified argument is unsupported");
                return 0;
            }
            if(!write_span(w,t.text,t.length))return 0;
        }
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
        if(!write_quote(c,&w,*q->raw,0)){
            fail(c,t->origin,final?"expanded source exceeds 128 KiB":"intermediate stringification exceeds 128 KiB");
            return 0;
        }
        q->text=start;q->length=room-w.room;
        if(!final)ngenerated+=q->length;
    }
    t->text=q->text;t->length=q->length;t->kind=LITERAL;
    if(!final)return 1;
    return fresh?pp_macro_commit(t->length,c->file,t->origin):
                 pp_macro_emit(t->text,t->length,c->file,t->origin,0);
}
static int write_operand(Context *c,Writer *w,Token t){
    if(t.kind!=STRINGIFIED)return write_span(w,t.text,t.length);
    const Quote *q=t.quote;
    return q->text?write_span(w,q->text,q->length):write_quote(c,w,*q->raw,0);
}
static int lex_join(Context *c,const U8 *p,U32 length,U32 origin,Token *out){
    U32 pos=0;
    Context lexer={0}; /* arena offsets are not source offsets */
    if(!raw_token(&lexer,p,&pos,length,out,0)||out->origin||pos!=length){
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
static int appendable(Context *c,Token left,Token right,U32 origin){
    /* A quoted token is nonempty even before its spelling is needed.
     * A complete literal cannot extend at its right edge. */
    if(left.kind==LITERAL||left.kind==STRINGIFIED||
       (right.kind==STRINGIFIED&&(left.kind!=IDENTIFIER||!literal_prefix(left.text,left.length,'"')))){
        fail(c,origin,"macro token paste must form exactly one preprocessing token");return 0;
    }
    return 1;
}
static int join_tokens(Context *c,Token left,Token right,Token third,U32 origin,Token *out){
    if(!appendable(c,left,right,origin))return 0;
    const U32 room=PP_TEXT_CAP-ngenerated;
    U8 *const start=generated_bytes+ngenerated;
    Writer w={start,room};
    if(left.length>room||right.length>room-left.length||
       third.length>room-left.length-right.length||
       !write_operand(c,&w,left)||!write_operand(c,&w,right)){
        fail(c,origin,"intermediate token paste exceeds 128 KiB");return 0;
    }
    if(!lex_join(c,start,room-w.room,origin,out))return 0;
    if(has_token(third)){
        /* C11 leaves association unspecified. Match the pinned oracle:
         * validate the left reduction, append once, then validate again. */
        if(!appendable(c,*out,third,origin))return 0;
        if(!write_operand(c,&w,third)){fail(c,origin,"intermediate token paste exceeds 128 KiB");return 0;}
        if(!lex_join(c,start,room-w.room,origin,out))return 0;
    }
    out->flags=left.flags&SPACE;out->pads=left.pads;
    ngenerated+=room-w.room;
    return 1;
}
static Token endpoint(const Plan *p,List arg,U32 origin,int left){
    if(p->param){
        const U32 edge=left?arg.tail:arg.head;
        return edge?tape[edge-1].tok:(Token){0};
    }
    return (Token){.text=p->text,.length=p->length,.origin=origin,
                   .kind=p->kind,.flags=p->flags&SPACE};
}
static int reduce_paste(Context *c,Token a,Token b,Token third,U8 site,U32 origin,Token *out){
    if(!has_token(a)){
        a=b;b=third;third=(Token){0};
        if(!has_token(a)){a=b;b=(Token){0};}
        if(!has_token(a)){*out=a;return 1;}
        a.flags=(a.flags&~SPACE)|(site&SPACE);
        a.pads=0; /* remove an empty left side's right outside boundary */
    }else if(!has_token(b)){
        b=third;third=(Token){0};
    }
    if(!has_token(b)){*out=a;return 1;}
    return join_tokens(c,a,b,third,origin,out);
}
static List operand(const Plan *p,const Argument args[ARG_SLOTS]){
    return p->param?args[p->param-1].pasted:(List){0};
}
static int prepare_pastes(Context *c,const Function *f,const Argument args[ARG_SLOTS],
                         U32 origin,Paste out[PASTE_SITES]){
    for(U32 i=f->first_paste;i;){
        const Plan *left=plans+f->first+i-1,*middle=left+1;
        const U32 operands=(left->flags&PASTE_CHAIN)?3:2;
        const Plan *right=left+operands-1;
        const List a=operand(left,args),b=operand(middle,args);
        const List tail=operands==3?operand(right,args):b;
        const Token x=endpoint(left,a,origin,1),y=endpoint(middle,b,origin,0);
        const Token z=operands==3?endpoint(right,tail,origin,0):(Token){0};
        *out=(Paste){.prefix=a.head!=a.tail?a.head:0,.prefix_stop=a.tail,
                     .suffix=tail.head?tape[tail.head-1].next:0,.operands=(U8)operands,
                     .leading=left->param?pad(left->flags&SPACE):0,
                     .trailing=right->param?PAD_FENCE:0};
        if(operands==3&&b.head!=b.tail){
            /* These seams touch different middle tokens and do not need
             * a joined intermediate. Borrow the strict middle interior. */
            const U32 next=tape[b.head-1].next;
            out->interior=next!=b.tail?next:0;out->interior_stop=b.tail;
            out->edges=2;
            if(!reduce_paste(c,x,y,(Token){0},left->flags,origin,&out->first)||
               !reduce_paste(c,endpoint(middle,b,origin,1),z,(Token){0},middle->flags,origin,&out->last))
                return 0;
        }else {
            if(!reduce_paste(c,x,y,z,left->flags,origin,&out->first))return 0;
            out->edges=has_token(out->first);
        }
        ++out;i=left->next_paste;
    }
    return 1;
}
static int emit(Context*c,Sink*s,Token t){
    static const U8 gap=' ';
    if(s->final&&s->count&&needs_gap(s->last,t)&&!pp_macro_emit(&gap,1,c->file,t.origin,0)){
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
static int emit_compound(Context *c,Sink *out,Token name,const Replacement *r,U32 depth);
static int stream_source(Context *c,Sink *out,Token name,const Replacement *r,U32 source,U32 depth){
    const U8 *p=pp_compound_source(r);
    const int names=pp_source_has_names(r);
    const enum SourceLeaf want=pp_source_has_string_tail(r)?LEAF_STRING:LEAF_INTEGER;
    int compound_seen=0;
    Token t;
    for(U32 at=0;raw_token(c,p,&at,source,&t,0);){
        if(!t.origin)t.pads=then_pad(name.pads,pad(name.flags&SPACE));
        t.origin=name.origin;t.flags&=SPACE; /* expansion, not literal source */
        if(names&&t.kind==IDENTIFIER){
            const AliasToken leaf=pp_source_leaf(t.text,t.length,want);
            if(leaf.kind==ALIAS_COMPOUND){
                if(compound_seen){fail(c,name.origin,PP_GROUP_FANOUT_ERROR);return 0;}
                compound_seen=1;
                if(depth==PP_GROUP_DEPTH){fail(c,name.origin,"grouped macro expansion nesting exceeds 64");return 0;}
                const Replacement *child=leaf.replacement;
                const int named=pp_named_integer_group(child);
                const U32 slot=r->compound.offset[1];
                if(named&&!pp_group_enter(slot,child->compound.offset[1])){
                    fail(c,name.origin,PP_GROUP_CYCLE_ERROR);return 0;
                }
                const int ok=emit_compound(c,out,t,child,depth+1);
                if(named)pp_group_leave(slot);
                if(!ok)return 0;
                continue;
            }
            if(!leaf.length){
                fail(c,name.origin,want==LEAF_INTEGER?PP_GROUP_LEAF_ERROR:
                    "quoted-tail macro prefix must resolve to one string token or an ordinary unbound identifier");
                return 0;
            }
            t.length=leaf.length;
            if(leaf.kind==ALIAS_QUOTED){
                t.text=leaf.replacement->bytes;t.kind=LITERAL;
            }else{
                t.text=leaf.text;
                if(leaf.kind==ALIAS_UNBOUND)t.flags|=NO_LOOKUP;
                else t.kind=NUMBER;
            }
        }
        /* The tape sees semantic SPACE, not the lexical fence the
         * dense sink may need after 0xE or an unbound literal prefix. */
        if(!emit(c,out,t))return 0;
    }
    if(c->reason)c->bad=name.origin;
    return !c->reason;
}
int pp_source_emit(const Replacement *r,U32 source,U32 file,U32 origin){
    Context c={.file=file};
    Sink out={.final=1};
    if(stream_source(&c,&out,(Token){.origin=origin},r,source,1))return 1;
    pp_macro_error(file,c.bad,c.reason);
    return 0;
}
static int emit_compound(Context *c,Sink *out,Token name,const Replacement *r,U32 depth){
    static const U8 left='(',minus='-',right=')';
    const U32 source=pp_compound_source_length(r);
    if(source&&pp_source_has_names(r))return stream_source(c,out,name,r,source,depth);
    const U32 shape=r->size,negative=(shape&GROUP_NEG)!=0;
    const U32 rhs=pp_group_length(r,1);
    Token close={.text=&right,.length=1,.origin=name.origin,.kind=PUNCT};
    if(out->final){
        /* The outer tokens cannot join neighbours. All tokens share
         * one origin, so write the final spelling without padding. */
        if(!pp_compound_emit(r,c->file,name.origin)){
            fail(c,name.origin,"function macro output exceeds capacity");return 0;
        }
        /* The final sink observes only empty or newly appended, not
         * atom count. The borrowed span is a single nonempty append. */
        out->last=close;out->count+=source?1:3+negative+2*(rhs!=0);out->pads=0;
        return 1;
    }
    if(source)return stream_source(c,out,name,r,source,depth);
    const Token open={.text=&left,.length=1,.origin=name.origin,.kind=PUNCT,
                      .pads=then_pad(name.pads,pad(name.flags&SPACE))};
    if(!emit(c,out,open))return 0;
    if(negative){
        const Token sign={.text=&minus,.length=1,.origin=name.origin,.kind=PUNCT,
                          .flags=(shape&GROUP_OPEN_SPACE)?SPACE:0};
        if(!emit(c,out,sign))return 0;
    }
    Token number={.text=pp_group_number(r,0),.length=pp_group_length(r,0),.origin=name.origin,
                  .kind=NUMBER,.flags=(shape&(negative?GROUP_NEG_SPACE:GROUP_OPEN_SPACE))?SPACE:0};
    if(!emit(c,out,number))return 0;
    if(rhs){
        const Token sub={.text=&minus,.length=1,.origin=name.origin,.kind=PUNCT,
                         .flags=(shape&GROUP_BEFORE_SUB_SPACE)?SPACE:0};
        if(!emit(c,out,sub))return 0;
        number.text=pp_group_number(r,1);number.length=rhs;
        number.flags=(shape&GROUP_AFTER_SUB_SPACE)?SPACE:0;
        if(!emit(c,out,number))return 0;
    }
    close.flags=(shape&GROUP_CLOSE_SPACE)?SPACE:0;
    return emit(c,out,close);
}
static int expand(Context *c,Cursor r,Sink *out,U32 depth);
enum Split { CONTENT, COMMA, CLOSE };
static enum Split split(Token t,U32 *depth,const Function *fn,U32 arg){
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
static int complete(Context*c,const Function *fn,U32 arg,U32 n,enum Split event,U32 at){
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
static int collect(Context*c,Cursor *r,Argument args[ARG_SLOTS],const Function *fn,U32 origin){
    Cursor start=*r;
    U32 depth=0,n=0,arg=0;
    List list={0};
    Token t;
    while(read(r,&t)){
        const enum Split event=split(t,&depth,fn,arg);
        const U32 bit=1u<<arg;
        if(event==CONTENT){
            if(fn->pasted&bit){
                if(!n)t.pads=0;
                if(!push(c,&list,t))return 0;
            }
            n++;continue;
        }
        const int save=complete(c,fn,arg,n,event,t.origin);
        if(save<=0)return !save;
        if(fn->pasted&bit)args[arg]=(Argument){.raw={.node=list.head,.remaining=n},.pasted=list};
        else if((fn->used|fn->quoted)&bit){
            args[arg].raw=start;args[arg].raw.remaining=n;args[arg].raw.trim=1;
        }
        if(event==CLOSE)return 1;
        arg++;start=*r;n=0;list=(List){0};
    }
    fail(c,origin,"unterminated function macro invocation on this line");return 0;
}
static int substitute(Context*c,const Function *fn,const Argument args[ARG_SLOTS],
                      U32 origin,Sink *out,U32 depth){
    /* Only ordinary uses are prescanned. A quote retains the original
     * cursor and is serialized upon an actual spelling observation. */
    Expanded expanded[ARG_SLOTS];
    Quote quotes[ARG_SLOTS];
    for(U32 i=0;i<argument_slots(fn);i++){
        const U32 bit=1u<<i;
        if(fn->quoted&bit)quotes[i]=(Quote){.raw=&args[i].raw};
        if(fn->used&bit){
            Sink arg={0};
            if(!expand(c,args[i].raw,&arg,depth+1))return 0;
            expanded[i]=(Expanded){arg.tape.head,arg.pads};
        }
    }
    Paste pastes[PASTE_SITES];
    if(fn->first_paste&&!prepare_pastes(c,fn,args,origin,pastes))return 0;
    /* Do not disable the callee until its arguments are prescanned: a
     * same-name call in an argument remains independently eligible. */
    const U32 bit=1u<<(fn->slot&31u);
    U32 *set=disabled+(fn->slot>>5);
    *set|=bit;
    Cursor body={.fn=fn,.expanded=expanded,.quotes=quotes,.pastes=pastes,
                 .remaining=(U32)-1,.origin=origin};
    const int ok=expand(c,body,out,depth+1);
    *set^=bit;
    return ok;
}
static int call(Context*c,const Function *fn,Cursor *r,Token name,Sink *out,U32 depth){
    if(depth==EXP_DEPTH){fail(c,name.origin,"function macro expansion nesting exceeds 32");return 0;}
    Argument args[ARG_SLOTS];
    return collect(c,r,args,fn,name.origin)&&substitute(c,fn,args,name.origin,out,depth);
}
static int expand(Context *c,Cursor r,Sink *out,U32 depth){
    Token t;
    while(!c->reason&&read(&r,&t)){
        if(may_call(t)){
            const Replacement *v=pp_replacement(t.text,t.length);
            if(v){
                const U8 *text=pp_spelling(v);
                U32 length=pp_spelling_size(v);
                U8 kind=NUMBER, flags=0;
                if(length&PP_SPECIAL){
                    const Replacement *callee=v;
                    if(pp_is_alias(v)){
                        const AliasToken terminal=pp_alias_token(v);
                        switch(terminal.kind){
                        case ALIAS_NUMBER: break;
                        case ALIAS_OPERATOR: kind=PUNCT;break;
                        case ALIAS_UNBOUND:
                            /* Do not silently treat unknown implementation
                             * spellings (e.g. __LINE__, _Pragma) as C names. */
                            if(pp_reserved_name(terminal.text,terminal.length)){
                                fail(c,t.origin,"object alias to an unbound reserved identifier is unsupported");
                                return 0;
                            }
                            kind=IDENTIFIER;flags=NO_LOOKUP;break;
                        case ALIAS_CYCLE:
                            fail(c,t.origin,"cyclic object alias in function macro expansion is unsupported");
                            return 0;
                        case ALIAS_FUNCTION:
                            callee=terminal.replacement;
                            goto function_terminal;
                        case ALIAS_COMPOUND:
                            callee=terminal.replacement;
                            goto compound_terminal;
                        case ALIAS_QUOTED:
                            callee=terminal.replacement;
                            goto quoted_terminal;
                        }
                        text=terminal.text;length=terminal.length;
                        goto object_terminal;
                    }
                    if(pp_is_operator(v)){
                        length=pp_operator_length(v);kind=PUNCT;
                        goto object_terminal;
                    }
                    if(pp_is_compound(v))goto compound_terminal;
                    if(pp_is_quoted(v))goto quoted_terminal;
function_terminal: {
                        const Function *fn=&callee->fn;
                        const int alias=callee!=v;
                        const U32 slot=fn->slot;
                        if(disabled[slot>>5]&(1u<<(slot&31u))){
                            if(alias){fail(c,t.origin,"object alias to an active function macro is unsupported");return 0;}
                            t.flags|=NO_LOOKUP;
                        }else if(consume_open(&r)){
                            /* Every alias frame is already exhausted after
                             * the opening token comes from this cursor. */
                            const U32 before=out->count;
                            out->pads=then_pad(out->pads,then_pad(t.pads,pad(t.flags&SPACE)));
                            if(!call(c,fn,&r,t,out,depth))return 0;
                            out->pads=then_pad(out->pads,PAD_FENCE);
                            Cursor look=r;
                            if(out->count!=before&&may_call(out->last)&&consume_open(&look)&&!boundary(c,out->last))return 0;
                            continue;
                        }else if(alias){
                            fail(c,t.origin,"object alias to a function macro requires a call in the same token cursor");
                            return 0;
                        }
                        goto emit_current; /* bare or actually disabled direct name */
                    }
compound_terminal:
                    if(!emit_compound(c,out,t,callee,1))return 0;
                    continue;
quoted_terminal:
                    text=callee->bytes;length=pp_quoted_length(callee);kind=LITERAL;
                }
object_terminal:
                t.pads=then_pad(t.pads,pad(t.flags&SPACE));
                if(!length){
                    out->pads=then_pad(out->pads,then_pad(t.pads,PAD_FENCE));
                    continue;
                }
                t.text=text;t.length=length;t.kind=kind;t.flags=flags;
            }
        }
emit_current:
        if(!emit(c,out,t))return 0;
    }
    if(r.remaining)out->pads=then_pad(out->pads,r.pads);
    return !c->reason;
}
static int collect_raw(Context*c,const Function *fn,const U8*p,U32 *pos,U32 end,
                       U32 origin,Argument args[ARG_SLOTS]){
    U32 depth=0,arg=0,n=0;
    List list={0};
    Token t;
    while(raw_token(c,p,pos,end,&t,0)){
        if(t.kind==IDENTIFIER){
            const char *why=pp_va_error(pp_va_word(t.text,t.length));
            if(why){fail(c,t.origin,why);return 0;}
        }
        const enum Split event=split(t,&depth,fn,arg);
        const int kept=((fn->used|fn->quoted|fn->pasted)&(1u<<arg))!=0;
        if(event==CONTENT){
            if(kept&&!push(c,&list,t))return 0;
            n++;
            continue;
        }
        const int save=complete(c,fn,arg,n,event,t.origin);
        if(save<=0)return !save;
        if(kept)args[arg]=(Argument){.raw={.node=list.head,.remaining=n},.pasted=list};
        if(event==CLOSE)return 1;
        arg++;list=(List){0};n=0;
    }
    fail(c,origin,"unterminated function macro invocation on this line");return 0;
}
int pp_macro_expand(const Replacement *r,const U8*p,U32 open,U32 end,U32 limit,
                    U32 file,U32 origin,U32 *after){
    ntape=ngenerated=0;
    Context c={.file=file};
    U32 pos=open+1;
    Argument args[ARG_SLOTS];
    if(collect_raw(&c,&r->fn,p,&pos,end,origin,args)){
        Sink output={.final=1};
        if(substitute(&c,&r->fn,args,origin,&output,0)&&output.count&&may_call(output.last)){
            U32 next;
            if(pp_macro_open(p,pos,end,limit,&next)!=0)boundary(&c,output.last);
        }
    }
    if(c.reason){pp_macro_error(file,c.bad,c.reason);return 0;}
    *after=pos;return 1;
}
