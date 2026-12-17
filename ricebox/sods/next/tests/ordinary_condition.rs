//! Pure conditional successors through the single ordinary UserTask owner.
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::Image,x86::word_cut::Limits},
    execution::{initial_stack::{AuxInputs,Request},
        linux_thread::{OutsideCurrent,Preparation,TaskStop,Tid,UserTask}},
};
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const AF:u64=1<<4;
const PC:u64=0x401000;
const LIMITS:Limits=Limits{spans:64,terms:4096};

fn owner(image:&Image)->UserTask<'_> {
    UserTask::prepare(image,Request{stack:0x7000_0000..0x7000_2000,argv:&[b"branch"],environment:&[],
        executable_name:b"/branch",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},
        Tid::new(1).unwrap(),1,0).unwrap()
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn pure_conditions_choose_only_their_funded_successor_on_ordinary_elf() {
    use sods_verifieder::execution::linux_thread::Completion;
    use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Scratch(PathBuf);
    impl Drop for Scratch {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    let d=Scratch(std::env::temp_dir().join(format!("sods-pure-conditional-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&d.0).unwrap();
    fs::write(d.0.join("start.s"),r#"
.text
.global _start
_start:
    xor %eax,%eax
    jne other
    je chosen
other:
    ud2
chosen:
    add $1,%rax
    mov $37,%edi
    mov $60,%eax
    syscall
    ud2
.section .note.GNU-stack,"",@progbits
"#).unwrap();
    let tool=|name,args:&[&str]| {
        let out=Command::new(name).current_dir(&d.0).args(args).output().unwrap();
        assert!(out.status.success(),"{name}: {}",String::from_utf8_lossy(&out.stderr));
    };
    tool("as",&["--64","-o","start.o","start.s"]);
    tool("ld",&["-m","elf_x86_64","-static","--build-id=none","--strip-all","-o","start","start.o"]);
    let path=d.0.join("start");
    let native=Command::new(&path).env_clear().output().unwrap();
    assert_eq!((native.status.code(),native.stdout.len(),native.stderr.len()),(Some(37),0,0));
    let image=Image::parse(fs::read(path).unwrap()).unwrap();
    let mut whole=owner(&image);
    let entry=whole.state().rip;
    let complete=whole.grant_current(7,LIMITS);
    let reference=whole.state();
    assert_eq!((complete.used,complete.retired,complete.preparation.direct.unwrap().source_bytes),
        (7,6,4)); // two checked, distinct control sites in a single grant
    println!("ordinary branch chart: used={} retired={} checked_control={:?} all_kernel_calls={}",
        complete.used,complete.retired,complete.preparation.direct,complete.work.wasm_calls);
    let TaskStop::Offer(exit)=complete.stop else {panic!("only the exit is an offer")};
    assert_eq!((exit.number(),exit.arguments()[0]),(60,37));
    assert_eq!(whole.ack_syscall(&exit).unwrap().completion,Completion::Exit{status:37});
    for first in 0..=6 {
        let mut t=owner(&image);
        let idle=t.grant_current(0,Limits{spans:0,terms:0});
        assert_eq!((idle.used,idle.retired,idle.preparation),(0,0,Preparation::default()));
        let a=t.grant_current(first,LIMITS);
        assert_eq!((a.used,a.retired,a.stop),(first,first,TaskStop::Budget));
        if let Some(offset)=match first {1=>Some(2),2=>Some(4),3=>Some(8),_=>None} {
            assert_eq!((t.state().rip,t.state().rflags.read(AF)),(entry+offset,None));
        }
        let b=t.grant_current(7-first,LIMITS);
        let TaskStop::Offer(exit)=b.stop else {panic!("unexpected boundary")};
        assert_eq!((a.used+b.used,a.retired+b.retired,exit.arguments()[0]),(7,6,37));
        assert_eq!(t.state(),reference);
        assert_eq!(t.ack_syscall(&exit).unwrap().completion,Completion::Exit{status:37});
    }
}

#[test]
fn successor_authority_is_never_demanded_for_an_unselected_or_unfunded_arm() {
    for taken in [false,true] {
        let mut code=vec![0x31,0xc0,0x0f,if taken {0x84} else {0x85}];
        code.extend_from_slice(&4096i32.to_le_bytes());
        code.push(0x90);
        let img=fixture(&code);
        let mut t=owner(&img);
        let a=t.grant_current(2,LIMITS);
        let to=PC+8+if taken {4096} else {0};
        assert_eq!((a.used,a.retired,a.stop,t.state().rip),(2,2,TaskStop::Budget,to));
        assert_eq!(a.preparation.scanned_bytes,8);
        assert_eq!(t.state().rflags.read(AF),None);
        let b=t.grant_current(1,LIMITS);
        if taken {
            assert!(matches!(b.stop,TaskStop::Outside{rip,reason:OutsideCurrent::Code(_)} if rip==to));
            assert_eq!((b.used,b.retired,b.work.wasm_calls,t.state().rip),(0,0,0,to));
        } else {
            assert_eq!((b.used,b.retired,b.stop,t.state().rip),(1,1,TaskStop::Budget,to+1));
        }
    }
}

#[test]
fn same_pc_does_not_require_a_branch_choice_and_recurrence_refuses_before_retry() {
    let no_choice=fixture(&[0x90,0x74,0]);
    let mut t=owner(&no_choice);
    let one=t.grant_current(2,LIMITS);
    assert_eq!((one.used,one.retired,one.stop,t.state().rip),(2,2,TaskStop::Budget,PC+3));

    let recurring=fixture(&[0x31,0xc0,0x74,0xfe]);
    let must_stop=TaskStop::Outside{rip:PC+2,reason:OutsideCurrent::RecurringConditional};
    let mut t=owner(&recurring);
    let whole=t.grant_current(u64::MAX,LIMITS);
    assert_eq!((whole.used,whole.retired,whole.stop),(2,2,must_stop.clone()));
    assert_eq!(t.state().rip,PC+2);
    let retry=t.grant_current(1,LIMITS);
    assert_eq!((retry.used,retry.retired,retry.stop,retry.work.wasm_calls,retry.preparation),
        (0,0,must_stop.clone(),0,Preparation::default()));
    let mut split=owner(&recurring);
    assert_eq!(split.grant_current(2,LIMITS).retired,2);
    let tail=split.grant_current(1,LIMITS);
    assert_eq!((tail.used,tail.retired,tail.stop,tail.work.wasm_calls),(0,0,must_stop,0));
    assert_eq!(split.state(),t.state());
}

#[test]
fn independently_published_control_invalidates_even_at_the_same_rip() {
    use sods_verifieder::{
        compiler::{self,x86},
        execution::x86::FrontierStop,
        verifieder,
    };
    let image=fixture(&[0x31,0xc0,0x74,0xfe]); // XOR, then JZ to its own site.
    let pc=PC+2;
    let code=image.executable(pc,2).unwrap();
    let m=x86::meaning(code.bytes(),pc).unwrap();
    let artifact=compiler::compile(&x86::frontier_source(m).unwrap()).unwrap();
    let permit=verifieder::frontier::verify(&image,pc,2,m,&artifact).unwrap();
    for pay in [0,1] {
        let mut t=owner(&image);
        assert_eq!(t.grant_current(1,LIMITS).retired,1);
        let before=t.state();
        let external=t.grant_frontier(&permit,pay).unwrap();
        assert_eq!((external.used,external.retired),(pay,pay));
        assert_eq!(external.stop,if pay==0 {FrontierStop::Budget} else {FrontierStop::Continue});
        assert_eq!(t.state(),before); // even RIP, flag facts and data are unchanged
        let next=t.grant_current(1,LIMITS);
        assert_eq!((next.used,next.retired,t.state().rip),(1,1,pc));
        assert_eq!(next.preparation.scanned_bytes,if pay==0 {0} else {2});
    }
}
