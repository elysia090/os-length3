#define _GNU_SOURCE
#include <errno.h>
#include <poll.h>
#include <signal.h>
#include <stddef.h>
#include <unistd.h>

static volatile sig_atomic_t calls, origins[2];
static void count(int sig, siginfo_t *info, void *context) {
    (void)sig; (void)context;
    if (calls < 2) origins[calls] = info->si_code == SI_TKILL ? 1 : info->si_code == SI_USER ? 2 : 3;
    ++calls;
}
static int pending(int sig) {
    sigset_t set;
    return sigpending(&set) ? -1 : sigismember(&set,sig);
}
static void reset(void) {calls=0;origins[0]=0;origins[1]=0;}

// Both thread-directed and process-directed queues belong to the caller.
// Installing SIG_DFL only discards pending signals ignored by that disposition.
int disposition_case(void) {
    const int signs[]={SIGUSR1,SIGWINCH,SIGCONT,SIGUSR1};
    unsigned char out[4*3*5];size_t n=0;
    struct sigaction handled={.sa_sigaction=count,.sa_flags=SA_SIGINFO}, replacement={0};
    sigemptyset(&handled.sa_mask);sigemptyset(&replacement.sa_mask);
    for(unsigned i=0;i<4;i++)for(unsigned queues=1;queues<=3;queues++){
        const int sig=signs[i];sigset_t mask,old;
        sigemptyset(&mask);sigaddset(&mask,sig);reset();
        if(sigaction(sig,&handled,0)||sigprocmask(SIG_BLOCK,&mask,&old))return 61;
        if((queues&1)&&raise(sig))return 62;
        if((queues&2)&&kill(getpid(),sig))return 63;
        out[n++]=(unsigned char)pending(sig);
        replacement.sa_handler=i==0?SIG_IGN:SIG_DFL;
        if(sigaction(sig,&replacement,0))return 64;
        out[n++]=(unsigned char)pending(sig);
        if(sigaction(sig,&handled,0)||sigprocmask(SIG_SETMASK,&old,0))return 65;
        out[n++]=(unsigned char)calls;out[n++]=(unsigned char)origins[0];out[n++]=(unsigned char)origins[1];
    }
    return write(1,out,n)==(ssize_t)n?47:66;
}

// Do not replace a real caught EINTR by a timeout, or an ignored signal by
// EINTR. A temporary ppoll mask must not remove the caller's original mask.
int wait_disposition(void) {
    unsigned char out[15];size_t n=0;
    for(int i=0;i<3;i++){
        const int sig=i==1?SIGUSR1:SIGCHLD;
        struct sigaction action={0};sigset_t set,old,after;struct timespec timeout={0,4000000};
        sigemptyset(&action.sa_mask);
        if(i==1){action.sa_flags=SA_SIGINFO;action.sa_sigaction=count;}
        if(i==2)action.sa_handler=SIG_IGN;
        sigemptyset(&set);sigaddset(&set,sig);reset();
        if(sigaction(sig,&action,0)||sigprocmask(SIG_BLOCK,&set,&old)||kill(getpid(),sig))return 67;
        out[n++]=(unsigned char)pending(sig);
        const int polled=ppoll(0,0,&timeout,&old);
        out[n++]=polled==0?0:polled==-1&&errno==EINTR?1:2;
        out[n++]=(unsigned char)calls;
        if(sigprocmask(SIG_SETMASK,0,&after))return 68;
        out[n++]=(unsigned char)sigismember(&after,sig);
        out[n++]=(unsigned char)pending(sig);
        if(sigprocmask(SIG_SETMASK,&old,0))return 69;
    }
    return write(1,out,n)==(ssize_t)n?48:70;
}

static volatile sig_atomic_t child_in_handler;
static void inspect_child(int ignored) {
    (void)ignored;
    child_in_handler=pending(SIGCHLD);
    ++calls;
}
int wait_order(void) {
    unsigned char out[25];size_t n=0;
    for(int k=0;k<5;k++){
        struct sigaction act={.sa_handler=inspect_child},child={0};sigset_t both,old,after;
        sigemptyset(&act.sa_mask);sigaddset(&act.sa_mask,SIGCHLD);sigemptyset(&child.sa_mask);
        child.sa_handler=k==4?SIG_IGN:SIG_DFL;
        if(sigaction(SIGUSR1,&act,0)||sigaction(SIGCHLD,&child,0))return 80;
        sigemptyset(&both);sigaddset(&both,SIGCHLD);sigaddset(&both,SIGUSR1);
        if(sigprocmask(SIG_BLOCK,&both,&old))return 81;
        if(k!=1&&(k==3?raise(SIGCHLD):kill(getpid(),SIGCHLD)))return 82;
        if(k!=0&&kill(getpid(),SIGUSR1))return 83;
        reset();child_in_handler=-1;
        struct timespec timeout={0,4000000};int r=ppoll(0,0,&timeout,&old);
        out[n++]=r==0?0:(r<0&&errno==EINTR?1:2);out[n++]=(unsigned char)calls;
        out[n++]=(unsigned char)(child_in_handler+1);out[n++]=(unsigned char)pending(SIGCHLD);
        if(sigprocmask(SIG_SETMASK,0,&after))return 84;
        out[n++]=(unsigned char)(sigismember(&after,SIGUSR1)&&sigismember(&after,SIGCHLD));
        if(sigprocmask(SIG_SETMASK,&old,0))return 85;
    }
    return write(1,out,n)==(ssize_t)n?53:86;
}
