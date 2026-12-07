/* State for one staged output: validate, replace, then release or undo.
 * Object files, Make sidecars and external tools share this state.
 * Callers choose the publication order for multiple destinations. */
typedef struct {
    const char *path, *leaf;
    char parent[PATH_CAP], temp[64];
    int dir;
    struct stat dir_stat, before, staged, retained;
    bool existed, published;
    bool temp_live, retained_old, identified_old;
} Target;

/* Return 1 if it exists, 0 if absent, -1 for any other error. */
static int target_stat(const Target *t, struct stat *v) {
    if(fstatat(t->dir,t->leaf,v,AT_SYMLINK_NOFOLLOW)==0) return 1;
    return errno==ENOENT?0:-1;
}
static bool open_target(Target *t, const char *path, const struct stat *source) {
    t->path=path;
    t->leaf=basename_of(path);
    if(t->leaf==path) strcpy(t->parent,"./");
    else {
        size_t n=(size_t)(t->leaf-path);
        memcpy(t->parent,path,n);
        t->parent[n]='\0';
    }
    t->dir=open(t->parent,O_RDONLY|O_DIRECTORY|O_CLOEXEC);
    if(t->dir<0) return syserr("open output directory for",path);
    if(fstat(t->dir,&t->dir_stat)<0) return syserr("inspect output directory for",path);
    int status=target_stat(t,&t->before);
    if(status<0) return syserr("inspect output",path);
    t->existed=status!=0;
    if(t->existed && (!S_ISREG(t->before.st_mode) || (source&&same_node(&t->before,source)))) {
        fprintf(stderr,"cozaic: refusing to replace '%s': not a regular output or aliases the input\n",path);
        return false;
    }
    return true;
}
static bool same_target(const Target *a, const Target *b) {
    return (same_node(&a->dir_stat,&b->dir_stat)&&strcmp(a->leaf,b->leaf)==0) ||
           (a->existed&&b->existed&&same_node(&a->before,&b->before));
}
static bool write_all(int fd, const unsigned char *p, size_t n) {
    while(n) {
        ssize_t k=write(fd,p,n);
        if(k<0) {if(errno==EINTR) continue;return false;}
        if(!k) {errno=EIO;return false;}
        p+=k;n-=(size_t)k;
    }
    return true;
}
static unsigned temp_sequence;
static bool stage(Target *t, const Target *other, const unsigned char *p, size_t n) {
    int fd=-1;
    for(unsigned trial=0;trial<128;trial++) {
        /* O_EXCL prevents symlink substitution or accidental reuse. A bounded
         * namespace search makes temporary-name exhaustion fail explicitly. */
        snprintf(t->temp,sizeof t->temp,".cozaic-%ld-%u.tmp",(long)getpid(),++temp_sequence);
        if(strcmp(t->temp,t->leaf)==0 || (other && other->leaf && strcmp(t->temp,other->leaf)==0)) continue;
        fd=openat(t->dir,t->temp,O_WRONLY|O_CREAT|O_EXCL|O_NOFOLLOW|O_CLOEXEC,0600);
        if(fd>=0) break;
        if(errno!=EEXIST) return syserr("create staged output for",t->path);
    }
    if(fd<0) {errno=EEXIST;return syserr("find a unique staging file for",t->path);}
    t->temp_live=true;
    bool ok=true;
    if(fstat(fd,&t->staged)<0) ok=syserr("inspect staged output for",t->path);
    if(ok&&!write_all(fd,p,n)) ok=syserr("write staged output for",t->path);
    if(ok&&fsync(fd)<0) ok=syserr("flush staged output for",t->path);
    if(ok) {
        struct stat completed;
        if(fstat(fd,&completed)<0) ok=syserr("recheck staged output for",t->path);
        else t->staged=completed;
    }
    if(close(fd)<0&&ok) ok=syserr("close staged output for",t->path);
    return ok;
}
static bool still_initial(Target *t) {
    struct stat now;
    int k=target_stat(t,&now);
    if(k<0) return syserr("recheck output",t->path);
    if (k!=(int)t->existed || (k && (!S_ISREG(now.st_mode) || !same_snapshot(&t->before,&now)))) {
        fprintf(stderr,"cozaic: output '%s' changed before publication\n",t->path);
        return false;
    }
    return true;
}
static bool publish(Target *t) {
    if(!still_initial(t)) return false;
    struct stat s;
    if(fstatat(t->dir,t->temp,&s,AT_SYMLINK_NOFOLLOW)<0) return syserr("recheck staged output for",t->path);
    if(!same_snapshot(&t->staged,&s)) {
        fprintf(stderr,"cozaic: staged output for '%s' changed before publication\n",t->path);
        return false;
    }
    if(renameat2(t->dir,t->temp,t->dir,t->leaf,t->existed?RENAME_EXCHANGE:RENAME_NOREPLACE)<0)
        return syserr("publish staged output to",t->path);
    t->published=true;
    t->retained_old=t->existed;
    t->temp_live=t->existed;
    if(t->existed) {
        if(fstatat(t->dir,t->temp,&t->retained,AT_SYMLINK_NOFOLLOW)<0) return syserr("inspect retained output for",t->path);
        t->identified_old=true;
        /* A rename can change ctime; it cannot change which inode moved. */
        if(!same_node(&t->before,&t->retained)) {
            fprintf(stderr,"cozaic: output '%s' changed during publication\n",t->path);
            return false;
        }
    }
    if(target_stat(t,&s)!=1 || !same_node(&s,&t->staged)) {
        fprintf(stderr,"cozaic: staged output did not arrive safely at '%s'\n",t->path);
        return false;
    }
    return true;
}
static void rollback(Target *t) {
    if(!t->published) return;
    struct stat at, backup;
    if(target_stat(t,&at)!=1 || !same_node(&at,&t->staged) ||
       (t->existed && (!t->identified_old || fstatat(t->dir,t->temp,&backup,AT_SYMLINK_NOFOLLOW)<0 ||
                      !same_node(&backup,&t->retained))) ||
       (t->existed?renameat2(t->dir,t->temp,t->dir,t->leaf,RENAME_EXCHANGE):
                   renameat2(t->dir,t->leaf,t->dir,t->temp,RENAME_NOREPLACE))<0) {
        fprintf(stderr,"cozaic: could not safely roll back '%s'; %s\n",t->path,
                t->retained_old?"previous destination retained in staging file":"no previous destination was replaced");
        if(t->retained_old) fprintf(stderr,"cozaic: check '%s%s' for the retained destination\n",t->parent,t->temp);
        return;
    }
    t->published=false;
    t->temp_live=true;
    t->retained_old=false;
}
static void remove_staged(Target *t,bool committed) {
    if(t->temp_live && (!t->retained_old||committed)) {
        struct stat at;
        const struct stat *expected=t->retained_old?&t->retained:&t->staged;
        if(fstatat(t->dir,t->temp,&at,AT_SYMLINK_NOFOLLOW)<0 || !same_node(&at,expected)) {
            fprintf(stderr,"cozaic: warning: staging name '%s%s' changed; left untouched\n",t->parent,t->temp);
        } else if(unlinkat(t->dir,t->temp,0)<0) {
            fprintf(stderr,"cozaic: warning: staged file '%s%s' was not removed: %s\n",t->parent,t->temp,strerror(errno));
        } else t->temp_live=false;
    }
}
static void cleanup(Target *t, bool committed) {
    if(t->dir<0)return;
    remove_staged(t,committed);
    close(t->dir);
}
