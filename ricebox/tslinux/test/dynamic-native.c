#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <linux/landlock.h>
#include <stdio.h>
#include <string.h>
#include <sys/prctl.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <unistd.h>

/* Native comparison used only inside a fresh unprivileged user/mount/net
   namespace and a private test root. Linux, not this program, decides each
   subsequent execve/open. The grants are real exact-inode Landlock rules. */
static void fail(const char *why) { perror(why); _exit(120); }
static void allow_file(int set, const char *path) {
    int fd=open(path,O_PATH|O_CLOEXEC); if(fd<0) fail("open grant inode");
    struct landlock_path_beneath_attr a={.allowed_access=LANDLOCK_ACCESS_FS_READ_FILE|LANDLOCK_ACCESS_FS_EXECUTE,.parent_fd=fd};
    if(syscall(SYS_landlock_add_rule,set,LANDLOCK_RULE_PATH_BENEATH,&a,0)<0) fail("add Landlock rule");
    close(fd);
}
static int read_errno(const char *path) {
    int fd=open(path,O_RDONLY|O_CLOEXEC); if(fd<0)return errno;close(fd);return 0;
}
int main(int argc,char **argv) {
    if(argc<7)return 120;
    const char *root=argv[1],*main_path=argv[2],*library=argv[3],*decoy=argv[4],*replacement=argv[5];
    if(chroot(root)||chdir("/"))fail("chroot");
    struct stat a,b,c; if(stat(library,&a)||stat(decoy,&b))fail("stat original objects");
    if(a.st_dev==b.st_dev&&a.st_ino==b.st_ino)fail("decoy must be a distinct inode");
    int abi=syscall(SYS_landlock_create_ruleset,NULL,0,LANDLOCK_CREATE_RULESET_VERSION);
    if(abi<1)fail("Landlock ABI");
    struct landlock_ruleset_attr rules={.handled_access_fs=LANDLOCK_ACCESS_FS_READ_FILE|LANDLOCK_ACCESS_FS_EXECUTE};
    int fd=syscall(SYS_landlock_create_ruleset,&rules,sizeof(rules),0);
    if(fd<0)fail("create Landlock ruleset");
    for(int i=6;i<argc;i++)allow_file(fd,argv[i]);
    if(strcmp(replacement,"-") && rename(replacement,library))fail("replace test inode");
    if(stat(library,&c))fail("stat selected DSO");
    if(prctl(PR_SET_NO_NEW_PRIVS,1,0,0,0)||syscall(SYS_landlock_restrict_self,fd,0))fail("install Landlock");
    close(fd);
    const int lib_err=read_errno(library), decoy_err=read_errno(decoy);
    const int changed=a.st_dev!=c.st_dev||a.st_ino!=c.st_ino;
    if(dprintf(3,"abi=%d library_errno=%d decoy_errno=%d replaced=%d\n",abi,lib_err,decoy_err,changed)<0)fail("write receipt");
    if(fcntl(3,F_SETFD,FD_CLOEXEC)<0)fail("close receipt on exec");
    char *args[]={(char *)main_path,"check",NULL};char *env[]={NULL};
    execve(main_path,args,env);
    const int exec_errno=errno;
    if(dprintf(3,"exec_errno=%d\n",exec_errno)<0)fail("write exec refusal");
    return 126;
}
