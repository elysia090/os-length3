// Independent witness: Linux KVM translates real four-level tables from the
// supplied private guest image, then the vCPU executes MOV AL,[RDI]; OUT; HLT.
// No Sods source, headers, address algorithm or host virtual-address mapping.
#include "kvm-vcpu.h"

int main(int argc,char **argv) {
    int info=argc==2 && !strcmp(argv[1],"--profile");
    require(info || argc>=5,"usage: kvm-read --profile | RAM-image CR3 RIP VA...");
    int kvm=open_kvm();
    unsigned bits,large;struct kvm_cpuid2 *cpuid=supported(kvm,&bits,&large);
    if(info){printf("profile %u %u\n",bits,large);free(cpuid);return 0;}
    struct witness v=make_witness(kvm,cpuid,argv[1]);int cpu=v.cpu;
    struct kvm_run *run=v.run;
    struct kvm_sregs s;CALL(cpu,KVM_GET_SREGS,&s);
    s.cs=segment(1,0);s.ds=s.es=s.ss=s.fs=s.gs=segment(0,0);
    s.gdt.base=0x14000;s.gdt.limit=23;s.idt.base=0x15000;s.idt.limit=4095;
    s.cr3=hex(argv[2]);s.cr4=1u<<5;
    s.cr0|=(1u<<31)|1u;s.efer=(1u<<8)|(1u<<10)|(1u<<11);
    CALL(cpu,KVM_SET_SREGS,&s);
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
            uint64_t error=exception_error(v,regs.rsp);
            printf("fault %u %" PRIx64 " %016" PRIx64 "\n",byte,error,(uint64_t)s.cr2);
        }
        CALL(cpu,KVM_RUN,0);require(run->exit_reason==KVM_EXIT_HLT,"guest did not halt normally");
    }
    return 0;
}
