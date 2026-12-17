#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

int dup_case(void) {
    char c=0;
    if(dup2(2,40)!=40||write(40,"e",1)!=1||fcntl(40,F_SETFD,FD_CLOEXEC))return 61;
    if(dup2(40,40)!=40||fcntl(40,F_GETFD)!=FD_CLOEXEC)return 62;
    if(dup2(-1,40)!=-1||errno!=EBADF||fcntl(40,F_GETFD)!=FD_CLOEXEC)return 63;
    if(dup2(1,40)!=40||fcntl(40,F_GETFD)!=0||write(40,"o",1)!=1)return 64;
    if(close(40)||dup2(40,40)!=-1||errno!=EBADF)return 65;
    if(dup2(0,-1)!=-1||errno!=EBADF||dup2(0,0x7fffffff)!=-1||errno!=EBADF)return 66;
    if(dup2(0,41)!=41||read(41,&c,1)!=1||c!='A'||close(41)||read(0,&c,1)!=1||c!='B')return 67;
    return write(1,"k\n",2)==2?49:68;
}

int created_case(char **names) {
    if(geteuid()==0)return 69; // The restrictive-mode failure must be a real DAC check.
    unsigned char out[6];int next=0;
    for(int i=0;i<3;i++){
        mode_t mode=i==2?0600:0400;int flags=O_CREAT|O_WRONLY|(i==1?0:O_TRUNC);
        int fd=open(names[i],flags,mode);
        if(fd<0||write(fd,"j",1)!=1||close(fd))return 70+i;
        fd=open(names[i],O_WRONLY);
        out[next++]=fd<0?errno:0;if(fd>=0)close(fd);
        fd=open(names[i],O_RDONLY);struct stat st;
        if(fd<0||fstat(fd,&st)||(st.st_mode&0777)!=mode||read(fd,out+next,1)!=1||close(fd))return 74+i;
        ++next;
    }
    return write(1,out,next)==next?50:79;
}
