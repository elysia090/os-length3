/* Minimal guest-side Prompt owner. Build for amd64 Linux and install as PID 1
 * in the authenticated capsule. COM1 carries a real terminal, COM2 only this
 * supervisor's control frames. No host syscalls, paths or shell parsing. */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <grp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mount.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/wait.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>

enum { FRAME_BYTES=24, CHALLENGE_BYTES=20, HELLO=1, READY=2, EXIT=3, FAULT=4 };

static int transfer(int fd, void *data, size_t len, int writing)
{
    unsigned char *p=data;
    while(len){
        ssize_t n=writing?write(fd,p,len):read(fd,p,len);
        if(n<0&&errno==EINTR)continue;
        if(n<=0){if(n==0)errno=EIO;return -1;}
        p+=(size_t)n;len-=(size_t)n;
    }
    return 0;
}
static int frame(int fd,unsigned char type,uint16_t status,const unsigned char *nonce)
{
    unsigned char raw[FRAME_BYTES]={'P','R','M','1',type,0u,
        (unsigned char)status,(unsigned char)(status>>8)};
    if(nonce)memcpy(raw+8,nonce,16);
    return transfer(fd,raw,sizeof raw,1);
}
static _Noreturn void park_control(int fd,unsigned char type,uint16_t status,const unsigned char *nonce)
{
    if(frame(fd,type,status,nonce)<0||tcdrain(fd)<0)perror("Prompt control");
    for(;;)pause(); /* Never return from PID 1; the supervisor owns machine stop. */
}
static int raw_control(int fd)
{
    struct termios t;
    if(tcgetattr(fd,&t)<0)return -1;
    cfmakeraw(&t);
    t.c_cflag|=CLOCAL|CREAD;
    return cfsetispeed(&t,B115200)<0||cfsetospeed(&t,B115200)<0
        ?-1:tcsetattr(fd,TCSANOW,&t);
}
static _Noreturn void control_fault(int fd,const unsigned char *nonce,const char *operation,int error)
{
    dprintf(STDERR_FILENO,"Prompt: %s (errno %d)\n",operation,error);
    park_control(fd,FAULT,(uint16_t)error,nonce);
}
static _Noreturn void command(char **argv,int report,int gate,int terminal,int control,
    const sigset_t *mask,int workspace)
{
    (void)close(control);
    unsigned char permit;
    if(transfer(gate,&permit,1,0)<0)goto fail;
    (void)close(gate);
    if(permit!=1u){errno=EINVAL;goto fail;}
    for(int fd=0;fd<=2;++fd)if(dup2(terminal,fd)<0)goto fail;
    if(terminal>2)(void)close(terminal);
    if(sigprocmask(SIG_SETMASK,mask,NULL)<0||setgroups(0,NULL)<0||setgid(1000)<0||setuid(1000)<0
        ||(workspace&&chdir("/work")<0)||setenv("TERM","xterm",1)<0||setenv("HOME","/tmp",0)<0
        ||setenv("PATH","/usr/local/bin:/usr/bin:/bin",0)<0)goto fail;
    execv(argv[0],argv);
fail:
    {
        int why=errno;
        (void)transfer(report,&why,sizeof why,1);
        _exit(126);
    }
}
/* Linux may pass unrecognized kernel options to init ahead of the tokens
 * following --. Only this explicit capsule boundary owns child argv. */
static char **launch_words(int argc,char **argv)
{
    char **words=NULL;
    for(int i=1;i<argc;++i){
        if(strcmp(argv[i],"--prompt-argv")!=0)continue;
        if(words||i+1==argc||argv[i+1][0]!='/')return NULL;
        words=argv+i+1;
    }
    return words;
}
static const char module_option[]="--prompt-module=";
static int wants_workspace(char **early,char **end)
{
    int workspace=0, modules=0;
    for(;early<end;++early){
        if(strcmp(*early,"--prompt-workspace")==0){
            if(workspace){errno=EINVAL;return -1;}
            workspace=1;
        }
        if(strncmp(*early,module_option,sizeof module_option-1)==0){
            if((*early)[sizeof module_option-1]!='/'){errno=EINVAL;return -1;}
            ++modules;
        }
    }
    if(modules&&!workspace){errno=EINVAL;return -1;}
    return workspace;
}
static int load_workspace_module(const char *path)
{
    const int fd=open(path,O_RDONLY|O_CLOEXEC);
    if(fd<0)return -1;
    const long status=syscall(SYS_finit_module,fd,"",0);
    const int error=errno;
    if(close(fd)<0&&status==0)return -1;
    if(status!=0){errno=error;return -1;}
    return 0;
}
static int mount_workspace(char **early,char **end)
{
    // These modules and mount policy come only from the authenticated
    // capsule. The disk is the actual granted guest device, not a host path.
    for(;early<end;++early)
        if(strncmp(*early,module_option,sizeof module_option-1)==0&&
            load_workspace_module(*early+sizeof module_option-1)<0)return -1;
    struct stat st;
    for(unsigned n=0;n<100&&stat("/dev/vda",&st)<0;++n)
        nanosleep(&(struct timespec){0,20000000},NULL);
    if(stat("/dev/vda",&st)<0)return -1;
    if(!S_ISBLK(st.st_mode)){errno=ENODEV;return -1;}
    return mount("/dev/vda","/work","ext4",MS_NODEV|MS_NOSUID,NULL);
}
static _Noreturn void boot_failure(const char *what,int error)
{
    fprintf(stderr,"Prompt: %s (errno %d)\n",what,error);
    for(;;)pause();
}
int main(int argc,char **argv)
{
    char **requested=launch_words(argc,argv);
    if(getpid()!=1)boot_failure("expected guest PID 1",EINVAL);
    if(!requested)boot_failure("capsule requires exactly one --prompt-argv boundary",EINVAL);
    const int workspace=wants_workspace(argv+1,requested-1);
    if(workspace<0)boot_failure("capsule workspace policy",errno);
    if(mount("proc","/proc","proc",0,NULL)<0)boot_failure("mount /proc",errno);
    if(mount("devtmpfs","/dev","devtmpfs",0,NULL)<0)boot_failure("mount /dev",errno);

    int control=open("/dev/ttyS1",O_RDWR|O_NOCTTY|O_CLOEXEC);
    unsigned char challenge[CHALLENGE_BYTES];
    if(control<0||fchmod(control,0600)<0||raw_control(control)<0
        ||frame(control,HELLO,0,NULL)<0
        ||transfer(control,challenge,sizeof challenge,0)<0)boot_failure("open control line",errno);
    const unsigned cols=(unsigned)challenge[16]|((unsigned)challenge[17]<<8);
    const unsigned rows=(unsigned)challenge[18]|((unsigned)challenge[19]<<8);
    if(cols<1u||cols>240u||rows<1u||rows>100u)
        control_fault(control,challenge,"terminal geometry",EINVAL);
    if(workspace&&mount_workspace(argv+1,requested-1)<0)
        control_fault(control,challenge,"mount granted workspace",errno);

    /* PID 1 retains the controlling session across the foreground group's
     * death. Making the child session leader would hang up all tty handles
     * at its exit and make a post-wait drain impossible. */
    const pid_t session=getsid(0);
    if(session<0||(session!=getpid()&&setsid()<0))
        control_fault(control,challenge,"own terminal session",errno);
    sigset_t blocked, child_mask;
    if(sigemptyset(&blocked)<0||sigaddset(&blocked,SIGTTOU)<0||
        sigaddset(&blocked,SIGPIPE)<0||sigprocmask(SIG_BLOCK,&blocked,&child_mask)<0)
        control_fault(control,challenge,"supervisor signal mask",errno);
    int terminal=open("/dev/ttyS0",O_RDWR|O_NOCTTY|O_CLOEXEC);
    int launch[2], gate[2];
    struct winsize window={.ws_row=(unsigned short)rows,.ws_col=(unsigned short)cols};
    if(terminal<0||ioctl(terminal,TIOCSCTTY,0)<0||ioctl(terminal,TIOCSWINSZ,&window)<0
        ||pipe2(launch,O_CLOEXEC)<0||pipe2(gate,O_CLOEXEC)<0)
        control_fault(control,challenge,"prepare controlling terminal",errno);
    pid_t child=fork();
    if(child<0)control_fault(control,challenge,"fork terminal command",errno);
    if(child==0){
        (void)close(launch[0]);(void)close(gate[1]);
        command(requested,launch[1],gate[0],terminal,control,&child_mask,workspace);
    }

    (void)close(launch[1]);(void)close(gate[0]);
    unsigned char permit=1;
    if(setpgid(child,child)<0||tcsetpgrp(terminal,child)<0||transfer(gate[1],&permit,1,1)<0)
        control_fault(control,challenge,"assign foreground group",errno);
    (void)close(gate[1]);
    int why=0;
    ssize_t n;
    do { n=read(launch[0],&why,sizeof why); } while(n<0&&errno==EINTR);
    const int read_error=errno;
    (void)close(launch[0]);
    if(n!=0)control_fault(control,challenge,"exec terminal command",
        n<0?read_error:n==(ssize_t)sizeof why?why:EIO);
    /* The child closed its reported exec-error descriptor on successful exec.
     * Output, including any prompt it prints, is still a separate byte stream. */
    if(frame(control,READY,0,challenge)<0||tcdrain(control)<0)
        control_fault(control,challenge,"notify readiness",errno);

    int status;
    for(;;){
        pid_t done=waitpid(-1,&status,0); /* Reap orphaned guest descendants too. */
        if(done==child)break;
        if(done<0&&errno!=EINTR)control_fault(control,challenge,"wait for foreground command",errno);
    }
    if(tcsetpgrp(terminal,getpgrp())<0||tcdrain(terminal)<0)
        control_fault(control,challenge,"drain foreground output",errno);
    (void)close(terminal);
    // A normal exit is not a crash: let the guest filesystem complete its
    // own unmount before the host is told that this session has finished.
    if(workspace&&umount("/work")<0)control_fault(control,challenge,"unmount granted workspace",errno);
    park_control(control,EXIT,(uint16_t)status,challenge);
}
