typedef unsigned int Count;
struct Pair { int small; Count total; };
enum { FIRST=1, STOP=4 };
extern const int bias;
const int bias=3;

int keyword_flow(void) {
    struct Pair p={0,0u};
    for(Count i=FIRST;i<STOP;++i) {
        if(i==2u)continue;
        else p.total+=i;
        p.total+=1u;
    }
    while(p.small<9) {
        p.small+=bias;
        if(p.small==3)continue;
        if(p.small==6)break;
        p.total+=100u;
    }
    return p.small+p.total;
}
int mainly(void) {return 9;}
int main(void) {
    Count wrap=4294967295u;
    if(keyword_flow()!=12||mainly()!=9||wrap/2!=2147483647u)return 1;
}
