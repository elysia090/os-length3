use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{compile,elf::Image,x86::{self,word_cut::Limits}},
    execution::{
        initial_stack::{AuxInputs,Request,StackError},
        linux_thread::{Completion,OutsideCurrent,Preparation,StartError,Stream,SyscallError,TaskStop,Tid,UserTask},
        memory::{Access,Fault,FaultCause,MapError},
    },
    verifieder::{frontier,word_cut},
};
#[cfg(all(target_arch="x86_64",target_os="linux"))]
use sods_verifieder::{
    execution::{initial_stack,x86::XmmBank},
};

mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const ORIGIN:u64=0x401000;
const STACK:u64=0x70000000;
const TOP:u64=STACK+8192;
const TID:u32=23;
#[cfg(all(target_arch="x86_64",target_os="linux"))]
const OUT:&[u8]=b"O\0\xff\n";
#[cfg(all(target_arch="x86_64",target_os="linux"))]
const ERR:&[u8]=b"E\0\xfe!\n";

fn request() -> Request<'static> {
    Request{stack:STACK..TOP,argv:&[b"file"],environment:&[b"CHECK=1"],executable_name:b"/file",
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}}
}

fn task(image:&Image, limit:usize)->UserTask<'_> {
    UserTask::prepare(image,request(),Tid::new(TID).unwrap(),2,limit).unwrap()
}

const LIMITS:Limits=Limits{spans:4*5/2,terms:256};
const ZERO_LIMITS:Limits=Limits{spans:0,terms:0};

fn quiet(image:&Image,start:u64,end:u64)->word_cut::Checked<'_> {
    let n=(end-start) as usize;
    let bytes=image.executable(start,n).unwrap();
    // All declared quiet slices in this exact fixture are <= four cells;
    // the existing word verifier covers every contiguous interval in it.
    let candidate=x86::word_cut::compile(bytes.bytes(),start,LIMITS).unwrap();
    word_cut::verify(image,start,n,&candidate,LIMITS).unwrap()
}

fn syscall(image:&Image,pc:u64)->frontier::Checked<'_> {
    let bytes=image.executable(pc,2).unwrap();
    let meaning=x86::meaning(bytes.bytes(),pc).unwrap();
    let candidate=compile(&x86::frontier_source(meaning).unwrap()).unwrap();
    frontier::verify(image,pc,bytes.bytes().len(),meaning,&candidate).unwrap()
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn stripped_elf_uses_only_current_pc_through_stdout_stderr_and_exit() {
    use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Scratch(PathBuf);
    impl Drop for Scratch { fn drop(&mut self){let _=fs::remove_dir_all(&self.0);} }
    let scratch=Scratch(std::env::temp_dir().join(format!("sods-owned-process-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&scratch.0).unwrap();
    for nr in [60,231] {
        fs::write(scratch.0.join("start.s"),format!(r#"
.text
.global _start
_start:
    mov $1,%eax
    mov $1,%edi
    lea stdout_bytes(%rip),%rsi
    mov $4,%edx
sys_out:
    syscall
after_out:
    mov $1,%eax
    mov $2,%edi
    lea stderr_bytes(%rip),%rsi
    mov $5,%edx
sys_err:
    syscall
after_err:
    mov $0x125,%edi
    mov ${nr},%eax
sys_exit:
    syscall
    ud2
.section .rodata
stdout_bytes:
    .byte 79,0,255,10
stderr_bytes:
    .byte 69,0,254,33,10
.section .note.GNU-stack,"",@progbits
"#)).unwrap();
        let tool=|name,args:&[&str]| {
            let p=Command::new(name).current_dir(&scratch.0).args(args).output().unwrap();
            assert!(p.status.success(),"{name}: {}",String::from_utf8_lossy(&p.stderr));
            p.stdout
        };
        tool("as",&["--64","-o","start.o","start.s"]);
        tool("ld",&["-m","elf_x86_64","-static","--build-id=none","--strip-all","-o","start","start.o"]);
        // The owner receives the same stripped ELF that Linux runs.
        // No symbol table, declared PCs or result feeds its selection.
        let native=Command::new(scratch.0.join("start")).output().unwrap();
        assert_eq!((&*native.stdout,&*native.stderr,native.status.code()),(OUT,ERR,Some(37)));
        let image=Image::parse(fs::read(scratch.0.join("start")).unwrap()).unwrap();
        for funding in [1,2,3,4,u64::MAX] {
            let mut guest=task(&image,OUT.len()+ERR.len());
            let start=guest.state().clone();
            assert_eq!(start,initial_stack::prepare(&image,request()).unwrap().state());
            assert_eq!(guest.memory().read::<8>(start.gpr[4]).unwrap(),1u64.to_le_bytes());
            let (mut used,mut retired)=(0,0);
            let mut outputs=Vec::new();
            let mut sizes=Vec::new();
            let mut calls=Vec::new();
            let mut numbers=Vec::new();
            let mut exited=None;
            for _ in 0..13 {
                let prior=guest.state().clone();
                let zero=guest.grant_current(0,ZERO_LIMITS);
                assert_eq!((zero.used,zero.retired,zero.stop,zero.preparation),
                    (0,0,TaskStop::Budget,Preparation::default()));
                assert_eq!(guest.state(),&prior);
                let cut=guest.grant_current(funding,LIMITS);
                used+=cut.used;
                retired+=cut.retired;
                if let Some(words)=cut.preparation.words {
                    sizes.push((cut.preparation.scanned_bytes,words));
                } else {assert_eq!(cut.preparation.scanned_bytes,0);}
                if let Some(syscall)=cut.preparation.syscall {
                    calls.push(syscall);
                }
                let offer=match cut.stop {
                    TaskStop::Budget=>{
                        assert_eq!((cut.used,cut.retired),(funding,funding));
                        assert_eq!(cut.work.wasm_calls,1);
                        assert!(cut.preparation.syscall.is_none());
                        continue;
                    }
                    TaskStop::Offer(o)=>o,
                    stop=>panic!("unexpected stop {stop:?} at {:#x}",guest.state().rip),
                };
                assert_eq!(cut.used,cut.retired+1);
                numbers.push(offer.number());
                let snap=guest.state().clone();
                let waiting=guest.grant_current(u64::MAX,LIMITS);
                assert_eq!((waiting.used,waiting.retired,waiting.stop,waiting.preparation),
                    (0,0,TaskStop::Awaiting,Preparation::default()));
                assert_eq!(guest.state(),&snap);
                assert!(guest.live_mut().is_none());
                let result=guest.ack_syscall(&offer).unwrap();
                assert_eq!((result.used,result.retired),(0,1));
                retired+=result.retired;
                match result.completion {
                    Completion::Output{stream,bytes}=>{
                        let mut next=snap;
                        next.rip+=2;
                        next.gpr[0]=bytes.len() as u64;
                        next.gpr[1]=next.rip;
                        next.gpr[11]=next.rflags;
                        assert_eq!(guest.state(),&next);
                        assert_eq!(guest.ack_syscall(&offer),Err(SyscallError::Ticket));
                        outputs.push((stream,bytes));
                    }
                    Completion::Exit{status}=>{
                        assert_eq!(result.reply(),None);
                        assert_eq!(u32::from(status),native.status.code().unwrap() as u32);
                        assert_eq!(guest.state(),&snap);
                        let stale=guest.grant_current(u64::MAX,LIMITS);
                        assert_eq!((stale.used,stale.retired,stale.stop,stale.preparation),
                            (0,0,TaskStop::Exited{status},Preparation::default()));
                        assert_eq!(guest.ack_syscall(&offer),Err(SyscallError::Exited{status}));
                        assert!(!guest.attach_xmm(XmmBank::unobserved()));
                        assert!(guest.live_mut().is_none());
                        exited=Some(status);
                        break;
                    }
                    other=>panic!("unexpected service {other:?}"),
                }
            }
            assert_eq!(exited,Some(37));
            assert_eq!((used,retired),(13,13));
            assert_eq!(numbers,[1,1,nr]);
            assert_eq!(outputs,[(Stream::Stdout,native.stdout.clone()),(Stream::Stderr,native.stderr.clone())]);
            assert_eq!(sizes.iter().map(|&(scanned,w)|(scanned,w.source_bytes,w.spans)).collect::<Vec<_>>(),
                [(24,22,10),(24,22,10),(12,10,3)]);
            assert_eq!(calls.iter().map(|w|w.source_bytes).collect::<Vec<_>>(),[2,2,2]);
            if funding==u64::MAX {
                println!("stripped case exit={nr} status={exited:?} used={used} retired={retired} final_pc={:#x} words={sizes:?} syscalls={calls:?}",guest.state().rip);
            }
        }
    }
}

fn set_call(task:&mut UserTask<'_>, number:u64, a:u64, b:u64,c:u64) {
    let (_,state)=task.live_mut().unwrap();
    state.gpr[0]=number;state.gpr[7]=a;state.gpr[6]=b;state.gpr[2]=c;
}

#[test]
fn admission_and_output_denials_keep_the_exact_frozen_task() {
    let image=fixture(&[0x0f,0x05]);
    let bad_start=Request{argv:&[],..request()};
    assert!(matches!(UserTask::prepare(&image,bad_start,Tid::new(TID).unwrap(),2,0),
        Err(StartError::Memory(MapError::Stack(StackError::NoArguments)))));
    let boundary=syscall(&image,ORIGIN);
    for (number,fd,address,count,expected) in [
        (1,1,TOP-1,2,SyscallError::OutputRead(Fault{address:TOP,access:Access::Read,cause:FaultCause::Unmapped})),
        (1,2,STACK,4,SyscallError::OutputLimit{count:4,remaining:3}),
        (1,0,u64::MAX,1,SyscallError::OutputDescriptor{fd:0}),
        (1,1,u64::MAX,0,SyscallError::ZeroWrite),
        (39,1,u64::MAX,1,SyscallError::Unsupported(sods_verifieder::execution::linux_thread::Outside::Syscall(39))),
        (0,0,u64::MAX,1,SyscallError::Unsupported(sods_verifieder::execution::linux_thread::Outside::Syscall(0))),
    ] {
        let mut owner=task(&image,3);
        owner.live_mut().unwrap().0.write_exact(TOP-1,&[0x7e]).unwrap();
        set_call(&mut owner,number,fd,address,count);
        let old=owner.state().clone();
        let tid=owner.thread_state();
        let TaskStop::Offer(offer)=owner.grant_syscall(&boundary,1).unwrap().stop else {panic!("offer")};
        for _ in 0..2 {
            assert_eq!(owner.ack_syscall(&offer),Err(expected));
            assert_eq!((owner.state(),owner.thread_state()),(&old,tid));
            assert_eq!(owner.memory().read::<1>(TOP-1).unwrap(),[0x7e]);
            assert!(owner.live_mut().is_none());
            let still=owner.grant_syscall(&boundary,u64::MAX).unwrap();
            assert_eq!((still.used,still.retired,still.stop),(0,0,TaskStop::Awaiting));
        }
    }
}

#[test]
fn wrong_owner_stale_offer_and_second_output_capacity_do_not_publish() {
    let image=fixture(&[0x0f,0x05,0x0f,0x05]);
    let unrelated=fixture(&[0x0f,0x05,0x0f,0x05]);
    let initial=syscall(&image,ORIGIN);
    let second=syscall(&image,ORIGIN+2);
    let mut left=task(&image,3);
    let mut right=task(&image,3);
    for owner in [&mut left,&mut right] {
        owner.live_mut().unwrap().0.write_exact(STACK+17,b"xy").unwrap();
        set_call(owner,0xffff_ffff_0000_0001,0x1234_abcd_0000_0002,STACK+17,2);
    }
    let mut foreign=task(&unrelated,3);
    assert_eq!(foreign.grant_syscall(&initial,1),Err(SyscallError::WrongOwner));
    let TaskStop::Offer(first)=left.grant_syscall(&initial,1).unwrap().stop else {panic!("offer")};
    let TaskStop::Offer(other)=right.grant_syscall(&initial,1).unwrap().stop else {panic!("offer")};
    let frozen=left.state().clone();
    assert_eq!(left.ack_syscall(&other),Err(SyscallError::Ticket));
    assert_eq!(left.state(),&frozen);
    let result=left.ack_syscall(&first).unwrap();
    assert_eq!(result.reply(),Some(2));
    assert_eq!(result.completion,Completion::Output{stream:Stream::Stderr,bytes:b"xy".to_vec()});
    assert_eq!(right.state(),&frozen);
    left.live_mut().unwrap().0.write_exact(STACK+17,b"yz").unwrap();
    assert_eq!(result.completion,Completion::Output{stream:Stream::Stderr,bytes:b"xy".to_vec()});
    set_call(&mut left,1,1,STACK+17,2);
    let TaskStop::Offer(again)=left.grant_syscall(&second,1).unwrap().stop else {panic!("offer")};
    assert_eq!(left.ack_syscall(&first),Err(SyscallError::Ticket));
    assert_eq!(left.ack_syscall(&again),Err(SyscallError::OutputLimit{count:2,remaining:1}));
}

#[test]
fn exit_with_a_registered_clear_child_tid_stays_pending() {
    let image=fixture(&[0x0f,0x05,0x0f,0x05]);
    let first=syscall(&image,ORIGIN);
    let second=syscall(&image,ORIGIN+2);
    let mut owner=task(&image,0);
    set_call(&mut owner,218,STACK+16,0,0);
    let TaskStop::Offer(register)=owner.grant_syscall(&first,1).unwrap().stop else {panic!("offer")};
    assert_eq!(owner.ack_syscall(&register).unwrap().reply(),Some(i64::from(TID)));
    set_call(&mut owner,60,37,0,0);
    let before=owner.state().clone();
    let TaskStop::Offer(exit)=owner.grant_syscall(&second,1).unwrap().stop else {panic!("offer")};
    assert_eq!(owner.ack_syscall(&exit),Err(SyscallError::ExitRequiresClearTid{address:STACK+16}));
    assert_eq!(owner.state(),&before);
    assert_eq!(owner.thread_state().clear_child_tid,STACK+16);
    assert!(owner.live_mut().is_none());
}

#[test]
fn first_unknown_pc_observes_the_same_paid_prefix_in_whole_or_split_grants() {
    use x86::{DecodeError,Outside};
    let image=fixture(&[0xb8,37,0,0,0,0x90,0x0f,0xff]);
    let rip=ORIGIN+6;
    let stop=TaskStop::Outside{rip,reason:OutsideCurrent::Decode(
        DecodeError::OutsideProfile{pc:rip,reason:Outside::After0F(0xff)})};
    let mut whole=task(&image,0);
    let mut split=task(&image,0);
    let start=split.state().clone();
    let zero=split.grant_current(0,ZERO_LIMITS);
    assert_eq!((zero.used,zero.retired,zero.stop,zero.preparation),(0,0,TaskStop::Budget,Preparation::default()));
    assert_eq!(split.state(),&start);
    let first=split.grant_current(1,LIMITS);
    assert_eq!((first.used,first.retired,first.stop),(1,1,TaskStop::Budget));
    assert_eq!(first.preparation.scanned_bytes,8);
    assert_eq!(first.preparation.words.unwrap().spans,3);
    // An already checked plan must not decode or compile again.
    let second=split.grant_current(1,ZERO_LIMITS);
    assert_eq!((second.used,second.retired,second.stop,second.preparation),
        (1,1,TaskStop::Budget,Preparation::default()));
    assert_eq!(split.state().rip,rip);
    let refused=split.grant_current(1,ZERO_LIMITS);
    assert_eq!((refused.used,refused.retired,refused.stop,refused.preparation),
        (0,0,stop.clone(),Preparation::default()));
    let one=whole.grant_current(3,LIMITS);
    assert_eq!((one.used,one.retired,one.stop),(2,2,stop));
    assert_eq!(one.work.wasm_calls,1);
    assert_eq!(whole.state(),split.state());
}

#[test]
fn file_end_truncation_flags_and_other_effects_are_named_only_after_paid_prefix() {
    for (wire,reason) in [
        (&[0x90][..],OutsideCurrent::FileEnd),
        (&[0x90,0x0f],OutsideCurrent::Decode(x86::DecodeError::Truncated{pc:ORIGIN+1,need:2,available:1})),
        (&[0x90,0x31,0xc0],OutsideCurrent::UndefinedFlags),
        (&[0x90,0xeb,0],OutsideCurrent::OtherEffect),
    ] {
        let image=fixture(wire);
        let mut guest=task(&image,0);
        let prior=guest.state().clone();
        let cut=guest.grant_current(2,LIMITS);
        assert_eq!((cut.used,cut.retired,cut.stop),(1,1,TaskStop::Outside{rip:ORIGIN+1,reason}));
        let mut next=prior;
        next.rip+=1;
        assert_eq!(guest.state(),&next);
    }
}

#[test]
fn preparation_refusal_never_replays_as_single_instructions() {
    use x86::word_cut::Error;
    let image=fixture(&[0x90,0x90,0x0f,0xff]);
    for (limits,reason,scanned,started) in [
        (Limits{spans:1,terms:256},Error::SpanLimit,2,false),
        (Limits{spans:3,terms:3},Error::TermLimit,4,true),
    ] {
        let mut guest=task(&image,0);
        let before=guest.state().clone();
        let cut=guest.grant_current(u64::MAX,limits);
        assert_eq!((cut.used,cut.retired,cut.stop),(0,0,TaskStop::Outside{
            rip:ORIGIN,reason:OutsideCurrent::PrepareWords(reason)}));
        assert_eq!(cut.preparation.scanned_bytes,scanned);
        assert_eq!(cut.preparation.words.is_some(),started);
        assert_eq!(cut.work.wasm_calls,0);
        assert_eq!(guest.state(),&before);
    }
}

#[test]
fn raw_mutation_or_an_undefined_low_level_cut_cannot_supply_entry_knowledge() {
    let image=fixture(&[0x31,0xc0,0x90]);
    let mut mutate=task(&image,0);
    assert!(mutate.live_mut().is_some());
    let cut=mutate.grant_current(2,LIMITS);
    assert_eq!((cut.used,cut.retired,cut.stop,cut.preparation),(0,0,
        TaskStop::Outside{rip:ORIGIN,reason:OutsideCurrent::EntryKnowledge},Preparation::default()));
    let permit=quiet(&image,ORIGIN,ORIGIN+2);
    let mut lower=task(&image,0);
    let one=lower.grant_words(&permit,1).unwrap();
    assert_eq!((one.retired,one.undefined_rflags),(1,16));
    let cut=lower.grant_current(2,LIMITS);
    assert_eq!((cut.used,cut.retired,cut.stop,cut.preparation),(0,0,
        TaskStop::Outside{rip:ORIGIN+2,reason:OutsideCurrent::EntryKnowledge},Preparation::default()));
}

#[test]
fn a_fully_defined_arithmetic_flag_snapshot_survives_a_split() {
    let image=fixture(&[0xb8,0xff,0xff,0xff,0xff,0x83,0xc0,1,0x90]);
    let mut guest=task(&image,0);
    let first=guest.grant_current(1,LIMITS);
    assert_eq!((first.retired,first.stop),(1,TaskStop::Budget));
    assert_eq!(guest.state().gpr[0],u32::MAX as u64);
    let second=guest.grant_current(1,ZERO_LIMITS);
    assert_eq!((second.retired,second.stop,second.preparation),(1,TaskStop::Budget,Preparation::default()));
    assert_eq!(guest.state().gpr[0],0);
    // ADD of -1 and +1 has defined CF, PF, AF and ZF, but not OF or SF set.
    assert_eq!(guest.state().rflags,0x257);
    let tail=guest.grant_current(2,ZERO_LIMITS);
    assert_eq!((tail.retired,tail.stop),(1,TaskStop::Outside{
        rip:ORIGIN+9,reason:OutsideCurrent::FileEnd}));
    assert_eq!(guest.state().rflags,0x257);
}
