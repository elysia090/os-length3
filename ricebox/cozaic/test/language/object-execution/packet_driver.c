#include <stddef.h>
#include <stdlib.h>
#include "packet.h"

static int reference_flow(int seed) {
    int result = 0;
    for (int i=0; i<10; ++i) {
        int tag = (i+seed)%4;
        if (tag==0) result += 7;
        else if (tag==1) result += 14;
        else if (tag==2) { result += 3; break; }
        else result -= 8;
    }
    const int mask[] = {19,17,13,11,7};
    return result ^ (seed>=-2 && seed<=2 ? mask[seed+2] : 5);
}

int main(void) {
    Packet a = {0}, b = {0};
    struct Tail *tail = calloc(1, sizeof *tail + 8 * sizeof tail->entries[0]);
    if (!tail) return 1;
    unsigned long amount = update_packet(&a, &b, tail, 2);
    if (amount != sizeof a*100+_Alignof(Packet)*10+offsetof(Packet,length) ||
        b.start != 0xba || b.narrow != 6 || b.delta != -38 || b.length != 20 ||
        b.payload.word != 0x123456789abUL || b.next != &b || b.values[1] != 13 ||
        tail->entries[2] != (unsigned short)(b.wide >> 16)) return 2;
    free(tail);
    if (packets[1].next != &packets[0] || packets[0].delta != -5 ||
        packets[0].narrow != 5 || fallback->code != 11 || fallback->route(2) != 6)
        return 3;
    for (int i=0; i<64; ++i) {
        if (delivery(i) != 4*i + 29) return 4;
        if (flow(i-30) != reference_flow(i-30)) return 5;
        int width=i+3;
        if (matrix(width) != (unsigned long)(width*20 + 58)) return 6;
        if (captured_sizes(width) != (unsigned long)(7*width+9)) return 7;
    }
    if (repeated_allocations(4096) != 1947) return 8;
    if (!aligned_integer_conversions()) return 9;
    if (!for_update_scope()) return 10;
    if (!control_statement_scope()) return 11;
    if (control_statement_allocations(4096) != 29818) return 12;
    if (!compound_literal_sizes()) return 13;
    return 0;
}
