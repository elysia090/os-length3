//! Same-snapshot alias evidence connects to the ordinary current-RIP owner.
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::Image,x86::{read_window,word_cut::{self,Limits}}},
    execution::{initial_stack::{AuxInputs,Request},
        linux_thread::{OutsideCurrent,Preparation,ReadWork,TaskStop,Tid,UserTask},
        memory::{Access,Fault,FaultCause}},
    verifieder,
};
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const PC:u64=0x401000;
const STACK:u64=0x7000_0000;
const TOP:u64=STACK+8192;
const LIMITS:Limits=Limits{spans:160,terms:20000};
const RETAINED:Limits=Limits{spans:0,terms:0};

fn owner(image:&Image)->UserTask<'_> {
    UserTask::prepare(image,Request{stack:STACK..TOP,argv:&[b"alias"],environment:&[],
        executable_name:b"/alias",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},
        Tid::new(1).unwrap(),2,0).unwrap()
}

// Same computed key although the second address uses an affine register form.
const FIRST:[u8;4]=[0x48,0x8b,0x04,0x24]; // RAX = [RSP]
const PURE:[u8;4]=[0x48,0x8d,0x5c,0x24]; // LEA RBX,[RSP+disp8], followed by -8.
const EQUAL:[u8;4]=[0x48,0x8b,0x53,0x08]; // RDX = [RBX+8]
const SUB:[u8;3]=[0x48,0x29,0xd0]; // RAX -= RDX
const THIRD:[u8;4]=[0x48,0x8b,0x0c,0x04]; // RCX = [RSP+RAX]

fn pair(second:&[u8]) -> Vec<u8> {
    [&FIRST[..],&PURE[..],&[0xf8],second,&SUB].concat()
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn strip_elf_alias_cancellation_is_one_checked_window_for_every_split() {
    use sods_verifieder::execution::linux_thread::Completion;
    use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Scratch(PathBuf);
    impl Drop for Scratch {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    let s=Scratch(std::env::temp_dir().join(format!("sods-owned-alias-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&s.0).unwrap();
    fs::write(s.0.join("start.s"),r#"
.text
.global _start
_start:
    mov sample(%rip),%rax
    lea sample-8(%rip),%rbx
    mov 8(%rbx),%rdx
    sub %rdx,%rax
    lea status(%rip),%rdi
    mov (%rdi,%rax),%rdi
    mov $60,%eax
    syscall
    ud2
.section .rodata
sample: .quad 0x8855aa0000123456
status: .quad 37
.section .note.GNU-stack,"",@progbits
"#).unwrap();
    let tool=|name,args:&[&str]| {
        let out=Command::new(name).current_dir(&s.0).args(args).output().unwrap();
        assert!(out.status.success(),"{name}: {}",String::from_utf8_lossy(&out.stderr));
    };
    tool("as",&["--64","-o","start.o","start.s"]);
    tool("ld",&["-m","elf_x86_64","-static","--build-id=none","--strip-all","-o","start","start.o"]);
    let path=s.0.join("start");
    let native=Command::new(&path).env_clear().output().unwrap();
    assert_eq!((native.status.code(),native.stdout.len(),native.stderr.len()),(Some(37),0,0));
    let image=Image::parse(fs::read(path).unwrap()).unwrap();
    let mut t=owner(&image);
    let root=t.state().rip;
    let native_covered=t.grant_current(7,LIMITS);
    let target=t.state();
    assert_eq!((native_covered.used,native_covered.retired,native_covered.work.wasm_calls,native_covered.reads),
        (7,7,1,ReadWork{windows:1,attempts:3,bytes:24}));
    let prepared=native_covered.preparation.reads.unwrap();
    assert_eq!((prepared.verified_windows,prepared.rooted_windows,prepared.key_lookups),(1,1,3));
    assert_eq!((target.gpr[0],target.gpr[7]),(60,37));
    println!("alias ordinary ELF: {prepared:?}; prep={:?}; reads={:?}; Wasm={}",
        native_covered.preparation, native_covered.reads, native_covered.work.wasm_calls);

    let n=(target.rip-root) as usize;
    let bytes=image.executable(root,n).unwrap();
    let candidate=read_window::compile(bytes.bytes(),root).unwrap();
    // The public arbitrary-entry checker does not mint an alias seal.
    assert!(matches!(verifieder::read_window::verify(&image,root,n,&candidate),
        Err(verifieder::read_window::Verification::DependsOnEarlierInput{..})));
    for first in 0..=7 {
        let mut split=owner(&image);
        let idle=split.grant_current(0,RETAINED);
        assert_eq!((idle.used,idle.retired,idle.preparation,idle.reads),
            (0,0,Preparation::default(),ReadWork::default()));
        let a=split.grant_current(first,LIMITS);
        if first==1 {assert_eq!(split.state().gpr[0],0x8855aa0000123456);}
        let b=split.grant_current(7-first,if first==0 {LIMITS} else {RETAINED});
        if first>0 {assert_eq!(b.preparation,Preparation::default());}
        assert_eq!((a.used+b.used,a.retired+b.retired,a.reads.attempts+b.reads.attempts,
            a.reads.bytes+b.reads.bytes),(7,7,3,24));
        assert_eq!(split.state(),target);
        let offered=split.grant_current(1,LIMITS);
        let TaskStop::Offer(exit)=offered.stop else {panic!("real exit boundary")};
        assert_eq!((offered.used,offered.retired,exit.number(),exit.arguments()[0]),(1,0,60,37));
        assert_eq!(split.ack_syscall(&exit).unwrap().completion,Completion::Exit{status:37});
    }
}

#[test]
fn equal_width_and_full_row_are_both_required_for_this_certificate() {
    for second in [
        &[0x8b,0x53,0x08][..], // same start, dword value
        &[0x48,0x8b,0x53,0x10][..], // same width, distinct start
    ] {
        let mut code=pair(second);
        let stop=PC+code.len() as u64;
        code.extend_from_slice(&THIRD);
        code.extend_from_slice(&[0x0f,0x0b]);
        let image=fixture(&code);
        let mut t=owner(&image);
        let cut=t.grant_current(u64::MAX,LIMITS);
        let why=TaskStop::Outside{rip:stop,reason:OutsideCurrent::ReadNeedsReply{producer:PC,coefficient:1}};
        let bytes=if second.len()==3 {12} else {16};
        assert_eq!((cut.used,cut.retired,cut.stop,cut.reads),(4,4,why.clone(),
            ReadWork{windows:1,attempts:2,bytes}));
        let p=cut.preparation.reads.unwrap();
        assert_eq!((p.verified_windows,p.rooted_windows,p.key_lookups),(1,0,2));
        let reference=t.state();
        assert_eq!((reference.rip,reference.gpr[1]),(stop,0));
        for first in 0..=4 {
            let mut split=owner(&image);
            let a=split.grant_current(first,LIMITS);
            let b=split.grant_current(u64::MAX,if first==0 {LIMITS} else {RETAINED});
            assert_eq!((a.used+b.used,a.retired+b.retired,a.reads.attempts+b.reads.attempts,
                a.reads.bytes+b.reads.bytes,b.stop),(4,4,2,bytes,why.clone()));
            assert_eq!(a.preparation.reads.or(b.preparation.reads),Some(p));
            if first>0 {assert_eq!(b.preparation,Preparation::default());}
            assert_eq!(split.state(),reference);
        }
    }
}

#[test]
fn alias_does_not_remove_the_first_denial_or_sample_beyond_it() {
    let mut code=pair(&EQUAL);
    code.extend_from_slice(&[0x49,0xb8]); // R8 = first of last 4 mapped stack bytes.
    code.extend_from_slice(&(TOP-4).to_le_bytes());
    let deny=PC+code.len() as u64;
    code.extend_from_slice(&[0x49,0x8b,0x0c,0x00]); // RCX = [R8+RAX], exact first denial
    code.extend_from_slice(&[0x48,0x8b,0x34,0x24]); // never read into RSI
    let image=fixture(&code);
    let stop=TaskStop::Memory{rip:deny,fault:Fault{address:TOP,access:Access::Read,cause:FaultCause::Unmapped}};
    for first in 0..=5 {
        let mut t=owner(&image);
        let a=t.grant_current(first,LIMITS);
        let b=t.grant_current(u64::MAX,if first==0 {LIMITS} else {RETAINED});
        assert_eq!((a.used+b.used,a.retired+b.retired,a.reads.attempts+b.reads.attempts,
            a.reads.bytes+b.reads.bytes,b.stop),(6,5,3,16,stop.clone()));
        let p=a.preparation.reads.or(b.preparation.reads).unwrap();
        assert_eq!((p.verified_windows,p.rooted_windows,p.key_lookups),(1,1,4));
        let before=t.state();
        assert_eq!((before.rip,before.gpr[0],before.gpr[1],before.gpr[6],t.memory().dirty_pages()),
            (deny,0,0,0,0));
        let retry=t.grant_current(1,RETAINED);
        assert_eq!((retry.used,retry.retired,retry.stop,retry.reads,retry.work.wasm_calls,retry.preparation),
            (1,0,stop.clone(),ReadWork{windows:1,attempts:1,bytes:0},0,Preparation::default()));
        assert_eq!(t.state(),before);
    }
}

#[test]
fn limits_preserve_the_free_prefix_and_other_publication_breaks_the_seal() {
    let mut code=pair(&EQUAL);
    let end=PC+code.len() as u64;
    code.extend_from_slice(&THIRD);
    let image=fixture(&code);
    let mut limited=owner(&image);
    let cap=limited.grant_current(u64::MAX,Limits{spans:8,terms:20000});
    assert_eq!((cap.used,cap.retired,cap.reads,limited.state().rip),
        (4,4,ReadWork{windows:1,attempts:2,bytes:16},end));
    assert!(matches!(cap.stop,TaskStop::Outside{rip,reason:OutsideCurrent::ReadNeedsReply{..}} if rip==end));
    assert_eq!(cap.preparation.reads.unwrap().rooted_windows,0);

    let pc=PC+FIRST.len() as u64;
    let n=PURE.len()+1;
    let code=image.executable(pc,n).unwrap();
    let bytes=word_cut::compile(code.bytes(),pc,LIMITS).unwrap();
    let explicit=verifieder::word_cut::verify(&image,pc,n,&bytes,LIMITS).unwrap();
    for pay in [0,1] {
        let mut t=owner(&image);
        let a=t.grant_current(1,LIMITS);
        assert_eq!(a.preparation.reads.unwrap().rooted_windows,1);
        assert_eq!(t.grant_words(&explicit,pay).unwrap().retired,pay);
        let b=t.grant_current(4-pay,RETAINED);
        if pay==0 {
            assert_eq!((b.used,b.retired,b.reads.attempts,b.preparation,t.state().gpr[1]),
                (4,4,2,Preparation::default(),1));
        } else {
            assert!(matches!(b.stop,
                TaskStop::Outside{reason:OutsideCurrent::PrepareReads(read_window::WindowError::SpanLimit),..}));
            assert_eq!((b.used,b.retired,b.reads.attempts,b.work.wasm_calls),(0,0,0,0));
        }
    }
}

#[test]
fn interior_addresses_reuse_the_original_basis_not_the_live_stack_pointer() {
    let image=fixture(&[
        0x48,0x8b,0x04,0x24,        // RAX = [RSP]
        0x48,0x8d,0x64,0x24,0x08,   // RSP += 8
        0x48,0x8b,0x54,0x24,0xf8,   // RDX = [RSP-8]
        0x48,0x29,0xd0,             // RAX -= RDX
        0x48,0x8b,0x4c,0x04,0xf8,   // RCX = [RSP+RAX-8]
    ]);
    let mut t=owner(&image);
    let old=t.state().gpr[4];
    assert_eq!(t.memory().read::<8>(old).unwrap(),1u64.to_le_bytes());
    assert_ne!(t.memory().read::<8>(old+8).unwrap(),1u64.to_le_bytes());
    let a=t.grant_current(2,LIMITS);
    assert_eq!((a.used,a.retired,t.state().gpr[0],t.state().gpr[4]),(2,2,1,old+8));
    assert_eq!(a.preparation.reads.unwrap().rooted_windows,1);
    let b=t.grant_current(3,RETAINED);
    assert_eq!((b.used,b.retired,b.reads.attempts,b.preparation),(3,3,2,Preparation::default()));
    assert_eq!((t.state().gpr[0],t.state().gpr[1],t.state().gpr[2],t.state().gpr[4]),(0,1,1,old+8));
    let mut whole=owner(&image);
    let c=whole.grant_current(5,LIMITS);
    assert_eq!((c.used,c.retired,c.reads.attempts,c.work.wasm_calls),(5,5,3,1));
    assert_eq!(whole.state(),t.state());
}
