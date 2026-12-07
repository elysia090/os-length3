#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
/* The reproduction command selects the ABI headers from each checkout. */

static unsigned char source[COZAIC_INPUT_CAP];
static unsigned char owned[COZAIC_INPUT_CAP];
static unsigned long long time_ns(void){
    struct timespec now;
    if(clock_gettime(CLOCK_MONOTONIC,&now))exit(1);
    return (unsigned long long)now.tv_sec*1000000000+now.tv_nsec;
}

int main(void){
    char request[4096];
    while(fgets(request,sizeof request,stdin)){
        unsigned mode,count;
        int path_at=0;
        if(sscanf(request,"%u %u %n",&mode,&count,&path_at)!=2||!count||!path_at)return 2;
        char *path=request+path_at,*end_of_line=strchr(path,'\n');
        if(!end_of_line||end_of_line==path)return 2;
        *end_of_line=0;
        FILE *file=fopen(path,"rb");
        if(!file)return 3;
        unsigned length=(unsigned)fread(source,1,sizeof source,file);
        const int complete=fgetc(file)==EOF&&!ferror(file);
        if(fclose(file)||!complete)return 4;
        unsigned size=0;
        unsigned long long start=time_ns();
        for(unsigned i=0;i<count;i++){
            memcpy(pp_root(),"unit.c",6);
            if(pp_begin(6)!=PP_NEED||(mode&&!pp_set_target()))return 5;
            memcpy(pp_dst(),source,length);
            if(pp_feed(length)!=PP_READY){
                fprintf(stderr,"%s %s\n",path,pp_error());return 6;
            }
            size=pp_size();
            memcpy(owned,compiler_input(),size);
            __asm__ volatile("" : : "r"(owned) : "memory");
        }
        unsigned long long end=time_ns();
        unsigned hash=2166136261u;
        for(unsigned i=0;i<size;i++)hash=(hash^owned[i])*16777619u;
        printf("%.9f %u %u\n",(double)(end-start)/1000/count,size,hash);
        fflush(stdout);
    }
    return 0;
}
