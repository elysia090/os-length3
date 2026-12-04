#include "record_reader.h"

static int tally(const unsigned char *record, RecordSize length, void *state) {
    unsigned *sum = state;
    *sum += (unsigned)length;
    for (RecordSize i = 0; i < length; ++i) *sum += record[i];
    return 1;
}

static int stop_at_hash(const unsigned char *record, RecordSize length, void *state) {
    return record[0] != '#' && tally(record, length, state);
}

static RecordSink *const consumers[] = {tally, stop_at_hash};

unsigned scan_checksum(const unsigned char *bytes, RecordSize length, unsigned mode) {
    unsigned sum = 0;
    unsigned accepted = scan_records(bytes, length, consumers[mode], &sum);
    return sum + accepted * 65536u;
}
