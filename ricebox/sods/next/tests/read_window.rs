mod read_window_fixture;
use read_window_fixture::{CODE,fixture};
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::Image,x86::read_window as compiler},execution::{
        initial_stack::{AuxInputs,Request},memory::{Access,Fault,FaultCause,Memory},
        read_window::{self as run,Stop},x86::State,
    },verifieder::read_window as verifier,
};

const PC:u64=0x401000;
const STACK:u64=0x70000000;
const PCS:[u64;5]=[PC,PC+5,PC+10,PC+15,PC+18];

fn owner(image:&Image)->Memory<'_> {
    Memory::prepare(image, Request{stack:STACK..STACK+8192,argv:&[b"window"],environment:&[],
        executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},
        2).unwrap()
}
fn checked<'a>(image:&'a Image,code:&[u8])->verifier::Checked<'a> {
    let artifact=compiler::compile(code,PC).unwrap();
    verifier::verify(image,PC,code.len(),&artifact).unwrap()
}

#[test]
fn every_cut_uses_only_funded_independent_inputs_from_its_live_state() {
    let image=fixture(&CODE);
    let plan=checked(&image,&CODE);
    assert_eq!(plan.read_sites().collect::<Vec<_>>(),PCS[..3]);
    let mut mem=owner(&image);
    let stack=STACK+256;
    let words=[(2,80,11u64),(1,88,56),(0,96,0x400040)];
    for (_,offset,v) in words {mem.write_exact(stack-offset,&v.to_le_bytes()).unwrap();}
    for from in 0..4 {
        for fuel in 0..=6 {
            let mut state=State{rip:PCS[from],gpr:[0xcafe;16],rflags:0xa93};
            state.gpr[4]=stack;
            let to=(from+fuel).min(4);
            let mut want=state.clone();
            for i in from..to {
                if let Some(&(dst,_,v))=words.get(i) {want.gpr[dst]=v;}
                else {
                    let x=want.gpr[2];
                    want.rflags=(want.rflags&!0x8c5)|(u64::from((x as u8).count_ones()%2==0)<<2)
                        |(u64::from(x==0)<<6)|((x>>63)<<7);
                }
            }
            want.rip=PCS[to];
            let cut=run::grant(&plan,&mem,&mut state,fuel as u64).unwrap();
            assert_eq!(state,want);
            assert_eq!((cut.used,cut.retired,cut.read_attempts),
                ((to-from) as u64,(to-from) as u64,(to.min(3)-from.min(3)) as u64));
            let mut start=State{rip:PCS[from],gpr:[0xcafe;16],rflags:0xa93};start.gpr[4]=stack;
            let n=(to-from) as u64;
            run::grant(&plan,&mem,&mut start,n/2).unwrap();
            run::grant(&plan,&mem,&mut start,n-n/2).unwrap();
            assert_eq!(start,want);
        }
    }
}

#[test]
fn second_denial_preserves_the_paid_first_read_and_no_later_state() {
    let image=fixture(&CODE);
    let plan=checked(&image,&CODE);
    let mut memory=owner(&image);
    memory.write_exact(STACK+4,&11u64.to_le_bytes()).unwrap();
    let mut state=State{rip:PC,gpr:[0x1234;16],rflags:0xa93};
    state.gpr[4]=STACK+84;
    let before=state.clone();
    let cut=run::grant(&plan,&memory,&mut state,u64::MAX).unwrap();
    assert_eq!((cut.used,cut.retired,cut.read_attempts,cut.read_bytes),(2,1,2,8));
    assert_eq!(cut.stop,Stop::Memory(Fault{address:STACK-4,access:Access::Read,cause:FaultCause::Unmapped}));
    let mut want=before;want.rip=PCS[1];want.gpr[2]=11;
    assert_eq!(state,want);
}

#[test]
fn a_dependency_in_the_actual_pulled_address_disqualifies_this_summary() {
    let wire=[0x48,0x8b,0x07,0x48,0x8b,0x08]; // MOV rax,[rdi], then MOV rcx,[rax]
    let image=fixture(&wire);
    let candidate=compiler::compile(&wire,PC).unwrap();
    let err=verifier::verify(&image,PC,wire.len(),&candidate).err().unwrap();
    assert_eq!(err,verifier::Verification::DependsOnEarlierInput{entry:PC,
        read:PC+3,sample:0,coefficient:1});
}
