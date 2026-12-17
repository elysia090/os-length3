//! Fresh single-process owners, with no precomputed PCs, state or read replies.
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::Image,x86::{read_window::WindowError,word_cut::Limits}},
    execution::{initial_stack::{AuxInputs,Request},
        linux_thread::{OutsideCurrent,Preparation,ReadWork,TaskStop,Tid,UserTask},
        memory::{Access,Fault,FaultCause}},
};
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const PC:u64=0x401000;
const STACK:u64=0x7000_0000;
const TOP:u64=STACK+8192;
const AF:u64=1<<4;
const LIMITS:Limits=Limits{spans:64,terms:4096};
const RETAINED:Limits=Limits{spans:0,terms:0};

fn owner(image:&Image)->UserTask<'_> {
    UserTask::prepare(image,Request{stack:STACK..TOP,argv:&[b"read"],environment:&[],
        executable_name:b"/read",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},
        Tid::new(1).unwrap(),2,0).unwrap()
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn two_independent_reads_and_their_pure_suffix_use_one_checked_window() {
    use sods_verifieder::execution::linux_thread::Completion;
    use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Scratch(PathBuf);
    impl Drop for Scratch {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    let scratch=Scratch(std::env::temp_dir().join(format!("sods-read-cohort-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&scratch.0).unwrap();
    fs::write(scratch.0.join("start.s"),r#"
.text
.global _start
_start:
    xor %ecx,%ecx
    mov left(%rip),%rax
    lea right(%rip),%rbx
    mov 8(%rbx),%rdx
    add %rdx,%rax
    mov %rax,%rdi
    mov $60,%eax
    syscall
    ud2
.section .rodata
left: .quad 15
right: .quad 0, 22
.section .note.GNU-stack,"",@progbits
"#).unwrap();
    let tool=|name,args:&[&str]| {
        let out=Command::new(name).current_dir(&scratch.0).args(args).output().unwrap();
        assert!(out.status.success(),"{name}: {}",String::from_utf8_lossy(&out.stderr));
    };
    tool("as",&["--64","-o","start.o","start.s"]);
    tool("ld",&["-m","elf_x86_64","-static","--build-id=none","--strip-all","-o","start","start.o"]);
    let path=scratch.0.join("start");
    let native=Command::new(&path).env_clear().output().unwrap();
    assert_eq!((native.status.code(),native.stdout.len(),native.stderr.len()),(Some(37),0,0));
    let image=Image::parse(fs::read(path).unwrap()).unwrap();
    let mut unbounded=owner(&image);
    let entire=unbounded.grant_current(u64::MAX,LIMITS);
    assert_eq!((entire.used,entire.retired,entire.reads),(8,7,ReadWork{windows:1,attempts:2,bytes:16}));
    let TaskStop::Offer(exit)=entire.stop else {panic!("first real external observation")};
    assert_eq!(exit.arguments()[0],37);
    let reference=unbounded.state();
    for first in 0..=6 {
        let mut t=owner(&image);
        let zero=t.grant_current(0,RETAINED);
        assert_eq!((zero.used,zero.retired,zero.preparation,zero.reads),
            (0,0,Preparation::default(),ReadWork::default()));
        let pre=t.grant_current(1,LIMITS);
        assert_eq!((pre.used,pre.retired,t.state().rflags.read(AF)),(1,1,None));
        assert!(pre.preparation.reads.is_none());
        let a=t.grant_current(first,LIMITS);
        if first==1 {assert_eq!((t.state().gpr[0],t.state().rflags.read(AF)),(15,None));}
        let b=t.grant_current(6-first,if first==0 {LIMITS} else {RETAINED});
        let prep=a.preparation.reads.or(b.preparation.reads).unwrap();
        assert_eq!((prep.verified_windows,prep.rooted_windows,prep.key_lookups,prep.coefficient_terms),
            (1,0,0,608));
        if first==6 {
            assert_eq!((a.work.wasm_calls,a.reads.windows),(1,1));
            println!("whole read window: {prep:?}, reads={:?}, wasm_calls={}, used={}, retired={}",
                a.reads,a.work.wasm_calls,a.used,a.retired);
        }
        if (1..6).contains(&first) {assert_eq!(b.preparation,Preparation::default());}
        assert_eq!((a.used+b.used,a.retired+b.retired,a.reads.attempts+b.reads.attempts,
            a.reads.bytes+b.reads.bytes),(6,6,2,16));
        assert_eq!(t.state(),reference);
        assert_eq!((t.state().gpr[7],t.state().rflags.read(AF)),(37,Some(1<<4)));
        let cut=t.grant_current(1,LIMITS);
        let TaskStop::Offer(exit)=cut.stop else {panic!("exit")};
        assert_eq!((cut.used,cut.retired,exit.number()),(1,0,60));
        let ack=t.ack_syscall(&exit).unwrap();
        assert_eq!((ack.used,ack.retired,ack.completion),(0,1,Completion::Exit{status:37}));
    }
}

#[test]
fn first_denied_read_only_publishes_earlier_paid_operations() {
    let mut bytes=vec![0x48,0xbe]; // RSI = final four mapped stack bytes.
    bytes.extend_from_slice(&(TOP-4).to_le_bytes());
    bytes.extend_from_slice(&[0x48,0x8b,0x04,0x24, // RAX = [RSP]
        0x48,0x8b,0x0e, // denied eight-byte span, RCX unchanged
        0x48,0x8b,0x14,0x24]); // valid RDX read must not be attempted
    let image=fixture(&bytes);
    let mut t=owner(&image);
    let fault=Fault{address:TOP,access:Access::Read,cause:FaultCause::Unmapped};
    let stop=TaskStop::Memory{rip:PC+14,fault};
    let page_edge=t.memory().read::<4>(TOP-4).unwrap();
    let a=t.grant_current(u64::MAX,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,a.reads),
        (3,2,stop.clone(),ReadWork{windows:1,attempts:2,bytes:8}));
    let built=a.preparation.reads.unwrap();
    assert_eq!((built.verified_windows,built.coefficient_terms),(1,48));
    let before=t.state();
    assert_eq!((before.rip,before.gpr[0],before.gpr[1],before.gpr[2]),(PC+14,1,0,0));
    assert_eq!(t.memory().read::<4>(TOP-4).unwrap(),page_edge);
    assert_eq!(t.memory().dirty_pages(),0);
    let retry=t.grant_current(u64::MAX,RETAINED);
    assert_eq!((retry.used,retry.retired,retry.stop,retry.reads,retry.work.wasm_calls,retry.preparation),
        (1,0,stop.clone(),ReadWork{windows:1,attempts:1,bytes:0},0,Preparation::default()));
    assert_eq!(t.state(),before);
    let mut split=owner(&image);
    assert_eq!(split.grant_current(2,LIMITS).retired,2);
    let again=split.grant_current(1,RETAINED);
    assert_eq!((again.used,again.retired,again.stop,again.reads),
        (1,0,stop,ReadWork{windows:1,attempts:1,bytes:0}));
    assert_eq!(split.state(),before);
}

#[test]
fn two_legal_same_extent_replies_expose_a_real_address_dependency() {
    const CODE:[u8;13]=[0x48,0x8b,0x05,6,0,0,0, // RAX = qword at PC+13
        0x48,0x8b,0x0c,0x04, // RCX = qword [RSP+RAX]
        0x0f,0x0b];
    let mut addresses=Vec::new();
    let stop=TaskStop::Outside{rip:PC+7,reason:OutsideCurrent::ReadNeedsReply{producer:PC,coefficient:1}};
    for input in [0u64,8] {
        let mut code=CODE.to_vec();
        code.extend_from_slice(&input.to_le_bytes()); // Only immutable data differs.
        let image=fixture(&code);
        assert_eq!(image.executable(PC,CODE.len()).unwrap().bytes(),CODE);
        let mut whole=owner(&image);
        let entry=whole.state();
        let s=entry.gpr[4];
        assert!(whole.memory().check(PC+13,8,Access::Read).is_ok());
        assert!(whole.memory().check(s,16,Access::Read).is_ok());
        assert!(whole.memory().check(s+input,8,Access::Read).is_ok());
        addresses.push((entry,s+input));
        let a=whole.grant_current(u64::MAX,LIMITS);
        assert_eq!((a.used,a.retired,a.stop,a.reads,a.work.wasm_calls),
            (1,1,stop.clone(),ReadWork{windows:1,attempts:1,bytes:8},1));
        assert_eq!((a.preparation.reads.unwrap().verified_windows,
            a.preparation.reads.unwrap().source_bytes,a.preparation.reads.unwrap().coefficient_terms),(1,7,16));
        assert_eq!(whole.state().gpr[0],input);
        let mut split=owner(&image);
        assert_eq!(split.grant_current(1,LIMITS).stop,TaskStop::Budget);
        let pending=split.grant_current(1,RETAINED);
        assert_eq!((pending.used,pending.retired,pending.stop,pending.reads,pending.preparation),
            (0,0,stop.clone(),ReadWork::default(),Preparation::default()));
        assert_eq!(split.state(),whole.state());
    }
    assert_eq!(addresses[0].0,addresses[1].0);
    assert_eq!(addresses[0].1+8,addresses[1].1);
}

#[test]
fn a_narrow_merge_is_not_an_address_dependency_or_a_scalar_detour() {
    let image=fixture(&[0x66,0x8b,0x04,0x24]); // MOV AX,[RSP]: partial merge.
    let mut t=owner(&image);
    let before=t.state();
    let observed=t.grant_current(1,LIMITS);
    assert_eq!((observed.used,observed.retired,observed.stop,observed.reads,observed.work.wasm_calls),
        (0,0,TaskStop::Outside{rip:PC,reason:OutsideCurrent::PrepareReads(WindowError::Effect{pc:PC})},
            ReadWork::default(),0));
    assert_eq!(t.state(),before);
}

#[test]
fn a_preparation_limit_is_not_a_smaller_unverified_read_plan() {
    let image=fixture(&[0x48,0x8b,0x04,0x24,0x48,0x8b,0x0c,0x24]);
    for (limits,error) in [
        (Limits{spans:1,terms:4096},WindowError::SpanLimit),
        (Limits{spans:64,terms:1},WindowError::TermLimit),
    ] {
        let mut t=owner(&image);
        let before=t.state();
        let observed=t.grant_current(u64::MAX,limits);
        assert_eq!((observed.used,observed.retired,observed.stop,observed.reads,observed.work.wasm_calls),
            (0,0,TaskStop::Outside{rip:PC,reason:OutsideCurrent::PrepareReads(error)},ReadWork::default(),0));
        let rejected=observed.preparation.reads.unwrap();
        assert_eq!((rejected.verified_windows,rejected.wasm_bytes),(0,0));
        assert_eq!(t.state(),before);
    }
}
