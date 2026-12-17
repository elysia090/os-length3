mod byte_scan_fixture;
mod x86_reference;
use x86_reference::flags;
use byte_scan_fixture::{CODE,HEAD,LO,fixture};
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::Image,x86::{self,scatter as source}},
    execution::{
        initial_stack::{AuxInputs,Request},memory::{Access,Fault,FaultCause,Memory},
        scatter::{self as run,Stop},x86::State,
    },
    verifieder::scatter as check,
};

const BASE:u64=0x70000000;
const TEXT:u64=BASE+4096;
const TO:u64=BASE+0x300;
const HI:u64=BASE+8192;
fn memory(owner:&Image)->Memory<'_> {
    Memory::prepare(owner,Request{stack:BASE..HI,argv:&[b"byte"],environment:&[],
        executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}
fn state(from:u64,dest:u64)->State {
    let mut x=State{rip:HEAD,gpr:[0x7654;16],rflags:0x0ad7};
    x.gpr[0]=from+1;x.gpr[1]=dest;x
}

#[test]
fn all_byte_cuts_preserve_first_zero_shadowed_slashes_and_exact_flags() {
    let image=fixture(&CODE);
    let a=source::compile(&CODE,LO,HEAD).unwrap();
    let plan=check::verify(&image,LO,CODE.len(),HEAD,&a).unwrap();
    assert_eq!(plan.domains().collect::<Vec<_>>(),vec![(0,0,3,true),(1,46,6,false),
        (47,47,8,false),(48,255,6,false)]);
    for raw in [&b"abc\0"[..],&b"/a/b//c\0"[..],&b"/\xff/\x80\0"[..],&[0u8][..]] {
        for fuel in 0..60 {
            let mut mem=memory(&image);
            mem.write_exact(TEXT,raw).unwrap();
            let mut actual=state(TEXT,TO);
            let mut expect=actual.clone();
            let (mut paid,mut read,mut published,mut undefined)=(0,0,0,0);
            let mut finished=false;
            while paid<fuel {
                paid+=1;
                expect.rip=match expect.rip-LO {
                    0=>{expect.rflags=flags(expect.rflags,expect.gpr[0],1,64,false,false);
                        undefined=0;expect.gpr[0]+=1;HEAD}
                    4=>{expect.gpr[2]=u64::from(raw[(expect.gpr[0]-1-TEXT) as usize]);
                        read+=1;LO+8}
                    8=>{expect.rflags=flags(expect.rflags,expect.gpr[2],expect.gpr[2],8,false,true);
                        undefined=16;LO+10}
                    10=>if expect.rflags&64!=0 {finished=true;LO+22} else {LO+12},
                    12=>{expect.rflags=flags(expect.rflags,expect.gpr[2],47,8,true,false);undefined=0;LO+15}
                    15=>if expect.rflags&64!=0 {LO+17} else {LO},
                    17=>{published=expect.gpr[0];LO+20}
                    20=>LO,
                    _=>unreachable!(),
                };
                if finished {break;}
            }
            let c=run::grant(&plan,&mut mem,&mut actual,fuel).unwrap();
            assert_eq!((c.used,c.retired,c.data.key_reads,c.data.value_reads,c.stop,c.undefined_rflags),
                (paid,paid,read,0,if finished{Stop::Terminal}else{Stop::Budget},undefined));
            expect.rflags&=!undefined;actual.rflags&=!undefined;
            assert_eq!(actual,expect);
            assert_eq!(u64::from_le_bytes(mem.read::<8>(TO).unwrap()),published);
        }
    }
}

#[test]
fn zero_at_last_readable_byte_is_not_a_qword_fault() {
    let image=fixture(&CODE);
    let a=source::compile(&CODE,LO,HEAD).unwrap();
    let plan=check::verify(&image,LO,CODE.len(),HEAD,&a).unwrap();
    let mut mem=memory(&image);
    mem.write_exact(HI-1,&[0]).unwrap();
    let mut x=state(HI-1,TO);
    let c=run::grant(&plan,&mut mem,&mut x,9).unwrap();
    assert_eq!((c.stop,c.retired,c.data.key_reads),(Stop::Terminal,3,1));
    mem.write_exact(HI-1,b"!").unwrap();
    let mut x=state(HI-1,TO);
    let c=run::grant(&plan,&mut mem,&mut x,9).unwrap();
    assert_eq!((c.stop,c.used,c.retired,c.data.key_reads,x.rip),
        (Stop::Memory(Fault{address:HI,access:Access::Read,cause:FaultCause::Unmapped}),7,6,2,HEAD));
    assert!(matches!(x86::meaning(&[0x84,0xe4],LO),Err(x86::DecodeError::OutsideProfile{..})));
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
std::arch::global_asm!(
    ".global sods_oracle_byte_loop",
    "sods_oracle_byte_loop:",
    "lea rax,[rdi+1]",
    "mov rcx,rsi",
    "jmp 2f",
    ".byte 0x48,0x83,0xc0,0x01",
    "2:",
    ".byte 0x0f,0xb6,0x50,0xff,0x84,0xd2,0x74,0x0a,0x80,0xfa,0x2f,0x75,0xef",
    ".byte 0x48,0x89,0x01,0xeb,0xea",
    "ret"
);
#[cfg(all(target_arch="x86_64",target_os="linux"))]
unsafe extern "C" {
    fn sods_oracle_byte_loop(start:*const u8, result:*mut u64)->u64;
}
#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn native_same_byte_loop_keeps_last_slash_and_return_pointer() {
    let image=fixture(&CODE);
    let a=source::compile(&CODE,LO,HEAD).unwrap();
    let plan=check::verify(&image,LO,CODE.len(),HEAD,&a).unwrap();
    for raw in [&b"\0"[..],&b"bash\0"[..],&b"/usr/local/bin/bash\0"[..],
                &b"//\xff/\xff\0"[..],&b"bash/\0"[..]] {
        let mut mem=memory(&image);mem.write_exact(TEXT,raw).unwrap();
        let before=raw.as_ptr() as u64;
        let mut expected=0;
        // The raw bytes access only the supplied zero-terminated slice
        // and its distinct eight-byte writable result.
        let last=unsafe{sods_oracle_byte_loop(raw.as_ptr(),&mut expected)};
        let mut x=state(TEXT,TO);
        let c=run::grant(&plan,&mut mem,&mut x,u64::MAX).unwrap();
        assert_eq!((c.stop,x.rip,x.gpr[0]-TEXT,x.gpr[2]),(Stop::Terminal,LO+22,last-before,0));
        let output=u64::from_le_bytes(mem.read::<8>(TO).unwrap());
        let source_relative=if output==0 {0}else{output-TEXT};
        assert_eq!(source_relative,if expected==0{0}else{expected-before});
    }
}
