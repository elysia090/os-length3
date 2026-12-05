/* One product compiler per process. stdin: iterations SPACE source-path LF. */
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <limits.h>
#include <time.h>
#include <stdlib.h>
#include <string.h>

typedef unsigned char byte;
extern byte *compiler_input(void);
extern const byte *compiler_output(void);
extern unsigned compiler_run(unsigned);
static byte source[131072],snapshot[524288];

static unsigned long long now_ns(void){
    struct timespec t;
    if(clock_gettime(CLOCK_MONOTONIC,&t))exit(6);
    return (unsigned long long)t.tv_sec*1000000000+t.tv_nsec;
}

int main(void){
    char request[8192];
    while(fgets(request,sizeof request,stdin)){
        char *newline=strchr(request,'\n'),*path;
        unsigned long parsed=strtoul(request,&path,10);
        if(!parsed||parsed>UINT_MAX||*path!=' '||!newline)return 1;
        const unsigned count=(unsigned)parsed;
        *newline=0;
        FILE *f=fopen(path+1,"rb");
        if(!f)return 2;
        size_t n=fread(source,1,sizeof source,f);
        if(!n||ferror(f)||fclose(f))return 3;
        unsigned size=0;
        unsigned long long start=now_ns();
        for(unsigned i=0;i<count;i++){
            memcpy(compiler_input(),source,n);
            size=compiler_run((unsigned)n);
            if(!size||size>sizeof snapshot)return 4;
            memcpy(snapshot,compiler_output(),size);
            __asm__ volatile("" : : "r"(snapshot) : "memory"); /* retain the entire owned result */
        }
        double us=(double)(now_ns()-start)/1000/count;
        unsigned digest=2166136261u;
        for(unsigned i=0;i<size;i++)digest=(digest^snapshot[i])*16777619u;
        printf("%.9g %u %u\n",us,size,digest);
        fflush(stdout);
    }
    return ferror(stdin)!=0;
}
