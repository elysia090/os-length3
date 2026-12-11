#define _GNU_SOURCE
#include <elf.h>
#include <fcntl.h>
#include <stdint.h>
#include <sys/mman.h>
#include <unistd.h>

typedef int (*Function)(void);
extern int measure(unsigned,Function);
extern int fixed_function(void);
struct grant { int fd; size_t page,length,entry; };
static struct grant member(const char *path) {
    struct grant out={.fd=-1};Elf64_Ehdr e;
    int fd=open(path,O_RDONLY);if(fd<0||pread(fd,&e,sizeof e,0)!=sizeof e)return out;
    for(unsigned i=0;i<e.e_phnum;i++){
        Elf64_Phdr p;
        if(pread(fd,&p,sizeof p,e.e_phoff+i*e.e_phentsize)!=sizeof p)break;
        if(p.p_type!=PT_LOAD || p.p_flags!=(PF_R|PF_X) || e.e_entry<p.p_vaddr || e.e_entry-p.p_vaddr>=p.p_filesz)continue;
        out.fd=fd;out.page=p.p_offset & ~(size_t)4095;
        out.length=(((p.p_vaddr&4095)+p.p_filesz)+4095)&~(size_t)4095;
        out.entry=e.e_entry-(p.p_vaddr&~(Elf64_Addr)4095);
        return out;
    }
    close(fd);return out;
}
static void *load(struct grant *g,void *where) {
    return mmap(where,g->length,PROT_READ|PROT_EXEC,MAP_PRIVATE|(where?MAP_FIXED:0),g->fd,(off_t)g->page);
}
int main(void) {
    struct grant a=member("/usr/lib/libwarm-a.so"),b=member("/usr/lib/libwarm-b.so");
    if(a.fd<0||b.fd<0||a.length!=b.length||a.entry!=b.entry)return 11;
    if(measure(0,fixed_function)!=37||measure(1,fixed_function)!=37)return 12;
    // This unrelated mapping really enters and leaves the caller's address
    // space, but has never been executed and cannot retire its hot main code.
    void *idle=load(&a,0);
    if(idle==MAP_FAILED||measure(2,fixed_function)!=37||munmap(idle,a.length)||measure(3,fixed_function)!=37)return 13;
    void *at=load(&a,0);
    if(at==MAP_FAILED||measure(4,(Function)((char *)at+a.entry))!=7)return 14;
    // The same virtual PC now belongs to a different authenticated DSO.
    if(load(&b,at)!=at||measure(5,(Function)((char *)at+b.entry))!=17||measure(6,(Function)((char *)at+b.entry))!=17)return 15;
    if(munmap(at,b.length)||measure(7,fixed_function)!=37||close(a.fd)||close(b.fd))return 16;
    return write(1,"live:37,7,17\n",13)==13?51:17;
}
