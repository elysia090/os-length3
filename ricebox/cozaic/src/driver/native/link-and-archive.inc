/* Run an explicitly named ld or ar. Keep the requested output untouched
 * until the selected tool has produced and closed a complete artifact. */
static int link_usage(const char *reason) {
    fprintf(stderr,"cozaic: %s\n"
        "usage: cozaic --link PATH/ld -o OUTPUT [-static|-pie|-shared] [LINK_OPTIONS] INPUT...\n"
        "       cozaic --archive PATH/ar -o LIBRARY.a OBJECT...\n",reason);
    return 2;
}
static bool one_of(const char *arg,const char *const *options,size_t count) {
    for(size_t i=0;i<count;i++)if(strcmp(arg,options[i])==0)return true;
    return false;
}
/* A runpath is a loader search list, not a file that Cozaic opens.
 * Keep it literal: neither a switch nor an ld response-file operand. */
static bool runpath_ok(const char *value) {
    if(!*value||strlen(value)>=PATH_CAP||*value=='-'||*value=='@')return false;
    for(const unsigned char *p=(const unsigned char *)value;*p;++p)
        if(*p<32||*p==127)return false;
    return true;
}
static bool run_link_tool(char **args) {
    pid_t child=fork();
    if(child<0)return syserr("start link tool",args[0]);
    if(child==0){
        execv(args[0],args);
        syserr("execute explicit link tool",args[0]);
        _exit(127);
    }
    int status;
    pid_t result;
    do result=waitpid(child,&status,0);while(result<0&&errno==EINTR);
    if(result<0)return syserr("wait for link tool",args[0]);
    if(WIFEXITED(status)&&WEXITSTATUS(status)==0)return true;
    fprintf(stderr,"cozaic: link tool '%s' %s %d\n",args[0],
            WIFEXITED(status)?"exited with status":"was terminated by signal",
            WIFEXITED(status)?WEXITSTATUS(status):WTERMSIG(status));
    return false;
}
static bool link_artifact(Target *target,bool archive,unsigned elf_type) {
    int fd=openat(target->dir,target->temp,O_RDONLY|O_NOFOLLOW|O_CLOEXEC|O_NONBLOCK);
    if(fd<0)return syserr("open link result for",target->path);
    struct stat file;
    if(fstat(fd,&file)<0||!S_ISREG(file.st_mode)){
        close(fd);
        fprintf(stderr,"cozaic: invalid link result for '%s'\n",target->path);
        return false;
    }
    unsigned char header[sizeof(Elf64_Ehdr)];
    ssize_t length;
    do length=pread(fd,header,sizeof header,0);while(length<0&&errno==EINTR);
    bool valid=archive?length>=8&&memcmp(header,"!<arch>\n",8)==0:
        length==(ssize_t)sizeof header&&memcmp(header,ELFMAG,SELFMAG)==0&&
        header[EI_CLASS]==ELFCLASS64&&header[EI_DATA]==ELFDATA2LSB&&header[EI_VERSION]==EV_CURRENT&&
        (header[16]|(unsigned)header[17]<<8)==elf_type&&
        (header[18]|(unsigned)header[19]<<8)==EM_X86_64;
    bool ok=length>=0&&valid;
    if(length<0)syserr("read link result for",target->path);
    else if(!valid)fprintf(stderr,"cozaic: unexpected link result format for '%s'\n",target->path);
    if(ok&&fsync(fd)<0)ok=syserr("flush link result for",target->path);
    if(ok&&fstat(fd,&target->staged)<0)ok=syserr("inspect link result for",target->path);
    if(close(fd)<0&&ok)ok=syserr("close link result for",target->path);
    return ok;
}
static bool link_stage(Target *target,char *directory,size_t capacity) {
    for(unsigned trial=0;trial<128;trial++){
        snprintf(directory,capacity,".cozaic-%ld-%u.link",(long)getpid(),++temp_sequence);
        if(strcmp(directory,target->leaf)==0)continue;
        if(mkdirat(target->dir,directory,0700)==0)return true;
        if(errno!=EEXIST)return syserr("create link staging directory for",target->path);
    }
    errno=EEXIST;
    return syserr("find a unique link staging directory for",target->path);
}
static bool link_inputs_distinct(const Target *target,const char **inputs,unsigned count) {
    if(!target->existed)return true;
    for(unsigned i=0;i<count;i++){
        struct stat source;
        if(stat(inputs[i],&source)!=0||!same_node(&target->before,&source))continue;
        fprintf(stderr,"cozaic: refusing to replace '%s': aliases a link input\n",target->path);
        return false;
    }
    return true;
}
/* The output transaction owns the stage and the Target until publication
 * succeeds or the previous destination has been restored. */
static bool publish_link_output(const char *output,const char **inputs,unsigned input_count,
                                char **args,bool archive,unsigned elf_type) {
    Target target={.dir=-1};
    char directory[48]={0},path[PATH_CAP+64];
    bool ok=open_target(&target,output,NULL);
    if(ok)ok=link_inputs_distinct(&target,inputs,input_count);
    if(ok)ok=link_stage(&target,directory,sizeof directory);
    if(ok){
        snprintf(target.temp,sizeof target.temp,"%s/output",directory);
        snprintf(path,sizeof path,"%s%s",target.parent,target.temp);
        args[2]=path;
        ok=run_link_tool(args);
        if(fstatat(target.dir,target.temp,&target.staged,AT_SYMLINK_NOFOLLOW)==0)target.temp_live=true;
        if(ok)ok=link_artifact(&target,archive,elf_type)&&publish(&target);
        if(!ok)rollback(&target);
        remove_staged(&target,ok);
        if(!target.temp_live&&unlinkat(target.dir,directory,AT_REMOVEDIR)<0)
            syserr("remove link staging directory for",output);
    }
    if(target.dir>=0)close(target.dir);
    return ok;
}
static int link_driver(int argc,char **argv,bool archive) {
    static const char *const modes[]={"-static","-pie","-shared","-r"};
    static const char *const flags[]={
        "--no-dynamic-linker","--no-undefined","--fatal-warnings","--export-dynamic",
        "--start-group","--end-group","--whole-archive","--no-whole-archive","--as-needed","--no-as-needed"
    };
    static const char *const keyed[]={"--entry","--dynamic-linker","--soname","-rpath","--version-script"};
    if(argc<6||!strchr(argv[2],'/')||!path_ok(argv[2]))return link_usage("an explicit tool path is required");
    char **args=calloc((size_t)argc+1,sizeof *args);
    const char **inputs=calloc((size_t)argc,sizeof *inputs);
    if(!args||!inputs){
        syserr("allocate link arguments for",argv[2]);
        free(args);free(inputs);return 1;
    }
    args[0]=argv[2];args[1]=archive?"rcsD":"-o";
    /* The output transaction fills args[2] with the staging path. */
    unsigned next=3,input_count=0,elf_type=ET_EXEC;
    bool mode=false,file_input=false;
    const char *output=NULL,*error=NULL;
    for(int i=3;i<argc&&!error;i++){
        const char *arg=argv[i];
        if(strcmp(arg,"-o")==0){
            if(output||++i==argc||!path_ok(argv[i]))error="one valid output path is required";
            else output=argv[i];
        }else if(!archive&&one_of(arg,modes,sizeof modes/sizeof *modes)){
            if(mode){error="choose one link format";continue;}
            mode=true;
            elf_type=strcmp(arg,"-static")==0?ET_EXEC:strcmp(arg,"-r")==0?ET_REL:ET_DYN;
            args[next++]=argv[i];
        }else if(!archive&&one_of(arg,keyed,sizeof keyed/sizeof *keyed)){
            const bool version_script=strcmp(arg,"--version-script")==0;
            args[next++]=argv[i];
            if(++i==argc||!(strcmp(arg,"-rpath")==0?runpath_ok(argv[i]):path_ok(argv[i])))
                error="link option requires a valid value";
            else if(version_script&&argv[i][0]=='@')error="version script requires a literal file path";
            else{
                args[next++]=argv[i];
                if(version_script)inputs[input_count++]=argv[i];
            }
        }else if(!archive&&(one_of(arg,flags,sizeof flags/sizeof *flags)||
                           (strncmp(arg,"--sysroot=",10)==0&&path_ok(arg+10)))){
            args[next++]=argv[i];
        }else if(!path_ok(arg)||arg[0]=='@'){
            error="unsupported link argument";
        }else{
            args[next++]=argv[i];
            inputs[input_count++]=arg;
            file_input=true;
        }
    }
    if(!error&&(!output||!file_input))error="specify an output and at least one input";
    if(error){free(inputs);free(args);return link_usage(error);}

    const bool ok=publish_link_output(output,inputs,input_count,args,archive,elf_type);
    free(inputs);free(args);
    return ok?0:1;
}
