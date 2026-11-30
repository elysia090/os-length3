/* Fault injection only for test_cli.py. Simulates an output I/O error. */
#define _GNU_SOURCE 1
#include <errno.h>
int __real_renameat2(int,const char*,int,const char*,unsigned);
int __real_fsync(int);
#ifndef FAIL_ROLLBACK
#define FAIL_ROLLBACK 0
#endif
static unsigned swapped, synced;
int __wrap_renameat2(int from,const char *old,int to,const char *new,unsigned flag){
    ++swapped;
    if(swapped==(unsigned)FAIL_RENAME || swapped==(unsigned)FAIL_ROLLBACK){errno=EIO;return -1;}
    return __real_renameat2(from,old,to,new,flag);
}
int __wrap_fsync(int fd){
    if(++synced==(unsigned)FAIL_SYNC){errno=EIO;return -1;}
    return __real_fsync(fd);
}
