/* Fault injection only for cli.test.py. Simulates an output I/O error. */
#define _GNU_SOURCE 1
#include <errno.h>
#include <sys/types.h>
int __real_renameat2(int,const char*,int,const char*,unsigned);
ssize_t __real_write(int,const void*,size_t);
#ifndef FAIL_ROLLBACK
#define FAIL_ROLLBACK 0
#endif
static unsigned swapped, written;
int __wrap_renameat2(int from,const char *old,int to,const char *new,unsigned flag){
    ++swapped;
    if(swapped==(unsigned)FAIL_RENAME || swapped==(unsigned)FAIL_ROLLBACK){errno=EIO;return -1;}
    return __real_renameat2(from,old,to,new,flag);
}
ssize_t __wrap_write(int fd,const void *bytes,size_t n){
    if(++written==(unsigned)FAIL_WRITE){errno=EIO;return -1;}
    return __real_write(fd,bytes,n);
}
