/* Native file input. The caller lends the root descriptor and owns the
 * destination buffer. Return a metadata snapshot for the alias checks.
 * Only definite absence in allow_miss mode may advance include search. */
/* The root directory handle is obtained from the user-provided root path.
 * Each following traversal uses one checked, non-symlink relative component;
 * the state machine excludes absolute paths, . and .. components. */
static int source_fd(int dir,const char *relative,bool *missing) {
    int f=dup(dir);
    if(f<0)return -1;
    while(*relative){
        const char *slash=strchr(relative,'/');
        const size_t n=slash?(size_t)(slash-relative):strlen(relative);
        char comp[PP_PATH_CAP];
        if(!n||n>=sizeof comp||(n==1&&relative[0]=='.')||(n==2&&relative[0]=='.'&&relative[1]=='.')){
            close(f);errno=EINVAL;return -1;
        }
        memcpy(comp,relative,n);comp[n]=0;
        int next=openat(f,comp,O_RDONLY|O_CLOEXEC|O_NOFOLLOW|
                       (slash?O_DIRECTORY:O_NONBLOCK));
        const int saved=errno;
        if(close(f)<0&&missing){
            /* An intermediate provider failure is not a missing name,
             * even when the open attempt itself returned ENOENT. */
            const int closed=errno;
            if(next>=0)close(next);
            errno=closed;return -1;
        }
        if(next<0){if(missing)*missing=saved==ENOENT;errno=saved;return -1;}
        if(!slash)return next;
        f=next;relative=slash+1;
    }
    close(f);errno=EINVAL;return -1;
}
enum SourceRead { SOURCE_ERROR=-1, SOURCE_BYTES, SOURCE_ABSENT, SOURCE_PRESENT };
static enum SourceRead read_source(int dir,const char *relative,const char *shown,unsigned char *dst,
                                  unsigned cap,unsigned *count,struct stat *meta,bool allow_miss) {
    bool missing=false;
    int f=source_fd(dir,relative,allow_miss?&missing:NULL);
    if(f<0){
        if(missing)return SOURCE_ABSENT;
        syserr("open local source",shown);return SOURCE_ERROR;
    }
    if(!meta){
        /* At the File limit this request can only distinguish a present
         * first candidate from absence; do not read or reserve bytes. */
        if(close(f)<0){syserr("close source",shown);return SOURCE_ERROR;}
        return SOURCE_PRESENT;
    }
    bool ok=false;
    struct stat after;
    if(fstat(f,meta)<0)syserr("inspect source",shown);
    else if(!S_ISREG(meta->st_mode))fprintf(stderr,"cozaic: source '%s' is not a regular file\n",shown);
    else if(meta->st_size>(off_t)cap)fprintf(stderr,"cozaic: source '%s' exceeds input capacity\n",shown);
    else {
        size_t n=0;
        for(;;) {
            unsigned char one;
            const bool full=n==cap;
            ssize_t got=read(f,full?&one:dst+n,full?1:cap-n);
            if(got<0){if(errno==EINTR)continue;syserr("read source",shown);break;}
            if(got==0){
                if(fstat(f,&after)<0)syserr("recheck source",shown);
                else if(!same_snapshot(meta,&after)||(off_t)n!=after.st_size)
                    fprintf(stderr,"cozaic: source '%s' changed during the read\n",shown);
                else {*count=(unsigned)n;ok=true;}
                break;
            }
            if(full){fprintf(stderr,"cozaic: source '%s' exceeds input capacity\n",shown);break;}
            n+=(size_t)got;
        }
    }
    if(close(f)<0&&ok){syserr("close source",shown);return SOURCE_ERROR;}
    return ok?SOURCE_BYTES:SOURCE_ERROR;
}
