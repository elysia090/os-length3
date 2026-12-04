#include "record_reader.h"

struct State {
    unsigned calls;
    RecordSize length;
    const unsigned char *last;
};

static int observe(const unsigned char *record, RecordSize length, void *context) {
    struct State *state = context;
    ++state->calls;
    state->length += length;
    state->last = record;
    return state->calls < 2;
}

int main(void) {
    static const unsigned char source[] = "ABcD1234" "\n\n# stop\nZ";
    static const unsigned char empty[] = "\n\n";
    struct State state = {0};
    if (scan_records(source, sizeof source - 1, observe, &state) != 1 ||
        state.calls != 2 || state.length != 14 || state.last != source + 10)
        return 1;
    if (scan_records(empty, sizeof empty - 1, observe, &state) != 0 || state.calls != 2)
        return 2;
    if (scan_checksum(source, sizeof source - 1, 0) != 3u * 65536u + 1126u ||
        scan_checksum(source, sizeof source - 1, 1) != 65536u + 508u)
        return 3;
    return lower_prefix(source) != 0x3433323164636261UL;
}
