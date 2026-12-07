#include "packet.h"

int step_value = 3;
int dispatch_code(int value) { return value ^ 0x55; }

static unsigned long dimensions(int count, int width, int grid[static count][width]) {
    unsigned long size = sizeof *grid;
    grid[1][2] = 7;
    return size + grid[0][0] + grid[1][2];
}

unsigned long matrix(int width) {
    int height = 3, times = 0;
    typedef int Row[width + times++];
    Row grid[height];
    int (*cursor)[width] = grid;
    (*cursor)[0] = 31;
    ++cursor;
    (*cursor)[0] = 20;
    cursor += 1;
    (*cursor)[width-1] = 12;
    const unsigned long row = sizeof *cursor--;
    if (cursor-grid != 1 || cursor[-1][0] != 31 || grid[2][width-1] != 12 || times != 1)
        return 0;
    return row + sizeof grid + dimensions(height,width,grid) + (unsigned long)(*cursor)[0];
}

int repeated_allocations(int length) {
    int result = 0;
    for (int i=0; i<600; ++i) {
        int scratch[length];
        scratch[length-1] = 3;
        if (i%4 == 0) continue;
        if (i == 599) goto finish;
        if (i%4 == 1) {
            int inner[length+1];
            inner[0] = 4;
            result += inner[0];
        }
        result += scratch[length-1];
    }
finish:
    return result;
}

int for_update_scope(void) {
    enum { step = 11 };
    struct Slot { char value; };
    int seen = 0;
    for (int i=0; i<2; i += sizeof(enum { step = 37 }) != 0) {
        seen += step;
        if (!i) continue;
        seen *= 2;
    }
    if (seen != 148 || step != 11) return 0;
    for (int i=0; i<1; i = sizeof(struct Slot { long value; }) != 0)
        seen = sizeof(struct Slot);
    return seen == 8 && sizeof(struct Slot) == 1;
}

int control_statement_scope(void) {
    enum { step = 3 };
    struct Slot { char value; };
    int seen = 0;
    if (sizeof(enum { step = 5 }) == 0) {
        seen = step;
    } else if (sizeof(enum { step = 7 })) {
        seen = step;
    }
    if (seen != 7 || step != 3) return 0;

    if (!seen)
        seen = sizeof(struct Slot { long value; });
    else
        seen = sizeof(struct Slot);
    if (seen != 1) return 0;

    switch (0) {
    case sizeof(struct Slot { long value; }): return 0;
    default: seen = sizeof(struct Slot); break;
    }
    if (seen != 8 || sizeof(struct Slot) != 1) return 0;
    switch (sizeof(struct Slot { long value; })) {
    case 8: seen = sizeof(struct Slot); break;
    default: return 0;
    }
    if (seen != 8 || sizeof(struct Slot) != 1) return 0;

    int i = 0;
    while (i++ == 0)
        seen = sizeof(enum { step = 5 });
    if (seen != sizeof(int) || step != 3) return 0;
    for (int j=0; j<1; j += sizeof(enum { step = 7 }) != 0)
        seen = sizeof(enum { step = 9 });
    if (seen != sizeof(int) || step != 3) return 0;

    do ++seen + sizeof(enum { step = 7 });
    while (seen < 6 && step == 3);
    return seen == 6 && step == 3;
}

int control_statement_allocations(int width) {
    int i = 0, total = 0, bounds = 0;
    if (width < 1) {
        int unused[1 + bounds++];
        return unused[0] = -1;
    }
    if (!sizeof(int[width + bounds++])) return -2;
    for (int row[width + bounds++]; i<24; ++i) {
        row[0] = i;
        if (row[0] % 3 == 0) {
            int scratch[width + bounds++];
            scratch[0] = i+1;
            total += scratch[0];
            continue;
        }
        switch (i % 3) {
        case 1: {
            int scratch[width + bounds++];
            scratch[0] = i+2;
            total += scratch[0];
            break;
        }
        default: total += i+3;
        }
        if (i == 22) goto done;
    }
done:
    return 100*total + bounds;
}

unsigned long captured_sizes(int width) {
    int bound = width;
    unsigned long first = sizeof (short[bound++]);
    unsigned long second = sizeof (int[sizeof(int[bound+1]) / sizeof(int)]);
    return first + second + (unsigned long)bound;
}

int flow(int seed) {
    int i = 0, total = 0, choice = 0, other = 0;
    _Generic(choice++, int: choice, default: other) = seed;
    if (other || choice != seed) return -1;
    do {
        switch ((i++ + seed) % 4) {
        case 0: total += packets[0].start; continue;
        case 1: total += packets[1].values[1]; break;
        case 2: total += step_value; goto done;
        default: total -= packets[0].length;
        }
        ++total;
    } while (i < 10);
done:
    switch ((long)seed * 0x100000001L) {
    case -0x200000002L: return total ^ 19;
    case -0x100000001L: return total ^ 17;
    case 0: return total ^ 13;
    case 0x100000001L: return total ^ 11;
    case 0x200000002L: return total ^ 7;
    default: return total ^ 5;
    }
}
