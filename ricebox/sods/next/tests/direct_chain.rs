//! The public owned route selects the same authenticated ELF at each PC.
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::{Image,RangeError},x86::word_cut::Limits},
    execution::{
        initial_stack::{AuxInputs,Request},
        linux_thread::{OutsideCurrent,Preparation,TaskStop,Tid,UserTask},
        memory::{Access,Fault,FaultCause},
    },
    verifieder::frontier::FrontierError,
};

mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const PC:u64=0x401000;
const STACK:u64=0x7000_0000;
const TOP:u64=STACK+8192;
const AF:u64=1<<4;
const LIMITS:Limits=Limits{spans:15,terms:4096};
const RETAINED:Limits=Limits{spans:0,terms:0};

fn task(image:&Image)->UserTask<'_> {
    UserTask::prepare(image,Request{stack:STACK..TOP,argv:&[b"fixture"],environment:&[],
        executable_name:b"/fixture",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},
        Tid::new(1).unwrap(),2,8).unwrap()
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn one_public_grant_crosses_a_backward_call_and_reaches_the_real_output() {
    use sods_verifieder::execution::linux_thread::{Completion,Stream};
    use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Scratch(PathBuf);
    impl Drop for Scratch {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    let scratch=Scratch(std::env::temp_dir().join(format!("sods-direct-chain-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&scratch.0).unwrap();
    fs::write(scratch.0.join("start.s"),r#"
.text
callee:
    add $1,%ebx
    mov %rsp,%rsi
    mov $1,%edi
    mov $8,%edx
    mov $1,%eax
    syscall
    mov %ebx,%edi
    mov $60,%eax
    syscall
    ud2
.global _start
_start:
    xor %ebp,%ebp
    mov $36,%ebx
    call callee
    ud2
.section .note.GNU-stack,"",@progbits
"#).unwrap();
    let tool=|name,args:&[&str]| {
        let result=Command::new(name).current_dir(&scratch.0).args(args).output().unwrap();
        assert!(result.status.success(),"{name}: {}",String::from_utf8_lossy(&result.stderr));
    };
    tool("as",&["--64","-o","start.o","start.s"]);
    tool("ld",&["-m","elf_x86_64","-static","--build-id=none","--strip-all","-o","start","start.o"]);
    let path=scratch.0.join("start");
    let native=Command::new(&path).env_clear().output().unwrap();
    assert_eq!((native.status.code(),native.stdout.len(),native.stderr.len()),(Some(37),8,0));
    let image=Image::parse(fs::read(path).unwrap()).unwrap();
    let link=image.entry()+12;
    assert_eq!(native.stdout,link.to_le_bytes());
    for first in (0..9).chain([u64::MAX]) {
        let mut owner=task(&image);
        let start=owner.state();
        let a=owner.grant_current(first,LIMITS);
        let (used,retired,scan,source,spans,direct,offered)=if first==u64::MAX {
            (a.used,a.retired,a.preparation.scanned_bytes,a.preparation.words.unwrap().source_bytes,
                a.preparation.words.unwrap().spans,a.preparation.direct.unwrap().source_bytes,a)
        } else {
            assert_eq!((a.used,a.retired,a.stop),(first,first,TaskStop::Budget));
            if first==0 {assert_eq!(a.preparation,Preparation::default());}
            let frozen=owner.state();
            let zero=owner.grant_current(0,RETAINED);
            assert_eq!((zero.used,zero.retired,zero.preparation,zero.stop),
                (0,0,Preparation::default(),TaskStop::Budget));
            assert_eq!(owner.state(),frozen);
            if first==3 {
                assert!(frozen.rip<image.entry());
                assert_eq!((frozen.gpr[3],frozen.rflags.read(AF)),(36,None));
                assert_eq!((a.preparation.scanned_bytes,a.preparation.words.unwrap().source_bytes),(12,7));
            }
            let b=owner.grant_current(u64::MAX,LIMITS);
            (a.used+b.used,a.retired+b.retired,a.preparation.scanned_bytes+b.preparation.scanned_bytes,
                a.preparation.words.unwrap_or_default().source_bytes+b.preparation.words.unwrap_or_default().source_bytes,
                a.preparation.words.unwrap_or_default().spans+b.preparation.words.unwrap_or_default().spans,
                a.preparation.direct.unwrap_or_default().source_bytes+b.preparation.direct.unwrap_or_default().source_bytes,b)
        };
        assert_eq!((used,retired,scan,source,spans,direct),(9,8,35,28,18,5));
        assert_eq!(offered.preparation.syscall.unwrap().source_bytes,2);
        let TaskStop::Offer(write)=offered.stop else {panic!("first true observation must be write")};
        let state=owner.state();
        assert!(state.rip<image.entry());
        assert_eq!((state.gpr[3],state.gpr[4],state.rflags.read(AF)),(37,start.gpr[4]-8,Some(0)));
        assert_eq!(owner.memory().read::<8>(state.gpr[4]).unwrap(),link.to_le_bytes());
        assert_eq!((write.number(),&write.arguments()[..3]),(1,&[1,state.gpr[4],8][..]));
        let out=owner.ack_syscall(&write).unwrap();
        assert_eq!((out.used,out.retired,out.completion),
            (0,1,Completion::Output{stream:Stream::Stdout,bytes:native.stdout.clone()}));
        let tail=owner.grant_current(u64::MAX,LIMITS);
        assert_eq!((tail.used,tail.retired),(3,2));
        let TaskStop::Offer(exit)=tail.stop else {panic!("ordinary exit")};
        let done=owner.ack_syscall(&exit).unwrap();
        assert_eq!((done.used,done.retired,done.completion),(0,1,Completion::Exit{status:37}));
        assert_eq!(owner.grant_current(1,RETAINED).stop,TaskStop::Exited{status:37});
    }
}

#[test]
fn denied_call_keeps_the_paid_straight_line_prefix_and_checked_edge() {
    let mut code=vec![0x48,0xbc]; // Guest itself moves RSP above the owner stack.
    code.extend_from_slice(&(TOP+4).to_le_bytes());
    code.extend_from_slice(&[0x31,0xed,0xe8,0,0,0,0,0x90]);
    let image=fixture(&code);
    let rip=PC+12;
    let fault=Fault{address:TOP,access:Access::Write,cause:FaultCause::Unmapped};
    let stop=TaskStop::Memory{rip,fault};
    let mut whole=task(&image);
    let untouched=whole.memory().read::<4>(TOP-4).unwrap();
    let full=whole.grant_current(u64::MAX,LIMITS);
    assert_eq!((full.used,full.retired,full.stop,full.work.wasm_calls),(3,2,stop.clone(),2));
    let state=whole.state();
    assert_eq!((state.rip,state.gpr[4],state.rflags.read(AF)),(rip,TOP+4,None));
    assert_eq!(whole.memory().read::<4>(TOP-4).unwrap(),untouched);
    assert_eq!(whole.memory().dirty_pages(),0);
    let retry=whole.grant_current(1,RETAINED);
    assert_eq!((retry.used,retry.retired,retry.work.wasm_calls,retry.stop,retry.preparation),
        (1,0,1,stop.clone(),Preparation::default()));
    assert_eq!(whole.state(),state);
    let mut split=task(&image);
    assert_eq!(split.grant_current(1,LIMITS).retired,1);
    let tail=split.grant_current(u64::MAX,RETAINED);
    assert_eq!((tail.used,tail.retired,tail.stop),(2,1,stop));
    assert_eq!(split.state(),state);
    assert_eq!(split.memory().read::<4>(TOP-4).unwrap(),untouched);
}

#[test]
fn verify_refusal_does_not_spend_or_publish_the_transfer() {
    // Valid encoded CALL with a target outside this exact owner profile.
    let image=fixture(&[0x31,0xed,0xe8,0,0,0,0x80]);
    let mut owner=task(&image);
    let start=owner.state();
    let old=owner.memory().read::<8>(start.gpr[4]-8).unwrap();
    let c=owner.grant_current(u64::MAX,LIMITS);
    assert_eq!((c.used,c.retired,c.work.wasm_calls,c.stop),(1,1,1,TaskStop::Outside{
        rip:PC+2,reason:OutsideCurrent::CheckEffect(FrontierError::OutsideControlledEffect)}));
    assert!(c.preparation.direct.unwrap().wasm_bytes>0);
    let state=owner.state();
    assert_eq!((state.rip,state.gpr[4],state.rflags.read(AF)),(PC+2,start.gpr[4],None));
    assert_eq!(owner.memory().read::<8>(start.gpr[4]-8).unwrap(),old);
    assert_eq!(owner.memory().dirty_pages(),0);
}

#[test]
fn destination_authority_is_checked_after_the_paid_call_and_only_with_fuel() {
    let image=fixture(&[0x31,0xed,0xe8,0,0x30,0,0]);
    let target=PC+7+0x3000;
    let stop=TaskStop::Outside{rip:target,reason:OutsideCurrent::Code(RangeError::Outside{at:target})};
    let mut split=task(&image);
    let part=split.grant_current(2,LIMITS);
    assert_eq!((part.used,part.retired,part.stop,part.preparation.scanned_bytes),(2,2,TaskStop::Budget,7));
    let after=split.state();
    assert_eq!(after.rip,target);
    assert_eq!(split.memory().read::<8>(after.gpr[4]).unwrap(),(PC+7).to_le_bytes());
    assert_eq!(split.grant_current(0,RETAINED).stop,TaskStop::Budget);
    let denied=split.grant_current(1,RETAINED);
    assert_eq!((denied.used,denied.retired,denied.stop,denied.preparation),
        (0,0,stop.clone(),Preparation::default()));
    assert_eq!(split.state(),after);
    let mut whole=task(&image);
    let full=whole.grant_current(u64::MAX,LIMITS);
    assert_eq!((full.used,full.retired,full.stop),(2,2,stop));
    assert_eq!(whole.state(),after);
}

#[test]
fn a_repeated_direct_pc_does_not_become_a_per_instruction_loop() {
    let image=fixture(&[0x90,0xeb,0xfe]); // NOP; direct jump to its own address.
    let stop=TaskStop::Outside{rip:PC+1,reason:OutsideCurrent::RecurringDirect};
    let mut whole=task(&image);
    let full=whole.grant_current(u64::MAX,LIMITS);
    assert_eq!((full.used,full.retired,full.stop,full.work.wasm_calls),(2,2,stop.clone(),2));
    assert_eq!(full.preparation.direct.unwrap().source_bytes,2);
    for first in [1,2] {
        let mut split=task(&image);
        assert_eq!(split.grant_current(first,LIMITS).stop,TaskStop::Budget);
        let next=split.grant_current(u64::MAX,RETAINED);
        assert_eq!((next.used,next.retired,next.stop),(2-first,2-first,stop.clone()));
        assert_eq!(split.state(),whole.state());
        let again=split.grant_current(1,RETAINED);
        assert_eq!((again.used,again.retired,again.stop,again.preparation),
            (0,0,stop.clone(),Preparation::default()));
    }
}

#[test]
fn a_completed_external_observation_starts_a_new_direct_history() {
    use sods_verifieder::execution::linux_thread::{Completion,Stream};
    let image=fixture(&[
        0xb8,1,0,0,0, 0xbf,1,0,0,0, 0x48,0x8d,0x35,11,0,0,0, 0xba,1,0,0,0,
        0xeb,0, 0x0f,0x05, 0xeb,0xfa, b'x', // direct; write; return to same direct PC
    ]);
    let mut owner=task(&image);
    for expected in [(6,5),(3,2)] {
        let cut=owner.grant_current(u64::MAX,LIMITS);
        assert_eq!((cut.used,cut.retired),expected);
        let TaskStop::Offer(write)=cut.stop else {panic!("write observation")};
        assert_eq!((write.number(),owner.state().rip),(1,PC+24));
        assert_eq!(owner.grant_current(1,RETAINED).stop,TaskStop::Awaiting);
        assert_eq!(owner.ack_syscall(&write).unwrap().completion,
            Completion::Output{stream:Stream::Stdout,bytes:vec![b'x']});
    }
}
