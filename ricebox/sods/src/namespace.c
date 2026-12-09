#include "namespace.h"

/* Immutable, bounded launch grants. The ordinary compiler owns their bytes;
   no runtime open, lookup or stat is forwarded to a host. Prefix tries are
   built once per root module; cold code calls the same process service. */
typedef struct { uint8_t parent,kind,namelen,closed,subdirs; uint16_t name,mode,start; uint32_t uid,gid,offset,size; } NodeRecord;
typedef struct { uint16_t child; uint8_t terminal,pad; } State;
typedef struct { uint16_t next,state; uint8_t ch,pad[3]; } Edge;
_Static_assert(sizeof(State)==4 && sizeof(Edge)==8,"guest trie layout");
static NodeRecord nodes[NS_NODES+1];
static State states[NS_STATES];
static Edge edges[NS_STATES];
static uint8_t names[256],scratch[256],payload[NS_PAYLOAD];
static unsigned count,names_end,payload_end,nstates,nedges;
#define API(name) __attribute__((export_name(name)))
static int match(const uint8_t *a,const uint8_t *b,unsigned n) {
    for(unsigned j=0;j<n;++j) if(a[j]!=b[j]) return 0;
    return 1;
}
static unsigned child(unsigned parent,const uint8_t *s,unsigned n) {
    for(unsigned i=2;i<=count;++i)
        if(nodes[i].parent==parent && nodes[i].namelen==n && match(names+nodes[i].name,s,n)) return i;
    return 0;
}
static int add(unsigned parent,const uint8_t *s,unsigned n,unsigned kind,unsigned mode,
               uint32_t uid,uint32_t gid,unsigned size,unsigned closed) {
    if(!n || n>255 || n>sizeof(names)-names_end || count==NS_NODES || (kind==NS_FILE && size>NS_PAYLOAD-payload_end)) return 0;
    if((n<=2 && s[0]=='.' && (n==1 || s[1]=='.')) || child(parent,s,n)) return 0;
    NodeRecord *v=&nodes[++count];
    *v=(NodeRecord){.parent=parent,.kind=kind,.namelen=n,.name=names_end,.mode=mode,.uid=uid,.gid=gid,
                    .offset=payload_end,.size=size,.closed=closed};
    for(unsigned j=0;j<n;++j) names[names_end++]=s[j];
    if(kind==NS_DIR) ++nodes[parent].subdirs;
    if(kind==NS_FILE) payload_end+=size;
    return 1;
}
void namespace_reset(void) {
    count=1; names_end=payload_end=0;
    nodes[1]=(NodeRecord){.parent=1,.kind=NS_DIR,.mode=0755};
    (void)add(1,(const uint8_t*)"dev",3,NS_DIR,0755,0,0,0,0);
    (void)add(2,(const uint8_t*)"tty",3,NS_TTY,0666,0,0,0,0);
}
API("namespacePath") uint8_t *namespace_path(void) { return scratch; }
API("namespacePayload") uint8_t *namespace_payload(unsigned n) {
    return n<=NS_PAYLOAD-payload_end?payload+payload_end:0;
}
API("namespaceAdd") int namespace_add(unsigned n,unsigned kind,unsigned size,unsigned mode,uint32_t uid,uint32_t gid,unsigned closed) {
    if(n<2 || n>sizeof(scratch) || scratch[0]!='/' || (kind!=NS_DIR && kind!=NS_FILE && kind!=NS_METADATA) ||
       (kind==NS_DIR && size) || (closed && kind!=NS_DIR) || closed>1 || mode>0777) return 0;
    unsigned from=1,parent=1;
    for(unsigned i=1;i<=n;++i) {
        if(i<n && !scratch[i]) return 0;
        if(i<n && scratch[i]!='/') continue;
        if(i==from) return 0;
        if(i==n) return add(parent,scratch+from,i-from,kind,mode,uid,gid,size,closed);
        parent=child(parent,scratch+from,i-from);
        if(!parent || nodes[parent].kind!=NS_DIR) return 0;
        from=i+1;
    }
    return 0;
}
static unsigned state(unsigned terminal) {
    if(nstates>=NS_STATES) return 0;
    states[nstates]=(State){.terminal=terminal};return nstates++;
}
static int spelling(unsigned at,const uint8_t *s,unsigned n,unsigned dest) {
    for(unsigned j=0;j<n;++j) {
        unsigned i=states[at].child;
        while(i && edges[i].ch!=s[j]) i=edges[i].next;
        if(!i) {
            unsigned next=state(0); if(!next || nedges>=NS_STATES) return 0;
            i=nedges++; edges[i]=(Edge){.next=states[at].child,.state=next,.ch=s[j]};states[at].child=i;
        }
        at=edges[i].state;
    }
    states[at].terminal=dest;return 1;
}
static int prepare(void) {
    nstates=nedges=1;
    for(unsigned i=1;i<=count;++i) if(nodes[i].kind==NS_DIR) {
        unsigned first=state(i); nodes[i].start=first;
        if(!first || !spelling(first,(const uint8_t*)".",1,i) ||
           !spelling(first,(const uint8_t*)"..",2,nodes[i].parent)) return 0;
    }
    for(unsigned i=2;i<=count;++i) if(!spelling(nodes[nodes[i].parent].start,
        names+nodes[i].name,nodes[i].namelen,i)) return 0;
    return 1;
}
static void segment(Writer *w,uint32_t offset,uint32_t length) {
    uleb(w,0);i32(w,offset);byte(w,END);uleb(w,length);
}
static void word(uint8_t *dst,unsigned offset,uint64_t value,unsigned bytes) {
    for(unsigned j=0;j<bytes;++j) dst[offset+j]=(uint8_t)(value>>(8*j));
}
void wasm_namespace_data(Writer *w,const Elf *e) {
    if(!prepare()) { w->failed=1;return; }
    segment(w,ns_nodes(e)+NS_RECORD,count*NS_RECORD);
    for(unsigned i=1;i<=count;++i) {
        const NodeRecord *v=&nodes[i]; uint8_t row[NS_RECORD]={0}; uint8_t *st=row+NODE_STAT;
        word(row,NODE_TRIE,v->start,4);word(row,NODE_KIND,v->kind,1);word(row,NODE_CLOSED,v->closed,1);
        unsigned shift=v->uid==GUEST_PRINCIPAL?6:v->gid==GUEST_PRINCIPAL?3:0;
        word(row,NODE_PERMS,(v->mode>>shift)&7,1);word(row,NODE_BYTES,ns_bytes(e)+v->offset,4);word(row,NODE_SIZE,v->size,4);
        word(st,0,1,8);word(st,8,i,8);
        unsigned links=v->kind==NS_DIR?2+v->subdirs:1;
        word(st,16,links,8);word(st,24,v->mode|(v->kind==NS_DIR?0040000:v->kind==NS_TTY?0020000:0100000),4);
        word(st,28,v->uid,4);word(st,32,v->gid,4);
        if(v->kind==NS_TTY) word(st,40,5u<<8,8);
        word(st,48,v->size,8);word(st,56,4096,8);word(st,64,((uint64_t)v->size+511)/512,8);
        /* Epoch timestamps and padding are zero; IDs describe this immutable mount. */
        write_bytes(w,row,sizeof(row));
    }
    segment(w,ns_states(e),nstates*sizeof(State));write_bytes(w,(const uint8_t*)states,nstates*sizeof(State));
    segment(w,ns_edges(e),nedges*sizeof(Edge));write_bytes(w,(const uint8_t*)edges,nedges*sizeof(Edge));
    segment(w,ns_bytes(e),payload_end);write_bytes(w,payload,payload_end);
}
