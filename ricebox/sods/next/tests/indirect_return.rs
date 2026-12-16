use std::num::NonZeroU64;

use sods_verifieder::{
    compiler::{compile,elf::Image,x86::{self,Flow,Operand}},
    execution::{initial_stack::{AuxInputs,Request},memory::{Access,Fault,FaultCause,Memory},
        x86::{grant_frontier,FrontierGrantError,FrontierStop,State}},
    verifieder::frontier,
};

mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const ENTRY:u64=0x401000;
const STACK:u64=0x70000000;
const END:u64=STACK+8192;

fn owner(image:&Image)->Memory<'_> {
    Memory::prepare(image,Request{stack:STACK..END,argv:&[b"return"],environment:&[],
        executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}

fn state(sp:u64,flags:u64)->State {
    let mut gpr=std::array::from_fn(|i|0xf123_4567_89ab_cd00+i as u64);
    gpr[4]=sp;
    State{rip:ENTRY,gpr,rflags:flags}
}

fn checked<'a>(image:&'a Image,raw:&[u8])->frontier::Checked<'a> {
    let effect=x86::meaning(raw,ENTRY).unwrap();
    assert!(matches!(effect.flow,Flow::IndirectNear(Operand::Loaded)));
    let candidate=compile(&x86::frontier_source(effect).unwrap()).unwrap();
    frontier::verify(image,ENTRY,raw.len(),effect,&candidate).unwrap()
}

#[test]
fn exact_near_returns_only_consume_one_funded_effect_without_fetching_destination() {
    for (raw,adjust) in [(&[0xc3][..],0u64),(&[0xc2,0x19,0],25),(&[0xc2,0xff,0xff],65535)] {
        let image=fixture(raw);let mut memory=owner(&image);let ret=checked(&image,raw);
        let target=0x1200_0201u64;
        assert!(memory.check(target,1,Access::Execute).is_err());
        for sp in [STACK+0x100,STACK+0x101,STACK+4096-3] {
            memory.write_exact(sp,&target.to_le_bytes()).unwrap();
            let mut x=state(sp,0xad7);let before=x.clone();
            let cut=grant_frontier(&ret,&mut memory,&mut x,u64::MAX).unwrap();
            assert_eq!((cut.used,cut.retired,cut.read_bytes,cut.written_bytes,cut.stop,cut.undefined_rflags),
                (1,1,8,0,FrontierStop::Continue,0));
            let mut want=before;want.rip=target;want.gpr[4]=sp+8+adjust;
            assert_eq!(x,want);
            assert_eq!(memory.read::<8>(sp).unwrap(),target.to_le_bytes());
            assert_eq!(grant_frontier(&ret,&mut memory,&mut x,1),
                Err(FrontierGrantError::WrongRip{expected:ENTRY,actual:target}));
        }
    }
}

#[test]
fn failed_operand_does_not_publish_stack_progress_or_invent_target_fault() {
    for raw in [&[0xc3][..],&[0xc2,0xff,0xff]] {
        let image=fixture(raw);let mut memory=owner(&image);let ret=checked(&image,raw);
        for sp in [END,END-4] {
            let mut x=state(sp,0xad7);let before=x.clone();
            let zero=grant_frontier(&ret,&mut memory,&mut x,0).unwrap();
            assert_eq!((zero.used,zero.retired,zero.read_bytes,zero.work.wasm_calls,zero.stop),
                (0,0,0,0,FrontierStop::Budget));
            assert_eq!(x,before);
            let fault=grant_frontier(&ret,&mut memory,&mut x,u64::MAX).unwrap();
            assert_eq!((fault.used,fault.retired,fault.read_bytes,fault.written_bytes,fault.stop),
                (1,0,0,0,FrontierStop::Memory(Fault{address:END,access:Access::Read,cause:FaultCause::Unmapped})));
            assert_eq!(x,before);
        }
        for target in [1u64<<47,u64::MAX] {
            let sp=STACK+0x103;
            memory.write_exact(sp,&target.to_le_bytes()).unwrap();
            let mut x=state(sp,0xad7);let before=x.clone();
            assert_eq!(grant_frontier(&ret,&mut memory,&mut x,1),
                Err(FrontierGrantError::OutsideControlTarget{rip:target}));
            assert_eq!(x,before);
            assert_eq!(memory.read::<8>(sp).unwrap(),target.to_le_bytes());
        }
    }
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
mod native {
    use super::*;
    use std::arch::global_asm;

    // The native continuation captures the hardware stack delta and flags,
    // then restores the original stack. No dereference follows the native pop.
    macro_rules! oracle {
        ($function:ident,$raw:literal)=>{
            global_asm!(concat!(".text\n.global ", stringify!($function),"\n",stringify!($function),":\n",
                "mov r9,rsp\npushfq\npop r10\nlea rax,[rip+1f]\nmov [rdi],rax\n",
                "push rdx\npopfq\nmov rsp,rdi\n.byte ",$raw,"\n1:\n",
                "mov [rsi],rsp\nlea rax,[rip+1b]\nmov [rsi+16],rax\nmov rsp,r9\n",
                "pushfq\npop qword ptr [rsi+8]\npush r10\npopfq\nret"));
            unsafe extern "C" { fn $function(stack:*mut u8, observation:*mut u64, flags:u64); }
        }
    }
    oracle!(sods_test_ret,"0xc3");
    oracle!(sods_test_ret_imm,"0xc2,0x19,0x00");
    oracle!(sods_test_ret_max,"0xc2,0xff,0xff");

    #[repr(align(4096))]
    struct NativeStack([u8;8192]);

    type Oracle=unsafe extern "C" fn(*mut u8,*mut u64,u64);
    #[test]
    fn actual_native_return_encodings_match_at_all_selected_stack_seams() {
        let variants:[(&[u8],Oracle);3]=[
            (&[0xc3],sods_test_ret),(&[0xc2,0x19,0],sods_test_ret_imm),(&[0xc2,0xff,0xff],sods_test_ret_max),
        ];
        let mut buffer=Box::new(NativeStack([0;8192]));
        for (raw,oracle) in variants {
            let image=fixture(raw);let mut memory=owner(&image);let ret=checked(&image,raw);
            for offset in [0x100usize,0x101,4096-1,4096-7,4096] {
                for flags in [0x202,0xad7,0x257,0xa82] {
                    let mut native=[0;3];
                    let sp=buffer.0.as_mut_ptr().wrapping_add(offset);
                    unsafe {oracle(sp,native.as_mut_ptr(),flags);}
                    let source=STACK+offset as u64;
                    let target=native[2];
                    let adjustment=native[0]-(sp as u64);
                    assert_eq!(memory.check(target,1,Access::Execute).err().map(|f|f.cause),Some(FaultCause::Unmapped));
                    memory.write_exact(source,&target.to_le_bytes()).unwrap();
                    let mut model=state(source,flags);
                    let mut expected=model.clone();expected.rip=target;
                    expected.gpr[4]=source+adjustment;expected.rflags=native[1];
                    let cut=grant_frontier(&ret,&mut memory,&mut model,2).unwrap();
                    assert_eq!(model,expected);
                    assert_eq!((cut.used,cut.retired,cut.stop),(1,1,FrontierStop::Continue));
                }
            }
        }
    }
}

#[test]
fn reject_aliased_or_side_effecting_indirection_and_keep_raw_authority() {
    use sods_verifieder::compiler::x86::{DecodeError,Flags,Logic,Store,Value,Width};
    let raw=[0xc3];
    let image=fixture(&raw);
    let original=x86::meaning(&raw,ENTRY).unwrap();
    let write=original.writes[0].unwrap();
    let load=original.load.unwrap();
    let reject=|effect|assert_eq!(x86::frontier_source(effect),Err(DecodeError::UnrepresentableEffect{pc:ENTRY}));
    let mut claim=original;
    claim.writes[1]=Some(write);
    reject(claim);

    claim=original;
    claim.store=Some(Store{address:load.address,width:Width::Qword,value:Value::Immediate(0)});
    reject(claim);

    claim=original;
    claim.flags=Flags::Logic{width:Width::Qword,value:Value::Logic{
        op:Logic::And,left:Operand::Immediate(1),right:Operand::Immediate(1),
    }};
    reject(claim);

    claim=original;
    claim.load=Some(x86::Load{width:Width::Dword,..load});
    reject(claim);

    claim=original;
    claim.flow=Flow::IndirectNear(Operand::Register(write.register));
    reject(claim);

    let bytes=[0xc2,0x19,0];
    let other=fixture(&bytes);
    let ret=x86::meaning(&bytes,ENTRY).unwrap();
    let wrong=compile(&x86::frontier_source(original).unwrap()).unwrap();
    assert!(matches!(frontier::verify(&other,ENTRY,bytes.len(),ret,&wrong),
        Err(frontier::FrontierError::Transfer(_))));
    assert!(matches!(frontier::verify(&image,ENTRY,raw.len(),claim,&wrong),
        Err(frontier::FrontierError::Candidate)));
    let ret=checked(&image,&raw);
    let mut foreign=owner(&other);
    let mut live=state(STACK+8,0xad7);
    assert_eq!(grant_frontier(&ret,&mut foreign,&mut live,0),Err(FrontierGrantError::WrongCodeOwner));
    assert_eq!(live,state(STACK+8,0xad7));
}
