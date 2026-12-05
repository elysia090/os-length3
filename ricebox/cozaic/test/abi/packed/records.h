typedef unsigned char U8;
typedef unsigned short U16;
typedef unsigned int U32;
typedef unsigned long U64;

struct __attribute__((__packed__)) Flexible {
    U8 tag;
    U64 len;
    U16 counts[2];
    U8 data[];
};
struct __attribute__((packed)) Memory {
    U8 a;
    U32 b;
    U16 c;
};
struct __attribute__((packed)) Register {
    U32 a;
    U16 b;
    U8 c;
};
struct __attribute__((packed)) TwoLanes {
    U64 a;
    U32 b;
    U8 c;
};
struct __attribute__((packed)) Large {
    U64 words[3];
    U8 tag;
};
union __attribute__((packed)) Mixed {
    U16 shorts[3];
    U32 word;
};
struct Envelope {
    U8 marker;
    struct __attribute__((packed)) { U8 a; U32 b; };
};
struct ArrayEnvelope {
    U8 tag;
    struct Memory a[2];
};

#define OFFSET(T,M) __builtin_offsetof(T,M)
_Static_assert(_Alignof(struct Flexible)==1 && sizeof(struct Flexible)==13, "flex layout");
_Static_assert(OFFSET(struct Flexible,tag)==0 && OFFSET(struct Flexible,len)==1 &&
               OFFSET(struct Flexible,counts)==9 && OFFSET(struct Flexible,data)==13, "flex members");
_Static_assert(_Alignof(struct Memory)==1 && sizeof(struct Memory)==7 &&
               OFFSET(struct Memory,b)==1 && OFFSET(struct Memory,c)==5, "unaligned fixed");
_Static_assert(_Alignof(struct Register)==1 && sizeof(struct Register)==7 &&
               OFFSET(struct Register,b)==4 && OFFSET(struct Register,c)==6, "one register");
_Static_assert(_Alignof(struct TwoLanes)==1 && sizeof(struct TwoLanes)==13 &&
               OFFSET(struct TwoLanes,b)==8 && OFFSET(struct TwoLanes,c)==12, "two registers");
_Static_assert(sizeof(struct Large)==25 && OFFSET(struct Large,tag)==24, "stack size");
_Static_assert(sizeof(union Mixed)==6 && _Alignof(union Mixed)==1 &&
               OFFSET(union Mixed,shorts)==0 && OFFSET(union Mixed,word)==0, "union");
_Static_assert(sizeof(struct Envelope)==6 && _Alignof(struct Envelope)==1 &&
               OFFSET(struct Envelope,a)==1 && OFFSET(struct Envelope,b)==2, "anonymous packed");
_Static_assert(sizeof(struct ArrayEnvelope)==15 && _Alignof(struct ArrayEnvelope)==1 &&
               OFFSET(struct ArrayEnvelope,a)==1, "packed arrays in ordinary objects");

void write_flexible(struct Flexible *);
U64 read_flexible(const struct Flexible *);
void write_nested(struct Envelope *, struct ArrayEnvelope *);
U64 read_nested(const struct Envelope *, const struct ArrayEnvelope *);
struct Memory stack_round_trip(U64,struct Memory,U64);
struct Register register_round_trip(U64,struct Register,U64);
struct TwoLanes two_lanes_round_trip(U64,struct TwoLanes,U64);
struct Large large_round_trip(U64,struct Large,U64);
union Mixed union_round_trip(U64,union Mixed,U64);
U64 spilled_register(U64,U64,U64,U64,U64,U64,struct Register,U64);
U64 variadic_round_trip(int,...);
