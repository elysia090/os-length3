/* Independent restricted file expansion. Owner resolves requests in native
 * rooted FS or an explicit browser map. No implicit I/O or runtime imports. */
#include "../compiler/core.h"
#include "preprocess.h"
#include "condition.h"
#include <stdint.h>
enum { CAP=PP_TEXT_CAP, FILES=PP_FILES, DEPTH=16, GROUPS=64, MAC_NAME=64,
       RAW=256*1024, MAPPINGS=4096, MACROS=256,
       HOSTED_RAW=COZAIC_WIDE_HOST?16*1024*1024:1024*1024,
       HOSTED_FILE=COZAIC_WIDE_HOST?12*1024*1024:768*1024,
       /* Each mapping owns at least one expanded byte. The large
        * profile's zero-initialized reserve cannot fill before text. */
       HOSTED_MAPPINGS=COZAIC_LARGE_HOST?COZAIC_HOSTED_INPUT_CAP:
                       COZAIC_WIDE_HOST?32768:8192 };
_Static_assert(PP_TEXT_CAP <= COZAIC_INPUT_CAP, "expanded text must fit compiler input");
#define NO_FILE ((U32)-1)
enum { SKIP_TAKEN=128, SKIP_LEVEL=127 };
/* Three tag bits distinguish a trigraph and the four splice widths.
 * A source change always frees its two record bytes. */
enum { ORIGIN_BLOCK=1u<<12, ORIGIN_BLOCKS=FILES+HOSTED_RAW/ORIGIN_BLOCK };
enum Predicate { NO_PREDICATE, TEST_DEFINED, TEST_UNDEFINED, TEST_EXPRESSION };

typedef struct {
    U8 name[PP_PATH_CAP];
    U32 start,n,path_hash;
    uint16_t origin_blocks,origin_first,name_length,directory_length;
    U8 once,structured,mapped,user;
} File;
typedef struct {
    U32 logical,physical,line,record;
    uint16_t block,remaining;
} LineCursor;
/* Alternate branches need one "else seen" bit per open level. File
 * indices are bounded, so the counters and comment occupy one word.
 * The top skip bit records a previous accepted arm at the first
 * inactive depth, only while that group may still switch branches. */
typedef struct {
    U32 pos,site;
    U32 presumed_base,physical_base,presumed_name_length;
    U8 file,groups,skip,system,alternate[GROUPS/8];
} Frame;
typedef struct { const U8 *text; U32 length; U8 system; } IncludeDir;
typedef struct {
    U8 name[PP_PATH_CAP];
    IncludeDir dirs[PP_INCLUDE_DIRS+3];
    U32 length,from,site,file,next,count,parents;
    int relative;
} IncludeSearch;
_Static_assert(FILES<=UINT8_MAX&&GROUPS%8==0&&(unsigned)GROUPS<=SKIP_LEVEL,
               "bounded frame indices and flags");
/* Wide native input still packs file identity and offset in one word. */
enum { SPAN_OFFSET_BITS=COZAIC_WIDE_HOST?24:20, SPAN_OFFSET_MASK=(1u<<SPAN_OFFSET_BITS)-1u,
       SPAN_LITERAL=1u<<(SPAN_OFFSET_BITS+6) };
_Static_assert((unsigned)HOSTED_FILE<=SPAN_OFFSET_MASK&&FILES<=64u,"source location fits a span word");
typedef struct { U32 end,location; } Span;
/* Macro names and plans borrow immutable source or option spellings. */
typedef struct { const U8 *name; U32 hash; uint16_t bucket,length; Replacement replacement; } Macro;

enum { MAC_NAME_MASK=MAC_NAME-1 };
_Static_assert(MAC_NAME==64,"macro name length occupies six hash bits");

/* Physical checkpoints every 4 KiB bound backward lookups. The cursor
 * on each active include frame handles increasing logical offsets.
 * See test/perf/preprocessing.md for the scaling and control cases. */
enum { LINE_INTERVAL=4096, LINE_INDEX_CAP=1+HOSTED_RAW/LINE_INTERVAL+FILES,
       LINE_POSITION_BITS=SPAN_OFFSET_BITS, LINE_POSITION_MASK=SPAN_OFFSET_MASK };
_Static_assert(LINE_INDEX_CAP<=UINT16_MAX&&(unsigned)HOSTED_FILE<LINE_POSITION_MASK&&
               (COZAIC_WIDE_HOST?ORIGIN_BLOCK/2<=UINT16_MAX:ORIGIN_BLOCK/2<(1u<<(32-LINE_POSITION_BITS))),
               "line and origin indices fit a compact checkpoint");
/* A checkpoint can pass its physical interval boundary by one
 * trigraph or splice. Pack that skip with the logical offset.
 * A wide line count leaves too few bits for changes in an origin
 * block, so store the two independently in that profile. */
#if COZAIC_WIDE_HOST
typedef struct { U32 logical_and_skip,line; uint16_t changes; } LineCheckpoint;
#else
typedef struct { U32 logical_and_skip,line_and_changes; } LineCheckpoint;
#endif
static LineCheckpoint line_index[LINE_INDEX_CAP];
typedef struct { LineCursor cursor; U32 file; } FrameLineCursor;
typedef struct { uint16_t first,count; } FileLineIndex;
static FrameLineCursor frame_lines[DEPTH];
static FileLineIndex file_lines[FILES];
static U32 usable_line_cursors,nline_anchors;
static uint64_t indexed_lines;

static U8 raw[HOSTED_RAW+1u], needed[PP_PATH_CAP], user_prefix[PP_PATH_CAP], system_prefix[PP_PATH_CAP];
static U8 *error_end,error_byte;
enum { PATH_BUCKETS=128, PATH_BUCKET_MASK=PATH_BUCKETS-1 };
_Static_assert(FILES*2<=PATH_BUCKETS&&(PATH_BUCKETS&PATH_BUCKET_MASK)==0,
               "keep the file index at most half full");
static U8 path_files[PATH_BUCKETS], dependency_files[FILES];
static U32 ndeps,needed_length,needed_hash,needed_bucket;
static const U8 builtin_include[]="<cozaic>/";
static const U8 stdatomic_header[]=
#include "headers/stdatomic.inc"
;
static const U8 tgmath_header[]=
#include "headers/tgmath.inc"
;
typedef struct { const U8 *text; U32 length; } StandardHeader;
static File files[FILES];
static Frame f[DEPTH];
static Span spans[HOSTED_MAPPINGS];
static U32 last_span_start;
static uint16_t origin_counts[ORIGIN_BLOCKS];
static U32 norigin_counts;
static Macro macros[PP_MACRO_CAP];
static uint16_t macro_initial[256];
enum { MAC_BUCKET_BITS=13, MAC_BUCKETS=1u<<MAC_BUCKET_BITS, MAC_BUCKET_MASK=MAC_BUCKETS-1 };
_Static_assert((unsigned)PP_MACRO_CAP<MAC_BUCKETS&&MAC_BUCKETS<=UINT16_MAX,"compact macro index with vacant buckets");
static uint16_t macro_buckets[MAC_BUCKETS];
static U32 nfile,nraw,nf,ns,nout,nmac,status,names_low,extended_macros;
static int target_profile,no_system_includes,compact_comments;
static U32 nuser_dirs,user_prefix_used,system_prefix_length;
static struct { uint16_t offset,length; } user_dirs[PP_INCLUDE_DIRS];
static IncludeSearch search;
static U32 diag_file,diag_off;
static const char *err;

/* A word is used only within the already bounded byte span. Testing
 * for any matching lane is independent of the host byte order. */
#define BYTE_LANES UINT64_C(0x0101010101010101)
#define BYTE_HIGH (BYTE_LANES<<7)
static inline uint64_t source_word(const U8 *p){
    uint64_t word;
    HOST_COPY(&word,p,sizeof word);
    return word;
}
static inline uint64_t has_byte(uint64_t word,U32 byte){
    const uint64_t different=word^(BYTE_LANES*byte);
    return (different-BYTE_LANES)&~different&BYTE_HIGH;
}
static U32 slen(const U8*p){U32 n=0;while(p[n])n++;return n;}
static void copy(U8*dst,const U8*src,U32 n){for(U32 i=0;i<n;i++)dst[i]=src[i];}
static int equal(const U8*a,const U8*b,U32 n){for(U32 i=0;i<n;i++)if(a[i]!=b[i])return 0;return 1;}
static int token(const U8*p,U32 a,U32 b,const char*s){U32 n=slen((const U8*)s);return n==b-a&&equal(p+a,(const U8*)s,n);}
static void error(U32 file,U32 off,const char *msg){
    if(!err){diag_file=file;diag_off=off;err=msg;}
    status=PP_ERROR;
}
static U32 expanded_capacity(void){
    return COZAIC_WIDE_HOST&&target_profile?COZAIC_HOSTED_INPUT_CAP:CAP;
}
static U8 *append(U32 n,U32 file,U32 off,int literal){
    if(!n||err)return 0;
    if(n>expanded_capacity()-nout){
        error(file,off,target_profile?"expanded source exceeds " COZAIC_HOSTED_INPUT_SIZE:
                       "expanded source exceeds 128 KiB");return 0;
    }
    Span *s=ns?spans+ns-1:0;
    const U32 location=(file<<SPAN_OFFSET_BITS)|off|(literal?SPAN_LITERAL:0u);
    if(s&&s->location+(literal?s->end-last_span_start:0u)==location)s->end+=n;
    else {
        if(ns==(target_profile?HOSTED_MAPPINGS:MAPPINGS)){error(file,off,"too many source locations");return 0;}
        last_span_start=nout;
        spans[ns++]=(Span){nout+n,location};
    }
    U8 *start=compiler_input()+nout;
    nout+=n;
    return start;
}
static void put(const U8 *p,U32 n,U32 file,U32 off,int literal){
    U8 *start=append(n,file,off,literal);
    if(start)copy(start,p,n);
}
HOST_NOINLINE int pp_macro_emit(const U8 *p,U32 n,U32 file,U32 off,int literal){
    put(p,n,file,off,literal);
    return !err;
}
U8 *pp_macro_output(U32 *room){*room=expanded_capacity()-nout;return compiler_input()+nout;}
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
/* The first byte rejects names outside the live initials. Other
 * lookups hash the entire spelling and stop at an empty bucket.
 * A hash match still verifies the spelling. See test/perf/preprocessing.md. */
static inline U32 macro_hash(const U8 *p,U32 length){
    U32 hash=name_key(p,length);
    for(U32 i=3;i<length;i++)hash=(hash^p[i])*16777619u;
    const U32 mixed=(hash^(hash>>16))*0x9e3779b1u;
    return (mixed&~(U32)MAC_NAME_MASK)|(length&MAC_NAME_MASK);
}
static int encoded_spelling(const U8 *p,U32 n){
    for(U32 i=0;i<n;i++)if(p[i]>=128||p[i]=='\\')return 1;
    return 0;
}
static U32 encoded_macro_hash(const U8 *p,U32 length){
    U32 hash=2166136261u;
    for(U32 at=0;at<length;)hash=(hash^pp_name_code(p,&at,length))*16777619u;
    return (hash^(hash>>16))*0x9e3779b1u;
}
static inline U32 macro_bucket(U32 hash){return hash>>(32-MAC_BUCKET_BITS);}
static int by_hash(const U8 *p,U32 n,U32 hash,int encoded){
    for(U32 i=macro_bucket(hash);macro_buckets[i];i=(i+1u)&MAC_BUCKET_MASK){
        const U32 slot=macro_buckets[i]-1u;
        const Macro *m=macros+slot;
        if(m->hash==hash&&((m->length==n&&equal(m->name,p,n))||
                          (encoded&&pp_same_name(m->name,m->length,p,n))))return (int)slot;
    }
    return -1;
}
static void add_macro(const U8 *name,U32 length,U32 hash,Replacement replacement){
    U32 i=macro_bucket(hash);
    while(macro_buckets[i])i=(i+1u)&MAC_BUCKET_MASK;
    ++macro_initial[name[0]];
    replacement.slot=(uint16_t)nmac;
    macros[nmac]=(Macro){name,hash,(uint16_t)i,(uint16_t)length,replacement};
    macro_buckets[i]=(uint16_t)++nmac;
}
/* Shift a probe entry only if its lookup would cross the new hole.
 * The final empty bucket terminates every affected probe sequence. */
static void remove_macro_bucket(U32 slot){
    U32 empty=macros[slot].bucket;
    for(U32 i=(empty+1u)&MAC_BUCKET_MASK;macro_buckets[i];i=(i+1u)&MAC_BUCKET_MASK){
        Macro *m=macros+macro_buckets[i]-1u;
        const U32 home=macro_bucket(m->hash);
        if(((empty-home)&MAC_BUCKET_MASK)<((i-home)&MAC_BUCKET_MASK)){
            macro_buckets[empty]=macro_buckets[i];
            m->bucket=(uint16_t)empty;
            empty=i;
        }
    }
    macro_buckets[empty]=0;
}
static int by_name(const U8 *p,U32 n){
    if(!n||n>UINT16_MAX)return -1;
    if(!macro_initial[p[0]]&&!(extended_macros&&(p[0]=='\\'||p[0]>=128)))return -1;
    const int encoded=extended_macros&&encoded_spelling(p,n);
    return by_hash(p,n,encoded?encoded_macro_hash(p,n):macro_hash(p,n),encoded);
}
const Replacement *pp_replacement(const U8 *name,U32 length){
    const int hit=by_name(name,length);
    return hit<0?0:&macros[hit].replacement;
}
void pp_macro_rebase(U32 first,const uint16_t *offsets){
    for(U32 i=0;i<nmac;i++){
        Replacement *r=&macros[i].replacement;
        if(r->count&&r->first>=first)r->first=offsets[r->first];
    }
}
static void forget_macro(const U8*p,U32 n){
    const int hit=by_name(p,n);
    if(hit<0)return;
    Replacement *removed=&macros[hit].replacement;
    --macro_initial[macros[hit].name[0]];
    extended_macros-=encoded_spelling(macros[hit].name,macros[hit].length);
    pp_macro_forget(removed->first,removed->count);
    remove_macro_bucket((U32)hit);
    const U32 tail=--nmac;
    if((U32)hit!=tail){
        macro_buckets[macros[tail].bucket]=(uint16_t)((U32)hit+1u);
        macros[hit]=macros[tail];
        macros[hit].replacement.slot=(uint16_t)hit;
    }
}
static int is_end(const U8*p,U32 a,U32 end){
    return pp_trivia_end(p,a,end)==end;
}
static void error_directive(const U8 *p,U32 sharp,U32 end,U32 file,U32 site){
    /* The directive ends preprocessing. Borrow its spelling and
     * preserve the byte needed by physical source coordinates at EOF. */
    error_end=raw+files[file].start+end;
    error_byte=*error_end;*error_end=0;
    error(file,site,(const char *)(p+sharp));
}
const char *pp_pragma_text(const U8 *p,U32 a,U32 end,U32 file){
    a=pp_trivia_end(p,a,end);
    U32 b=name_end(p,a,end);
    if(token(p,a,b,"once")&&is_end(p,b,end)){
        files[file].once=1;
        return 0;
    }
    if(!token(p,a,b,"STDC"))return 0;
    a=pp_trivia_end(p,b,end);
    b=name_end(p,a,end);
    if(!token(p,a,b,"FP_CONTRACT")&&!token(p,a,b,"FENV_ACCESS")&&
       !token(p,a,b,"CX_LIMITED_RANGE"))return "unknown STDC pragma";
    a=pp_trivia_end(p,b,end);
    b=name_end(p,a,end);
    if((!token(p,a,b,"ON")&&!token(p,a,b,"OFF")&&!token(p,a,b,"DEFAULT"))||
       !is_end(p,b,end))return "STDC pragma requires ON, OFF, or DEFAULT";
    /* Separate operations are used even when contraction is permitted.
     * FP instructions read the hardware environment at execution time. */
    return 0;
}
static U32 line_end(const U8 *p,U32 at,U32 n){
    while(at<n&&p[at]!='\n')++at;
    return at;
}
typedef struct { U32 scan,comment_start,comment_end; } LinePrefix;
/* Only a newline outside a comment can end a preprocessing line.
 * Retain comment bytes in the borrowed spelling so existing output
 * can render ordinary source verbatim and still resolve its origins.
 * Dispatch and copy/expansion consume the same leading scan. */
static U32 logical_line_end(const U8*p,U32 a,U32 n,U32 file,LinePrefix *prefix){
    for(;;){
        a=space(p,a,n);
        if(!block_comment(p,a,n))break;
        const U32 stop=comment_end(p,a,n);
        if(!stop){error(file,a,"unterminated block comment in source file");return n;}
        if(!prefix->comment_end){prefix->comment_start=a;prefix->comment_end=stop;}
        a=stop;
    }
    if(line_comment(p,a,n)){prefix->scan=a;return line_end(p,a+2,n);}
    prefix->scan=a;
    U32 scalar_end=0;
    while(a<n&&p[a]!='\n'){
        /* Only these bytes can change where the logical line ends.
         * After a hit, use the original scanner through that word. */
        if(a>=scalar_end){
            while(n-a>=sizeof(uint64_t)){
                const uint64_t word=source_word(p+a);
                if(has_byte(word,'\n')||has_byte(word,'/')||has_byte(word,'\'')||has_byte(word,'"'))break;
                a+=sizeof word;
            }
            if(a==n||p[a]=='\n')break;
            scalar_end=n-a<sizeof(uint64_t)?n:a+sizeof(uint64_t);
        }
        if(block_comment(p,a,n)){
            const U32 stop=comment_end(p,a,n);
            if(!stop){error(file,a,"unterminated block comment in source file");return n;}
            if(!prefix->comment_end){prefix->comment_start=a;prefix->comment_end=stop;}
            a=stop;
        }else if(line_comment(p,a,n))return line_end(p,a+2,n);
        else if(p[a]=='\''||p[a]=='"'){
            const U32 stop=quoted_end(p,a,n);
            if(!stop)return line_end(p,a+1,n);
            a=stop;
        }else ++a;
    }
    return a;
}
static void register_macro(const U8 *name,U32 length,const U8 *p,U32 value,U32 end,
                           U32 file,U32 start,int function_like){
    const int encoded=encoded_spelling(name,length);
    const U32 hash=encoded?encoded_macro_hash(name,length):macro_hash(name,length);
    const int prior=by_hash(name,length,hash,encoded);
    if(prior>=0){
        if(!pp_macro_same(&macros[prior].replacement,p+value,end-value,function_like))
            error(file,start,"conflicting macro definition");
        return;
    }
    if(nmac==(target_profile?PP_MACRO_CAP:MACROS)){
        error(file,start,function_like?"too many macros":"too many object-like macros");return;
    }
    Replacement r;
    U32 bad=value;
    const char *why=pp_macro_define(p,value,end,&r,&bad,function_like,target_profile);
    if(why){error(file,bad,why);return;}
    add_macro(name,length,hash,r);
    extended_macros+=(U32)encoded;
}
static int protected_macro(const U8 *p,U32 start,U32 end,U32 file){
    static const char *const reserved[]={
        "__STDC__", "__STDC_HOSTED__", "__STDC_VERSION__", "__DATE__",
        "__TIME__", "__FILE__", "__LINE__", "__STDC_UTF_16__", "__STDC_UTF_32__",
    };
    if(target_profile)for(U32 i=0;i<sizeof reserved/sizeof *reserved;i++){
        if(token(p,start,end,reserved[i])){
            error(file,start,"standard predefined macro cannot be redefined or undefined");return 1;
        }
    }
    return 0;
}
static int macro_name(const U8*p,U32 start,U32 end,U32 file){
    if(end==start){error(file,start,"expected object-like macro name");return 0;}
    const char *why=pp_va_error(pp_va_word(p+start,end-start));
    if(why){error(file,start,why);return 0;}
    if(token(p,start,end,"defined")){error(file,start,"defined cannot be a macro name");return 0;}
    if(end-start>(target_profile?UINT16_MAX:MAC_NAME_MASK)){
        error(file,start,"macro name exceeds capacity");return 0;
    }
    if(encoded_spelling(p+start,end-start)&&!pp_valid_name(p+start,end-start)){
        error(file,start,"invalid extended macro identifier");return 0;
    }
    return !protected_macro(p,start,end,file);
}
static void define_macro(const U8*p,U32 a,U32 end,U32 file){
    const U32 start=pp_trivia_end(p,a,end),stop=name_end(p,start,end);
    if(!macro_name(p,start,stop,file))return;
    const int function_like=stop<end&&p[stop]=='(';
    const U32 value=function_like?stop:pp_trivia_end(p,stop,end);
    if(!function_like&&stop<end&&value==stop){
        error(file,stop,"object-like macro requires a separator before the replacement");return;
    }
    register_macro(p+start,stop-start,p,value,end,file,start,function_like);
}
static void undef_macro(const U8*p,U32 a,U32 end,U32 file){
    const U32 start=pp_trivia_end(p,a,end),stop=name_end(p,start,end);
    if(stop==start||stop-start>(target_profile?UINT16_MAX:MAC_NAME_MASK)||!is_end(p,stop,end)){
        error(file,start,"#undef requires one bounded macro name");return;
    }
    const char *why=pp_va_error(pp_va_word(p+start,stop-start));
    if(why){error(file,start,why);return;}
    if(token(p,start,stop,"defined")){error(file,start,"defined cannot be a macro name");return;}
    if(!protected_macro(p,start,stop,file))forget_macro(p+start,stop-start);
}
static int condition(Frame *q,const U8 *p,U32 a,U32 end){
    const char *why;
    U32 head;
    if(!pp_macro_tokens(p,a,end,q->file,1,nmac,&head))return 0;
    const int selected=pp_condition(head,end,&a,&why);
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
    const U32 start=pp_trivia_end(p,a,end),stop=name_end(p,start,end);
    if(stop==start||stop-start>(target_profile?UINT16_MAX:MAC_NAME_MASK)||!is_end(p,stop,end)){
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
    a=pp_trivia_end(p,a,end);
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
    a=pp_trivia_end(p,a,end);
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
static void frame(U32 file,U32 from,U32 off,int system){
    files[file].user|=!system;
    if(files[file].once)return;
    if(nf==DEPTH){
        /* A guarded reentry can finish normally. At the depth bound
         * report the first repeated edge, if this path contains one. */
        U32 seen[(FILES+31)/32]={0};
        for(U32 i=0;i<nf;i++){
            const U32 index=f[i].file,bit=1u<<(index&31u);
            if(seen[index>>5]&bit){error(f[i-1].file,f[i].site,"quoted include cycle");return;}
            seen[index>>5]|=bit;
        }
        const int cycle=(seen[file>>5]&(1u<<(file&31u)))!=0;
        error(from,off,cycle?"quoted include cycle":"quoted include depth exceeded");return;
    }
    f[nf++]=(Frame){.file=(U8)file,.system=(U8)system,.site=off};
}
static int path_byte(U32 c){return name_byte(c)||c=='.'||c=='-';}
static int path_segment(const U8 *p,U32 start,U32 end){
    return end!=start&&!token(p,start,end,".")&&!token(p,start,end,"..");
}
static int project_path(const U8 *path,U32 length){
    U32 start=0;
    for(U32 i=0;i<length;i++){
        if(path[i]=='/'&&path_segment(path,start,i))start=i+1;
        else if(!path_byte(path[i]))return 0;
    }
    return path_segment(path,start,length);
}
/* Hash the two parts without building a second path. Compare full
 * spelling on a hit: hash equality never establishes file identity. */
static U32 path_hash(IncludeDir dir,const U8 *name,U32 length){
    U32 hash=2166136261u;
    for(U32 i=0;i<dir.length;i++)hash=(hash^dir.text[i])*16777619u;
    for(U32 i=0;i<length;i++)hash=(hash^name[i])*16777619u;
    return hash^(hash>>16);
}
static U32 path_bucket(IncludeDir dir,const U8 *name,U32 length,U32 hash){
    U32 bucket=hash&PATH_BUCKET_MASK;
    while(path_files[bucket]){
        const File *file=files+path_files[bucket]-1u;
        if(file->path_hash==hash&&file->name_length==dir.length+length&&
           equal(file->name,dir.text,dir.length)&&equal(file->name+dir.length,name,length))break;
        bucket=(bucket+1u)&PATH_BUCKET_MASK;
    }
    return bucket;
}
static void search_dir(const U8 *prefix,U32 length,int system){
    for(U32 i=0;i<search.count;i++){
        const IncludeDir *d=search.dirs+i;
        if(d->length==length&&equal(d->text,prefix,length))return;
    }
    search.dirs[search.count++]=(IncludeDir){prefix,length,(U8)system};
}
static StandardHeader standard_header(const U8 *name,U32 length){
    if(token(name,0,length,"stdatomic.h"))return (StandardHeader){stdatomic_header,sizeof stdatomic_header-1u};
    if(token(name,0,length,"tgmath.h"))return (StandardHeader){tgmath_header,sizeof tgmath_header-1u};
    return (StandardHeader){0};
}
static void receive_file(U32 n,int builtin,int system,U32 parent,U32 site);
static void include_request(void){
    const U32 file=search.file,from=search.from,site=search.site;
    if(search.next==search.count){error(file,site,"included file was not found");return;}
    const U32 n=search.length;
    const IncludeDir dir=search.dirs[search.next++];
    if(dir.length+n>=PP_PATH_CAP){error(file,from,"include path too long");return;}
    needed_hash=path_hash(dir,search.name,n);
    needed_bucket=path_bucket(dir,search.name,n,needed_hash);
    const U32 hit=path_files[needed_bucket];
    if(hit){frame(hit-1u,file,site,dir.system);return;}
    needed_length=dir.length+n;
    copy(needed,dir.text,dir.length);copy(needed+dir.length,search.name,n);needed[needed_length]=0;
    if(dir.text==builtin_include){
        const StandardHeader header=standard_header(search.name,n);
        if(nfile==FILES||header.length>pp_limit()){
            error(file,site,"source file or combined include bytes exceed limit");return;
        }
        copy(pp_dst(),header.text,header.length);
        receive_file(header.length,1,1,file,site);
        return;
    }
    if(nfile==FILES){
        /* Probe presence at capacity if a definite miss can still reach
         * a previously loaded identity. Do not reserve another slot. */
        U32 i=search.next;
        for(;i<search.count;i++){
            const IncludeDir later=search.dirs[i];
            const U32 hash=path_hash(later,search.name,n);
            if(path_files[path_bucket(later,search.name,n,hash)])break;
        }
        if(i==search.count){error(file,from,"too many included files");return;}
    }
    status=PP_NEED;
    diag_file=file;diag_off=site;
}
static int include_spelling(const U8 *p,U32 a,U32 end,int angle,U32 file,U32 origin,int literal,int project){
    const U32 start=a;
    search.parents=0;
    if(project&&!angle){
        while(a+1u<end&&p[a]=='.'){
            if(p[a+1u]=='/')a+=2u;
            else if(a+2u<end&&p[a+1u]=='.'&&p[a+2u]=='/'){++search.parents;a+=3u;}
            else break;
        }
    }
    search.relative=a!=start;
    U32 seg=a;
    for(U32 i=a;i<end;i++){
        const U32 c=p[i],at=origin+(literal?i-start:0);
        if(c=='/'){
            if(!path_segment(p,seg,i)){
                error(file,at,"include path must stay within the root source directory");return 0;
            }
            seg=i+1;
        }else if(!path_byte(c)){
            error(file,at,angle?"unsupported character in angle include path":
                                 "unsupported character in quoted include path");return 0;
        }
    }
    if(!path_segment(p,seg,end)){
        error(file,origin+(literal?end-start:0),angle?"invalid angle include path":"invalid quoted include path");return 0;
    }
    if(end-start>=PP_PATH_CAP){error(file,origin,"include path too long");return 0;}
    copy(search.name,p+a,end-a);
    search.length=end-a;
    return 1;
}
static int include_angle(const U8 *p,U32 a,U32 end){
    return a<end&&p[a]=='<'&&pp_punct_size(p,a,end)==1;
}
static int include_expanded(const U8 *p,U32 a,U32 end,U32 file,int *angle,int project){
    U32 head;
    if(!pp_macro_tokens(p,a,end,file,0,nmac,&head))return 0;
    PpToken t;
    if(pp_token_next(&head,&t)){
        if(t.kind==PP_ATOM_QUOTE&&t.text[0]=='"'&&!head)
            return include_spelling(t.text,1,t.length-1,0,file,t.origin,0,project);
        if(t.kind==PP_ATOM_PUNCT&&t.length==1&&t.text[0]=='<'){
            U8 name[PP_PATH_CAP];
            U32 n=0;
            *angle=1;
            while(pp_token_next(&head,&t)){
                if(t.kind==PP_ATOM_PUNCT&&t.length==1&&t.text[0]=='>'){
                    if(!head)return include_spelling(name,0,n,1,file,a,0,0);
                    break;
                }
                if(t.space){
                    error(file,t.origin,"unsupported character in angle include path");return 0;
                }
                if(t.length>=PP_PATH_CAP-n){error(file,a,"include path too long");return 0;}
                copy(name+n,t.text,t.length);n+=t.length;
            }
        }
    }
    error(file,a,nuser_dirs||system_prefix_length?
          "expected one quoted or angle header name after macro expansion":
          "only quoted project-local includes are supported");
    return 0;
}
static void include_file(Frame *q,const U8*p,U32 a,U32 end,U32 off){
    a=pp_trivia_end(p,a,end);
    const U32 file=q->file;
    int angle=include_angle(p,a,end);
    const int project=target_profile&&!q->system;
    U32 from=a;
    if(angle||(a<end&&p[a]=='"')){
        if(angle&&!nuser_dirs&&!system_prefix_length&&!target_profile){
            error(file,a,"only quoted project-local includes are supported");return;
        }
        const U32 close=angle?'>':'"';
        from=++a;
        while(a<end&&p[a]!=close)++a;
        if(!include_spelling(p,from,a,angle,file,from,1,project))return;
        if(a==end||!is_end(p,a+1,end)){
            error(file,a,angle?"invalid angle include path":"invalid quoted include path");return;
        }
    }else if(!include_expanded(p,a,end,file,&angle,project))return;
    if(angle&&!nuser_dirs&&!system_prefix_length&&!target_profile){
        error(file,a,"only quoted project-local includes are supported");return;
    }
    search.file=file;search.from=from;search.site=off;search.count=search.next=0;
    if(!angle){
        U32 plen=files[file].directory_length;
        const U8 *prefix=files[file].name;
        for(U32 i=0;i<search.parents;i++){
            if(!plen){error(file,from,"include path must stay within the root source directory");return;}
            --plen;
            while(plen&&prefix[plen-1u]!='/')--plen;
        }
        search_dir(prefix,plen,q->system);
    }
    if(!search.relative){
        for(U32 i=0;i<nuser_dirs;i++)
            search_dir(user_prefix+user_dirs[i].offset,user_dirs[i].length,q->system);
        if(!no_system_includes){
            if(target_profile&&standard_header(search.name,search.length).text)
                search_dir(builtin_include,sizeof builtin_include-1u,1);
            if(system_prefix_length)search_dir(system_prefix,system_prefix_length,1);
        }
    }
    include_request();
}
static U32 plain_line(Frame *q,const U8*p,U32 line_start,U32 a,U32 end,U32 limit,LinePrefix prefix){
    /* Source outside an invocation retains its bytes and location.
     * Rescan may consume the arguments of a call on following lines. */
    static const U8 space=' ';
    U32 base=line_start;
    /* In the hosted profile, retain token separation and physical
     * coordinates while large documentation comments consume one space.
     * Leading whitespace remains in the literal span; only a leading
     * comment requires any of the prefix to be visited for compaction. */
    if(compact_comments&&prefix.comment_end&&prefix.comment_start<a){
        put(p+base,prefix.comment_start-base,q->file,base,1);
        put(&space,1,q->file,prefix.comment_start,0);
        base=a=prefix.comment_end;
    }
    PpToken previous={0};
    while(a<end&&!err){
        const U32 c=p[a],id=a;
        if(horizontal(c)){++a;continue;}
        if(line_comment(p,a,end)){
            if(compact_comments){put(p+base,id-base,q->file,base,1);base=end;}
            break;
        }
        if(block_comment(p,a,end)){
            a=prefix.comment_end&&id==prefix.comment_start?prefix.comment_end:comment_end(p,a,end);
            if(compact_comments){
                put(p+base,id-base,q->file,base,1);
                put(&space,1,q->file,id,0);
                base=a;
            }
            continue;
        }
        const PpAtom atom=pp_raw_atom(p,a,end);
        a=atom.end;
        if(atom.kind==PP_ATOM_BAD_NAME){error(q->file,id,"invalid extended identifier");break;}
        if(atom.kind==PP_ATOM_QUOTE){
            a=quoted_end(p,a,end);
            if(!a)break;
        }else if(atom.kind==PP_ATOM_NAME){
            const char *why=pp_va_error(pp_va_word(p+id,a-id));
            if(why){error(q->file,id,why);break;}
            const Replacement *r=pp_replacement(p+id,a-id);
            if(r||(c=='_'&&pp_pragma_operator(p+id,a-id))){
                put(p+base,id-base,q->file,base,1);
                base=id;
                if(err)break;
                const PpToken left=previous.origin+previous.length==id?previous:(PpToken){0};
                const int expanded=pp_macro_expand(r,p,id,end,limit,q->file,left,nmac,&a);
                if(expanded<0)break;
                if(expanded){
                    if(a>end){
                        prefix=(LinePrefix){0};
                        end=logical_line_end(p,a,limit,q->file,&prefix);
                    }
                    base=a;
                    previous=(PpToken){0};
                    continue;
                }
            }
        }
        previous=(PpToken){.text=p+id,.length=a-id,.origin=id,.kind=(U8)atom.kind};
    }
    put(p+base,end-base,q->file,base,1);
    return end;
}
typedef struct { U32 sharp,name,args,scan; } Directive;
static inline Directive directive(const U8*p,U32 sharp,U32 end){
    if(sharp<end&&(p[sharp]=='#'||p[sharp]=='%')){
        const U32 n=pp_punct_size(p,sharp,end);
        if((p[sharp]=='#'&&n==1)||(p[sharp]=='%'&&n==2&&p[sharp+1]==':')){
            const U32 name=pp_trivia_end(p,sharp+n,end);
            return (Directive){sharp,name,name_end(p,name,end),sharp};
        }
    }
    return (Directive){end,end,end,sharp};
}
static int elif_group(Frame*q,const U8*p,U32 a,U32 end,U32 at){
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
    return !s;
}
static U32 source_line(U32 file,U32 offset);
static void line_control(Frame *q,const U8 *p,U32 start,U32 end){
    U32 head;
    if(!pp_macro_tokens(p,start,end,q->file,0,nmac,&head))return;
    PpToken t;
    U32 line=0;
    if(!pp_token_next(&head,&t)||t.kind!=PP_ATOM_NUMBER)goto invalid;
    for(U32 i=0;i<t.length;i++){
        const U32 d=t.text[i]-'0';
        if(d>9||line>(INT32_MAX-d)/10u)goto invalid;
        line=line*10u+d;
    }
    if(!line)goto invalid;
    if(pp_token_next(&head,&t)){
        if(head||t.kind!=PP_ATOM_QUOTE||t.text[0]!='"'||t.length>=PP_PATH_CAP)goto invalid;
        /* Active virtual filenames grow down from the end of the same
         * source arena. Replacing or leaving a frame releases its name. */
        const U32 high=names_low+q->presumed_name_length;
        if(t.length>high-nraw){error(q->file,t.origin,"source files and presumed names exceed capacity");return;}
        names_low=high-t.length;
        copy(raw+names_low,t.text,t.length);
        q->presumed_name_length=t.length;
    }
    q->physical_base=source_line(q->file,q->pos);
    q->presumed_base=line;
    return;
invalid:
    error(q->file,pp_trivia_end(p,start,end),"expected a positive decimal line number and optional filename");
}
static U32 advance(void){
    static const U8 newline='\n';
    status=PP_READY;
    while(nf&&status==PP_READY&&!err){
        Frame *q=f+nf-1;File *s=files+q->file;
        const U8 *p=raw+s->start;
        if(q->pos>=s->n){
            if(q->groups){error(q->file,s->n,"unterminated preprocessing conditional");break;}
            /* An inserted file needs a token separator before its includer
             * resumes. The root is already delimited by the lexer sentinel. */
            if(nf>1&&s->n&&p[s->n-1]!='\n')put(&newline,1,q->file,s->n,0);
            names_low+=q->presumed_name_length;
            --nf;continue;
        }
        /* No directives, substitutions, or multiline comment state.
         * A single literal span coalesces exactly like the individual
         * lines. Keep the detailed path if the fit check fails, because
         * the first overflowing line determines the diagnostic. */
        if(!q->pos&&!s->structured&&!nmac&&s->n<=expanded_capacity()-nout){
            put(p,s->n,q->file,0,1);
            q->pos=s->n;
            continue;
        }
        LinePrefix prefix={0};
        const U32 a=q->pos,end=logical_line_end(p,a,s->n,q->file,&prefix);
        if(err)break;
        q->pos=end+(end<s->n);
        const Directive d=directive(p,prefix.scan,end);
        if(d.sharp<end){
            const U32 sharp=d.sharp,ci=d.name;
            U32 x=d.args;
            const int enabled=!q->skip;
            const enum Predicate predicate=token(p,ci,x,"ifdef")?TEST_DEFINED:
                token(p,ci,x,"ifndef")?TEST_UNDEFINED:token(p,ci,x,"if")?TEST_EXPRESSION:NO_PREDICATE;
            if(predicate!=NO_PREDICATE){
                open_group(q,p,x,end,sharp,predicate);
                if(enabled)put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"endif")){
                if(close_group(q,p,x,end,sharp))put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"else")){
                if(alternate_group(q,p,x,end,sharp))put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"elif")){
                if(elif_group(q,p,x,end,sharp))put(&newline,1,q->file,sharp,0);
            }else if(!enabled){
                /* Other conditional transitions cannot be ignored:
                 * they may select a different arm. Nonconditional
                 * directives do not run at all. */
                if(token(p,ci,x,"elifdef")||token(p,ci,x,"elifndef"))
                    error(q->file,ci,"unsupported preprocessing directive");
            }else if(ci==end){
                put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"include")){
                put(&newline,1,q->file,sharp,0);
                if(!err)include_file(q,p,x,end,sharp);
            }else if(token(p,ci,x,"define")){
                define_macro(p,x,end,q->file);put(&newline,1,q->file,sharp,0);
            }else if(token(p,ci,x,"undef")){
                undef_macro(p,x,end,q->file);put(&newline,1,q->file,sharp,0);
            }else if(target_profile&&token(p,ci,x,"line")){
                line_control(q,p,x,end);put(&newline,1,q->file,sharp,0);
            }else if(target_profile&&token(p,ci,x,"error")){
                error_directive(p,sharp,end,q->file,ci);
            }else if(token(p,ci,x,"pragma")){
                const U32 w=pp_trivia_end(p,x,end);
                const char *why=pp_pragma_text(p,w,end,q->file);
                if(why)error(q->file,w,why);
                else put(&newline,1,q->file,sharp,0);
            }else error(q->file,ci,"unsupported preprocessing directive");
        }else if(!q->skip){
            const U32 after=plain_line(q,p,a,d.scan,end,s->n,prefix);
            q->pos=after+(after<s->n);
            if(after<s->n)put(p+after,1,q->file,after,1);
        }
    }
    return err?PP_ERROR:status;
}
U8 *pp_root(void){return needed;}
static U32 begin_source(U32 n,int hosted,int compile){
    pp_macro_reset();
    if(error_end){*error_end=error_byte;error_end=0;}
    ndeps=norigin_counts=0;
    if(nfile)HOST_FILL(path_files,0,sizeof path_files);
    nline_anchors=usable_line_cursors=0;indexed_lines=0;
    if(nmac)for(U32 i=0;i<sizeof macro_initial/sizeof *macro_initial;i++)macro_initial[i]=0;
    for(U32 i=0;i<nmac;i++)macro_buckets[macros[i].bucket]=0;
    nfile=nraw=nf=ns=nout=nmac=extended_macros=0;names_low=RAW;err=0;diag_file=NO_FILE;diag_off=0;
    user_prefix_used=system_prefix_length=search.count=search.next=0;
    target_profile=nuser_dirs=no_system_includes=0;
    compact_comments=compile;
    status=PP_NEED;
    if(!n||n>=PP_PATH_CAP){error(NO_FILE,0,"bad root source name");return status;}
    int nested=0;
    for(U32 i=0;i<n;i++){
        nested|=needed[i]=='/';
        if(needed[i]<32||needed[i]==127||(!hosted&&nested)){
            error(NO_FILE,0,"root source name must be one leaf");return status;
        }
    }
    if((nested&&!project_path(needed,n))||token(needed,0,n,".")||token(needed,0,n,"..")){
        error(NO_FILE,0,"bad root source name");return status;
    }
    needed[n]=0;
    needed_length=n;
    needed_hash=path_hash((IncludeDir){0},needed,n);
    needed_bucket=needed_hash&PATH_BUCKET_MASK;
    if(hosted)pp_set_target();
    return status;
}
U32 pp_begin(U32 n){return begin_source(n,0,0);}
U32 pp_begin_hosted(U32 n,U32 compile){return begin_source(n,1,compile!=0);}
static int set_include(U32 n,U8 *prefix,U32 *prefix_length,const char *tail,const char *message){
    const U32 extra=slen((const U8*)tail);
    if(status==PP_NEED&&!nfile&&!*prefix_length&&n&&n<=PP_PATH_CAP-extra&&
       (n!=1||raw[0]!='-')&&project_path(raw,n)){
        copy(prefix,raw,n);copy(prefix+n,(const U8*)tail,extra);
        *prefix_length=n+extra;
        return 1;
    }
    error(NO_FILE,0,message);
    return 0;
}
int pp_set_user_include(U32 n){
    static const char message[]="-I requires a nonempty project-relative include directory";
    if(status!=PP_NEED||nfile||(!target_profile&&nuser_dirs)||nuser_dirs==PP_INCLUDE_DIRS||
       !n||n>=PP_PATH_CAP){
        error(NO_FILE,0,message);return 0;
    }
    const int root=target_profile&&n==1&&raw[0]=='.';
    if(!root&&((n==1&&raw[0]=='-')||!project_path(raw,n))){error(NO_FILE,0,message);return 0;}
    const U32 length=root?0:n+1u;
    for(U32 i=0;i<nuser_dirs;i++){
        if(user_dirs[i].length==length&&(!length||equal(user_prefix+user_dirs[i].offset,raw,n)))return 1;
    }
    if(length>sizeof user_prefix-user_prefix_used){
        error(NO_FILE,0,"total -I directory spelling exceeds limit");return 0;
    }
    if(length){copy(user_prefix+user_prefix_used,raw,n);user_prefix[user_prefix_used+n]='/';}
    user_dirs[nuser_dirs].offset=(uint16_t)user_prefix_used;
    user_dirs[nuser_dirs++].length=(uint16_t)length;
    user_prefix_used+=length;
    return 1;
}
int pp_disable_system_includes(void){
    if(status!=PP_NEED||nfile||!target_profile){
        error(NO_FILE,0,"-nostdinc requires the hosted target before input");return 0;
    }
    no_system_includes=1;
    return 1;
}
int pp_set_sysroot(U32 n){
    return set_include(n,system_prefix,&system_prefix_length,"/usr/include/",
                       "--sysroot requires one nonempty project-relative directory");
}
U32 pp_miss(void){
    if(status!=PP_NEED||!nfile||(!nuser_dirs&&!system_prefix_length&&!target_profile)){
        error(diag_file,diag_off,"no configured include request to miss");return status;
    }
    status=PP_READY;
    include_request();
    return status==PP_READY?advance():status;
}
/* The CLI keeps the original option bytes alive through preprocessing. */
int pp_define(const char *definition,U32 n){
    static const U8 one[]="1";
    const U8 *p=(const U8*)definition;
    const U32 name=name_end(p,0,n);
    if(status!=PP_NEED||nfile||!name||(name<n&&p[name]!='=')){
        error(NO_FILE,0,"invalid command-line macro definition");return 0;
    }
    if(!macro_name(p,0,name,NO_FILE))return 0;
    for(U32 i=name;i<n;i++)if((p[i]<32&&!horizontal(p[i]))||p[i]>=127){
        error(NO_FILE,i,"invalid character in command-line macro");return 0;
    }
    if(name<n)register_macro(p,name,p,name+1,n,NO_FILE,0,0);
    else register_macro(p,name,one,0,1,NO_FILE,0,0);
    return !err;
}
int pp_undef(const char *name,U32 n){
    const U8 *p=(const U8*)name;
    if(status!=PP_NEED||nfile||!n||n>(target_profile?UINT16_MAX:MAC_NAME_MASK)||name_end(p,0,n)!=n){
        error(NO_FILE,0,"invalid command-line macro name for -U");return 0;
    }
    const char *why=pp_va_error(pp_va_word(p,n));
    if(why){error(NO_FILE,0,why);return 0;}
    if(token(p,0,n,"defined")){error(NO_FILE,0,"defined cannot be a macro name");return 0;}
    if(protected_macro(p,0,n,NO_FILE))return 0;
    forget_macro(p,n);
    return 1;
}
int pp_set_target(void){
    if(status!=PP_NEED||nfile||target_profile||nmac){
        error(NO_FILE,0,"configure the C17 x86-64 musl target before input and options");
        return 0;
    }
    /* The exposed target facts also hold for the native and Worker ELF
     * backend. No compiler-brand or optional language feature claims. */
    typedef struct {const U8 *name,*text; U8 name_length,text_length;} TargetMacro;
#define SEED(name,text) {(const U8 *)(name),(const U8 *)(text),sizeof(name)-1u,sizeof(text)-1u}
    static const TargetMacro seeds[]={
        SEED("__STDC__","1"),
        SEED("__STDC_HOSTED__","1"),
        SEED("__STDC_VERSION__","201710L"),
        SEED("__STDC_UTF_16__","1"),
        SEED("__STDC_UTF_32__","1"),
        SEED("__STRICT_ANSI__","1"),
        SEED("__DATE__","\"Jan  1 1970\""),
        SEED("__TIME__","\"00:00:00\""),
        SEED("__linux__","1"),
        SEED("__unix__","1"),
        SEED("__x86_64__","1"),
        SEED("__LP64__","1"),
        SEED("_LP64","1"),
        SEED("__CHAR_BIT__","8"),
        SEED("__SIZEOF_SHORT__","2"),
        SEED("__SIZEOF_INT__","4"),
        SEED("__SIZEOF_LONG__","8"),
        SEED("__SIZEOF_LONG_LONG__","8"),
        SEED("__SIZEOF_POINTER__","8"),
        SEED("__SIZEOF_SIZE_T__","8"),
        SEED("__SIZEOF_PTRDIFF_T__","8"),
        SEED("__SIZEOF_WCHAR_T__","4"),
        SEED("__INT_MAX__","2147483647"),
        SEED("__LONG_MAX__","9223372036854775807L"),
        SEED("__LONG_LONG_MAX__","9223372036854775807LL"),
        SEED("__WCHAR_MAX__","2147483647"),
        SEED("__WCHAR_MIN__","(-2147483647-1)"),
        SEED("__FLT_EVAL_METHOD__","0"),
    };
#undef SEED
    enum { target_names=sizeof seeds/sizeof *seeds+2 };
    static Macro target[target_names];
    if(pp_macro_restore_target()){
        HOST_COPY(macros,target,sizeof target);
        nmac=target_names;
        for(U32 i=0;i<nmac;i++){
            macro_buckets[macros[i].bucket]=(uint16_t)(i+1u);
            ++macro_initial[macros[i].name[0]];
        }
    }else{
        /* First use: the ordinary planner and index build the template.
         * Replacement pointers may escape here only for static spellings. */
        for(U32 i=0;i<sizeof seeds/sizeof *seeds;i++){
            const TargetMacro *seed=seeds+i;
            Replacement replacement;
            U32 bad;
            const char *why=pp_macro_define(seed->text,0,seed->text_length,&replacement,&bad,0,0);
            if(why){error(NO_FILE,bad,why);return 0;}
            add_macro(seed->name,seed->name_length,macro_hash(seed->name,seed->name_length),replacement);
        }
        static const U8 line[]="__LINE__",file[]="__FILE__";
        add_macro(line,sizeof line-1,macro_hash(line,sizeof line-1),(Replacement){.builtin=PP_BUILTIN_LINE});
        add_macro(file,sizeof file-1,macro_hash(file,sizeof file-1),(Replacement){.builtin=PP_BUILTIN_FILE});
        if(pp_macro_save_target())HOST_COPY(target,macros,sizeof target);
    }
    names_low=HOSTED_RAW;
    target_profile=1;
    return 1;
}
const U8 *pp_presumed_name(U32 file,U32 *length){
    *length=f[nf-1].presumed_name_length;
    return *length?raw+names_low:files[file].name;
}
const char *pp_needed(void){return (const char*)needed;}
U8 *pp_dst(void){return raw+nraw;}
U32 pp_limit(void){
    const U32 left=names_low-nraw,limit=target_profile?HOSTED_FILE:CAP;
    return left>limit?limit:left;
}
/* C17 5.2.1.1. A question pair alone has no phase-1 meaning. */
static inline U32 trigraph_char(U32 c){
    switch(c){
    case '=':return '#';
    case '/':return '\\';
    case '\'':return '^';
    case '(':return '[';
    case ')':return ']';
    case '!':return '|';
    case '<':return '{';
    case '>':return '}';
    case '-':return '~';
    default:return 0;
    }
}
static inline U32 physical_newline_end(const U8*p,U32 at,U32 end){
    if(at==end)return 0;
    if(p[at]=='\n')return at+1;
    if(p[at]=='\r'&&at+1<end&&p[at+1]=='\n')return at+2;
    return 0;
}
static inline void record_origin_change(File *file,U8 *record,U32 at,U32 tag){
    const U32 local=at%ORIGIN_BLOCK;
    record[0]=(U8)local;
    record[1]=(U8)((local>>8)|(tag<<5));
    ++origin_counts[file->origin_first+at/ORIGIN_BLOCK];
}
/* The temporary records live only during intake of this one file. */
HOST_NOINLINE static void normalize_source(File*s,U32 file,U32 n){
    U8*p=raw+s->start;
    U8 records[CAP];
    U32 out=0,used=0;
    s->structured=0;
    s->origin_blocks=(uint16_t)(1u+n/ORIGIN_BLOCK);
    s->origin_first=(uint16_t)norigin_counts;
    HOST_FILL(origin_counts+norigin_counts,0,s->origin_blocks*sizeof *origin_counts);
    norigin_counts+=s->origin_blocks;
    /* C17 5.1.1.2 phases 1 and 2. Decode a trigraph before testing
     * its backslash for splicing. The read cursor stays in the original
     * input, so no transformation can be triggered by compacted bytes. */
    U32 scalar_end=0;
    for(U32 i=0;i<n;){
        if(i>=scalar_end){
            while(n-i>=sizeof(uint64_t)){
                const uint64_t word=source_word(p+i);
                /* Validate and advance a whole unchanged word. Before
                 * structured input is known, also detect any possible
                 * opening byte of the scalar structure checks. */
                if((word&BYTE_HIGH)||has_byte(word,0)||has_byte(word,'\r')||
                   has_byte(word,'?')||has_byte(word,'\\')||
                   (!s->structured&&(has_byte(word,'#')||has_byte(word,'%')||
                                     has_byte(word,'/')||has_byte(word,'_'))))break;
                if(out!=i)HOST_COPY(p+out,&word,sizeof word);
                i+=sizeof word;
                out+=sizeof word;
            }
            if(i==n)break;
            scalar_end=n-i<sizeof(uint64_t)?n:i+sizeof(uint64_t);
        }
        U32 c=p[i],next=i+1;
        if(!c||(!target_profile&&c>=128)){error(file,out,"source must be non-NUL ASCII");break;}
        if(c>=128){
            const Utf8Character utf8=decode_utf8(p+i,n-i);
            if(!utf8.width){error(file,out,"invalid UTF-8 in source file");break;}
            if(out!=i)copy(p+out,p+i,utf8.width);
            out+=utf8.width;i+=utf8.width;
            continue;
        }
        if(c=='\r'&&(i+1==n||p[i+1]!='\n')){
            error(file,out,"only LF or CRLF source lines are supported");break;
        }
        if(c=='?'&&n-i>=3&&p[i+1]=='?'){
            const U32 decoded=trigraph_char(p[i+2]);
            if(decoded){c=decoded;next+=2;}
        }
        if(c=='\\'){
            const U32 after=physical_newline_end(p,next,n);
            if(after){
                if(after==n){error(file,out,"line splicing requires a continued line");break;}
                if(used==CAP){error(file,out,"too many physical source transformations");break;}
                record_origin_change(s,records+used,i,after-i-1);
                used+=2;
                i=after;
                continue;
            }
        }
        const int translated=next-i==3;
        if(translated){
            if(used==CAP){error(file,out,"too many physical source transformations");break;}
            record_origin_change(s,records+used,i,0);used+=2;
        }
        /* The next byte is needed only after a slash. False positives in
         * quotes/comments are fine; a missing opening pair is not. */
        /* Possible reserved macro tokens must reach the active scanner. */
        if(c=='#'||(c=='%'&&i+1<n&&p[i+1]==':')||(c=='/'&&i+1<n&&p[i+1]=='*')||
           (c=='_'&&((n-i>=10&&p[i+1]=='_'&&p[i+2]=='V'&&p[i+3]=='A')||
                    (n-i>=7&&pp_pragma_operator(p+i,7)))))s->structured=1;
        if(out!=i||translated)p[out]=(U8)c;
        ++out;
        i=next;
    }
    s->n=out;
    s->mapped=used!=0;
    copy(p+out,records,used);
    /* Compaction can form a directive, comment or reserved token that
     * was not adjacent in the physical prefix used by the fast path. */
    s->structured|=s->mapped;
}
static void receive_file(U32 n,int builtin,int system,U32 parent,U32 site){
    const U32 file=nfile++;
    File*s=files+file;
    copy(s->name,needed,needed_length+1u);
    s->name_length=(uint16_t)needed_length;
    U32 directory=needed_length;
    while(directory&&needed[directory-1u]!='/')--directory;
    s->directory_length=(uint16_t)directory;
    s->path_hash=needed_hash;
    path_files[needed_bucket]=(U8)(file+1u);
    if(!builtin)dependency_files[ndeps++]=(U8)file;
    s->start=nraw;s->once=s->user=0;
    nraw+=n;
    normalize_source(s,file,n);
    if(!err)frame(file,parent,site,system);
}
U32 pp_feed(U32 n){
    if(status!=PP_NEED||n>pp_limit()||nfile==FILES){
        error(diag_file,diag_off,"source file or combined include bytes exceed limit");return status;
    }
    receive_file(n,0,nfile&&search.dirs[search.next-1].system,diag_file,diag_off);
    return err?status:advance();
}
U32 pp_size(void){return nout;}
U32 pp_deps(void){return ndeps;}
static const File *dependency(U32 index){return index<ndeps?files+dependency_files[index]:0;}
const char *pp_dep(U32 i){const File *s=dependency(i);return s?(const char*)s->name:0;}
int pp_dep_user(U32 i){const File *s=dependency(i);return s&&s->user;}
const char *pp_error(void){return err;}
void pp_locate(U32 at){
    diag_file=nfile?0:NO_FILE;diag_off=nfile?files[0].n:0;
    if(at<nout){
        U32 first=0,last=ns;
        while(first<last){
            const U32 mid=first+(last-first)/2u;
            if(at<spans[mid].end)last=mid;
            else first=mid+1u;
        }
        const U32 location=spans[first].location;
        diag_file=(location>>SPAN_OFFSET_BITS)&63u;
        const U32 start=first?spans[first-1u].end:0;
        diag_off=(location&SPAN_OFFSET_MASK)+((location&SPAN_LITERAL)?at-start:0u);
    }
}
const char *pp_file(void){return diag_file<nfile?(const char*)files[diag_file].name:0;}
typedef struct { U32 line,column; } SourceLocation;
static inline void scan_location(SourceLocation *at,const U8 *source,U32 n){
    for(U32 i=0;i<n;++i){
        if(source[i]=='\n'){++at->line;at->column=1;}
        else ++at->column;
    }
}
static SourceLocation input_location(const File *file,U32 offset){
    SourceLocation result={1,1};
    if(offset>file->n)offset=file->n;
    const U8 *source=raw+file->start,*change=source+file->n;
    U32 physical=0;
    for(U32 block=0;block<file->origin_blocks;++block){
        for(U32 left=origin_counts[file->origin_first+block];left;--left,change+=2){
            const U32 tag=change[1]>>5;
            const U32 at=block*ORIGIN_BLOCK+((change[1]&31u)<<8)+change[0];
            const U32 run=at-physical;
            if(offset<run||(!tag&&offset==run))goto survivors;
            scan_location(&result,source,run);
            source+=run;
            offset-=run;
            if(tag){
                physical=at+tag+1;
                ++result.line;result.column=1;
            }else{
                physical=at+3;
                ++source;--offset;
                result.column+=3;
            }
        }
    }
survivors:
    scan_location(&result,source,offset);
    return result;
}
static void line_change(const File *file,LineCursor *at){
    while(!at->remaining&&at->block+1u<file->origin_blocks)
        at->remaining=origin_counts[file->origin_first+ ++at->block];
}
static U32 count_lines(const U8 *start,U32 n){
    U32 lines=0;
    for(U32 i=0;i<n;i++)lines+=(start[i]=='\n');
    return lines;
}
static void walk_lines(const File *file,U32 size,LineCursor *at,U32 goal,int physical_goal){
    const U8 *source=raw+file->start,*records=source+file->n;
    for(;;){
        U32 next=size,tag=0;
        if(at->remaining){
            const U8 *change=records+at->record;
            next=at->block*ORIGIN_BLOCK+((change[1]&31u)<<8)+change[0];
            tag=change[1]>>5;
        }
        const U32 run=next-at->physical;
        const U32 distance=goal-(physical_goal?at->physical:at->logical);
        const U32 take=distance<run?distance:run;
        at->line+=count_lines(source+at->logical,take);
        at->logical+=take;at->physical+=take;
        if(take!=run||!at->remaining||
           (physical_goal?at->physical==goal:!tag&&at->logical==goal))return;
        /* A splice advances the physical line at this logical offset.
         * A trigraph retains one logical non-newline character. */
        if(tag){at->physical+=tag+1u;++at->line;}
        else{at->physical+=3u;++at->logical;}
        at->record+=2u;--at->remaining;line_change(file,at);
        if(physical_goal&&at->physical>=goal)return;
    }
}
static LineCursor first_line_cursor(const File *file){
    LineCursor at={.line=1,.remaining=origin_counts[file->origin_first]};
    if(file->mapped)line_change(file,&at);
    return at;
}
static U32 previous_changes(const File *file,U32 block){
    U32 count=0;
    for(U32 i=0;i<block;i++)count+=origin_counts[file->origin_first+i];
    return count;
}
static void index_lines(U32 index,U32 size){
    const File *file=files+index;
    LineCursor at=first_line_cursor(file);
    const U32 first=nline_anchors;
    for(U32 goal=0;goal<size;goal+=LINE_INTERVAL){
        walk_lines(file,size,&at,goal,1);
        const U32 skip=at.physical-goal;
        /* The cursor's next change cannot precede its physical position.
         * In its block, use the remaining count; an earlier block is done. */
        const U32 block=at.physical/ORIGIN_BLOCK;
        const U32 changes=file->mapped?origin_counts[file->origin_first+block]-
                            (at.block==block?at.remaining:0u):0u;
        line_index[nline_anchors++]=(LineCheckpoint){
#if COZAIC_WIDE_HOST
            at.logical|(skip<<LINE_POSITION_BITS),at.line,(uint16_t)changes};
#else
            at.logical|(skip<<LINE_POSITION_BITS),at.line|(changes<<LINE_POSITION_BITS)};
#endif
    }
    file_lines[index]=(FileLineIndex){(uint16_t)first,(uint16_t)(nline_anchors-first)};
    indexed_lines|=UINT64_C(1)<<index;
}
static U32 line_checkpoint_offset(const LineCheckpoint *entry){
    return entry->logical_and_skip&LINE_POSITION_MASK;
}
static LineCursor seek_line(U32 index,U32 offset){
    const File *file=files+index;
    if(!(indexed_lines&(UINT64_C(1)<<index)))return first_line_cursor(file);
    const LineCheckpoint *start=line_index+file_lines[index].first;
    U32 lo=0,hi=file_lines[index].count;
    while(lo+1u<hi){
        const U32 mid=lo+(hi-lo)/2u;
        if(line_checkpoint_offset(start+mid)<=offset)lo=mid;else hi=mid;
    }
    const LineCheckpoint *entry=start+lo;
    const U32 physical=lo*LINE_INTERVAL+(entry->logical_and_skip>>LINE_POSITION_BITS);
#if COZAIC_WIDE_HOST
    const U32 line=entry->line,changes=entry->changes;
#else
    const U32 line=entry->line_and_changes&LINE_POSITION_MASK,changes=entry->line_and_changes>>LINE_POSITION_BITS;
#endif
    const U32 block=physical/ORIGIN_BLOCK;
    LineCursor at={.logical=line_checkpoint_offset(entry),.physical=physical,.line=line};
    if(file->mapped){
        at.block=(uint16_t)block;
        at.remaining=(uint16_t)(origin_counts[file->origin_first+block]-changes);
        at.record=2u*(previous_changes(file,block)+changes);
        line_change(file,&at);
    }
    return at;
}
HOST_NOINLINE static U32 source_line(U32 index,U32 offset){
    const File *file=files+index;
    const U32 end=index+1u<nfile?files[index+1u].start:nraw;
    const U32 size=end-file->start;
    if(offset>file->n)offset=file->n;
    FrameLineCursor *cached=frame_lines+nf-1u;
    const U32 bit=1u<<(nf-1u);
    if(!(usable_line_cursors&bit)||cached->file!=index){
        cached->cursor=seek_line(index,offset);
        cached->file=index;usable_line_cursors|=bit;
    }
    LineCursor *cursor=&cached->cursor;
    if(offset>=cursor->logical){
        walk_lines(file,size,cursor,offset,0);
        return cursor->line;
    }
    if(!(indexed_lines&(UINT64_C(1)<<index))&&size>LINE_INTERVAL)index_lines(index,size);
    LineCursor earlier=seek_line(index,offset);
    walk_lines(file,size,&earlier,offset,0);
    return earlier.line;
}
U32 pp_presumed_line(U32 file,U32 offset){
    const Frame *q=f+nf-1;
    const U32 line=source_line(file,offset);
    return q->presumed_base&&line>=q->physical_base?line-q->physical_base+q->presumed_base:line;
}
U32 pp_line(void){
    if(diag_file>=nfile)return 1;
    const File *file=files+diag_file;
    if(error_end)*error_end=error_byte;
    const U32 length=diag_off<file->n?diag_off:file->n;
    const U32 line=file->mapped?input_location(file,diag_off).line:
                                  1u+count_lines(raw+file->start,length);
    if(error_end)*error_end=0;
    return line;
}
U32 pp_col(void){
    U32 col=1;
    if(diag_file<nfile){
        const File*s=files+diag_file;
        if(error_end)*error_end=error_byte;
        if(s->mapped)col=input_location(s,diag_off).column;
        else{
            U32 at=diag_off<s->n?diag_off:s->n;
            while(at&&raw[s->start+at-1]!='\n'){col++;at--;}
        }
        if(error_end)*error_end=0;
    }
    return col;
}
