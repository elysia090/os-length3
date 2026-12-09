// Independent witness: Linux KVM translates real four-level tables from the
// supplied private guest image, then the vCPU executes MOV AL,[RDI]; OUT; HLT.
// No Sods source, headers, address algorithm or host virtual-address mapping.
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <linux/kvm.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

static void die(const char *s){perror(s);exit(1);}
static void require(int ok,const char *s){if(!ok){fprintf(stderr,"KVM witness: %s\n",s);exit(1);}}
static int control(int fd,unsigned long request,unsigned long arg) {
    int r; do r=ioctl(fd,request,arg);while(r<0 && errno==EINTR);
    if(r<0)die("KVM ioctl");
    return r;
}
#define CALL(fd,which,p) control(fd,which,(unsigned long)(p))
static uint64_t hex(const char *s){
    char *end;errno=0;uint64_t x=strtoull(s,&end,16);
    require(*s && !*end && !errno,"bad hexadecimal argument");return x;
}
static struct kvm_segment segment(int code){
    return (struct kvm_segment){.selector=code?8:16,.limit=0xffffffff,
        .type=code?11:3,.present=1,.s=1,.l=code,.db=!code,.g=1};
}
static struct kvm_cpuid2 *supported(int kvm,unsigned *bits,unsigned *large){
    // KVM exposes which processor features can actually be used by this guest.
    const unsigned cap=256;
    struct kvm_cpuid2 *cpuid=calloc(1,sizeof(*cpuid)+cap*sizeof(cpuid->entries[0]));
    if(!cpuid)die("supported CPUID");
    cpuid->nent=cap;
    CALL(kvm,KVM_GET_SUPPORTED_CPUID,cpuid);
    unsigned nx=0; *bits=*large=0;
    for(unsigned i=0;i<cpuid->nent;i++) {
        struct kvm_cpuid_entry2 e=cpuid->entries[i];
        if(e.function==0x80000008)*bits=e.eax&255;
        if(e.function==0x80000001){*large=(e.edx>>26)&1;nx=(e.edx>>20)&1;}
    }
    require(*bits>=36 && *bits<=52 && nx,"requires 4-level x86-64/NXE");
    return cpuid;
}
int main(int argc,char **argv) {
    int info=argc==2 && !strcmp(argv[1],"--profile");
    require(info || argc>=5,"usage: kvm-read --profile | RAM-image CR3 RIP VA...");
    int kvm=open("/dev/kvm",O_RDWR|O_CLOEXEC);if(kvm<0)die("/dev/kvm (hardware witness required)");
    require(CALL(kvm,KVM_GET_API_VERSION,0)==12,"unsupported KVM API");
    unsigned bits,large;struct kvm_cpuid2 *cpuid=supported(kvm,&bits,&large);
    if(info){printf("profile %u %u\n",bits,large);free(cpuid);return 0;}
    int vm=CALL(kvm,KVM_CREATE_VM,0);
    if(CALL(kvm,KVM_CHECK_EXTENSION,KVM_CAP_SET_TSS_ADDR))
        CALL(vm,KVM_SET_TSS_ADDR,0xfffbd000UL);
    int file=open(argv[1],O_RDONLY|O_CLOEXEC);if(file<0)die("guest image");
    struct stat st;if(fstat(file,&st)<0)die("guest image size");
    require(st.st_size>0 && st.st_size<=0x40000000 && !(st.st_size&4095),"invalid guest RAM size");
    void *ram=mmap(NULL,(size_t)st.st_size,PROT_READ|PROT_WRITE,MAP_PRIVATE,file,0);
    if(ram==MAP_FAILED)die("guest RAM mmap");
    struct kvm_userspace_memory_region region={.slot=0,.guest_phys_addr=0,
        .userspace_addr=(uintptr_t)ram,.memory_size=(uint64_t)st.st_size};
    CALL(vm,KVM_SET_USER_MEMORY_REGION,&region);
    int cpu=CALL(vm,KVM_CREATE_VCPU,0);
    CALL(cpu,KVM_SET_CPUID2,cpuid);free(cpuid);
    struct kvm_sregs s;CALL(cpu,KVM_GET_SREGS,&s);
    s.cs=segment(1);s.ds=s.es=s.ss=s.fs=s.gs=segment(0);
    s.gdt.base=0x14000;s.gdt.limit=23;s.idt.base=0x15000;s.idt.limit=4095;
    s.cr3=hex(argv[2]);s.cr4=1u<<5;
    s.cr0|=(1u<<31)|1u;s.efer=(1u<<8)|(1u<<10)|(1u<<11);
    CALL(cpu,KVM_SET_SREGS,&s);
    int size=CALL(kvm,KVM_GET_VCPU_MMAP_SIZE,0);
    struct kvm_run *run=mmap(NULL,size,PROT_READ|PROT_WRITE,MAP_SHARED,cpu,0);
    if(run==MAP_FAILED)die("vCPU run");
    printf("profile %u %u\n",bits,large);
    for(int i=4;i<argc;i++){
        uint64_t va=hex(argv[i]);
        struct kvm_translation tr={.linear_address=va};CALL(cpu,KVM_TRANSLATE,&tr);
        struct kvm_regs regs={.rip=hex(argv[3]),.rdi=va,.rflags=2,.rsp=0x13000};
        CALL(cpu,KVM_SET_REGS,&regs);CALL(cpu,KVM_RUN,0);
        printf("%016" PRIx64 " ",va);
        if(tr.valid) printf("%016" PRIx64 " ",(uint64_t)tr.physical_address);
        else printf("- ");
        if(run->exit_reason==KVM_EXIT_MMIO){
            require(i==argc-1 && !run->mmio.is_write && run->mmio.len==1,
                    "unexpected physical read outside registered RAM");
            printf("mmio %016" PRIx64 "\n",(uint64_t)run->mmio.phys_addr);
            break; // Never supply fictitious device data to the real guest.
        }
        if(run->exit_reason!=KVM_EXIT_IO) fprintf(stderr,"unexpected KVM exit %u, va=%"PRIx64"\n",run->exit_reason,va);
        require(run->exit_reason==KVM_EXIT_IO && run->io.direction==KVM_EXIT_IO_OUT &&
            run->io.size==1 && run->io.count==1,"guest did not emit an observation");
        unsigned byte=*((unsigned char*)run+run->io.data_offset);
        if(run->io.port==0xe9){
            require(tr.valid,"KVM translation did not agree with guest read");
            printf("read %02x\n",byte);
        }else{
            require(run->io.port==0xe8 && (byte==13 || byte==14),"unexpected guest exception");
            CALL(cpu,KVM_GET_SREGS,&s);CALL(cpu,KVM_GET_REGS,&regs);
            struct kvm_translation stack={.linear_address=regs.rsp};CALL(cpu,KVM_TRANSLATE,&stack);
            require(stack.valid && stack.physical_address<=(uint64_t)st.st_size-8,"no real exception frame");
            uint64_t error;memcpy(&error,(uint8_t*)ram+stack.physical_address,8);
            printf("fault %u %" PRIx64 " %016" PRIx64 "\n",byte,error,(uint64_t)s.cr2);
        }
        CALL(cpu,KVM_RUN,0);require(run->exit_reason==KVM_EXIT_HLT,"guest did not halt normally");
    }
    return 0;
}
