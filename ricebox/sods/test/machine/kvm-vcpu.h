// Test device setup shared by independent hardware witnesses. No Sods headers or walker.
#ifndef SODS_TEST_KVM_VCPU_H
#define SODS_TEST_KVM_VCPU_H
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
static struct kvm_segment segment(int code,unsigned cpl){
    return (struct kvm_segment){.selector=(code?8:16)+(cpl?16+cpl:0),.dpl=cpl,.limit=0xffffffff,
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
struct witness {
    int cpu; uint8_t *ram; size_t bytes; struct kvm_run *run;
};
static int open_kvm(void){
    int kvm=open("/dev/kvm",O_RDWR|O_CLOEXEC);if(kvm<0)die("/dev/kvm (hardware witness required)");
    require(CALL(kvm,KVM_GET_API_VERSION,0)==12,"unsupported KVM API");
    return kvm;
}
static struct witness witness_on_vm(int kvm, int vm, struct kvm_cpuid2 *cpuid, const char *path) {
    if(CALL(kvm,KVM_CHECK_EXTENSION,KVM_CAP_SET_TSS_ADDR))
        CALL(vm,KVM_SET_TSS_ADDR,0xfffbd000UL);
    int file=open(path,O_RDONLY|O_CLOEXEC);if(file<0)die("guest image");
    struct stat st;if(fstat(file,&st)<0)die("guest image size");
    require(st.st_size>0 && st.st_size<=0x40000000 && !(st.st_size&4095),"invalid guest RAM size");
    void *ram=mmap(NULL,(size_t)st.st_size,PROT_READ|PROT_WRITE,MAP_PRIVATE,file,0);
    if(ram==MAP_FAILED)die("guest RAM mmap");
    struct kvm_userspace_memory_region region={.slot=0,.guest_phys_addr=0,
        .userspace_addr=(uintptr_t)ram,.memory_size=(uint64_t)st.st_size};
    CALL(vm,KVM_SET_USER_MEMORY_REGION,&region);
    int cpu=CALL(vm,KVM_CREATE_VCPU,0);
    CALL(cpu,KVM_SET_CPUID2,cpuid);free(cpuid);
    int size=CALL(kvm,KVM_GET_VCPU_MMAP_SIZE,0);
    struct kvm_run *run=mmap(NULL,size,PROT_READ|PROT_WRITE,MAP_SHARED,cpu,0);
    if(run==MAP_FAILED)die("vCPU run");
    return (struct witness){cpu,ram,(size_t)st.st_size,run};
}
static struct witness make_witness(int kvm, struct kvm_cpuid2 *cpuid, const char *path) {
    return witness_on_vm(kvm, CALL(kvm, KVM_CREATE_VM, 0), cpuid, path);
}
static uint64_t exception_error(struct witness v,uint64_t sp){
    struct kvm_translation stack={.linear_address=sp};CALL(v.cpu,KVM_TRANSLATE,&stack);
    require(stack.valid && stack.physical_address<=v.bytes-8,"no real exception frame");
    uint64_t error;memcpy(&error,v.ram+stack.physical_address,8);return error;
}
#endif
