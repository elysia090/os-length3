#define _GNU_SOURCE
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mount.h>
#include <sys/reboot.h>
#include <sys/wait.h>
#include <sys/utsname.h>
#include <unistd.h>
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
    char *const script="IFS= read -r ver < /etc/debian_version && printf 'RICEBOX-DEBIAN-SHELL %s\\n' \"$ver\" && exit 37";
    char *const argv[]={path,"-c",script,0};
    char *const env[]={"PATH=/usr/bin:/bin",0};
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
