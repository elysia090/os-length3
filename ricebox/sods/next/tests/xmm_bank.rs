use std::num::NonZeroU64;

use sods_verifieder::{
    compiler::{elf::Image,x86::word_cut::{compile,Limits}},
    execution::{initial_stack::{AuxInputs,Request},memory::Memory,
        x86::{bind_word,bind_word_with_xmm,Boundary,State,XmmBank,XmmValue}},
    verifieder::word_cut::verify,
};

mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const BASE:u64=0x401000;
const RAW:[u8;9]=[0x66,0x48,0x0f,0x6e,0xc3,0x66,0x0f,0x6c,0xc0];
const POS:[u64;3]=[0,5,9];
const LIMITS:Limits=Limits{spans:16,terms:4096};

fn owner(image:&Image)->Memory<'_> {
    Memory::prepare(image,Request{stack:0x7000_0000..0x7000_2000,argv:&[b"xmm"],
        environment:&[],executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}

fn state(pc:u64,rbx:u64,flags:u64)->State {
    let mut gpr=std::array::from_fn(|n| 0x5544_3322_1000_0000+n as u64);
    gpr[3]=rbx;
    State{rip:pc,gpr,rflags:flags}
}

#[test]
fn unobserved_symbols_are_copied_not_guessed_and_survive_grant_splits() {
    let image=fixture(&RAW);
    let memory=owner(&image);
    let artifact=compile(&RAW,BASE,LIMITS).unwrap();
    let checked=verify(&image,BASE,RAW.len(),&artifact,LIMITS).unwrap();
    let bank=XmmBank::unobserved();
    for i in 0..32 {assert_eq!(bank.word(i),Some(XmmValue::Origin(i as u8)));}
    let rbx=0xff00_f011_5533_1122;
    for i in 0..2 {
        let initial=state(BASE+POS[i],rbx,0xad7);
        let mut run=bind_word_with_xmm(&checked,&memory,&initial,bank.clone()).unwrap();
        let zero=run.grant(0);
        assert_eq!((zero.state,zero.used,zero.retired,zero.work.wasm_calls,zero.boundary),
            (initial.clone(),0,0,0,Boundary::Budget));
        for j in 0..32 {assert_eq!(run.xmm().word(j),bank.word(j));}
        if i==0 {
            let one=run.grant(1);
            assert_eq!((one.state.rip,one.used,one.retired,one.boundary),(BASE+5,1,1,Boundary::Budget));
            assert_eq!(run.xmm().word(0),Some(XmmValue::Known(rbx)));
            assert_eq!(run.xmm().word(1),Some(XmmValue::Known(0)));
        }
        let final_cut=run.grant(u64::MAX);
        let mut want=initial;want.rip=BASE+9;
        assert_eq!((final_cut.state,final_cut.used,final_cut.retired,final_cut.total_retired,final_cut.boundary),
            (want,1,1,(2-i) as u128,Boundary::ScopeEnd));
        let val=if i==0 {XmmValue::Known(rbx)}else{XmmValue::Origin(0)};
        assert_eq!((run.xmm().word(0),run.xmm().word(1)),(Some(val),Some(val)));
        for j in 2..32 {assert_eq!(run.xmm().word(j),bank.word(j));}
    }
}

#[test]
fn unavailable_bank_stops_at_first_funded_xmm_after_quiet_prefix() {
    let raw=[&[0x90][..],&RAW].concat();
    let image=fixture(&raw);
    let memory=owner(&image);
    let artifact=compile(&raw,BASE,LIMITS).unwrap();
    let checked=verify(&image,BASE,raw.len(),&artifact,LIMITS).unwrap();
    let initial=state(BASE,7,0x202);
    let mut run=bind_word(&checked,&memory,&initial).unwrap();
    assert_eq!(run.grant(0).boundary,Boundary::Budget);
    let prefix=run.grant(1);
    assert_eq!((prefix.state.rip,prefix.used,prefix.retired,prefix.boundary),(BASE+1,1,1,Boundary::Budget));
    assert_eq!(run.grant(0).boundary,Boundary::Budget);
    let stop=run.grant(1);
    assert_eq!((stop.state,stop.used,stop.retired,stop.total_retired,stop.boundary),
        (prefix.state,0,0,1,Boundary::OutsideXmmBank{rip:BASE+1}));
    let mut fresh=bind_word(&checked,&memory,&initial).unwrap();
    let combined=fresh.grant(u64::MAX);
    assert_eq!((combined.state.rip,combined.used,combined.retired,combined.boundary),
        (BASE+1,1,1,Boundary::OutsideXmmBank{rip:BASE+1}));
    assert_eq!(fresh.xmm().word(0),None);
    let mut pending=bind_word(&checked,&memory,&state(BASE+6,7,0x202)).unwrap();
    assert_eq!(pending.grant(0).boundary,Boundary::Budget);
    assert_eq!(pending.grant(1).boundary,Boundary::OutsideXmmBank{rip:BASE+6});
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
mod native {
    use super::*;
    use std::arch::global_asm;

    type Native=unsafe extern "C" fn(*mut u64,u64,u64);
    macro_rules! oracle {
        ($name:ident,$raw:literal)=>{
            global_asm!(concat!(".text\n.global ",stringify!($name),"\n",stringify!($name),":\n",
                "push rbx\npushfq\nmov rbx,rsi\nmov rax,[rdi+16]\nmovdqu xmm0,[rdi]\n",
                "push rdx\npopfq\n.byte ",$raw,"\n",
                "movdqu [rdi],xmm0\nmov [rdi+16],rax\npushfq\npop qword ptr [rdi+24]\npopfq\npop rbx\nret"));
            unsafe extern "C" {fn $name(out:*mut u64,value:u64,flags:u64);}
        }
    }
    oracle!(sods_xmm_movq_only,"0x66,0x48,0x0f,0x6e,0xc3");
    oracle!(sods_xmm_movq_unpack,"0x66,0x48,0x0f,0x6e,0xc3,0x66,0x0f,0x6c,0xc0");
    oracle!(sods_xmm_unpack_only,"0x66,0x0f,0x6c,0xc0");

    #[test]
    fn checked_word_bank_matches_native_exact_bash_bytes_at_each_positive_interval() {
        let image=fixture(&RAW);let memory=owner(&image);
        let artifact=compile(&RAW,BASE,LIMITS).unwrap();
        let checked=verify(&image,BASE,RAW.len(),&artifact,LIMITS).unwrap();
        let intervals:[(usize,usize,Native);3]=[
            (0,1,sods_xmm_movq_only),(0,2,sods_xmm_movq_unpack),(1,2,sods_xmm_unpack_only),
        ];
        for (i,j,native) in intervals {
            for rbx in [0,1,1<<63,u64::MAX,0xdead_beef_ca11_ab1e] {
                for (lo,hi) in [(0,u64::MAX),(u64::MAX,0),(1<<63,17),(0x1234_5678,0x9876_5432)] {
                    for flags in [0x202,0x257,0xad7] {
                        let initial=state(BASE+POS[i],rbx,flags);
                        let mut observed=[lo,hi,initial.gpr[0],0];
                        unsafe {native(observed.as_mut_ptr(),rbx,flags);}
                        let words=std::array::from_fn(|k|XmmValue::Known(match k {0=>lo,1=>hi,_=>0x8877_6655_4433_0000+k as u64}));
                        let bank=XmmBank::Available(words);
                        let mut run=bind_word_with_xmm(&checked,&memory,&initial,bank).unwrap();
                        let cut=run.grant((j-i) as u64);
                        let mut expected=initial;expected.rip=BASE+POS[j];
                        expected.gpr[0]=observed[2];expected.rflags=observed[3];
                        assert_eq!((cut.state,cut.used,cut.retired,cut.work.wasm_calls,cut.undefined_rflags),
                            (expected,(j-i) as u64,(j-i) as u64,1,0));
                        assert_eq!(run.xmm().word(0),Some(XmmValue::Known(observed[0])));
                        assert_eq!(run.xmm().word(1),Some(XmmValue::Known(observed[1])));
                        for k in 2..32 {assert_eq!(run.xmm().word(k),Some(words[k]));}
                    }
                }
            }
        }
    }
}

#[test]
fn extended_register_indices_distinguish_source_from_destination() {
    // MOVQ XMM9,R11; PUNPCKLQDQ XMM9,XMM12.
    let raw=[0x66,0x4d,0x0f,0x6e,0xcb,0x66,0x45,0x0f,0x6c,0xcc];
    let image=fixture(&raw);let memory=owner(&image);
    let artifact=compile(&raw,BASE,LIMITS).unwrap();
    let checked=verify(&image,BASE,raw.len(),&artifact,LIMITS).unwrap();
    let initial=state(BASE,0x5678,0xad7);
    let seed=XmmBank::unobserved();
    let mut run=bind_word_with_xmm(&checked,&memory,&initial,seed.clone()).unwrap();
    let cut=run.grant(u64::MAX);
    let mut expected=initial.clone();expected.rip=BASE+raw.len() as u64;
    assert_eq!((cut.state,cut.retired,cut.work.wasm_calls),(expected,2,1));
    for k in 0..32 {
        assert_eq!(run.xmm().word(k),match k {
            18=>Some(XmmValue::Known(initial.gpr[11])),
            19=>Some(XmmValue::Origin(24)),
            _=>seed.word(k),
        });
    }
}

#[test]
fn checked_bank_and_pending_linux_offer_share_one_owner() {
    use sods_verifieder::{
        compiler::{compile as compile_kernel,x86},
        execution::{linux_thread::{SyscallStop,Tid,UserTask},x86::WordBindError},
        verifieder::frontier,
    };
    let raw=[&[0x0f,0x05][..],&RAW].concat();
    let image=fixture(&raw);
    let effect=x86::meaning(&raw[..2],BASE).unwrap();
    let kernel=compile_kernel(&x86::frontier_source(effect).unwrap()).unwrap();
    let call=frontier::verify(&image,BASE,2,effect,&kernel).unwrap();
    let vector=compile(&RAW,BASE+2,LIMITS).unwrap();
    let vector=verify(&image,BASE+2,RAW.len(),&vector,LIMITS).unwrap();
    let mut entry=state(BASE,0x6aa0,0x202);
    entry.gpr[0]=158;entry.gpr[7]=0x1002;entry.gpr[6]=0x7000_0010;
    let mut task=UserTask::from_live(owner(&image),entry,Tid::new(3).unwrap());
    let SyscallStop::Offer(offer)=task.grant_syscall(&call,1).unwrap().stop else {panic!("offer")};
    assert_eq!(task.grant_words(&vector,1),Err(WordBindError::RequestPending));
    assert!(!task.attach_xmm(XmmBank::unobserved()));
    assert_eq!(task.thread_state().fs_base,0);
    assert_eq!(task.ack_syscall(&offer).unwrap().thread.fs_base,0x7000_0010);
    assert!(task.attach_xmm(XmmBank::unobserved()));
    assert!(!task.attach_xmm(XmmBank::unobserved()));
    assert_eq!(task.grant_words(&vector,u64::MAX).unwrap().retired,2);
    assert_eq!(task.thread_state().fs_base,0x7000_0010);
    for i in [0,1] {assert_eq!(task.xmm().word(i),Some(XmmValue::Known(0x6aa0)));}
    for i in 2..32 {assert_eq!(task.xmm().word(i),Some(XmmValue::Origin(i as u8)));}
}
