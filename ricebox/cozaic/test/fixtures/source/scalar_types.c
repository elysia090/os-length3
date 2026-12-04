#include "local/scalar_types.h"
#include "local/scalar_types.h"
typedef I32 SignedWord;
typedef u32 UnsignedWord;
typedef u32 UnsignedWord;
typedef struct TypedPair {SignedWord lo; UnsignedWord hi;} TypedPair;
struct UnsignedWord {SignedWord lo; UnsignedWord hi;};
typedef U32 DecisionWord;
const pid_t typedef_fixed = -7;
uint32_t typedef_mutable = 037777777777;
I32 typedef_provider(UnsignedWord);
extern int typedef_provider(unsigned);
SignedWord typedef_signed(SignedWord x) {return x/3;}
UnsignedWord typedef_unsigned(UnsignedWord x) {return x/3;}
I32 typedef_local(I32 base) {
    DecisionWord t=base;
    return t<0;
}
I32 typedef_loop(I32 n) {
    I32 sum=0;
    for(u32 i=0;i<4;++i) {sum+=n+i;}
    return sum;
}
I32 typedef_mode(mode_t mode) {return (mode&0170000)==0040000;}
I32 typedef_extern(u32 x) {return typedef_provider(x)+1;}
TypedPair typedef_pair(SignedWord x, UnsignedWord y) {return (TypedPair){x,y};}
struct UnsignedWord typedef_tag(UnsignedWord v) {return (struct UnsignedWord){typedef_fixed,v};}
