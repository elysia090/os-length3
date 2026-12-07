typedef struct Packet Packet;

union Payload {
    unsigned char bytes[8];
    unsigned long word;
};

struct Packet {
    unsigned char start;
    unsigned narrow : 3;
    signed delta : 7;
    unsigned : 0;
    unsigned long long wide : 40;
    _Bool active : 1;
    _Alignas(16) short length;
    union { union Payload payload; long tag; };
    Packet *next;
    int values[3];
};

struct Tail {
    unsigned count;
    unsigned short entries[];
};

struct Delivery {
    int code;
    int (*route)(int);
};

extern Packet packets[2];
extern const struct Delivery *const fallback;
extern const int aligned_marker;
extern int step_value;

unsigned long update_packet(Packet *, Packet *, struct Tail *, int);
int delivery(int);
int aligned_integer_conversions(void);
int compound_literal_sizes(void);
int flow(int);
unsigned long matrix(int);
int repeated_allocations(int);
int for_update_scope(void);
int control_statement_scope(void);
int control_statement_allocations(int);
unsigned long captured_sizes(int);
