#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

static int failure(const char *name)
{
    printf("RICEBOX-DISK-FAIL %s errno=%d\n",name,errno);
    return 1;
}

static int load(const char *path)
{
    int fd=open(path,O_RDONLY|O_CLOEXEC);
    if(fd<0)return failure(path);
    int status=(int)syscall(SYS_finit_module,fd,"",0);
    if(status<0)return failure(path);
    if(close(fd)<0)return failure(path);
    printf("RICEBOX-MODULE %s\n",path);
    return 0;
}

int main(void)
{
    setvbuf(stdout,0,_IONBF,0);
    if(getpid()!=1||mount("proc","/proc","proc",0,0)<0||
       mount("devtmpfs","/dev","devtmpfs",0,0)<0) return failure("guest devices");
    const char *phase=getenv("RICEBOX_DISK_PHASE");
    const char *token=getenv("RICEBOX_DISK_EXPECT");
    if(!token||!phase||strlen(token)!=32u) return failure("test inputs");
    const char *mods[]={"/mod/virtio_mmio.ko","/mod/virtio_blk.ko",
        "/mod/crc16.ko","/mod/jbd2.ko","/mod/mbcache.ko","/mod/crc32c_generic.ko","/mod/ext4.ko"};
    for(unsigned i=0;i<sizeof mods/sizeof mods[0];++i) if(load(mods[i]))return 1;
    struct stat st;
    for(unsigned n=0;n<100&&stat("/dev/vda",&st)<0;++n)
        nanosleep(&(struct timespec){0,20000000},0);
    if(stat("/dev/vda",&st)<0||!S_ISBLK(st.st_mode)) return failure("actual virtio block missing");
    if(mount("/dev/vda","/disk","ext4",0,"commit=1")<0) return failure("mount /dev/vda");
    if(!strcmp(phase,"write")){
        int fd=open("/disk/sods-proof",O_WRONLY|O_CREAT|O_EXCL|O_CLOEXEC,0600);
        if(fd<0||write(fd,token,32)!=32||fsync(fd)<0||close(fd)<0)return failure("durable file");
        int dir=open("/disk",O_DIRECTORY|O_RDONLY|O_CLOEXEC);
        if(dir<0||fsync(dir)<0||syncfs(dir)<0||close(dir)<0)return failure("durable directory");
        puts("RICEBOX-DISK-COMMITTED");
    }else if(!strcmp(phase,"read")){
        char data[33];
        int fd=open("/disk/sods-proof",O_RDONLY|O_CLOEXEC);
        if(fd<0||read(fd,data,sizeof data)!=32||memcmp(data,token,32)!=0||close(fd)<0)
            return failure("different reopened bytes");
        puts("RICEBOX-DISK-REOPENED");
    }else return failure("unknown test phase");
    while(1) pause();
}
