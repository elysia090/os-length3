/* Independent linked oracle. Only live, individually bounded byte arrays. */
typedef unsigned u32;
typedef unsigned char u8;
typedef __UINTPTR_TYPE__ Bits;
_Static_assert(sizeof(u32)==4&&sizeof(Bits)==8,"x86-64 oracle");
extern int puts(const char *);
u32 skip_entry(const u8 *,u32,u32);
int byte_value(const u8 *,u32);
int byte_effect(const u8 *,u32);
int byte_lazy(const u8 *,u32,int);
unsigned byte_unsigned(const u8 *,u32);
long byte_wide(const u8 *,u32);
int byte_promoted(const u8 *,u32);
int byte_selected(const u8 *,u32,u32,int);
int byte_indirect(const u8 *,u32);
int byte_narrowed(const u8 *,u32,unsigned long);
int byte_shadow(const u8 *,u32);

enum { CAP=1024 };
static u8 area[CAP];
static u32 effects;
static u8 supplied;
u32 choose_index(u32 i){
    ++effects;
    area[i]=supplied;
    return i;
}

struct Case {const u8 *p;u32 cap,n,i,want;};
#define CASE(s,start,answer) {(const u8*)(s),sizeof(s)-1,sizeof(s)-1,start,answer}
static const u8 high[]={ '[',0x80,0xff,']',0 };
static const struct Case small[]={
    CASE("[a]z",0,3),CASE("[^a]",0,4),CASE("[]x]",0,4),
    CASE("[\\]]",0,4),CASE("[[x]y]",0,6),CASE("[a[:digit:]z]",0,13),
    CASE("[",0,2),CASE("[\\",0,4),CASE("[[a",0,5),CASE("[a[:q",0,7),
    CASE("X[a]Y",1,4),
    {high,sizeof(high),4,0,4},{high,sizeof(high),0,0,2},{high,sizeof(high),2,0,3},
};

static int scan(struct Case c){
    if(c.cap>CAP||c.i>c.n||c.n>c.cap)return 1;
    return skip_entry(c.p,c.n,c.i)!=c.want;
}

int main(int argc,char **argv){
    (void)argv;
    const u32 edited=argc==2;
    if((Bits)area<=0xffffffffu)return 9;
    for(u32 j=0;j<sizeof(small)/sizeof(small[0]);++j)if(scan(small[j]))return 5;
    for(u32 d=1;d<=64;++d){
        for(u32 j=0;j<d;++j){area[j]='[';area[d+1+j]=']';}
        area[d]='x';
        if(scan((struct Case){area,CAP,2*d+1,0,2*d+1}))return 5;
    }
    area[257]='[';area[258]=0x80;area[259]=0xff;area[260]=']';
    if(scan((struct Case){area,CAP,261,257,261})||
       scan((struct Case)CASE("[^]",0,4-edited))||
       scan((struct Case)CASE("[!]",0,3+edited)))return 5;
    const u32 positions[]={13u,130u,257u,511u};
    const u8 values[]={0,0x7f,0x80,0xff};
    for(u32 j=0;j<4;++j){
        area[positions[j]]=values[j];
        area[values[j]]=values[3-j];
    }
    area[1]=0x80;
    if(byte_shadow(area,0)!=5+0xff||byte_shadow(area,1)!=8+0x80)return 5;
    for(u32 j=0;j<4;++j){
        const u32 i=positions[j],k=positions[(j+1)%4],s=effects;
        if(byte_value(area,i)!=values[j]||
           byte_unsigned(area,i)!=0xff000000u+values[j]||
           byte_wide(area,i)!=(long)values[j]+123L||
           byte_promoted(area,i)!=(values[j]==0)||
           byte_selected(area,i,k,1)!=values[j]||
           byte_selected(area,k,i,0)!=values[j]||
           byte_indirect(area,i)!=values[3-j]||
           byte_narrowed(area,k,0x100000000UL+i)!=values[j])return 5;
        supplied=values[3-j];
        if(byte_lazy(area,i,0)!=0||effects!=s||area[i]!=values[j])return 5;
        if(byte_effect(area,i)!=supplied||effects!=s+1||area[i]!=supplied)return 5;
        supplied=values[j];
        if(byte_lazy(area,i,1)!=(supplied!=0)||effects!=s+2||area[i]!=supplied)return 5;
    }
    if(effects!=8)return 5;
    return puts("79 bounded skip cases through depth 64; edit, promotion and bytes 0/127/128/255; 8 executed and 4 skipped index effects OK")<0;
}
