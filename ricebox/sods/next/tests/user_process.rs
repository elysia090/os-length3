use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{compile,elf::Image,x86},
    execution::{
        initial_stack::{AuxInputs,Request,StackError},
        linux_thread::{Completion,StartError,Stream,SyscallError,SyscallStop,Tid,UserTask},
        memory::{Access,Fault,FaultCause,MapError},
    },
    verifieder::frontier,
};
#[cfg(all(target_arch="x86_64",target_os="linux"))]
use sods_verifieder::{
    compiler::x86::word_cut::Limits,
    execution::{initial_stack,x86::{Boundary,FrontierGrantError,WordBindError,XmmBank}},
    verifieder::word_cut,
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

#[cfg(all(target_arch="x86_64",target_os="linux"))]
fn quiet(image:&Image,start:u64,end:u64)->word_cut::Checked<'_> {
    let n=(end-start) as usize;
    let bytes=image.executable(start,n).unwrap();
    // All declared quiet slices in this exact fixture are <= four cells;
    // the existing word verifier covers every contiguous interval in it.
    let limits=Limits{spans:4*5/2,terms:256};
    let candidate=x86::word_cut::compile(bytes.bytes(),start,limits).unwrap();
    word_cut::verify(image,start,n,&candidate,limits).unwrap()
}

fn syscall(image:&Image,pc:u64)->frontier::Checked<'_> {
    let bytes=image.executable(pc,2).unwrap();
    let meaning=x86::meaning(bytes.bytes(),pc).unwrap();
    let candidate=compile(&x86::frontier_source(meaning).unwrap()).unwrap();
    frontier::verify(image,pc,bytes.bytes().len(),meaning,&candidate).unwrap()
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn ordinary_elf_uses_only_owned_checked_cuts_through_stdout_stderr_and_exit() {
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
        tool("ld",&["-m","elf_x86_64","-static","--build-id=none","-o","start","start.o"]);
        let symbols=String::from_utf8(tool("nm",&["-n","start"])).unwrap();
        let sym=|name| symbols.lines().find_map(|line|{
            let mut words=line.split_whitespace();
            let address=words.next()?;
            (words.last()==Some(name)).then(||u64::from_str_radix(address,16).unwrap())
        }).unwrap();
        // The native process supplies only the independent oracle. The
        // following owner takes the identical ELF bytes, starting at entry.
        let native=Command::new(scratch.0.join("start")).output().unwrap();
        assert_eq!((&*native.stdout,&*native.stderr,native.status.code()),(OUT,ERR,Some(37)));
        let image=Image::parse(fs::read(scratch.0.join("start")).unwrap()).unwrap();
        assert_eq!(image.entry(),sym("_start"));
        let capacity=OUT.len()+ERR.len();
        let one=quiet(&image,image.entry(),sym("sys_out"));
        let two=quiet(&image,sym("after_out"),sym("sys_err"));
        let three=quiet(&image,sym("after_err"),sym("sys_exit"));
        for first_fuel in 1..=4 {
            let mut guest=task(&image,capacity);
            let start=guest.state().clone();
            assert_eq!(start,initial_stack::prepare(&image,request()).unwrap().state());
            assert_eq!(guest.memory().read::<8>(start.gpr[4]).unwrap(),1u64.to_le_bytes());
            let (mut used,mut retired)=(0,0);
            let mut events=Vec::new();
            let mut ended=false;
            for (word,n,service,expect) in [
                (&one,4,"sys_out",1), (&two,4,"sys_err",1), (&three,2,"sys_exit",nr),
            ] {
                let prior=guest.state().clone();
                let zero=guest.grant_words(word,0).unwrap();
                assert_eq!((zero.used,zero.retired,zero.boundary),(0,0,Boundary::Budget));
                assert_eq!(guest.state(),&prior);
                let funding=first_fuel.min(n);
                let initial=guest.grant_words(word,funding).unwrap();
                assert_eq!((initial.used,initial.retired,initial.work.wasm_calls),(funding,funding,1));
                used+=initial.used;retired+=initial.retired;
                if funding<n {
                    assert_eq!(initial.boundary,Boundary::Budget);
                    let tail=guest.grant_words(word,u64::MAX).unwrap();
                    assert_eq!((tail.used,tail.retired,tail.boundary),(n-funding,n-funding,Boundary::ScopeEnd));
                    used+=tail.used;retired+=tail.retired;
                } else { assert_eq!(initial.boundary,Boundary::ScopeEnd); }
                let snap=guest.state().clone();
                assert_eq!(snap.rip,sym(service));
                let syscall=syscall(&image,snap.rip);
                let empty=guest.grant_syscall(&syscall,0).unwrap();
                assert_eq!((empty.used,empty.retired,empty.stop),(0,0,SyscallStop::Budget));
                let paid=guest.grant_syscall(&syscall,1).unwrap();
                assert_eq!((paid.used,paid.retired),(1,0));
                used+=paid.used;
                let SyscallStop::Offer(offer)=paid.stop else {panic!("expected paid offer")};
                assert_eq!(offer.number(),expect);
                assert_eq!(guest.state(),&snap);
                assert!(guest.live_mut().is_none());
                let result=guest.ack_syscall(&offer).unwrap();
                assert_eq!((result.used,result.retired),(0,1));
                retired+=result.retired;
                match result.completion {
                    Completion::Output{stream,bytes}=>{
                        assert_eq!(expect,1);
                        let mut next=snap;
                        next.rip+=2;
                        next.gpr[0]=bytes.len() as u64;
                        next.gpr[1]=next.rip;
                        next.gpr[11]=next.rflags;
                        assert_eq!(guest.state(),&next);
                        assert_eq!(guest.ack_syscall(&offer),Err(SyscallError::Ticket));
                        events.push((stream,bytes));
                    }
                    Completion::Exit{status}=>{
                        assert_eq!(expect,nr);
                        assert_eq!(result.reply(),None);
                        assert_eq!(u32::from(status),native.status.code().unwrap() as u32);
                        // No x86 continuation commits past the final SYSCALL.
                        assert_eq!(guest.state(),&snap);
                        let stale=guest.grant_syscall(&syscall,u64::MAX).unwrap();
                        assert_eq!((stale.used,stale.retired,stale.stop),(0,0,SyscallStop::Exited{status}));
                        assert_eq!(guest.ack_syscall(&offer),Err(SyscallError::Exited{status}));
                        assert_eq!(guest.grant_words(word,1),Err(WordBindError::TaskExited{status}));
                        assert_eq!(guest.grant_frontier(&syscall,1),Err(FrontierGrantError::TaskExited{status}));
                        assert!(!guest.attach_xmm(XmmBank::unobserved()));
                        assert!(guest.live_mut().is_none());
                        ended=true;
                    }
                    other=>panic!("unexpected service {other:?}"),
                }
            }
            assert!(ended);
            assert_eq!((used,retired),(13,13));
            assert_eq!(events,[(Stream::Stdout,native.stdout.clone()),(Stream::Stderr,native.stderr.clone())]);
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
        let SyscallStop::Offer(offer)=owner.grant_syscall(&boundary,1).unwrap().stop else {panic!("offer")};
        for _ in 0..2 {
            assert_eq!(owner.ack_syscall(&offer),Err(expected));
            assert_eq!((owner.state(),owner.thread_state()),(&old,tid));
            assert_eq!(owner.memory().read::<1>(TOP-1).unwrap(),[0x7e]);
            assert!(owner.live_mut().is_none());
            let still=owner.grant_syscall(&boundary,u64::MAX).unwrap();
            assert_eq!((still.used,still.retired,still.stop),(0,0,SyscallStop::Awaiting));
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
    let SyscallStop::Offer(first)=left.grant_syscall(&initial,1).unwrap().stop else {panic!("offer")};
    let SyscallStop::Offer(other)=right.grant_syscall(&initial,1).unwrap().stop else {panic!("offer")};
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
    let SyscallStop::Offer(again)=left.grant_syscall(&second,1).unwrap().stop else {panic!("offer")};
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
    let SyscallStop::Offer(register)=owner.grant_syscall(&first,1).unwrap().stop else {panic!("offer")};
    assert_eq!(owner.ack_syscall(&register).unwrap().reply(),Some(i64::from(TID)));
    set_call(&mut owner,60,37,0,0);
    let before=owner.state().clone();
    let SyscallStop::Offer(exit)=owner.grant_syscall(&second,1).unwrap().stop else {panic!("offer")};
    assert_eq!(owner.ack_syscall(&exit),Err(SyscallError::ExitRequiresClearTid{address:STACK+16}));
    assert_eq!(owner.state(),&before);
    assert_eq!(owner.thread_state().clear_child_tid,STACK+16);
    assert!(owner.live_mut().is_none());
}
