#[path="x86_owner_fixture/mod.rs"]
mod fixture;
use fixture::fixture;
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::Image,x86::{self,repeated as source}},
    execution::{
        initial_stack::{AuxInputs,Request},memory::{Access,Fault,FaultCause,Memory,WriteError},
        repeated::{self as run,Cut},x86::{FrontierStop,State},
    },
    verifieder::repeated as check,
};
const BASE:u64=0x401000;
const LO:u64=0x70000000;
const HI:u64=LO+8192;
const FORMS:[(&[u8],usize);4]=[(&[0xf3,0xaa],1),(&[0x66,0xf3,0xab],2),
    (&[0x48,0xf3,0xab],4),(&[0xf3,0x48,0xab],8)];
fn owner(image:&Image,pages:usize)->Memory<'_> {
    Memory::prepare(image,Request{stack:LO..HI,argv:&[b"repeat"],environment:&[],executable_name:b"test",
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},pages).unwrap()
}
fn plan<'a>(image:&'a Image,code:&[u8])->check::Checked<'a> {
    let artifact=source::compile(code,BASE).unwrap();
    check::verify(image,BASE,code.len(),&artifact).unwrap()
}
fn state(address:u64,count:u64,descending:bool)->State {
    let mut x=State{rip:BASE,gpr:[0x1234;16],rflags:0x2d7};
    x.gpr[0]=0x1023_4567_89ab_cdef;x.gpr[1]=count;x.gpr[7]=address;
    if descending {x.rflags|=1<<10;}
    x
}

#[test]
fn funded_repeat_matches_immediate_whole_stores_and_exact_restart() {
    for (code,n) in FORMS {
        let image=fixture(code);let v=plan(&image,code);
        for descending in [false,true] {
            for at in [LO-1,LO,LO+3,LO+4093,HI-12,HI-5,HI,u64::MAX] {
                for count in [0,1,2,9] {
                    let mut a=owner(&image,2);let mut b=owner(&image,2);
                    let mut expect=state(at,count,descending);let mut actual=expect.clone();
                    let empty=run::grant(&v,&mut a,&mut actual,0).unwrap();
                    assert_eq!((actual.clone(),empty.used,empty.retired,empty.bytes,empty.stop),
                        (expect.clone(),0,0,0,FrontierStop::Budget));
                    let mut good=0;let mut fault=None;
                    for _ in 0..count {
                        let word=expect.gpr[0].to_le_bytes();
                        match b.write_exact(expect.gpr[7],&word[..n]) {
                            Ok(())=>{
                                good+=1;
                                expect.gpr[1]-=1;
                                expect.gpr[7]=expect.gpr[7].wrapping_add(
                                    if descending {(n as u64).wrapping_neg()} else {n as u64});
                            }
                            Err(WriteError::Fault(f))=>{fault=Some(f);break;}
                            Err(e)=>panic!("unexpected model capacity {e:?}"),
                        }
                    }
                    let stop=fault.map_or(FrontierStop::Continue,FrontierStop::Memory);
                    let retire=u64::from(fault.is_none());
                    if retire!=0 {expect.rip+=code.len() as u64;}
                    let c=run::grant(&v,&mut a,&mut actual,1).unwrap();
                    assert_eq!((c.used,c.retired,c.elements,c.bytes,c.stop),(1,retire,good,good*n as u64,stop));
                    assert_eq!(a.read::<8192>(LO).unwrap(),b.read::<8192>(LO).unwrap());
                    assert_eq!(actual,expect);
                    if fault.is_some() {
                        let again=run::grant(&v,&mut a,&mut actual,1).unwrap();
                        assert_eq!((again.used,again.retired,again.elements,again.stop),(1,0,0,stop));
                        assert_eq!(actual,expect);
                    }
                }
            }
        }
    }
}

#[test]
fn huge_count_cannot_hide_the_first_denial_or_publish_partial_element() {
    let code=[0xf3,0x48,0xab];let image=fixture(&code);let v=plan(&image,&code);
    let mut owner=owner(&image,2);
    let mut x=state(HI-20,u64::MAX,false);
    let start=x.clone();
    let c=run::grant(&v,&mut owner,&mut x,1).unwrap();
    assert_eq!((c.elements,c.bytes,c.retired,c.stop),
        (2,16,0,FrontierStop::Memory(Fault{address:HI,access:Access::Write,cause:FaultCause::Unmapped})));
    assert_eq!(x.gpr[1],u64::MAX-2); assert_eq!(x.gpr[7],HI-4); assert_eq!(x.rip,start.rip);
    assert_eq!(owner.read::<4>(HI-4).unwrap(),[0;4]);
    let mut zero=state(u64::MAX,0,false);
    let c=run::grant(&v,&mut owner,&mut zero,1).unwrap();
    assert_eq!(Cut{work:Default::default(),..c},Cut{used:1,retired:1,elements:0,bytes:0,
        stop:FrontierStop::Continue,work:Default::default()});
    let wrong=fixture(&code);let mut wrong=Memory::prepare(&wrong,Request{stack:LO..HI,argv:&[b"rep"],
        environment:&[],executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap();
    assert!(matches!(run::grant(&v,&mut wrong,&mut x,1),Err(run::Error::WrongOwner)));
    assert!(x86::frontier_source(x86::meaning(&code,BASE).unwrap()).is_err());
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn native_same_effect_matches_memory_pointer_and_remaining_count_in_both_directions() {
    use std::arch::asm;
    for (code,n) in FORMS {
        let image=fixture(code);let v=plan(&image,code);
        for down in [false,true] {
            for count in [0,1,3,8] {
                let mut m=owner(&image,2);let mut native=[0xccu8;192];
                m.write_exact(LO+256,&native).unwrap();
                let mut x=state(LO+352,count,down);
                let pointer=native.as_mut_ptr().wrapping_add(96) as u64;
                let mut dest=pointer;
                let mut left=count;
                let val=x.gpr[0];
                // The complete buffer contains all possible stores, and DF
                // is cleared before returning to the Rust compiler.
                macro_rules! native_store {($mn:literal)=>{{
                    if down {
                        unsafe {asm!("std",$mn,"cld",inout("rdi")dest,inout("rcx")left,in("rax")val,options(nostack));}
                    } else {
                        unsafe {asm!("cld",$mn,inout("rdi")dest,inout("rcx")left,in("rax")val,options(nostack));}
                    }
                }};}
                match n {
                    1=>native_store!("rep stosb"), 2=>native_store!("rep stosw"),
                    4=>native_store!("rep stosd"), 8=>native_store!("rep stosq"), _=>unreachable!(),
                }
                let original=x.gpr[7];
                let c=run::grant(&v,&mut m,&mut x,1).unwrap();
                assert_eq!((x.gpr[7].wrapping_sub(original),x.gpr[1],c.elements,c.retired),
                    (dest.wrapping_sub(pointer),left,count,1));
                assert_eq!(m.read::<192>(LO+256).unwrap(),native);
            }
        }
    }
}
