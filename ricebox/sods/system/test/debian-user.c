#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/wait.h>
#include <sys/utsname.h>
#include <unistd.h>
#ifdef SODS_TEST_INTERACTIVE
#include <fcntl.h>
#include <sys/ioctl.h>
#include <termios.h>
#endif
int main(void) {
  setvbuf(stdout,0,_IONBF,0);
  struct utsname u;
  if (getpid()!=1 || uname(&u)<0 || mount("proc","/proc","proc",0,0)<0) {perror("PID1");return 1;}
  const char *sentinel=getenv("RICEBOX_HOST_SENTINEL");
  if (!sentinel) {puts("host sentinel test absent");return 1;}
  errno=0;
  if (access(sentinel,F_OK)!=-1 || errno!=ENOENT) {puts("host-only witness is visible");return 1;}
  printf("RICEBOX-FIRST pid=%d system=%s release=%s machine=%s hidden=1\n",getpid(),u.sysname,u.release,u.machine);
  pid_t child=fork();
  if (child<0) {perror("fork");return 1;}
  if (!child) {
    char *const path="/usr/bin/dash";
#ifdef SODS_TEST_INTERACTIVE
    if (setsid()<0) {perror("setsid");_exit(127);}
    int fd=open("/dev/ttyS0",O_RDWR|O_NOCTTY);
    if (fd<0 || ioctl(fd,TIOCSCTTY,0)<0) {perror("console tty");_exit(127);}
    struct termios tty;
    if (tcgetattr(fd,&tty)<0) {perror("console attributes");_exit(127);}
    tty.c_lflag &= (tcflag_t)~ECHO;
    if (tcsetattr(fd,TCSANOW,&tty)<0) {perror("console attributes");_exit(127);}
    for (int n=0;n<3;++n) if (dup2(fd,n)<0) {perror("console dup2");_exit(127);}
    if (fd>2) close(fd);
    char *const argv[]={path,"-i",0};
    char *const env[]={"PATH=/usr/bin:/bin","PS1=RICEBOX-TTY> ","TERM=dumb",0};
#else
    char *const script="IFS= read -r ver < /etc/debian_version && printf 'RICEBOX-DEBIAN-SHELL %s\\n' \"$ver\" && exit 37";
    char *const argv[]={path,"-c",script,0};
    char *const env[]={"PATH=/usr/bin:/bin",0};
#endif
    execve(path,argv,env); perror("execve dash"); _exit(127);
  }
  int status=0;
  if (waitpid(child,&status,0)!=child || !WIFEXITED(status) || WEXITSTATUS(status)!=37) {
    printf("RICEBOX-DEBIAN-FAIL wait=%d\n",status);
    return 1;
  }
  puts("RICEBOX-DEBIAN-EXIT 37");
  sync();
  reboot(RB_POWER_OFF);
  return 1;
}
