use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::Image,x86::scatter}, execution::{
        initial_stack::{AuxInputs,Request},memory::{Access,Fault,FaultCause,Memory,WriteError},
        scatter::{self as run,Stop},x86::State,
    }, verifieder::scatter as check,
};
const LO:u64=0x401000;
const HEAD:u64=LO+4;
const END:u64=LO+29;
const STACK_LO:u64=0x70000000;
const STACK_HI:u64=STACK_LO+8192;
const LATER:u64=STACK_HI+4096;
mod scatter_fixture;
use scatter_fixture::{BYTES,fixture};

fn memory(elf:&Image)->Memory<'_> {
    Memory::prepare(elf,Request{stack:STACK_LO..STACK_HI,argv:&[b"records"],
        environment:&[],executable_name:b"test",
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),
            hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}

fn plan(elf:&Image)->check::Checked<'_> {
    let a=scatter::compile(&BYTES,LO,HEAD).unwrap();
    check::verify(elf,LO,BYTES.len(),HEAD,&a).unwrap()
}

fn start(m:&Memory<'_>,source:u64,dest:u64)->State {
    let mut s=m.initial_state();
    s.rip=HEAD;
    s.gpr[4]=dest+120;
    s.gpr[2]=source;
    s.gpr[9]=0xdead;
    s.rflags=0xa93;
    s
}

fn ref_run(m:&mut Memory<'_>,x:&mut State,budget:u64)->(u64,u64,Stop) {
    let arithmetic=|old:u64,a:u64,b:u64,sub:bool| {
        let s=if sub {i128::from(a)-i128::from(b)} else {i128::from(a)+i128::from(b)};
        let signed=if sub {i128::from(a as i64)-i128::from(b as i64)}
            else {i128::from(a as i64)+i128::from(b as i64)};
        let r=s as u64;
        let af=if sub {a&15<b&15} else {(a&15)+(b&15)>=16};
        (old&!0x8d5)|u64::from(!(0..=i128::from(u64::MAX)).contains(&s))
            |(u64::from((r as u8).count_ones()%2==0)<<2)|(u64::from(af)<<4)
            |(u64::from(r==0)<<6)|((r>>63)<<7)|(u64::from(i64::try_from(signed).is_err())<<11)
    };
    for used in 0..budget {
        let next=match x.rip-LO {
            0=>{
                let p=x.gpr[2];
                x.gpr[2]=p.wrapping_add(16);
                x.rflags=arithmetic(x.rflags,p,16,false);
                4
            }
            off @ (4|18)=>{
                let late=off==18;
                let addr=x.gpr[2]+if late {8}else{0};
                match m.read::<8>(addr) {
                    Ok(bytes)=>x.gpr[if late {9}else{1}]=u64::from_le_bytes(bytes),
                    Err(fault)=>return (used+1,used,Stop::Memory(fault)),
                }
                if late {22}else{7}
            }
            7=>{
                let key=x.gpr[1];
                x.rflags=(x.rflags&!0x8c5)|(u64::from((key as u8).count_ones()%2==0)<<2)
                    |(u64::from(key==0)<<6)|((key>>63)<<7);
                10
            },
            10 if x.rflags&64!=0=>{
                x.rip=END;
                return (used+1,used+1,Stop::Terminal);
            }
            10=>12,
            12=>{x.rflags=arithmetic(x.rflags,x.gpr[1],31,true);16}
            16=>if x.rflags&65==0 {0} else {18},
            22=>{
                let addr=x.gpr[4].wrapping_sub(120).wrapping_add(x.gpr[1].wrapping_mul(8));
                match m.write_exact(addr,&x.gpr[9].to_le_bytes()) {
                    Ok(())=>(),
                    Err(WriteError::Fault(fault))=>return (used+1,used,Stop::Memory(fault)),
                    Err(e)=>panic!("{e:?}"),
                }
                27
            }
            27=>0,
            _=>unreachable!(),
        };
        x.rip=LO+next;
    }
    (budget,budget,Stop::Budget)
}

#[test]
fn actual_word_effect_graph_derives_three_weighted_arms_and_all_head_cuts() {
    let elf=fixture(&BYTES);
    let checked=plan(&elf);
    assert_eq!(checked.domains().collect::<Vec<_>>(),[(0,0,3,true),(1,31,9,false),(32,u64::MAX,6,false)]);
    let source=STACK_LO+1024;
    let dest=STACK_LO+128;
    let input=[
        [(1,0x11),(u64::MAX,0x99),(1,0x21),(31,0),(0,3)],
        [(0,0x11),(1,0x99),(3,0x30),(4,0),(0,3)],
        [(32,0x11),(31,0x99),(1,0x30),(32,0),(0,3)],
    ];
    for fixture in input {
        let bytes=fixture.into_iter().flat_map(|(k,v)| [k,v])
            .flat_map(u64::to_le_bytes).collect::<Vec<_>>();
        for budget in (0..=54).chain([u64::MAX]) {
            let mut m=memory(&elf);
            let mut other=memory(&elf);
            for m in [&mut m,&mut other] {
                m.write_exact(source,&bytes).unwrap();
                m.write_exact(dest,&[0x99;256]).unwrap();
            }
            let mut state=start(&m,source,dest);
            let mut expect=state.clone();
            let outcome=ref_run(&mut other,&mut expect,budget);
            let got=run::grant(&checked,&mut m,&mut state,budget).unwrap();
            assert_eq!((got.used,got.retired,got.stop),outcome,"budget={budget}");
            assert_eq!(state.rip,expect.rip);
            assert_eq!(state.gpr,expect.gpr);
            assert_eq!(state.rflags&!got.undefined_rflags,expect.rflags&!got.undefined_rflags);
            assert_eq!(m.read::<256>(dest).unwrap(),other.read::<256>(dest).unwrap());
            assert!(got.data.value_reads<=got.data.key_reads);
            if budget==0 {assert_eq!((got.data.key_reads,got.work.wasm_calls),(0,0));}
        }
    }
}

#[test]
fn auxv_skips_unfunded_values_and_keeps_the_exact_first_failed_action() {
    let elf=fixture(&BYTES);
    let checked=plan(&elf);
    let dest=STACK_LO+128;
    let source=STACK_HI-8;

    for (key,budget,offset,retired,used,pc,denied) in [
        (32,6,8,6,6,HEAD,false),(32,7,8,6,7,HEAD,true),
        (1,5,0,5,5,LO+18,false),(1,6,0,5,6,LO+18,true),
        (0,30,0,3,3,END,false),
    ] {
        let mut mem=memory(&elf);
        mem.write_exact(source,&u64::to_le_bytes(key)).unwrap();
        let mut state=start(&mem,source,dest);
        let cut=run::grant(&checked,&mut mem,&mut state,budget).unwrap();
        assert_eq!((cut.used,cut.retired,state.rip),(used,retired,pc));
        let target=STACK_HI+offset;
        if denied {
            assert_eq!(cut.stop,Stop::Memory(Fault{address:target,access:Access::Read,cause:FaultCause::Unmapped}));
        }
        assert_eq!(cut.data.value_reads,u64::from(key==1&&budget>=6));
    }
    let mut mem=memory(&elf);
    mem.write_exact(STACK_HI-4,&[17;4]).unwrap();
    let mut state=start(&mem,LATER,STACK_HI-12);
    let cut=run::grant(&checked,&mut mem,&mut state,100).unwrap();
    assert_eq!((cut.used,cut.retired,state.rip,state.gpr[9]),(7,6,LO+22,0xab08e9));
    assert_eq!(cut.stop,Stop::Memory(Fault{address:STACK_HI,access:Access::Write,cause:FaultCause::Unmapped}));
    assert_eq!(mem.read::<4>(STACK_HI-4).unwrap(),[17;4]);
}

#[test]
fn address_or_candidate_rejection_never_becomes_an_x86_fault_or_a_write() {
    let elf=fixture(&BYTES);
    let checked=plan(&elf);
    let mut mem=memory(&elf);
    let head=STACK_LO+1024;
    mem.write_exact(head,&1u64.to_le_bytes()).unwrap();
    let mut state=start(&mem,head,head);
    let before=state.clone();
    assert_eq!(run::grant(&checked,&mut mem,&mut state,9),Err(run::Error::Data(run::SelectError::Alias)));
    assert_eq!(state,before);
    let mut different=BYTES;
    different[15]=0x20; // change the actual normalized unsigned comparator
    let alternative=scatter::compile(&different,LO,HEAD).unwrap();
    assert!(matches!(check::verify(&elf,LO,BYTES.len(),HEAD,&alternative),Err(check::Verification::Transfer(_))));
    let mut state=start(&mem,head,STACK_LO+128);
    state.rip=LO+22; // arbitrary unverified interior cannot be called a head
    assert_eq!(run::grant(&checked,&mut mem,&mut state,1),Err(run::Error::OutsideEntry{rip:LO+22}));
}

#[test]
fn known_first_denied_mandatory_record_proves_below_output_nonalias() {
    let source=0x405000;
    let elf=scatter_fixture::fixture_at(&BYTES,source);
    let checked=plan(&elf);
    let dest=STACK_LO+128;
    let mut memory=memory(&elf);
    let mut state=start(&memory,source,dest);
    // Without the next inaccessible key rank, the overly large nominal
    // source envelope includes the destination and would not certify.
    let cap=memory.first_denied_qword(source,16,u64::MAX).unwrap().unwrap();
    assert_eq!((cap.rank,cap.fault.address),(256,source+4096));
    let got=run::grant(&checked,&mut memory,&mut state,u64::MAX).unwrap();
    assert_eq!((got.used,got.retired,got.stop,got.data.key_reads,got.data.value_reads),
        (12,12,Stop::Terminal,2,1));
    assert_eq!((state.rip,state.gpr[2],state.gpr[1],state.gpr[9]),(END,source+16,0,0xab08e9));
    assert_eq!(u64::from_le_bytes(memory.read::<8>(dest+8).unwrap()),0xab08e9);
}
