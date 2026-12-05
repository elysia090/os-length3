#define _GNU_SOURCE 1
/* Linux file/diagnostic adapter only. The independent compiler is separately
 * compiled. A separate closed input state machine requests rooted files. */
#include <elf.h>
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>
#include "../../compiler/core.h"
#include "../../preprocess/preprocess.h"

enum { PATH_CAP = 4096 };

typedef struct {
    const char *text;
    bool undefine;
} MacroOption;

typedef struct {
    const char *input, *object, *dep, *rule_target, *sysroot;
    const char *include_dirs[PP_INCLUDE_DIRS];
    bool dependencies, system_dependencies, preprocess, no_markers, language_c, target_profile;
    unsigned nmacro_opts,tls_model,ninclude_dirs;
    bool no_stdinc;
    bool tls_model_given;
    MacroOption macro_opts[128];
    char object_name[PATH_CAP], dep_name[PATH_CAP];
} Options;

static void usage(void) {
    fputs("usage: cozaic -c input.c [-DNAME[=VALUE]] [-UNAME] [-o file.o] [-I dir]... [-nostdinc] [--sysroot dir] [--target=x86_64-linux-musl] [-MD|-MMD [-MF file.d] [-MT target.o]]\n       cozaic -E -P [-DNAME[=VALUE]] [-UNAME] [-I dir]... [-nostdinc] [--sysroot dir] [--target=x86_64-linux-musl] [-x c] FILE.c|-\n", stderr);
}
static bool badarg(const char *s) {
    fprintf(stderr, "cozaic: %s\n", s);
    usage();
    return false;
}
static bool syserr(const char *op, const char *path) {
    int e = errno;
    fprintf(stderr, "cozaic: %s '%s': %s\n", op, path, strerror(e));
    return false;
}
static const char *basename_of(const char *s) {
    const char *slash = strrchr(s, '/');
    return slash ? slash+1 : s;
}
static bool suffix(const char *s, const char *tail) {
    size_t n = strlen(s), t = strlen(tail);
    return n >= t && memcmp(s+n-t, tail, t) == 0;
}
/* Names are POSIX path bytes. Controls are rejected for plain, unambiguous
 * diagnostics, and lone '-' is not a special stream name. */
static bool path_ok(const char *s) {
    size_t n = strlen(s);
    if (!n || n >= PATH_CAP || s[0]=='-') return false;
    const char *leaf = basename_of(s);
    if (!*leaf || strcmp(leaf,".")==0 || strcmp(leaf,"..")==0) return false;
    for (const unsigned char *p=(const unsigned char *)s; *p; ++p) {
        if (*p<32 || *p==127) return false;
    }
    return true;
}
static bool make_path_ok(const char *s) {
    /* An intentionally literal Make token subset; no expansion syntax,
     * wildcards, pattern rules, comments, recipes or order-only separators. */
    for(const unsigned char *p=(const unsigned char *)s; *p; ++p) {
        const unsigned c=*p;
        if ((c>='a'&&c<='z') || (c>='A'&&c<='Z') || (c>='0'&&c<='9') ||
            c>=128 || c=='_' || c=='.' || c=='/' || c=='-' || c=='+' ||
            c=='@' || c==',' || c==' ' || c=='#') continue;
        return false;
    }
    return true;
}
static bool object_rule_name(const char *s) {
    const char *leaf=basename_of(s);
    return leaf[0]!='.' && suffix(leaf,".o") && make_path_ok(s);
}
static bool options(int argc, char **argv, Options *o) {
    bool c_opt = false;
    for (int i=1; i<argc; ++i) {
        const char *a=argv[i];
        if (strcmp(a,"-c")==0) {
            if (c_opt) return badarg("duplicate -c");
            c_opt=true;
        } else if (strcmp(a,"-E")==0 || strcmp(a,"-P")==0) {
            bool *flag=a[1]=='E'?&o->preprocess:&o->no_markers;
            if(*flag)return badarg("duplicate preprocessing flag");
            *flag=true;
        } else if (strcmp(a,"-x")==0) {
            if(o->language_c||++i>=argc||strcmp(argv[i],"c")!=0)return badarg("-x requires c");
            o->language_c=true;
        } else if (a[0]=='-'&&(a[1]=='D'||a[1]=='U')) {
            const bool undefine=a[1]=='U';
            if(o->nmacro_opts==128)return badarg("too many command-line macro options");
            const char *value=a+2;
            if(!*value){
                if(++i>=argc||!*argv[i])return badarg(undefine?"-U needs a macro name":"-D needs a macro name");
                value=argv[i];
            }
            o->macro_opts[o->nmacro_opts++]=(MacroOption){value,undefine};
        } else if (a[0]=='-'&&a[1]=='I') {
            if(o->ninclude_dirs==PP_INCLUDE_DIRS)return badarg("too many -I directories");
            const char *d=a+2;
            if(!*d)d=++i<argc?argv[i]:NULL;
            if(!d||!*d)return badarg("-I requires one project-relative include directory");
            o->include_dirs[o->ninclude_dirs++]=d;
        } else if(strcmp(a,"-nostdinc")==0){
            if(o->no_stdinc)return badarg("duplicate -nostdinc");
            o->no_stdinc=true;
        } else if (strncmp(a,"-ftls-model=",12)==0) {
            static const char *const names[]={"global-dynamic","local-dynamic","initial-exec","local-exec"};
            if(o->tls_model_given)return badarg("duplicate -ftls-model");
            o->tls_model_given=true;
            for(o->tls_model=0;o->tls_model<sizeof names/sizeof *names;o->tls_model++)
                if(strcmp(a+12,names[o->tls_model])==0)break;
            if(o->tls_model>COZAIC_TLS_LOCAL_EXEC)return badarg("unknown TLS model");
        } else if (strcmp(a,"--target=x86_64-linux-musl")==0) {
            if(o->target_profile)return badarg("duplicate target profile");
            o->target_profile=true;
        } else if (strcmp(a,"--sysroot")==0||strncmp(a,"--sysroot=",10)==0) {
            if(o->sysroot)return badarg("one --sysroot directory is supported");
            const char *d=a[9]=='='?a+10:++i<argc?argv[i]:NULL;
            if(!d||!*d)return badarg("--sysroot requires one project-relative directory");
            o->sysroot=d;
        } else if (strcmp(a,"-MD")==0||strcmp(a,"-MMD")==0) {
            if(o->dependencies)return badarg("duplicate dependency generation option");
            o->dependencies=true;
            o->system_dependencies=a[2]=='D';
        } else if (strncmp(a,"-MT",3)==0) {
            if(o->rule_target)return badarg("multiple -MT targets not supported");
            const char *t=a+3;
            if(!*t)t=++i<argc?argv[i]:NULL;
            /* GCC -MT is raw Make syntax, unlike implicit output names or
             * -MQ. Admit just one literal token for which quoting is identity. */
            if(!t||!path_ok(t)||!object_rule_name(t)||strpbrk(t," #"))
                return badarg("-MT needs one literal, non-hidden .o target");
            o->rule_target=t;
        } else if (strcmp(a,"-o")==0 || strcmp(a,"-MF")==0) {
            const bool dep=strcmp(a,"-MF")==0;
            const char **slot = dep ? &o->dep : &o->object;
            if (*slot) return badarg(dep ? "duplicate -MF" : "duplicate -o");
            if (++i>=argc || !path_ok(argv[i])) return badarg(dep ? "-MF needs a file path" : "-o needs a file path");
            *slot=argv[i];
        } else if (a[0]=='-'&&a[1]) {
            return badarg("unsupported option");
        } else {
            if (o->input) return badarg("expected only one C source file");
            if (strcmp(a,"-")!=0&&!path_ok(a)) return badarg("invalid input file path");
            o->input=a;
        }
    }
    if (!o->input) return badarg("one C source file is required");
    if(!o->target_profile&&o->ninclude_dirs>1)return badarg("one -I directory is supported");
    if(!o->target_profile&&o->no_stdinc)return badarg("-nostdinc requires the hosted target");
    if(o->ninclude_dirs&&(strcmp(o->input,"-")==0||(!o->target_profile&&strchr(o->input,'/'))))
        return badarg("-I requires a project-root source leaf in the working directory");
    if(o->sysroot&&(strcmp(o->input,"-")==0||(!o->target_profile&&strchr(o->input,'/'))))
        return badarg("--sysroot requires a project-root source leaf in the working directory");
    if(o->rule_target&&!o->dependencies)return badarg("-MT requires -MD or -MMD");
    if(o->preprocess){
        if(c_opt||!o->no_markers||o->object||o->dep||o->dependencies||o->tls_model_given)return badarg("-E requires -P and cannot be combined with object output");
        if(strcmp(o->input,"-")==0)return o->language_c||badarg("standard input requires -x c");
    }else if(!c_opt||o->no_markers||o->language_c){
        return badarg("-c and one named C source are required for object output");
    }
    const char *base=basename_of(o->input);
    const size_t len=strlen(base);
    if (len<=2 || !suffix(base,".c")) return badarg("input must have a nonempty name ending in .c");
    if(o->preprocess)return true;
    if (o->dep&&!o->dependencies) return badarg("-MF requires -MD or -MMD");
    if (!o->object) {
        memcpy(o->object_name,base,len+1);
        o->object_name[len-1]='o';
        o->object=o->object_name;
    }
    if (o->dependencies) {
        /* Require an .o target in a dependency sidecar: no accidental Make
         * special target (.PHONY/.DEFAULT/etc.), even through ./ components. */
        if (!object_rule_name(o->object) || !make_path_ok(o->input)) {
            return badarg("dependency output needs a non-hidden .o target and literal Make-safe source/target paths");
        }
        if (!o->dep) {
            const size_t n=strlen(o->object);
            memcpy(o->dep_name,o->object,n+1);
            o->dep_name[n-1]='d';
            o->dep=o->dep_name;
        }
    }
    return true;
}
static bool same_node(const struct stat *a, const struct stat *b) {
    return a->st_dev==b->st_dev && a->st_ino==b->st_ino;
}
static bool same_snapshot(const struct stat *a, const struct stat *b) {
    return same_node(a,b) && a->st_size==b->st_size &&
           a->st_mtim.tv_sec==b->st_mtim.tv_sec && a->st_mtim.tv_nsec==b->st_mtim.tv_nsec &&
           a->st_ctim.tv_sec==b->st_ctim.tv_sec && a->st_ctim.tv_nsec==b->st_ctim.tv_nsec;
}
#include "source-files.inc"

#include "publish-outputs.inc"

static void emit_diag(const char *prefix,const char *fallback,const char *message) {
    const char *leaf=pp_file();
    if(leaf)fprintf(stderr,"%s%s:%u:%u: error: %s\n",prefix,leaf,pp_line(),pp_col(),message);
    else fprintf(stderr,"%s:1:1: error: %s\n",fallback,message);
}
static bool aliases_prerequisite(const Target *target,const struct stat *all,unsigned n) {
    if(target->existed)for(unsigned i=0;i<n;i++)if(same_node(&target->before,all+i)){
        fprintf(stderr,"cozaic: refusing to replace '%s': aliases a compile prerequisite\n",target->path);
        return true;
    }
    return false;
}
static bool x86_64_object(const unsigned char *p, unsigned n, unsigned limit) {
    return p && n>=sizeof(Elf64_Ehdr) && n<=limit && memcmp(p,ELFMAG,SELFMAG)==0 &&
           p[EI_CLASS]==ELFCLASS64 && p[EI_DATA]==ELFDATA2LSB && p[EI_VERSION]==EV_CURRENT &&
           (p[16]|(unsigned)p[17]<<8)==ET_REL && (p[18]|(unsigned)p[19]<<8)==EM_X86_64;
}
static size_t make_token(unsigned char *d, const char *s) {
    size_t n=0;
    for(const unsigned char *p=(const unsigned char *)s; *p; ++p) {
        if(*p==' ' || *p=='#') d[n++]='\\';
        d[n++]=*p;
    }
    return n;
}
#include "link-and-archive.inc"

int main(int argc, char **argv) {
    if(argc>1&&(strcmp(argv[1],"--link")==0||strcmp(argv[1],"--archive")==0))
        return link_driver(argc,argv,strcmp(argv[1],"--archive")==0);
    Options opt={0};
    if(!options(argc,argv,&opt))return 2;
    Target obj={.dir=-1},dep={.dir=-1};
    struct stat in[PP_FILES];
    unsigned loaded=0;
    bool done=false;
    int dir=-1;
    const bool from_stdin=strcmp(opt.input,"-")==0;
    const bool project=opt.target_profile&&(opt.ninclude_dirs||opt.sysroot);
    const char *root=from_stdin?"stdin.c":project?opt.input:basename_of(opt.input);
    char prefix[PATH_CAP],shown[PATH_CAP];
    size_t pre=from_stdin?0:(size_t)(root-opt.input),root_n=strlen(root);
    memcpy(prefix,opt.input,pre);prefix[pre]=0;
    memcpy(shown,prefix,pre);
    if(root_n>=PP_PATH_CAP){fputs("cozaic: root source leaf too long\n",stderr);goto end;}
    if(!from_stdin){
        dir=open(pre?prefix:".",O_RDONLY|O_CLOEXEC|O_DIRECTORY);
        if(dir<0){syserr("open root source directory",opt.input);goto end;}
    }
    memcpy(pp_root(),root,root_n);
    unsigned state=opt.target_profile?pp_begin_hosted((unsigned)root_n,!opt.preprocess):pp_begin((unsigned)root_n);
    for(unsigned i=0;state==PP_NEED&&i<=opt.ninclude_dirs;i++){
        const int system=i==opt.ninclude_dirs;
        const char *root_dir=system?opt.sysroot:opt.include_dirs[i];
        if(!root_dir)continue;
        const size_t n=strnlen(root_dir,PP_PATH_CAP);
        if(n==PP_PATH_CAP){fputs("cozaic: include directory is too long\n",stderr);goto end;}
        memcpy(pp_dst(),root_dir,n);
        if(!(system?pp_set_sysroot((unsigned)n):pp_set_user_include((unsigned)n))){
            emit_diag(prefix,opt.input,pp_error());goto end;
        }
    }
    if(state==PP_NEED&&opt.no_stdinc&&!pp_disable_system_includes()){
        emit_diag(prefix,opt.input,pp_error());goto end;
    }
    for(unsigned i=0;i<opt.nmacro_opts;i++){
        const MacroOption *op=opt.macro_opts+i;
        size_t len=strlen(op->text);
        if(len>PATH_CAP||!(op->undefine?pp_undef(op->text,(unsigned)len):pp_define(op->text,(unsigned)len))){
            emit_diag(prefix,opt.input,pp_error()?pp_error():(op->undefine?"invalid command-line macro name for -U":"invalid command-line macro definition"));
            goto end;
        }
    }
    while(state==PP_NEED){
        const char *relative=pp_needed();
        const bool full=loaded==PP_FILES,allow_miss=(opt.ninclude_dirs||opt.sysroot||opt.target_profile)&&loaded;
        if((full&&!allow_miss)||pre+strlen(relative)>=sizeof shown){fputs("cozaic: source dependency path or count exceeds limit\n",stderr);goto end;}
        /* options() already checked the prefix as part of the input path. */
        if(opt.dependencies&&!make_path_ok(relative)){fputs("cozaic: dependency path is not literal Make-safe\n",stderr);goto end;}
        strcpy(shown+pre,relative);
        unsigned count=0;
        if(from_stdin){
            if(loaded){fputs("cozaic: standard input cannot request local headers\n",stderr);goto end;}
            count=(unsigned)fread(pp_dst(),1,pp_limit(),stdin);
            if(fgetc(stdin)!=EOF||ferror(stdin)){fputs("cozaic: standard input exceeds capacity or could not be read\n",stderr);goto end;}
        }else{
            const enum SourceRead got=read_source(dir,relative,shown,full?NULL:pp_dst(),
                full?0:pp_limit(),&count,full?NULL:in+loaded,allow_miss);
            if(got==SOURCE_ABSENT){state=pp_miss();continue;}
            if(got==SOURCE_PRESENT){emit_diag(prefix,opt.input,"too many included files");goto end;}
            if(got!=SOURCE_BYTES)goto end;
        }
        ++loaded;
        state=pp_feed(count);
    }
    if(state!=PP_READY){emit_diag(prefix,opt.input,pp_error()?pp_error():"source preprocessing failed");goto end;}
    if(pp_deps()!=loaded){fputs("cozaic: dependency tracking invariant\n",stderr);goto end;}
    if(opt.preprocess){
        const unsigned n=pp_size();
        const unsigned char *text=compiler_input();
        if(fwrite(text,1,n,stdout)!=n||(n&&text[n-1]!='\n'&&fputc('\n',stdout)==EOF)||fflush(stdout)!=0){
            syserr("write preprocessed output","stdout");goto end;
        }
        done=true;goto end;
    }
    if(opt.tls_model_given)compiler_set_tls_model(opt.tls_model);
    unsigned n=opt.target_profile?compiler_run_hosted(pp_size()):compiler_run(pp_size());
    if(!n){
        pp_locate(compiler_error_at());
        emit_diag(prefix,opt.input,compiler_error()?compiler_error():"compilation failed");
        goto end;
    }
    const unsigned char *bytes=compiler_output();
    if(!x86_64_object(bytes,n,opt.target_profile?COZAIC_HOSTED_OUTPUT_CAP:COZAIC_OUTPUT_CAP)){
        fputs("cozaic: compiler did not emit an x86-64 ELF relocatable object\n",stderr);goto end;
    }
    if(!open_target(&obj,opt.object,in)||aliases_prerequisite(&obj,in,loaded))goto end;
    if(opt.dependencies&&(!open_target(&dep,opt.dep,in)||aliases_prerequisite(&dep,in,loaded)))goto end;
    if(opt.dependencies&&same_target(&obj,&dep)){fputs("cozaic: object and dependency outputs must be separate files\n",stderr);goto end;}
    if(!stage(&obj,opt.dependencies?&dep:NULL,bytes,n))goto end;
    if(opt.dependencies){
        /* Each byte grows by at most 2 in Make escaping; dependency
         * names were bounded and screened before any output is staged. */
        const size_t raw=opt.rule_target?strlen(opt.rule_target):0;
        size_t cap=(raw?raw:2*strlen(opt.object))+2; /* ':' and newline */
        for(unsigned i=0;i<loaded;i++)if(opt.system_dependencies||pp_dep_user(i))
            cap+=1+2*(pre+strlen(pp_dep(i)));
        unsigned char *line=malloc(cap);
        if(!line){fputs("cozaic: no memory to stage dependency file\n",stderr);goto end;}
        size_t j=raw;
        if(raw)memcpy(line,opt.rule_target,raw);
        else j=make_token(line,opt.object);
        line[j++]=':';
        for(unsigned i=0;i<loaded;i++){
            if(!opt.system_dependencies&&!pp_dep_user(i))continue;
            line[j++]=' ';
            j+=make_token(line+j,prefix);
            j+=make_token(line+j,pp_dep(i));
        }
        line[j++]='\n';
        bool staged=stage(&dep,&obj,line,j);
        free(line);
        if(!staged)goto end;
    }
    if(opt.dependencies&&!publish(&dep))goto end;
    if(!publish(&obj))goto end;
    done=true;
end:
    if(!done){rollback(&obj);rollback(&dep);}
    cleanup(&dep,done);cleanup(&obj,done);
    if(dir>=0)close(dir);
    return done?0:1;
}
