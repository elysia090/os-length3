/* Test-only observation of real request attempts and state transitions. */
#define _GNU_SOURCE 1
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <sys/types.h>

int __real_openat(int dir,const char *name,int flags,...);
unsigned __real_pp_feed(unsigned size);
unsigned __real_pp_miss(void);

int __wrap_openat(int dir,const char *name,int flags,...){
    mode_t mode=0;
    if(flags&O_CREAT){
        va_list ap;
        va_start(ap,flags);mode=va_arg(ap,mode_t);va_end(ap);
    }
    const int fd=__real_openat(dir,name,flags,mode),saved=errno;
    fprintf(stderr,"open %s %d\n",name,fd<0?saved:0);
    errno=saved;
    return fd;
}
unsigned __wrap_pp_feed(unsigned size){
    fprintf(stderr,"feed %u\n",size);
    return __real_pp_feed(size);
}
unsigned __wrap_pp_miss(void){
    fputs("miss\n",stderr);
    return __real_pp_miss();
}
