use std::num::NonZeroU64;

use sods_verifieder::{
    compiler::{compile,elf::Image,x86},
    execution::{
        initial_stack::{AuxInputs,Request},
        linux_thread::{SyscallStop,Tid,UserTask},
        memory::{Access,Memory},
        read_window::{grant_with_store,Stop},
        x86::{grant_frontier,FrontierGrantError,FrontierStop,State},
    },
    verifieder::{frontier,read_window},
};

mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const CODE:[u8;15]=[0x48,0x8b,0x30,0x48,0x83,0xc2,8,0x48,0x83,0xc0,8,0x48,0x89,0x72,0xf8];
const ENTRY:u64=0x401000;
const STACK:u64=0x70000000;
const END:u64=STACK+8192;
const PCS:[u64;5]=[ENTRY,ENTRY+3,ENTRY+7,ENTRY+11,ENTRY+15];
const SAMPLE:u64=0x0123_4567_89ab_cdef;
const PRE:u64=0xfedc_ba98_7654_3210;
const FS:[u8;9]=[0x64,0x48,0x8b,0x04,0x25,0,0,0,0];

fn owner(image:&Image)->Memory<'_>{
    Memory::prepare(image,Request{stack:STACK..END,argv:&[b"copy-fs"],environment:&[],
        executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
        clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}
fn start(i:usize,src:u64,dst:u64)->State{
    let mut gpr=std::array::from_fn(|i|0x0123_4567_89ab_0000+i as u64);
    gpr[0]=src;
    gpr[2]=dst;
    gpr[6]=PRE;
    gpr[4]=END-256;
    State{rip:PCS[i],gpr,rflags:0xad7}
}

fn addition_flags(flags:u64,a:u64)->u64{
    let (v,carry)=a.overflowing_add(8);
    (flags&!0x8d5) | u64::from(carry) | (u64::from((v as u8).count_ones()%2==0)<<2)
        | (u64::from((a&15)+8>15)<<4) | (u64::from(v==0)<<6) | ((v>>63)<<7)
        | (((!a&v)>>63)<<11)
}
fn reference(mut s:State,from:usize,to:usize)->(State,Option<(u64,u64)>){
    let mut write=None;
    for i in from..to{
        match i {
            0=>s.gpr[6]=SAMPLE,
            1|2=>{
                let r=if i==1{2}else{0};
                s.rflags=addition_flags(s.rflags,s.gpr[r]);
                s.gpr[r]=s.gpr[r].wrapping_add(8);
            },
            3=>write=Some((s.gpr[2]-8,s.gpr[6])),
            _=>unreachable!(),
        }
    }
    s.rip=PCS[to];
    (s,write)
}

#[test]
fn copy_exact_every_start_cut_split_including_read_before_aliased_write(){
    let image=fixture(&CODE);
    let c=x86::read_window::compile(&CODE,ENTRY).unwrap();
    let p=read_window::verify(&image,ENTRY,CODE.len(),&c).unwrap();
    let src=STACK+0x103;
    for alias in [false,true]{
        let dst=if alias {src} else {STACK+0x903};
        for from in 0..4{
            let initial=start(from,src,dst+if from>1{8}else{0});
            for budget in 0..=5{
                let to=(from+budget).min(4);
                let (want,write)=reference(initial.clone(),from,to);
                for split in [0,budget/2]{
                    let mut mem=owner(&image);
                    mem.write_exact(dst-1,&[0xa5;10]).unwrap();
                    mem.write_exact(src,&SAMPLE.to_le_bytes()).unwrap();
                    let mut state=initial.clone();
                    let a=grant_with_store(&p,&mut mem,&mut state,split as u64).unwrap();
                    let b=if state.rip!=PCS[4] {
                        Some(grant_with_store(&p,&mut mem,&mut state,(budget-split) as u64).unwrap())
                    } else {None};
                    assert_eq!((a.used+b.as_ref().map_or(0,|b|b.used),a.retired+b.as_ref().map_or(0,|b|b.retired)),((to-from) as u64,(to-from) as u64));
                    assert_eq!(a.read_bytes+b.as_ref().map_or(0,|b|b.read_bytes),if to>0 && from==0 {8}else{0});
                    assert_eq!(a.written_bytes+b.as_ref().map_or(0,|b|b.written_bytes),if write.is_some(){8}else{0});
                    assert_eq!(state,want);
                    let value=write.map(|(address,value)|{assert_eq!(address,dst);value}).unwrap_or(
                        if alias {SAMPLE}else{0xa5a5_a5a5_a5a5_a5a5});
                    assert_eq!(mem.read::<8>(dst).unwrap(),value.to_le_bytes());
                    assert_eq!(mem.read::<1>(dst-1).unwrap(),[0xa5]);
                    assert_eq!(mem.read::<1>(dst+8).unwrap(),[0xa5]);
                }
            }
        }
    }
}

#[test]
fn earlier_read_and_later_write_denials_are_funded_and_atomic(){
    let image=fixture(&CODE);
    let c=x86::read_window::compile(&CODE,ENTRY).unwrap();
    let p=read_window::verify(&image,ENTRY,CODE.len(),&c).unwrap();
    let mut m=owner(&image);
    m.write_exact(STACK+128,&SAMPLE.to_le_bytes()).unwrap();
    let tail=m.read::<4>(END-4).unwrap();
    let mut denied_read=start(0,END-4,END-4);
    let untouched=denied_read.clone();
    let cut=grant_with_store(&p,&mut m,&mut denied_read,4).unwrap();
    assert_eq!((cut.used,cut.retired,cut.read_attempts,cut.read_bytes,cut.written_bytes),(1,0,1,0,0));
    assert!(matches!(cut.stop,Stop::Memory(f) if f.address==END && f.access==Access::Read));
    assert_eq!(denied_read,untouched);
    let mut denied_write=start(0,STACK+128,END-4);
    let want=reference(denied_write.clone(),0,3).0;
    let prefix=grant_with_store(&p,&mut m,&mut denied_write,3).unwrap();
    assert_eq!((prefix.used,prefix.retired,prefix.read_bytes,prefix.written_bytes),(3,3,8,0));
    assert_eq!(denied_write,want);
    let empty=grant_with_store(&p,&mut m,&mut denied_write,0).unwrap();
    assert_eq!((empty.used,empty.retired,empty.stop),(0,0,Stop::Budget));
    let last=grant_with_store(&p,&mut m,&mut denied_write,1).unwrap();
    assert_eq!((last.used,last.retired,last.read_attempts,last.written_bytes),(1,0,0,0));
    assert!(matches!(last.stop,Stop::Memory(f) if f.address==END && f.access==Access::Write));
    assert_eq!(denied_write,want);
    assert_eq!(m.read::<4>(END-4).unwrap(),tail);
}

fn effect<'a>(image:&'a Image,raw:&[u8],pc:u64)->frontier::Checked<'a>{
    let meaning=x86::meaning(raw,pc).unwrap();
    let artifact=compile(&x86::frontier_source(meaning).unwrap()).unwrap();
    frontier::verify(image,pc,raw.len(),meaning,&artifact).unwrap()
}

#[test]
fn fs_load_uses_authenticated_live_base_and_preserves_other_state(){
    let mut raw=vec![0x0f,0x05];raw.extend(FS);
    let image=fixture(&raw);
    let syscall=effect(&image,&raw[..2],ENTRY);
    let fs=effect(&image,&FS,ENTRY+2);
    let mut m=owner(&image);
    let mut unowned=start(0,0,0);
    unowned.rip=ENTRY+2;
    let unchanged=unowned.clone();
    assert_eq!(grant_frontier(&fs,&mut m,&mut unowned,0).unwrap().stop,FrontierStop::Budget);
    assert_eq!(grant_frontier(&fs,&mut m,&mut unowned,1),Err(FrontierGrantError::MissingFsBase{rip:ENTRY+2}));
    assert_eq!(unowned,unchanged);
    let tls=STACK+0x107;
    m.write_exact(tls,&SAMPLE.to_le_bytes()).unwrap();
    let mut state=start(0,158,0);
    state.gpr[6]=tls;
    state.gpr[7]=0x1002;
    let mut task=UserTask::from_live(m,state,Tid::new(17).unwrap());
    let SyscallStop::Offer(offer)=task.grant_syscall(&syscall,1).unwrap().stop else{panic!("missing offer")};
    assert_eq!(task.ack_syscall(&offer).unwrap().reply(),Some(0));
    assert_eq!(task.thread_state().fs_base,tls);
    let start=task.state().clone();
    let zero=task.grant_frontier(&fs,0).unwrap();
    assert_eq!((zero.used,zero.retired,zero.stop),(0,0,FrontierStop::Budget));
    assert_eq!(task.state(),&start);
    let active=task.grant_frontier(&fs,u64::MAX).unwrap();
    assert_eq!((active.used,active.retired,active.read_bytes,active.written_bytes,active.stop),(1,1,8,0,FrontierStop::Continue));
    let mut end=start;end.gpr[0]=SAMPLE;end.rip+=FS.len() as u64;
    assert_eq!(task.state(),&end);
    assert_eq!(task.thread_state().fs_base,tls);
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn native_copy_four_raw_instructions_and_canaries() {
    let mut p=[0xa5u8;96];
    for (src,dst) in [(7,49),(7,7),(15,19),(31,12)] {
        p.fill(0xa5);
        p[src..src+8].copy_from_slice(&SAMPLE.to_le_bytes());
        let mut out=p;
        out[dst..dst+8].copy_from_slice(&SAMPLE.to_le_bytes());
        let a=p.as_mut_ptr().wrapping_add(src) as u64;
        let d=p.as_mut_ptr().wrapping_add(dst) as u64;
        let (mut rax,mut rdx,mut rsi)=(a,d,PRE);
        let flags:u64;
        unsafe {
            std::arch::asm!(
                "pushfq","push 0xad7","popfq",
                ".byte 0x48,0x8b,0x30,0x48,0x83,0xc2,8,0x48,0x83,0xc0,8,0x48,0x89,0x72,0xf8",
                "pushfq","pop r8","popfq",
                inout("rax") rax,inout("rdx") rdx,inout("rsi") rsi,lateout("r8") flags,
            );
        }
        assert_eq!((rax,rdx,rsi,flags&0x8d7),(a+8,d+8,SAMPLE,addition_flags(0xad7,a)&0x8d7));
        assert_eq!(p,out);
    }
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn native_fs_load_from_same_elf_and_live_tls_bytes(){
    use std::{fs,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    let temp=Scratch(std::env::temp_dir().join(format!("sods-fs-copy-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&temp.0).unwrap();
    fs::write(temp.0.join("fs.S"),format!(r#"
.text
.global _start
_start:
    mov $158,%eax
    mov $0x1002,%edi
    lea tls(%rip),%rsi
sys:
    .byte 0x0f,0x05
site:
    .byte 0x64,0x48,0x8b,0x04,0x25,0,0,0,0
    mov %rax,payload(%rip)
    mov $1,%eax
    mov $1,%edi
    lea payload(%rip),%rsi
    mov $8,%edx
    syscall
    mov $60,%eax
    mov $37,%edi
    syscall
.section .note.GNU-stack,"",@progbits
.data
.balign 8
tls: .quad {SAMPLE}
payload: .skip 8
"#)).unwrap();
    let cmd=|tool,args:&[&str]|{
        let r=Command::new(tool).args(args).current_dir(&temp.0).output().unwrap();
        assert!(r.status.success(),"{tool}: {}",String::from_utf8_lossy(&r.stderr));
        r.stdout
    };
    cmd("as",&["--64","-o","fs.o","fs.S"]);
    cmd("ld",&["-m","elf_x86_64","-static","--build-id=none","-o","fs","fs.o"]);
    let symbols=String::from_utf8(cmd("nm",&["-n","fs"])).unwrap();
    let symbol=|name:&str|{
        let s=symbols.lines().find(|l| l.split_whitespace().last()==Some(name)).unwrap();
        u64::from_str_radix(s.split_whitespace().next().unwrap(),16).unwrap()
    };
    let output=Command::new(temp.0.join("fs")).output().unwrap();
    assert_eq!(output.status.code(),Some(37));
    assert_eq!(output.stdout,SAMPLE.to_le_bytes());

    let image=Image::parse(fs::read(temp.0.join("fs")).unwrap()).unwrap();
    let sys=effect(&image,&[0x0f,0x05],symbol("sys"));
    let fs=effect(&image,&FS,symbol("site"));
    let mut state=start(0,158,0);state.rip=symbol("sys");state.gpr[6]=symbol("tls");state.gpr[7]=0x1002;
    let mut task=UserTask::from_live(owner(&image),state,Tid::new(19).unwrap());
    let SyscallStop::Offer(offer)=task.grant_syscall(&sys,1).unwrap().stop else{panic!("missing offer")};
    assert_eq!(task.ack_syscall(&offer).unwrap().reply(),Some(0));
    let result=task.grant_frontier(&fs,1).unwrap();
    assert_eq!((result.used,result.retired,result.read_bytes),(1,1,8));
    assert_eq!(task.state().gpr[0].to_le_bytes().as_slice(),output.stdout);
}
