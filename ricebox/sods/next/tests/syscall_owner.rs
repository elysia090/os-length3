use std::num::NonZeroU64;

use sods_verifieder::{
    compiler::{compile,elf::Image,x86},
    execution::{
        initial_stack::{AuxInputs,Request},
        linux_thread::{SyscallError,TaskStop,ThreadState,Tid,UserTask},
        memory::Memory,
        x86::State,
    },
    verifieder::frontier,
};

mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const ENTRY:u64=0x401000;
const RAW:[u8;2]=[0x0f,0x05];
const STACK:u64=0x70000000;
const ARCH_SET_FS:u64=0x2468_acef_0000_1002;
const ARCH_PRCTL:u64=0x0135_79ab_0000_009e;

fn memory(image:&Image)->Memory<'_> {
    Memory::prepare(image,Request{stack:STACK..STACK+8192,argv:&[b"syscall"],environment:&[],
        executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}

fn checked(image:&Image,pc:u64)->frontier::Checked<'_> {
    let meaning=x86::meaning(&RAW,pc).unwrap();
    let artifact=compile(&x86::frontier_source(meaning).unwrap()).unwrap();
    frontier::verify(image,pc,RAW.len(),meaning,&artifact).unwrap()
}

fn initial(pc:u64,call:u64,args:[u64;6],flags:u64)->State {
    let mut gpr=std::array::from_fn(|i|0xf123_4567_89ab_cd00+i as u64);
    gpr[4]=STACK+1024;
    gpr[0]=call;
    for (reg,v) in [7,6,2,10,8,9].into_iter().zip(args) {gpr[reg]=v;}
    State{rip:pc,gpr,rflags:flags}
}

fn after(mut start:State,reply:i64)->State {
    start.rip+=2;
    start.gpr[0]=reply as u64;
    start.gpr[1]=start.rip;
    start.gpr[11]=start.rflags;
    start
}

#[test]
fn offer_captures_all_six_arguments_and_only_acknowledgment_publishes_state() {
    let image=fixture(&RAW);
    let effect=checked(&image,ENTRY);
    let args=[ARCH_SET_FS,0x5678_1234,0xffff_ffff_0000_0011,0x8000_0000_0000_0010,0x8765_0000_0000_0008,0x9999_0000_0000_0009];
    let start=initial(ENTRY,ARCH_PRCTL,args,0xad7);
    let mut a=UserTask::from_live(memory(&image),start.clone(),Tid::new(17).unwrap());
    let empty=a.grant_syscall(&effect,0).unwrap();
    assert_eq!((empty.used,empty.retired),(0,0));
    assert!(matches!(empty.stop,TaskStop::Budget));
    assert_eq!(a.state().exact(),Some(start.clone()));
    assert!(a.live_mut().is_some());
    let cut=a.grant_syscall(&effect,u64::MAX).unwrap();
    assert_eq!((cut.used,cut.retired),(1,0));
    let TaskStop::Offer(offer)=cut.stop else {panic!("missing offer");};
    assert_eq!((offer.number(),offer.arguments()),(158,args));
    assert_eq!(a.state().exact(),Some(start.clone()));
    assert_eq!(a.thread_state(),ThreadState::default());
    assert!(a.live_mut().is_none());
    for fund in [0,1,u64::MAX] {
        let paused=a.grant_syscall(&effect,fund).unwrap();
        assert_eq!((paused.used,paused.retired),(0,0));
        assert!(matches!(paused.stop,TaskStop::Awaiting));
    }

    // Even within the same verified image the second task is a distinct owner.
    let mut b=UserTask::from_live(memory(&image),start.clone(),Tid::new(18).unwrap());
    let TaskStop::Offer(foreign)=b.grant_syscall(&effect,1).unwrap().stop else {panic!("missing foreign offer");};
    assert!(a.ack_syscall(&foreign).is_err());
    assert!(b.ack_syscall(&offer).is_err());
    assert_eq!(a.state().exact(),Some(start.clone()));
    assert_eq!(b.state().exact(),Some(start.clone()));
    let ack=a.ack_syscall(&offer).unwrap();
    assert_eq!((ack.used,ack.retired,ack.reply().unwrap(),ack.thread),
        (0,1,0,ThreadState{fs_base:args[1],clear_child_tid:0}));
    assert_eq!(a.state().exact(),Some(after(start.clone(),0)));
    assert_eq!(a.thread_state(),ack.thread);
    assert!(a.live_mut().is_some());
    assert!(a.ack_syscall(&offer).is_err());
    assert_eq!(a.state().exact(),Some(after(start,0)));
    assert_eq!(b.ack_syscall(&foreign).unwrap().retired,1);
}

#[test]
fn out_of_scope_offer_is_not_host_dispatched_and_stays_pending() {
    let image=fixture(&RAW);let foreign=fixture(&RAW);let effect=checked(&image,ENTRY);
    let args=[1,STACK,8,0,0,0];
    let start=initial(ENTRY,0xabad_1234_0000_0001,args,0x202);
    let mut other=UserTask::from_live(memory(&foreign),start.clone(),Tid::new(11).unwrap());
    assert!(other.grant_syscall(&effect,1).is_err());
    assert_eq!(other.state().exact(),Some(start.clone()));
    let mut task=UserTask::from_live(memory(&image),start.clone(),Tid::new(11).unwrap());
    let TaskStop::Offer(offer)=task.grant_syscall(&effect,1).unwrap().stop else {panic!("missing offer");};
    let before=task.memory().read::<8>(STACK).unwrap();
    assert_eq!((offer.number(),offer.arguments()),(1,args));
    for _ in 0..2 {
        assert_eq!(task.ack_syscall(&offer),Err(SyscallError::NoProcess));
        assert_eq!(task.state().exact(),Some(start.clone()));
        assert_eq!(task.thread_state(),ThreadState::default());
        assert_eq!(task.memory().read::<8>(STACK).unwrap(),before);
        assert!(task.live_mut().is_none());
        let next=task.grant_syscall(&effect,1).unwrap();
        assert_eq!((next.used,next.retired),(0,0));
        assert!(matches!(next.stop,TaskStop::Awaiting));
    }
}

#[test]
fn signed_return_and_clear_tid_pointer_do_not_touch_guest_memory() {
    let image=fixture(&RAW);let effect=checked(&image,ENTRY);
    for (call,args,reply,thread) in [
        (ARCH_PRCTL,[ARCH_SET_FS,u64::MAX,0,0,0,0],-1,ThreadState::default()),
        (0x7135_79ab_0000_00da,[u64::MAX,0,0,0,0,0],23,ThreadState{fs_base:0,clear_child_tid:u64::MAX}),
    ] {
        let before=initial(ENTRY,call,args,0x257);
        let mut task=UserTask::from_live(memory(&image),before.clone(),Tid::new(23).unwrap());
        let TaskStop::Offer(offer)=task.grant_syscall(&effect,1).unwrap().stop else {panic!("missing offer");};
        let ack=task.ack_syscall(&offer).unwrap();
        assert_eq!((ack.used,ack.retired,ack.reply().unwrap(),ack.thread),(0,1,reply,thread));
        assert_eq!(task.state().exact(),Some(after(before,reply)));
    }
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn native_standalone_arch_set_fs_matches_authenticated_reply_and_syscall_registers() {
    use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Scratch(PathBuf);
    impl Drop for Scratch {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    let tmp=Scratch(std::env::temp_dir().join(format!("sods-native-syscall-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&tmp.0).unwrap();
    fs::write(tmp.0.join("native.S"),r#"
.text
.global _start
_start:
    lea tls(%rip),%rsi
    movabs $0x013579ab0000009e,%rax
    movabs $0x2468acef00001002,%rdi
    push $0xad7
    popfq
    pushfq
    popq words(%rip)
site:
    syscall
after_site:
    movq %rax,words+8(%rip)
    movq %rcx,words+16(%rip)
    movq %r11,words+24(%rip)
    pushfq
    popq words+32(%rip)
    movq %fs:0,%r8
    movq %r8,words+40(%rip)
    mov $1,%eax
    mov $1,%edi
    lea words(%rip),%rsi
    mov $48,%edx
    syscall
    mov $60,%eax
    mov $37,%edi
    syscall
.section .note.GNU-stack,"",@progbits
.data
.balign 8
tls: .quad 0x12345678abcd1234
words: .skip 48
"#).unwrap();
    let command=|tool,args:&[&str]| {
        let out=Command::new(tool).args(args).current_dir(&tmp.0).output().unwrap();
        assert!(out.status.success(),"{tool}: {}",String::from_utf8_lossy(&out.stderr));
        out.stdout
    };
    command("as",&["--64","-o","native.o","native.S"]);
    command("ld",&["-m","elf_x86_64","-static","--build-id=none","-o","native","native.o"]);
    let symbols=String::from_utf8(command("nm",&["-n","native"])).unwrap();
    let symbol=|wanted| {
        let address=symbols.lines().find_map(|line| {
            let mut pieces=line.split_whitespace();
            let value=pieces.next()?;
            pieces.next()?;
            (pieces.next()?==wanted).then_some(value)
        }).unwrap();
        u64::from_str_radix(address,16).unwrap()
    };
    let output=Command::new(tmp.0.join("native")).output().unwrap();
    assert_eq!(output.status.code(),Some(37));
    assert!(output.stderr.is_empty());
    let observed:Vec<_>=output.stdout.chunks_exact(8).map(|b|u64::from_le_bytes(b.try_into().unwrap())).collect();
    assert_eq!(observed.len(),6);
    assert_eq!(observed[5],0x12345678abcd1234);

    // Check the raw 0f 05 in that very ELF at its true prestate and successor.
    let image=Image::parse(fs::read(tmp.0.join("native")).unwrap()).unwrap();
    let effect=checked(&image,symbol("site"));
    let start=initial(symbol("site"),ARCH_PRCTL,[ARCH_SET_FS,symbol("tls"),0,0,0,0],observed[0]);
    let mut task=UserTask::from_live(memory(&image),start.clone(),Tid::new(91).unwrap());
    let TaskStop::Offer(offer)=task.grant_syscall(&effect,1).unwrap().stop else {panic!("missing offer");};
    assert_eq!(task.state().exact(),Some(start.clone()));
    let ack=task.ack_syscall(&offer).unwrap();
    assert_eq!(ack.reply().unwrap(),observed[1] as i64);
    let result=task.state().exact().unwrap();
    assert_eq!((result.gpr[0],result.gpr[1],result.gpr[11],result.rflags),
        (observed[1],observed[2],observed[3],observed[4]));
    assert_eq!(result.rip,symbol("after_site"));
    assert_eq!(task.thread_state().fs_base,symbol("tls"));
}
