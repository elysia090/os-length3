#include "record_reader.h"
#include "word.h"

unsigned scan_records(const unsigned char bytes[static 1], RecordSize length,
                      RecordSink sink, void *context) {
    const unsigned char *end = bytes + length;
    unsigned accepted = 0;
    while (bytes < end) {
        const unsigned char *last = bytes;
        while (last != end && *last != '\n') ++last;
        if (last != bytes) {
            if (!sink(bytes, (RecordSize)(last - bytes), context)) break;
            ++accepted;
        }
        bytes = last;
        if (bytes != end) ++bytes;
    }
    return accepted;
}

unsigned long lower_prefix(const unsigned char *bytes) {
    u8 buffer[16] = {0};
    lower(buffer, bytes, 8);
    return ld64(buffer);
}
