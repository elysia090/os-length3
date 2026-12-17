//! Tiny ordinary ELF proofs with no pin, old runner, or injected owner state.
use std::num::NonZeroU64;
use sods_verifieder::{compiler::{elf::Image,x86::word_cut::Limits},
    execution::{initial_stack::{AuxInputs,Request},
        linux_thread::{OutsideCurrent,Preparation,TaskStop,Tid,UserTask}}};
#[cfg(all(target_arch="x86_64",target_os="linux"))]
use sods_verifieder::execution::linux_thread::Completion;
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const PC:u64=0x401000;
const LIMITS:Limits=Limits{spans:64,terms:4096};
const STATUS:u64=0x8d5;

fn owner(image:&Image)->UserTask<'_> {
    UserTask::prepare(image,Request{stack:0x7000_0000..0x7000_2000,argv:&[b"rank"],environment:&[],
        executable_name:b"/rank",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},
        Tid::new(1).unwrap(),1,0).unwrap()
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
fn assemble(source:&str,native:bool)->(Image,Option<std::process::Output>) {
    use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Temp(PathBuf);
    impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    let scratch=Temp(std::env::temp_dir().join(format!("sods-ordinary-ranked-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&scratch.0).unwrap();
    fs::write(scratch.0.join("source.s"),source).unwrap();
    let tool=|name,args:&[&str]| {
        let output=Command::new(name).current_dir(&scratch.0).args(args).output().unwrap();
        assert!(output.status.success(),"{name}: {}",String::from_utf8_lossy(&output.stderr));
    };
    tool("as",&["--64","-o","source.o","source.s"]);
    tool("ld",&["-m","elf_x86_64","-static","--build-id=none","--strip-all","-o","source","source.o"]);
    let path=scratch.0.join("source");
    let reference=native.then(||Command::new(&path).env_clear().output().unwrap());
    (Image::parse(fs::read(path).unwrap()).unwrap(),reference)
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
fn square(m:u64,native:bool)->(Image,Option<std::process::Output>) {
    assemble(&format!(r#"
.text
.global _start
_start:
    mov $-1,%rdx
    mov $0,%rax
    movabs ${},%r8
    jmp head
head:
    add $2,%rdx
    add %rdx,%rax
    cmp %r8,%rax
    jne head
    jne wrong
    jc wrong
    jo wrong
    js wrong
    jnp wrong
    mov %rax,%rdi
    mov $60,%eax
    syscall
wrong:
    ud2
.section .note.GNU-stack,"",@progbits
"#,m*m),native)
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
fn status(a:u64,b:u64,subtract:bool)->u64 {
    let (r,c)=if subtract {a.overflowing_sub(b)} else {a.overflowing_add(b)};
    let (x,y,z)=(a>>63,b>>63,r>>63);
    let o=if subtract {x!=y && x!=z} else {x==y && x!=z};
    u64::from(c)|(u64::from((r as u8).count_ones()%2==0)<<2)|((a^b^r)&16)
        |(u64::from(r==0)<<6)|(z<<7)|(u64::from(o)<<11)
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
fn check_square_state(task:&UserTask<'_>,entry:u64,initial:&sods_verifieder::execution::linux_thread::TaskState,q:u64,m:u64) {
    let mut regs=initial.gpr;
    let start_flags=initial.rflags.read(u64::MAX).unwrap();
    let mut expected_flags=start_flags;
    // The test only uses encoded lengths to observe RIP; the owner receives
    // solely the ELF and its program entry, never these expected positions.
    let offset=if q<4 {
        if q>=1 {regs[2]=u64::MAX;}
        if q>=2 {regs[0]=0;}
        if q>=3 {regs[8]=m*m;}
        [0,7,14,24][q as usize]
    } else {
        let (laps,part)=((q-4)/4,(q-4)%4);
        let d=(2*laps+2*u64::from(part>=1)).wrapping_sub(1);
        let y=laps*laps+if part>=2 {d} else {0};
        regs[0]=y; regs[2]=d; regs[8]=m*m;
        let f=match part {
            1=>status(d.wrapping_sub(2),2,false),
            2=>status(laps*laps,d,false),
            3=>status(y,m*m,true),
            _ if laps!=0=>status(y,m*m,true),
            _=>start_flags&STATUS,
        };
        expected_flags=(start_flags&!STATUS)|f;
        if laps==m {38} else {[26,30,33,36][part as usize]}
    };
    let out=task.state();
    assert_eq!((out.rip,out.gpr,out.rflags.read(u64::MAX)),(entry+offset,regs,Some(expected_flags)),"cut {q}");
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn ordinary_linux_square_exit_and_every_small_funded_cut() {
    let (image,native)=square(7,true);
    let native=native.unwrap();
    assert_eq!((native.status.code(),native.stdout,native.stderr),(Some(49),vec![],vec![]));
    let bound=4+4*7;
    let mut reference=owner(&image);
    let initial=reference.state();
    let start=initial.rip;
    let full=reference.grant_current(bound,LIMITS);
    assert_eq!((full.used,full.retired,full.stop,full.work.root_solves,full.work.service_bytes),
        (bound,bound,TaskStop::Budget,1,0));
    assert_eq!(full.preparation.ranked.unwrap().source_bytes,12);
    check_square_state(&reference,start,&initial,bound,7);
    for q in 0..=bound {
        let mut task=owner(&image);
        let zero=task.grant_current(0,Limits{spans:0,terms:0});
        assert_eq!((zero.used,zero.retired,zero.preparation),(0,0,Preparation::default()));
        let cut=task.grant_current(q,LIMITS);
        assert_eq!((cut.used,cut.retired,cut.stop),(q,q,TaskStop::Budget));
        check_square_state(&task,start,&initial,q,7);
        let tail=task.grant_current(bound-q,LIMITS);
        assert_eq!((tail.used,tail.retired,tail.stop,task.state()),
            (bound-q,bound-q,TaskStop::Budget,reference.state()));
        assert_eq!(tail.preparation.ranked.is_some(),q<=4);
    }
    let out=reference.grant_current(8,LIMITS);
    let TaskStop::Offer(exit)=out.stop else {panic!("real owner exit after ordinary flag checks: {out:?}")};
    assert_eq!((out.used,out.retired,exit.number(),exit.arguments()[0]),(8,7,60,49));
    assert_eq!(reference.ack_syscall(&exit).unwrap().completion,Completion::Exit{status:49});
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn billion_iteration_elf_uses_the_same_owner_once_without_native_execution() {
    let m=(1<<30)+3;
    let (img,native)=square(m,false);
    assert!(native.is_none());
    let mut t=owner(&img);
    let initial=t.state();
    let end=4+4*m;
    let a=t.grant_current(end,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,a.work.root_solves,a.work.service_bytes,a.work.redirects),
        (end,end,TaskStop::Budget,1,0,0));
    assert!(a.work.wasm_calls<100);
    check_square_state(&t,initial.rip,&initial,end,m);
    let cost=a.preparation.ranked.unwrap();
    assert_eq!(cost.source_bytes,12);
    println!("ordinary closed chart: start={:#x}, exit={:#x}, retired={}, root-solves={}, root-work={}, all-Wasm={}, ranked-source={}, ranked-kernel={}",
        initial.rip,t.state().rip,a.retired,a.work.root_solves,a.work.root_work,a.work.wasm_calls,cost.source_bytes,cost.wasm_bytes);
    for q in [0,4,5,6,7,8,4+4*(m/2)+3,end-1,end] {
        let mut split=owner(&img);
        let first=split.grant_current(q,LIMITS);
        check_square_state(&split,initial.rip,&initial,q,m);
        assert_eq!(first.retired,q);
        let rest=split.grant_current(end-q,LIMITS);
        assert_eq!((rest.used,rest.retired,rest.stop,split.state()),(end-q,end-q,TaskStop::Budget,t.state()));
    }
}

#[test]
fn scope_exit_defers_the_selected_permission_and_preserves_the_first_fault() {
    let mut code=vec![0x48,0xc7,0xc0,2,0,0,0,0xeb,0, // RAX=2; direct to header
        0x48,0x83,0xe8,1,0x75,0xfa]; // SUB 1; return to header while ZF=0
    let cutoff=PC+code.len() as u64;
    let img=fixture(&code);
    let mut t=owner(&img);
    let a=t.grant_current(5,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,t.state().rip),(5,5,TaskStop::Budget,cutoff-2));
    let b=t.grant_current(1,LIMITS);
    assert_eq!((b.used,b.retired,b.stop,b.preparation,t.state().rip),(1,1,TaskStop::Budget,Preparation::default(),cutoff));
    let c=t.grant_current(1,LIMITS);
    assert!(matches!(c.stop,TaskStop::Outside{rip,reason:OutsideCurrent::Code(_)} if rip==cutoff));
    assert_eq!((c.used,c.retired,c.work.wasm_calls,t.state().rip),(0,0,0,cutoff));

    code.extend_from_slice(&[0x4c,0x8b,0x18]); // funded next instruction reads unmapped guest address zero
    let img=fixture(&code);
    let mut t=owner(&img);
    let a=t.grant_current(7,LIMITS);
    assert!(matches!(a.stop,TaskStop::Memory{rip,..} if rip==cutoff));
    assert_eq!((a.used,a.retired,a.reads.attempts,t.state().gpr[0],t.state().rip),(7,6,1,0,cutoff));
}

#[test]
fn low_width_flags_close_despite_nonzero_high_word() {
    let high=0xdead_beef_0000_0000u64;
    let mut code=vec![0x48,0xb8]; // RAX=high+2, direct to the closed header
    code.extend_from_slice(&(high+2).to_le_bytes());
    code.extend_from_slice(&[0xeb,0,0x48,0x83,0xe8,1,0x83,0xf8,0,0x75,0xf7]);
    let img=fixture(&code);
    let mut t=owner(&img);
    let a=t.grant_current(8,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,t.state().rip,t.state().gpr[0],t.state().rflags.read(STATUS)),
        (8,8,TaskStop::Budget,PC+code.len() as u64,high,Some(0x44)));
    assert_eq!(a.work.root_solves,1);
}

#[test]
fn closed_guard_is_neither_guessed_nor_scalar_replayed_when_producer_is_absent() {
    let code=[0x48,0xc7,0xc0,2,0,0,0,0xeb,0, // setup and direct to header
        0x48,0x8d,0x40,0xff,0x75,0xfa]; // affine LEA without a ZF writer
    let img=fixture(&code);
    let mut t=owner(&img);
    let a=t.grant_current(100,LIMITS);
    assert!(matches!(a.stop,TaskStop::Outside{rip,reason:OutsideCurrent::PrepareRanked(_)} if rip==PC+13));
    assert_eq!((a.used,a.retired,t.state().gpr[0],a.work.root_solves,a.work.service_bytes),
        (3,3,1,0,0));
    let b=t.grant_current(100,LIMITS);
    assert_eq!((b.used,b.retired,b.stop,b.preparation),(0,0,a.stop,Preparation::default()));
}

#[test]
fn closed_logic_keeps_af_unknown_and_does_not_create_a_raw_r11() {
    let code=[0x48,0xc7,0xc0,2,0,0,0,0xeb,0, // setup and direct to header
        0x48,0x83,0xe8,1,0x48,0x85,0xc0,0x75,0xf7, // SUB + TEST + pure backedge
        0xb8,0x3c,0,0,0,0x0f,0x05]; // next real SYSCALL would save raw RFLAGS
    let img=fixture(&code);
    let mut t=owner(&img);
    let a=t.grant_current(8,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,t.state().rip,t.state().rflags.read(0x40),t.state().rflags.read(0x10)),
        (8,8,TaskStop::Budget,PC+18,Some(0x40),None));
    let next=t.grant_current(2,LIMITS);
    assert!(matches!(next.stop,TaskStop::Outside{rip,reason:OutsideCurrent::BindSyscall(_)} if rip==PC+23));
    assert_eq!((next.used,next.retired,next.work.service_bytes,t.state().rflags.read(0x10)),(1,1,0,None));
}

#[test]
fn closed_rank_proof_failure_keeps_the_funded_prefix_but_never_replays_laps() {
    let code=[0x48,0xc7,0xc0,1,0,0,0,0x48,0xc7,0xc1,1,0,0,0,0xeb,0,
        0x48,0x8d,0x04,0x00,0x48,0x8d,0x0c,0x49,0x48,0x39,0xc8,0x75,0xf3];
    let img=fixture(&code);
    let mut t=owner(&img);
    let a=t.grant_current(100,LIMITS);
    assert!(matches!(a.stop,TaskStop::Outside{rip,reason:OutsideCurrent::CheckRanked(_)} if rip==PC+27));
    assert_eq!((a.used,a.retired,[t.state().gpr[0],t.state().gpr[1]],a.work.root_solves),(6,6,[2,3],0));
    let b=t.grant_current(100,LIMITS);
    assert_eq!((b.retired,b.stop,b.preparation),(0,a.stop,Preparation::default()));
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn ordinary_linux_folded_cubic_uses_verified_paid_cuts() {
    let (image,native)=assemble(r#"
.text
.global _start
_start:
    mov $-4235,%rax
    mov $1415,%rcx
    mov $-88,%rdx
    jmp head
head:
    add %rcx,%rax
    lea 2(%rcx,%rdx,4),%rcx
    add $12,%rdx
    cmp $0,%rax
    jne head
    jne wrong
    jc wrong
    jo wrong
    js wrong
    jnp wrong
    mov $37,%edi
    mov $60,%eax
    syscall
wrong:
    ud2
.section .note.GNU-stack,"",@progbits
"#,true);
    let native=native.unwrap();
    assert_eq!((native.status.code(),native.stdout,native.stderr),(Some(37),vec![],vec![]));
    let entry=image.entry();
    let mut all=owner(&image);
    let initial=all.state();
    let start_flags=initial.rflags.read(u64::MAX).unwrap();
    let expected_at=|q:u64| {
        if q<4 {
            let mut regs=initial.gpr;
            if q>=1 {regs[0]=(-4235i64) as u64;}
            if q>=2 {regs[1]=1415;}
            if q>=3 {regs[2]=(-88i64) as u64;}
            return (entry+[0,7,14,21][q as usize],regs,start_flags);
        }
        let (laps,part)=((q-4)/5,(q-4)%5);
        let (mut value,mut delta,mut z)=((-4235i64) as u64,1415u64,(-88i64) as u64);
        let mut flags=start_flags&STATUS;
        for _ in 0..laps {
            value=value.wrapping_add(delta);
            delta=delta.wrapping_add(4u64.wrapping_mul(z).wrapping_add(2));
            z=z.wrapping_add(12);
            flags=status(value,0,true);
        }
        if part>=1 { flags=status(value,delta,false);value=value.wrapping_add(delta); }
        if part>=2 { delta=delta.wrapping_add(4u64.wrapping_mul(z).wrapping_add(2)); }
        if part>=3 { flags=status(z,12,false);z=z.wrapping_add(12); }
        if part>=4 { flags=status(value,0,true); }
        let mut regs=initial.gpr; regs[0]=value;regs[1]=delta;regs[2]=z;
        (entry+if laps==7 {41} else {[23,26,31,35,39][part as usize]},
            regs,(start_flags&!STATUS)|flags)
    };
    let end=4+7*5;
    let full=all.grant_current(end,LIMITS);
    assert_eq!((full.used,full.retired,full.stop,full.work.root_solves,full.work.service_bytes),
        (end,end,TaskStop::Budget,1,0));
    let ranked=full.preparation.ranked.unwrap();
    assert_eq!(ranked.source_bytes,18);
    assert!(ranked.wasm_bytes>0);
    println!("cubic-fold: retired={end} source_bytes={} wasm_bytes={} roots={} root_work={}",ranked.source_bytes,ranked.wasm_bytes,full.work.root_solves,full.work.root_work);
    assert!(full.work.root_work>0 && full.work.root_work<=134);
    let mut expected=owner(&image).state().gpr;
    expected[0]=0;
    expected[1]=(-27i64) as u64;
    expected[2]=(-4i64) as u64;
    assert_eq!((all.state().gpr,all.state().rflags.read(STATUS)),(expected,Some(0x44)));
    for q in 0..=end {
        let mut task=owner(&image);
        let paid=task.grant_current(q,LIMITS);
        assert_eq!((paid.used,paid.retired,paid.stop),(q,q,TaskStop::Budget),"{q}");
        let st=task.state();
        let expected=expected_at(q);
        assert_eq!((st.rip,st.gpr,st.rflags.read(u64::MAX)),(expected.0,expected.1,Some(expected.2)),"cut {q}");
        let tail=task.grant_current(end-q,LIMITS);
        assert_eq!((tail.used,tail.retired,tail.stop,task.state()),
            (end-q,end-q,TaskStop::Budget,all.state()),"{q}");
    }
    let last=all.grant_current(8,LIMITS);
    let TaskStop::Offer(exit)=last.stop else {panic!("first external offer: {last:?}")};
    assert_eq!((last.used,last.retired,exit.number(),exit.arguments()[0]),(8,7,60,37));
    assert_eq!(all.ack_syscall(&exit).unwrap().completion,Completion::Exit{status:37});
}
