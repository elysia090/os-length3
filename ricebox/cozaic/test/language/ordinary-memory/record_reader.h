#ifndef COZAIC_TEST_RECORD_READER_H
#define COZAIC_TEST_RECORD_READER_H
typedef unsigned long RecordSize;
typedef int RecordSink(const unsigned char *, RecordSize, void *);

unsigned scan_records(const unsigned char bytes[static 1], RecordSize length,
                      RecordSink sink, void *context);
unsigned scan_checksum(const unsigned char *bytes, RecordSize length, unsigned mode);
unsigned long lower_prefix(const unsigned char *bytes);
#endif
