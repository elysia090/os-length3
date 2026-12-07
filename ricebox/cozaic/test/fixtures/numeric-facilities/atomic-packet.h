#include <stdatomic.h>

struct Packet { unsigned long count, check, fixed; };
int update_packet(void *);
