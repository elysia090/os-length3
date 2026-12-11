// Run one ordinary guest instruction sequence on the physical CPU. Do not
// issue KVM_TRANSLATE before execution: the test observes guest A/D bytes.
#include "kvm-vcpu.h"

int main(int argc,char **argv){
    require(argc>=8,"usage: kvm-access IMAGE RIP VA VALUE CPL WP GPA...");
    unsigned cpl=(unsigned)hex(argv[5]),wp=(unsigned)hex(argv[6]);
    require((cpl==0||cpl==3)&&wp<=1,"invalid privilege inputs");
    int kvm=open_kvm();unsigned bits,large;
    struct kvm_cpuid2 *cpuid=supported(kvm,&bits,&large);
    struct witness v=make_witness(kvm,cpuid,argv[1]);
    int cpu=v.cpu;struct kvm_sregs s;CALL(cpu,KVM_GET_SREGS,&s);
    s.cs=segment(1,cpl);s.ds=s.es=s.ss=s.fs=s.gs=segment(0,cpl);
    s.tr=(struct kvm_segment){.base=0x18000,.limit=103,.selector=40,.type=11,.present=1};
    s.gdt.base=0x14000;s.gdt.limit=55;s.idt.base=0x15000;s.idt.limit=4095;
    s.cr3=0x1000;s.cr4=1u<<5;
    s.cr0=(s.cr0&~(1u<<16))|(wp<<16)|(1u<<31)|1u;
    s.efer=(1u<<8)|(1u<<10)|(1u<<11);
    CALL(cpu,KVM_SET_SREGS,&s);
    struct kvm_regs regs={.rip=hex(argv[2]),.rdi=hex(argv[3]),.r10=hex(argv[4]),
        .rflags=2,.rsp=0x1b000};
    CALL(cpu,KVM_SET_REGS,&regs);CALL(cpu,KVM_RUN,0);
    struct kvm_run *rx=v.run;
    if(rx->exit_reason==KVM_EXIT_MMIO){
        printf("mmio %"PRIx64" %u %u\n",(uint64_t)rx->mmio.phys_addr,rx->mmio.len,
               rx->mmio.is_write);
        return 0; // report the first real bus event; do not fabricate an MMIO response.
    }
    if(rx->exit_reason!=KVM_EXIT_IO)fprintf(stderr,"KVM exit %u (hardware=%"PRIx64")\n",rx->exit_reason,(uint64_t)rx->fail_entry.hardware_entry_failure_reason);
    require(rx->exit_reason==KVM_EXIT_IO && rx->io.direction==KVM_EXIT_IO_OUT &&
        rx->io.count==1 && rx->io.size==1,"real guest produced no result");
    CALL(cpu,KVM_GET_REGS,&regs);CALL(cpu,KVM_GET_SREGS,&s);
    unsigned vector=0;uint64_t error=0;
    if(rx->io.port==0xe8){
        vector=*((uint8_t*)rx+rx->io.data_offset);
        require(vector==13 || vector==14,"unrecognized guest exception vector");
        error=exception_error(v,regs.rsp);
    }else require(rx->io.port==0xe9,"unexpected guest output port");
    printf("%u %"PRIx64" %"PRIx64" %"PRIx64" ",vector,error,(uint64_t)s.cr2,(uint64_t)regs.r10);
    for(int i=7;i<argc;i++){
        uint64_t at=hex(argv[i]);require(at<v.bytes,"probe beyond guest RAM");
        printf("%02x",v.ram[at]);
    }
    putchar('\n');CALL(cpu,KVM_RUN,0);
    require(rx->exit_reason==KVM_EXIT_HLT,"guest did not halt");
    return 0;
}
