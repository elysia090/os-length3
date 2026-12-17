//! Synthetic checked scalar word cuts. No external guest or host I/O is needed.
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{compile,x86::{self,word_cut::Limits}},
    execution::{
        initial_stack::{AuxInputs,Request},
        linux_thread::{Completion,OutsideCurrent,Preparation,SyscallError,TaskState,TaskStop,Tid,UserTask},
        memory::{Access,Fault,FaultCause},
        x86::{FrontierGrantError,FrontierStop},
    },
    verifieder::{frontier,word_cut},
};

mod x86_owner_fixture;
use x86_owner_fixture::fixture;
use sods_verifieder::compiler::elf::Image;

const PC:u64=0x401000;
const AF:u64=1<<4;
const LIMITS:Limits=Limits{spans:21,terms:4096};
const RETAINED:Limits=Limits{spans:0,terms:0};

fn prepared(image:&Image)->UserTask<'_> {
    UserTask::prepare(image,Request{stack:0x7000_0000..0x7000_2000,argv:&[b"fixture"],
        environment:&[],executable_name:b"/fixture",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},
        Tid::new(1).unwrap(),2,0).unwrap()
}

const QUIET:[u8;21]=[
    0xb8,0xff,0xff,0xff,0xff, // mov eax, -1
    0x31,0xc9,                // xor ecx, ecx: AF unspecified
    0x90,                     // nop: AF must remain unspecified
    0x83,0xc0,0x01,           // add eax, 1: AF is defined true
    0xb8,60,0,0,0,            // mov eax, 60
    0xbf,37,0,0,0,            // mov edi, 37
];

fn expect_prefix(state:TaskState,start:TaskState,paid:usize) {
    assert_eq!(state.rip,PC+[0,5,7,8,11,16,21][paid]);
    let mut gpr=start.gpr;
    gpr[0]=[0,u32::MAX as u64,u32::MAX as u64,u32::MAX as u64,0,60,60][paid];
    if paid==6 {gpr[7]=37;}
    assert_eq!(state.gpr,gpr);
    let missing=if (2..=3).contains(&paid) {AF} else {0};
    let bits=[0x202,0x202,0x246,0x246,0x257,0x257,0x257][paid];
    assert_eq!(state.rflags.known(),!missing);
    assert_eq!(state.rflags.read(!missing),Some(bits));
    assert_eq!(state.rflags.read(AF),if missing!=0 {None} else {Some(bits&AF)});
    assert_eq!(state.exact().map(|v|v.rflags),if missing==0 {Some(bits)} else {None});
}

#[test]
fn every_paid_prefix_and_all_partitionings_share_the_same_flag_facts() {
    let image=fixture(&[QUIET.as_slice(),&[0x0f,0x05]].concat());
    let reference=prepared(&image).state();
    // A seven-unit horizon includes the first service. All partitions of
    // every horizon (including no grant) must preserve its exact prefixes.
    let mut sequences=0;
    for total in 0usize..=7 {
        for splits in 0..(1 << total.saturating_sub(1)) {
            sequences+=1;
            let mut task=prepared(&image);
            let at_zero=task.grant_current(0,RETAINED);
            assert_eq!((at_zero.used,at_zero.retired,at_zero.stop,at_zero.preparation),
                (0,0,TaskStop::Budget,Preparation::default()));
            assert_eq!(task.state(),reference);
            let mut last=0;
            let mut offered=None;
            let mut charged=0;
            let mut retired=0;
            for end in 1..=total {
                if end!=total && (splits&(1<<(end-1)))==0 {continue;}
                let cut=task.grant_current((end-last)as u64,if last==0 {LIMITS} else {RETAINED});
                assert_eq!((cut.used,cut.retired),((end-last)as u64,(end.min(6)-last.min(6))as u64));
                if end<7 {
                    assert_eq!(cut.stop,TaskStop::Budget);
                    assert_eq!(cut.work.wasm_calls,1);
                } else {
                    let TaskStop::Offer(offer)=cut.stop else {panic!("fully defined R11 input")};
                    assert_eq!(offer.number(),60);
                    assert_eq!(offer.arguments()[0],37);
                    offered=Some(offer);
                }
                if last!=0 {assert_eq!(cut.preparation.scanned_bytes,0);}
                if last==0 {
                    assert_eq!(cut.preparation.scanned_bytes,(QUIET.len()+2) as u128);
                    let words=cut.preparation.words.unwrap();
                    assert_eq!((words.source_bytes,words.spans),(QUIET.len() as u128,21));
                }
                expect_prefix(task.state(),reference,end.min(6));
                charged+=cut.used;
                retired+=cut.retired;
                last=end;
            }
            assert_eq!((charged,retired),(total as u64,total.min(6)as u64));
            if let Some(offer)=offered {
                let frozen=task.state();
                let done=task.ack_syscall(&offer).unwrap();
                assert_eq!((done.used,done.retired,done.completion),(0,1,Completion::Exit{status:37}));
                assert_eq!(task.state(),frozen); // terminal request has no successor
            }
        }
    }
    assert_eq!(sequences,128);
    let mut whole=prepared(&image);
    let final_cut=whole.grant_current(u64::MAX,LIMITS);
    assert_eq!((final_cut.used,final_cut.retired),(7,6));
    assert!(matches!(final_cut.stop,TaskStop::Offer(_)));
    println!("checked all {sequences} partitions; first={:?}; unbounded={:?}",
        final_cut.preparation.words,final_cut.preparation.syscall);
}

#[test]
fn exact_r11_observation_refuses_unknown_af_without_an_offer() {
    let image=fixture(&[0x31,0xc9,0x90,0x0f,0x05]);
    let mut task=prepared(&image);
    let cut=task.grant_current(u64::MAX,LIMITS);
    let rip=PC+3;
    let reason=OutsideCurrent::BindSyscall(SyscallError::UnknownFlags{missing:AF});
    assert_eq!((cut.used,cut.retired,cut.stop),(2,2,TaskStop::Outside{rip,reason:reason.clone()}));
    assert_eq!(cut.preparation.syscall,None);
    assert_eq!(cut.work.wasm_calls,1);
    let before=task.state();
    assert_eq!((before.rip,before.gpr[1],before.gpr[11]),(rip,0,0));
    assert_eq!(before.rflags.read(AF),None);
    assert_eq!(before.rflags.read(!AF),Some(0x246));
    assert!(before.exact().is_none());
    assert!(task.live_mut().is_none());
    let effect=x86::meaning(&[0x0f,0x05],rip).unwrap();
    let artifact=compile(&x86::frontier_source(effect).unwrap()).unwrap();
    let permit=frontier::verify(&image,rip,2,effect,&artifact).unwrap();
    assert_eq!(task.grant_syscall(&permit,0).unwrap().stop,TaskStop::Budget);
    assert_eq!(task.grant_syscall(&permit,1),Err(SyscallError::UnknownFlags{missing:AF}));
    let retry=task.grant_current(1,RETAINED);
    assert_eq!((retry.used,retry.retired,retry.stop,retry.preparation,retry.work.wasm_calls),
        (0,0,TaskStop::Outside{rip,reason},Preparation::default(),0));
    assert_eq!(task.state(),before);
}

#[test]
fn an_explicit_owned_word_cut_also_returns_only_typed_facts() {
    let image=fixture(&[0x31,0xc9,0x90]);
    let w=image.executable(PC,2).unwrap();
    let candidate=x86::word_cut::compile(w.bytes(),PC,LIMITS).unwrap();
    let checked=word_cut::verify(&image,PC,2,&candidate,LIMITS).unwrap();
    let mut task=prepared(&image);
    let cut=task.grant_words(&checked,1).unwrap();
    assert_eq!((cut.state.rip,cut.undefined_rflags),(PC+2,AF));
    assert_eq!(cut.state.rflags.read(!AF),Some(0x246));
    assert!(cut.state.exact().is_none());
    assert_eq!(cut.state,task.state());
    let next=task.grant_current(2,LIMITS);
    assert_eq!((next.used,next.retired,next.stop),(1,1,TaskStop::Outside{
        rip:PC+3,reason:OutsideCurrent::FileEnd}));
    assert_eq!(task.state().rflags.read(AF),None);

    // The raw word supplied by the caller is initially exact, including AF.
    // Logic makes the two prior AF values indistinguishable in the owner
    // projection, even though the raw low-level model may preserve either.
    let projected=[0,AF].map(|af| {
        let mut declared=prepared(&image);
        declared.live_mut().unwrap().1.rflags=0x202|af;
        assert_eq!(declared.state().rflags.read(AF),Some(af));
        let outcome=declared.grant_words(&checked,1).unwrap();
        assert!(outcome.state.exact().is_none());
        assert!(declared.live_mut().is_none());
        outcome.state.rflags
    });
    assert_eq!(projected,[cut.state.rflags;2]);
}

#[test]
fn unsupported_raw_flags_store_and_pure_branch_do_not_fill_bits() {
    let image=fixture(&[0x31,0xc9,0x9c]); // PUSHFQ is outside the long-mode decoder.
    let mut task=prepared(&image);
    let rsp=task.state().gpr[4];
    let initial=task.memory().read::<8>(rsp-8).unwrap();
    let cut=task.grant_current(2,LIMITS);
    assert_eq!((cut.used,cut.retired,cut.stop),(1,1,TaskStop::Outside{
        rip:PC+2,reason:OutsideCurrent::Decode(x86::DecodeError::OutsideProfile{
            pc:PC+2,reason:x86::Outside::PrefixOrOpcode(0x9c)})}));
    assert_eq!(task.state().gpr[4],rsp);
    assert_eq!(task.memory().read::<8>(rsp-8).unwrap(),initial);
    assert_eq!(task.memory().dirty_pages(),0);

    let image=fixture(&[0x31,0xc9,0x74,0x00]); // JE has the same two successors and does not read AF.
    let mut task=prepared(&image);
    let rip=PC+2;
    assert_eq!(task.grant_current(1,LIMITS).stop,TaskStop::Budget);
    let m=x86::meaning(&[0x74,0],rip).unwrap();
    let artifact=compile(&x86::frontier_source(m).unwrap()).unwrap();
    let permit=frontier::verify(&image,rip,2,m,&artifact).unwrap();
    let mut expected=task.state();
    let free=task.grant_frontier(&permit,0).unwrap();
    assert_eq!((free.used,free.retired,free.work.wasm_calls),(0,0,0));
    assert_eq!(task.state(),expected);
    let branch=task.grant_frontier(&permit,1).unwrap();
    assert_eq!((branch.used,branch.retired,branch.stop,branch.undefined_rflags),
        (1,1,sods_verifieder::execution::x86::FrontierStop::Continue,AF));
    expected.rip+=2;
    assert_eq!(task.state(),expected);
    assert!(task.state().exact().is_none());
}

fn frontier_at(image:&Image,pc:u64,n:usize)->frontier::Checked<'_> {
    let m=x86::meaning(image.executable(pc,n).unwrap().bytes(),pc).unwrap();
    let artifact=compile(&x86::frontier_source(m).unwrap()).unwrap();
    frontier::verify(image,pc,n,m,&artifact).unwrap()
}

const DIRECT:&[u8]=&[0x31,0xc9,0xe8,1,0,0,0,0x90,0x0f,0x05]; // XOR, CALL, nop, SYSCALL
const DIRECT_PC:u64=PC+2;
const LINK:u64=PC+7;
const TARGET:u64=PC+8;

#[test]
fn an_owned_direct_call_preserves_unknown_flags_without_saving_them() {
    let image=fixture(DIRECT);
    let call=frontier_at(&image,DIRECT_PC,5);
    let save=frontier_at(&image,TARGET,2);
    assert_eq!((call.meaning().flow,call.meaning().flags),
        (x86::Flow::Direct(TARGET),x86::Flags::Preserve));
    assert_eq!((save.meaning().flow,save.meaning().flags,save.meaning().system),
        (x86::Flow::Continue,x86::Flags::Preserve,Some(x86::SystemEffect::SystemCall64)));
    let candidate=x86::word_cut::compile(&DIRECT[..2],PC,LIMITS).unwrap();
    let quiet=word_cut::verify(&image,PC,2,&candidate,LIMITS).unwrap();
    let mut canonical=None;
    for incoming in [None,Some(0),Some(AF)] {
        let mut task=prepared(&image);
        if let Some(af)=incoming {
            let (_,state)=task.live_mut().unwrap();
            state.rflags|=af; // Two declared pre-XOR representatives.
            assert_eq!(state.rflags&AF,af);
            assert_eq!(task.grant_words(&quiet,1).unwrap().retired,1);
        } else {
            assert_eq!(task.grant_current(1,LIMITS).retired,1);
        }
        let before=task.state();
        assert_eq!((before.rip,before.rflags.known(),before.rflags.read(!AF)),
            (DIRECT_PC,!AF,Some(0x246)));
        let slot=before.gpr[4]-8;
        let surroundings=task.memory().read::<10>(slot-1).unwrap();
        let free=task.grant_frontier(&call,0).unwrap();
        assert_eq!((free.stop,free.used,free.retired,free.work,free.undefined_rflags),
            (FrontierStop::Budget,0,0,Default::default(),AF));
        assert_eq!((task.state(),task.memory().dirty_pages()),(before,0));
        assert_eq!(task.memory().read::<10>(slot-1).unwrap(),surroundings);
        let paid=task.grant_frontier(&call,1).unwrap();
        assert_eq!((paid.stop,paid.used,paid.retired,paid.work.wasm_calls,
            paid.read_bytes,paid.written_bytes,paid.undefined_rflags),(FrontierStop::Continue,1,1,1,0,8,AF));
        let after=task.state();
        let mut want=before;
        want.gpr[4]=slot;
        want.rip=TARGET;
        assert_eq!(after,want);
        let mut stack=surroundings;
        stack[1..9].copy_from_slice(&LINK.to_le_bytes());
        assert_eq!(task.memory().read::<10>(slot-1).unwrap(),stack);
        assert_eq!(after.rflags.read(AF),None);
        assert!(after.exact().is_none() && task.live_mut().is_none());
        assert_eq!(task.grant_frontier(&save,1),Err(FrontierGrantError::UnknownFlags{missing:AF}));
        assert_eq!(task.grant_syscall(&save,1),Err(SyscallError::UnknownFlags{missing:AF}));
        assert_eq!(task.state(),after);
        assert_eq!(task.memory().read::<10>(slot-1).unwrap(),stack);
        let result=(paid,after,stack);
        assert_eq!(canonical.get_or_insert(result),&result);
        if incoming.is_some() {
            assert_eq!(task.grant_current(1,RETAINED).stop,
                TaskStop::Outside{rip:TARGET,reason:OutsideCurrent::EntryKnowledge});
        }
    }
}

#[test]
fn a_denied_direct_store_preserves_the_entire_prestate_and_knowledge() {
    const END:u64=0x7000_2000;
    let image=fixture(DIRECT);
    let call=frontier_at(&image,DIRECT_PC,5);
    let candidate=x86::word_cut::compile(&DIRECT[..2],PC,LIMITS).unwrap();
    let quiet=word_cut::verify(&image,PC,2,&candidate,LIMITS).unwrap();
    let mut task=prepared(&image);
    let bytes=[7,8,9,10];
    let (memory,state)=task.live_mut().unwrap();
    state.gpr[4]=END+4;
    memory.write_exact(END-4,&bytes).unwrap();
    assert_eq!(task.grant_words(&quiet,1).unwrap().retired,1);
    let before=task.state();
    let dirty=task.memory().dirty_pages();
    let denied=task.grant_frontier(&call,1).unwrap();
    let fault=Fault{address:END,access:Access::Write,cause:FaultCause::Unmapped};
    assert_eq!((denied.stop,denied.used,denied.retired,denied.work.wasm_calls,
        denied.read_bytes,denied.written_bytes,denied.undefined_rflags),(FrontierStop::Memory(fault),1,0,1,0,0,AF));
    assert_eq!((task.state(),task.memory().dirty_pages()),(before,dirty));
    assert_eq!(task.memory().read::<4>(END-4).unwrap(),bytes);
    assert_eq!(task.state().rflags.read(AF),None);
}

#[test]
fn known_loaded_operands_define_flags_without_needing_old_af() {
    let image=fixture(&[0x31,0xc9,0x48,0x03,0x04,0x24]); // XOR; ADD RAX,[RSP]
    let add=frontier_at(&image,DIRECT_PC,4);
    let mut task=prepared(&image);
    assert_eq!(task.grant_current(1,LIMITS).retired,1);
    let before=task.state();
    assert_eq!((before.gpr[0],before.rflags.read(AF)),(0,None));
    assert_eq!(task.memory().read::<8>(before.gpr[4]).unwrap(),1u64.to_le_bytes());
    let result=task.grant_frontier(&add,1).unwrap();
    assert_eq!((result.used,result.retired,result.stop,result.work.wasm_calls,
        result.read_bytes,result.written_bytes,result.undefined_rflags),(1,1,FrontierStop::Continue,2,8,0,0));
    let after=task.state().exact().unwrap();
    assert_eq!((after.rip,after.gpr[0],after.rflags),(DIRECT_PC+4,1,0x202));
    assert_eq!(task.memory().dirty_pages(),0);
}
