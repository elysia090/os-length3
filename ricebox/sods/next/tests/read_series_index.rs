use std::{num::NonZeroU64,ops::Range};

use sods_verifieder::{
    compiler::{elf::Image,x86},
    execution::{
        initial_stack::{AuxInputs,Request},
        memory::{Access,Fault,FaultCause,Memory},
        read_series::{self,DataWork,Stop},
        x86::State,
    },
    verifieder::read_series as verifier,
};

mod scan_fixture;
use scan_fixture::{ENTRY,SCAN_BYTES,fixture};

const OWN_STACK: Range<u64> = 0x70000000..0x70010000;
const ARGV: &[&[u8]] = &[
    b"bash", b"--noprofile", b"--norc", b"-c",
    br#"printf '%s\n' "$1"; printf 'err:%s\n' "$1" >&2; printf 'post:%s\n' "$1"; exit 37"#,
    b"sh", b"101010101010101010101010",
];

fn request<'a>(env: &'a [&'a [u8]], range: Range<u64>) -> Request<'a> {
    Request {
        stack: range, argv: ARGV, environment: env, executable_name: b"/bin/bash",
        aux: AuxInputs {uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[7;16]},
    }
}

fn program(image:&Image,head:u64)->verifier::Checked<'_> {
    let code=image.executable(head,SCAN_BYTES.len()).unwrap();
    assert_eq!(code.bytes(),SCAN_BYTES);
    let artifact=x86::read_series::compile(code.bytes(),head).unwrap();
    verifier::verify(image,head,code.bytes().len(),&artifact).unwrap()
}

fn start_for(memory:&Memory<'_>,head:u64,address:u64)->State {
    let mut state=memory.initial_state();
    state.rip=head;
    state.gpr[7]=address-8;
    state.gpr[8]=0x890a;
    state
}

fn flags_for(r:u64)->u64 {
    (u64::from((r as u8).count_ones().is_multiple_of(2))<<2)
        | (u64::from(r==0)<<6) | ((r>>63)<<7)
}

/// Independent architectural scalar loop, using only the ordinary owner
/// reader. Never asks for the index, checked source or Wasm tables.
fn scalar(memory:&Memory<'_>,head:u64,state:&mut State,fuel:u64)->(u64,u64,u64,Stop) {
    let mut reads=0;
    for paid in 0..fuel {
        let off=state.rip-head;
        let next = match off {
            0=>{
                reads+=1;
                let address=state.gpr[7].wrapping_add(8u64.wrapping_mul(state.gpr[0])).wrapping_add(8);
                match memory.read::<8>(address) {
                    Ok(bytes)=>state.gpr[8]=u64::from_le_bytes(bytes),
                    Err(fault)=>return (paid+1,paid,reads,Stop::Memory(fault)),
                }
                5
            }
            5=>{state.gpr[2]=state.gpr[0];8}
            8=>{
                let before=state.gpr[0];
                let (after, carry)=before.overflowing_add(1);
                state.gpr[0]=after;
                state.rflags=(state.rflags & !0x8d5) | flags_for(after)
                    | u64::from(carry) | (u64::from(before&15==15)<<4)
                    | (u64::from(before==i64::MAX as u64)<<11);
                12
            }
            12=>{state.rflags=(state.rflags & !0x8c5) | flags_for(state.gpr[8]);15}
            15 if state.rflags&64==0=>0,
            15=>{state.rip=head+17;return (paid+1,paid+1,reads,Stop::Fallthrough);}
            _=>panic!("outside scalar reference PC {:#x}",state.rip),
        };
        state.rip=head+next;
    }
    (fuel,fuel,reads,Stop::Budget)
}

fn compare(
    compiled:&verifier::Checked<'_>,memory:&Memory<'_>,head:u64,start:&State,fuel:u64,
)->(State,read_series::Cut) {
    let (mut want,mut got)=(start.clone(),start.clone());
    let expected=scalar(memory,head,&mut want,fuel);
    let cut=read_series::grant(compiled,memory,&mut got,fuel).unwrap();
    assert_eq!((cut.used,cut.retired,cut.probes,cut.stop),expected,"start={start:?} fuel={fuel}");
    assert_eq!(got.gpr,want.gpr);
    assert_eq!(got.rip,want.rip);
    assert_eq!(got.rflags & !cut.undefined_rflags,want.rflags & !cut.undefined_rflags);
    (got,cut)
}

#[test]
fn clipped_index_subsequently_checks_an_unmapped_or_unindexed_neighbour() {
    let image=fixture(&SCAN_BYTES);
    let c=program(&image,ENTRY);
    let top=OWN_STACK.end;
    let mut m=Memory::prepare(&image,request(&[],OWN_STACK),3).unwrap();
    m.write_exact(top-16,&[0x22;16]).unwrap();
    let start=start_for(&m,ENTRY,top-16);
    let (last,cut)=compare(&c,&m,ENTRY,&start,40);
    assert_eq!((cut.used,cut.retired,cut.probes),(11,10,3));
    assert_eq!(cut.stop,Stop::Memory(Fault {address:top,access:Access::Read,cause:FaultCause::Unmapped}));
    assert_eq!(cut.data,DataWork {index_queries:1,indexed_words:2,owner_reads:2});
    assert_eq!(last.rip,ENTRY);

    // Make the next page readable by choosing a stack immediately before
    // this ELF's read-only header page. Read native ELF magic, then zeros.
    let top=0x400000;
    let mut m=Memory::prepare(&image,request(&[],top-4096..top),2).unwrap();
    m.write_exact(top-8,&[0x33;8]).unwrap();
    assert_ne!(m.read::<8>(top).unwrap(),[0;8]);
    assert_eq!(m.read::<8>(top+8).unwrap(),[0;8]);
    let start=start_for(&m,ENTRY,top-8);
    let (_,cut)=compare(&c,&m,ENTRY,&start,40);
    assert_eq!((cut.used,cut.retired,cut.probes,cut.stop),(15,15,3,Stop::Fallthrough));
    assert_eq!(cut.data,DataWork {index_queries:1,indexed_words:1,owner_reads:3});
}

#[test]
fn misaligned_or_uninitialized_start_uses_actual_owner_reads_only() {
    let image=fixture(&SCAN_BYTES);
    let c=program(&image,ENTRY);
    let mut m=Memory::prepare(&image,request(&[],OWN_STACK),3).unwrap();
    let sp=m.initial_state().gpr[4];
    for at in [sp-32,sp+1] {
        let mut words=[1u8;24]; words[16..].fill(0);
        m.write_exact(at,&words).unwrap();
        let (_,cut)=compare(&c,&m,ENTRY,&start_for(&m,ENTRY,at),u64::MAX);
        assert_eq!((cut.used,cut.retired,cut.probes,cut.stop),(15,15,3,Stop::Fallthrough));
        assert_eq!(cut.data,DataWork {index_queries:1,indexed_words:0,owner_reads:3});
    }
}

#[test]
#[ignore = "requires SODS_BASH_ELF, the pinned static Bash fixture"]
fn actual_bash_envp_qwords_match_scalar_on_every_chosen_budget_and_after_store() {
    let path=std::env::var_os("SODS_BASH_ELF").expect("set SODS_BASH_ELF");
    let image=Image::parse_at(std::fs::read(path).unwrap(),Some(0x400000)).unwrap();
    let head=image.load_bias()+0x169a0;
    assert_eq!(image.entry(),0x41695f);
    let c=program(&image,head);
    assert_eq!(c.stride(),8);
    for n in [0usize,1,7,257] {
        let entries:Vec<_>=(0..n).map(|i|format!("INDEX_TEST_{i}=value_{i}").into_bytes()).collect();
        let env:Vec<_>=entries.iter().map(Vec::as_slice).collect();
        let mut m=Memory::prepare(&image,request(&env,OWN_STACK),3).unwrap();
        let mut start=m.initial_state();
        start.rip=head;
        start.gpr[7]=start.gpr[4];
        start.gpr[0]=(ARGV.len()+1) as u64; // envp starts after argc/argv/null
        start.gpr[2]=0xabc;
        start.gpr[8]=0x123;
        let envp=start.gpr[7]+8*(start.gpr[0]+1);

        let (got,cut)=compare(&c,&m,head,&start,u64::MAX);
        let logical=n as u64+1;
        assert_eq!((cut.retired,cut.probes,cut.stop),(5*logical,logical,Stop::Fallthrough));
        assert_eq!((got.rip,got.gpr[8]),(head+17,0));
        assert_eq!(cut.data,DataWork {index_queries:1,indexed_words:logical,owner_reads:0});
        if n==7 {
            for fuel in 0..=5*logical+2 {
                let (_,cut)=compare(&c,&m,head,&start,fuel);
                if fuel==0 { assert_eq!(cut.data,DataWork::default()); }
                else {
                    assert_eq!(cut.data.index_queries,1);
                    assert_eq!(cut.data.indexed_words,cut.probes);
                    assert!(cut.data.owner_reads<=2);
                }
            }
            for prefix in 0..5*logical { // reach every funded interior through the actual loop
                let mut start_at=start.clone();
                scalar(&m,head,&mut start_at,prefix);
                for fuel in [0,1,2,3,4,5,6,11,u64::MAX] {
                    compare(&c,&m,head,&start_at,fuel);
                }
            }
            let original=m.read::<8>(envp).unwrap();
            assert_ne!(original,[0;8]);
            m.write_exact(envp,&[0;8]).unwrap();
            let (_,short)=compare(&c,&m,head,&start,u64::MAX);
            assert_eq!((short.retired,short.probes,short.data.indexed_words,short.data.owner_reads),
                (5,1,1,0));
            m.write_exact(envp,&original).unwrap();
            let (_,restored)=compare(&c,&m,head,&start,u64::MAX);
            assert_eq!((restored.retired,restored.probes,restored.data.indexed_words,restored.data.owner_reads),
                (5*logical,logical,logical,0));
        }
    }
}
