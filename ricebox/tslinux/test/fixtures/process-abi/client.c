#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <stdlib.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <ucontext.h>
#include <unistd.h>
static char alt[32768], bytes[8];
static volatile sig_atomic_t caught,good,external_pid;
extern int check_context(pid_t);
int disposition_case(void);
int wait_disposition(void);
int wait_order(void);
int dup_case(void);
int created_case(char **names);
extern const char after_signal[];
static const uint64_t low=0x0123456789abcdefULL, high=0xfedcba9876543210ULL;
static void edited_frame(int sig,siginfo_t *info,void *ucp) {
    ucontext_t *uc=ucp;
    uint64_t data[2]={0,0},entry[2],entryflags;
    __asm__ volatile("movdqu %%xmm15,%0; pushfq; pop %1" : "=m"(entry),"=r"(entryflags));
    const unsigned char *fp=(const unsigned char *)uc->uc_mcontext.fpregs;
    if(fp)memcpy(data,fp+160+15*16,sizeof data);
    int ok=sig==SIGUSR2 && info->si_code==SI_TKILL &&
        uc->uc_mcontext.gregs[REG_RIP]==(greg_t)(uintptr_t)after_signal &&
        uc->uc_mcontext.gregs[REG_RAX]==0 && (uc->uc_mcontext.gregs[REG_EFL]&0x401)==0x401 &&
        entry[0]==0 && entry[1]==0 && !(entryflags&0x400) &&
        (uint64_t)uc->uc_mcontext.gregs[REG_R12]==0x3456789aULL && data[0]==low && data[1]==high;
    if(ok)uc->uc_mcontext.gregs[REG_R12]+=7;
    /* A caller-saved XMM register is genuinely overwritten inside the
       handler; rt_sigreturn must restore it from the guest's fpstate. */
    __asm__ volatile("pxor %%xmm15,%%xmm15" ::: "xmm15");
}
static void from_peer(int sig,siginfo_t *info,void *ucp) {
    ucontext_t *uc=ucp;
    if(sig==SIGUSR1 && info->si_code==SI_USER && info->si_pid>0 &&
       sigismember(&uc->uc_sigmask,sig)==1)external_pid=info->si_pid;
}
static int publish(const char *path) {
    pid_t id=getpid();int d=open(path,O_WRONLY|O_TRUNC|O_CREAT,0600);
    if(d<0)return -1;
    int ok=write(d,&id,sizeof id)==sizeof id;close(d);return ok?0:-1;
}
static pid_t peer(const char *path) {
    for(int i=0;i<3000;++i){pid_t id=0;int d=open(path,O_RDONLY);
        if(d>=0){ssize_t n=read(d,&id,sizeof id);close(d);if(n==sizeof id)return id;}
        poll(NULL,0,1);
    }
    return 0;
}
static int receiver(const char *receiver_file,const char *sender_file) {
    struct sigaction a={0};sigset_t block,old,check;
    a.sa_sigaction=from_peer;a.sa_flags=SA_SIGINFO;sigemptyset(&a.sa_mask);
    sigemptyset(&block);sigaddset(&block,SIGUSR1);
    if(sigprocmask(SIG_BLOCK,&block,&old)||sigaction(SIGUSR1,&a,0)||publish(receiver_file))return 41;
    struct timespec delay={.tv_sec=5};int r=ppoll(NULL,0,&delay,&old),err=errno;
    if(r!=-1 || err!=EINTR || external_pid<=0 || external_pid!=peer(sender_file))return 42;
    if(sigprocmask(SIG_SETMASK,0,&check)||sigismember(&check,SIGUSR1)!=1)return 43;
    if(write(1,"interrupted\n",12)!=12)return 44;
    return 38;
}
static int sender(const char *receiver_file,const char *sender_file) {
    pid_t dest=peer(receiver_file);
    if(dest<=0||publish(sender_file)||kill(dest,0)||kill(dest,SIGUSR1))return 45;
    return 39;
}
static void handle(int sig,siginfo_t *info,void *ucp) {
    volatile unsigned char stackbyte=0;
    ucontext_t *u=ucp;
    caught++;
    int okay=sig==SIGUSR1 && info->si_signo==sig && info->si_code==SI_TKILL && info->si_pid==getpid() && info->si_uid==getuid();
    uintptr_t x=(uintptr_t)&stackbyte;
    okay&=x>=(uintptr_t)alt && x<(uintptr_t)(alt+sizeof alt);
    okay&=u->uc_stack.ss_sp==alt && u->uc_stack.ss_size==sizeof alt && u->uc_stack.ss_flags==0;
    okay&=!sigismember(&u->uc_sigmask,SIGUSR1);
    sigset_t now;
    okay&=sigprocmask(SIG_SETMASK,0,&now)==0 && sigismember(&now,SIGUSR1)==1;
    good=okay;write(2,"signal\n",7);
}
void busy_signal(int sig){if(sig==SIGUSR1)caught=1;}
int main(int ac,char **av) {
    if(ac<2)return 20;
    if(!strcmp(av[1],"dup"))return dup_case();
    if(ac==5&&!strcmp(av[1],"created"))return created_case(av+2);
    if(!strcmp(av[1],"disposition"))return disposition_case();
    if(!strcmp(av[1],"wait-order"))return wait_order();
    if(!strcmp(av[1],"wait-disposition"))return wait_disposition();
    if(!strcmp(av[1],"init-default")){
        sigset_t blocked,pending;sigemptyset(&blocked);sigaddset(&blocked,SIGTERM);
        if(getpid()!=1||sigprocmask(SIG_BLOCK,&blocked,0)||kill(getpid(),SIGTERM))return 56;
        if(sigpending(&pending)||sigismember(&pending,SIGTERM)!=1||sigprocmask(SIG_UNBLOCK,&blocked,0))return 57;
        if(write(1,"init-alive\n",11)!=11)return 58;
        return 18;
    }
    if(ac==4&&!strcmp(av[1],"retired")){
        pid_t a=peer(av[2]),b=peer(av[3]);
        if(a<=0||b<=0||a==b||a==getpid()||b==getpid())return 51;
        if(kill(a,0)!=-1||errno!=ESRCH||kill(b,0)!=-1||errno!=ESRCH||kill(getpid(),0))return 52;
        if(write(1,"retired\n",8)!=8)return 53;
        return 46;
    }
    if(ac==4&&!strcmp(av[1],"busy")){
        struct sigaction a={0};a.sa_handler=busy_signal;sigemptyset(&a.sa_mask);
        if(sigaction(SIGUSR1,&a,0)||publish(av[2]))return 47;
        while(!caught)__asm__ volatile("" ::: "memory");
        if(write(1,"interrupted cpu\n",16)!=16)return 48;
        return 40;
    }
    if(ac==4&&!strcmp(av[1],"receive"))return receiver(av[2],av[3]);
    if(ac==4&&!strcmp(av[1],"send"))return sender(av[2],av[3]);
    if(!strcmp(av[1],"hold")){if(poll(NULL,0,60)!=0)return 81;return 0;}
    if(!strcmp(av[1],"term")){raise(SIGTERM);return 82;}
    if(!strcmp(av[1],"exit143"))return 143;
    stack_t stack={.ss_sp=alt,.ss_size=sizeof alt};struct sigaction a={0};
    a.sa_sigaction=handle;a.sa_flags=SA_SIGINFO|SA_ONSTACK;sigemptyset(&a.sa_mask);
    if(sigaltstack(&stack,0)||sigaction(SIGUSR1,&a,NULL))return 21;
    sigset_t us,pending,old;sigemptyset(&us);sigaddset(&us,SIGUSR1);
    if(sigprocmask(SIG_BLOCK,&us,&old)||raise(SIGUSR1)||raise(SIGUSR1)||caught)return 22;
    if(sigpending(&pending)||!sigismember(&pending,SIGUSR1))return 23;
    if(sigprocmask(SIG_SETMASK,&old,NULL)||caught!=1||!good)return 24;
    a.sa_sigaction=edited_frame;a.sa_flags=SA_SIGINFO;sigemptyset(&a.sa_mask);
    if(sigaction(SIGUSR2,&a,NULL)||!check_context(getpid()))return 30;
    if(ac==3){
        int pagefd=open(av[2],O_RDONLY|O_CLOEXEC);if(pagefd<0)return 31;
        void *page=mmap(NULL,4096,PROT_READ,MAP_PRIVATE,pagefd,4096);
        if(page==MAP_FAILED || memcmp(page,"mapped!",7) || munmap(page,4096) || close(pagefd))return 32;
        if(open(av[2],O_CREAT|O_EXCL|O_WRONLY,0600)!=-1 || errno!=EEXIST)return 54;
        /* AMD64 Linux also truncates with O_RDONLY, after checking write permission. */
        int truncate_fd=open(av[2],O_RDONLY|O_TRUNC);
        struct stat st;
        if(truncate_fd<0||fstat(truncate_fd,&st)||st.st_size!=0||close(truncate_fd))return 55;
    }
    if(kill(0,0)||getpgid(0)!=getpgrp()||getsid(0)<0)return 33;
    if(syscall(SYS_kill,getpid(),65)!=-1||errno!=EINVAL)return 34;
    if(kill(0x7fffffff,0)!=-1||errno!=ESRCH)return 35;
    char mark=0;
    if(read(12,&mark,1)!=-1||errno!=EBADF||read(13,&mark,1)!=1||mark!='R'||close(13))return 36;
    int d=fcntl(0,F_DUPFD_CLOEXEC,4);
    if(d<4||fcntl(d,F_GETFD)!=FD_CLOEXEC)return 25;
    ssize_t n=read(d,bytes,sizeof bytes); if(n!=3||memcmp(bytes,"abc",3))return 26;
    if(close(d)||read(d,bytes,1)!=-1||errno!=EBADF||read(0,bytes,1)!=0)return 27;
    if(pread(0,bytes,1,-1)!=-1 || errno!=EINVAL)return 28;
    if(write(1,bytes,3)!=3||write(1,"\n",1)!=1)return 29;
    return 37;
}
