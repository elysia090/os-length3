//! A single unchanged ELF binds its checked payload from each owner's argc.
use std::{num::NonZeroU64,ops::Range};
use sods_verifieder::{
    compiler::{self,elf::Image,x86::{self,word_cut::Limits}},
    execution::{initial_stack::{AuxInputs,Request},linux_thread::{OutsideCurrent,TaskStop,Tid,UserTask},
        memory::{Access,Fault,FaultCause}},verifieder,
};
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const ENTRY:u64=0x401000;
const STACK:Range<u64>=0x7000_0000..0x7001_0000;
const LIMITS:Limits=Limits{spans:64,terms:4096};
const PRESTORE:[u8;5]=[0xc6,0x44,0x24,0xf8,0x5a];
const PREFIX:u64=3;

#[derive(Clone,Copy)]
enum Shape { WordDrift(u32), DeniedWide, QwordValue }

struct Program {image:Image,head:u64,exit:u64,second:Option<u64>}

fn program(shape:Shape,address:u64,visits:u32)->Program {
    with_seed(shape,address,visits,true)
}

fn with_seed(shape:Shape,address:u64,visits:u32,prestore:bool)->Program {
    let mut code=if prestore {PRESTORE.to_vec()} else {Vec::new()};
    if matches!(shape,Shape::QwordValue) {
        // The argv terminator for argc=1 is an initially indexed zero.
        code.extend_from_slice(&[0x48,0x8d,0x7c,0x24,16]); // LEA RDI,[RSP+16]
    } else {
        code.extend_from_slice(&[0x48,0xbf]);
        code.extend_from_slice(&address.to_le_bytes()); // MOVABS RDI,address
    }
    code.extend_from_slice(&[0x48,0xc7,0xc1]);
    code.extend_from_slice(&visits.to_le_bytes()); // MOV RCX,visits
    code.extend_from_slice(&[0x4c,0x8b,0x04,0x24]); // MOV R8,[RSP], ordinary argc
    let head=code.len();
    let mut second=None;
    let step=match shape {
        Shape::WordDrift(drift)=>{
            code.extend_from_slice(&[0x66,0x44,0x89,0x07]); // MOV [RDI],R8W
            code.extend_from_slice(&[0x49,0x81,0xc0]); // ADD R8,drift (full word)
            code.extend_from_slice(&drift.to_le_bytes());
            2
        }
        Shape::DeniedWide=>{
            code.extend_from_slice(&[0x44,0x89,0x07]); // MOV [RDI],R8D
            second=Some(ENTRY+code.len() as u64);
            code.extend_from_slice(&[0x4c,0x89,0x47,4]); // MOV [RDI+4],R8
            12
        }
        Shape::QwordValue=>{
            code.extend_from_slice(&[0x4c,0x89,0x07]); // MOV [RDI],R8
            8
        }
    };
    code.extend_from_slice(&[0x48,0x83,0xc7,step,0x48,0x83,0xe9,1]);
    let rel=-i8::try_from(code.len()+2-head).unwrap();
    code.extend_from_slice(&[0x75,rel as u8]);
    Program{image:fixture(&code),head:ENTRY+head as u64,exit:ENTRY+code.len() as u64,second}
}

fn owner(image:&Image,argc:usize)->UserTask<'_> {
    let args=vec![b"stripe".as_slice();argc];
    UserTask::prepare(image,Request{stack:STACK,argv:&args,environment:&[],
        executable_name:b"/stripe",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[7;16]}},
        Tid::new(1).unwrap(),1,0).unwrap()
}

fn warm_page(t:&mut UserTask<'_>,image:&Image) {
    let bytes=image.entry_code(PRESTORE.len()).unwrap();
    let m=x86::meaning(bytes.bytes(),image.entry()).unwrap();
    let a=compiler::compile(&x86::frontier_source(m).unwrap()).unwrap();
    let p=verifieder::frontier::verify(image,image.entry(),PRESTORE.len(),m,&a).unwrap();
    let cut=t.grant_frontier(&p,1).unwrap();
    assert_eq!((cut.used,cut.retired,cut.written_bytes,t.memory().dirty_pages()),(1,1,1,1));
}

#[test]
fn projected_word_is_owner_local_and_exact_at_every_cut() {
    const N:u64=5;
    const LAP:u64=5;
    let at=STACK.end-256;
    let Program{image,head,exit,..}=program(Shape::WordDrift(1<<16),at,N as u32);
    let n=(exit-head) as usize;
    let bytes=image.executable(head,n).unwrap();
    let a=x86::write_series::compile(bytes.bytes(),head).unwrap();
    let checked=verifieder::write_series::verify(&image,head,n,&a).unwrap();
    assert_eq!(checked.wasm_bytes(),a.kernel);
    assert!(checked.stripe().is_none());
    let total=PREFIX+LAP*N;
    for argc in [1,7] {
        let mut full=owner(&image,argc);
        warm_page(&mut full,&image);
        let initial=full.memory().read::<10>(at).unwrap();
        let end=full.grant_current(total,LIMITS);
        assert_eq!((end.used,end.retired,end.stop,end.writes.published_bytes,end.writes.published_chunks,
            full.state().rip,full.state().gpr[7],full.state().gpr[8],full.memory().dirty_pages()),
            (total,total,TaskStop::Budget,u128::from(2*N),1,exit,at+2*N,argc as u64+N*(1<<16),1));
        assert!(end.preparation.writes.is_some());
        for at_cut in 0..=total {
            let mut split=owner(&image,argc);
            warm_page(&mut split,&image);
            let left=split.grant_current(at_cut,LIMITS);
            let stored=at_cut.saturating_sub(PREFIX).div_ceil(LAP).min(N);
            let mut expected=initial;
            for word in expected[..stored as usize*2].chunks_exact_mut(2) {
                word.copy_from_slice(&(argc as u16).to_le_bytes());
            }
            assert_eq!((left.used,left.retired,left.stop,left.writes.published_bytes,
                split.memory().read::<10>(at).unwrap()),(at_cut,at_cut,TaskStop::Budget,u128::from(2*stored),expected));
            let right=split.grant_current(total-at_cut,LIMITS);
            assert_eq!((right.used,right.retired,right.stop,right.writes.published_bytes,split.state(),
                split.memory().read::<10>(at).unwrap(),split.memory().dirty_pages()),
                (total-at_cut,total-at_cut,TaskStop::Budget,u128::from(2*(N-stored)),full.state(),
                 full.memory().read::<10>(at).unwrap(),1));
        }
    }
}

#[test]
fn one_written_bit_of_drift_rejects_before_the_store() {
    let addr=STACK.end-256;
    let Program{image,head,exit,..}=program(Shape::WordDrift((1<<16)+1),addr,3);
    let mut task=owner(&image,1);
    warm_page(&mut task,&image);
    let before=task.memory().read::<8>(addr).unwrap();
    let n=(exit-head) as usize;
    let code=image.executable(head,n).unwrap();
    let a=x86::write_series::compile(code.bytes(),head).unwrap();
    let expected=verifieder::write_series::verify(&image,head,n,&a).err().unwrap();
    assert!(matches!(expected,verifieder::write_series::SeriesError::VaryingWriteData{at:0,residual:1,..}));
    let cut=task.grant_current(PREFIX+4,LIMITS);
    assert_eq!((cut.used,cut.retired,cut.stop,cut.writes.published_bytes,task.memory().read::<8>(addr).unwrap()),
        (PREFIX,PREFIX,TaskStop::Outside{rip:head,reason:OutsideCurrent::CheckWriteSeries(expected)},0,before));
}

#[test]
fn owner_value_is_published_only_for_whole_permitted_stores() {
    let addr=STACK.end-6;
    let Program{image,second,..}=program(Shape::DeniedWide,addr,1);
    let second=second.unwrap();
    let denied=TaskStop::Memory{rip:second,
        fault:Fault{access:Access::Write,address:STACK.end,cause:FaultCause::Unmapped}};
    for at_cut in 0..=PREFIX+1 {
        let mut task=owner(&image,1);
        warm_page(&mut task,&image);
        let last=STACK.end-8;
        assert_eq!(task.memory().read::<8>(last).unwrap(),[7;8]);
        let left=task.grant_current(at_cut,LIMITS);
        assert_eq!((left.used,left.retired,left.stop),(at_cut,at_cut,TaskStop::Budget));
        let right=task.grant_current(PREFIX+2-at_cut,LIMITS);
        assert_eq!((left.used+right.used,left.retired+right.retired,right.stop,
            left.writes.published_bytes+right.writes.published_bytes,task.state().rip,task.memory().dirty_pages(),
            task.memory().read::<8>(last).unwrap()),
            (PREFIX+2,PREFIX+1,denied.clone(),4,second,1,[7,7,1,0,0,0,7,7]));
    }
    let no_seed=with_seed(Shape::DeniedWide,addr,1,false);
    let mut unbacked=owner(&no_seed.image,1);
    let original=unbacked.memory().read::<8>(STACK.end-8).unwrap();
    let cut=unbacked.grant_current(PREFIX+2,LIMITS);
    let outside=TaskStop::Outside{rip:no_seed.head,reason:OutsideCurrent::WriteSeriesUnbacked{address:addr}};
    assert_eq!((cut.used,cut.retired,cut.stop,cut.writes.checked_spans,cut.writes.backing_pages,
        cut.writes.published_bytes,unbacked.memory().dirty_pages(),unbacked.memory().read::<8>(STACK.end-8).unwrap()),
        (PREFIX,PREFIX,outside,1,1,0,0,original));
}

#[test]
fn dynamic_full_word_publication_refreshes_the_existing_zero_index() {
    // argc is nonzero, so writing it to an initially indexed zero qword
    // must move that slot out of the zero rank.
    let Program{image,exit,..}=program(Shape::QwordValue,0,1);
    let mut task=owner(&image,1);
    let start=task.state().gpr[4]+16;
    warm_page(&mut task,&image);
    let before=task.memory().first_indexed_zero(start,1).unwrap();
    assert_eq!(before.first,Some(0));
    let cut=task.grant_current(PREFIX+4,LIMITS);
    assert_eq!((cut.used,cut.retired,cut.writes.published_bytes,cut.stop,task.state().rip,
        task.memory().read::<8>(start).unwrap(),task.memory().first_indexed_zero(start,1).unwrap().first),
        (PREFIX+4,PREFIX+4,8,TaskStop::Budget,exit,1u64.to_le_bytes(),None));
}
