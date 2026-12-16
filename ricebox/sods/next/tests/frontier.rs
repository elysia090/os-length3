use std::{num::NonZeroU64, ops::Range};

use sods_verifieder::{
    compiler::{compile,elf::Image,x86::{self,Flow}},
    execution::{
        initial_stack::{AuxInputs,Request},
        memory::{Access,Fault,FaultCause,Memory},
        x86::{FrontierGrantError,FrontierStop,grant_frontier},
    },
    verifieder::frontier::{self,FrontierError},
};

const ENTRY:u64=0x401000;
const TARGET:u64=0x404000;
const STACK:Range<u64>=0x7000_0000..0x7000_2000;
const CALL:[u8;5]=[0xe8,0xfb,0x2f,0,0];

fn fixture(code:&[u8])->Image {
    let mut b=vec![0;0x1000+code.len()];
    b[..9].copy_from_slice(b"\x7fELF\x02\x01\x01\0\0");
    b[16..18].copy_from_slice(&2u16.to_le_bytes());
    b[18..20].copy_from_slice(&62u16.to_le_bytes());
    b[20..24].copy_from_slice(&1u32.to_le_bytes());
    b[24..32].copy_from_slice(&ENTRY.to_le_bytes());
    b[32..40].copy_from_slice(&64u64.to_le_bytes());
    b[52..54].copy_from_slice(&64u16.to_le_bytes());
    b[54..56].copy_from_slice(&56u16.to_le_bytes());
    b[56..58].copy_from_slice(&2u16.to_le_bytes());
    for (i,(pc,at,n,flags)) in [
        (0x400000u64,0u64,0x200u64,4u32),(ENTRY,0x1000,code.len() as u64,5),
    ].into_iter().enumerate() {
        let start=64+i*56;
        b[start..start+4].copy_from_slice(&1u32.to_le_bytes());
        b[start+4..start+8].copy_from_slice(&flags.to_le_bytes());
        for (o,v) in [(8,at),(16,pc),(32,n),(40,n),(48,4096)] {
            b[start+o..start+o+8].copy_from_slice(&v.to_le_bytes());
        }
    }
    b[0x1000..].copy_from_slice(code);
    Image::parse(b).unwrap()
}

fn request()->Request<'static> {
    Request {stack:STACK,argv:&[b"test"],environment:&[],executable_name:b"test",
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}}
}

fn checked(image:&Image,n:usize)->frontier::Checked<'_> {
    let m=x86::meaning(image.entry_code(n).unwrap().bytes(),ENTRY).unwrap();
    let art=compile(&x86::frontier_source(m).unwrap()).unwrap();
    frontier::verify(image,ENTRY,n,m,&art).unwrap()
}

#[test]
fn call_commits_one_funded_effect_without_prefetching_its_destination() {
    let image=fixture(&CALL);
    let action=checked(&image,CALL.len());
    assert_eq!(action.meaning().successor(),TARGET);
    assert!(action.wasm_bytes().starts_with(b"\0asm"));
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    assert_eq!(memory.check(TARGET,1,Access::Execute).unwrap_err().cause,FaultCause::Unmapped);
    let mut state=memory.initial_state();
    state.gpr[0]=0x33445566;
    state.rflags=0x8d7;
    let old=state.clone();
    let zero=grant_frontier(&action,&mut memory,&mut state,0).unwrap();
    assert_eq!((zero.stop,zero.used,zero.retired,zero.work.wasm_calls),(FrontierStop::Budget,0,0,0));
    assert_eq!(state,old);
    assert_eq!(memory.dirty_pages(),0);
    let funded=grant_frontier(&action,&mut memory,&mut state,1).unwrap();
    assert_eq!((funded.stop,funded.used,funded.retired,funded.work.wasm_calls),
        (FrontierStop::Continue,1,1,1));
    assert_eq!(u64::from_le_bytes(memory.read::<8>(old.gpr[4]-8).unwrap()),ENTRY+5);
    let mut expect=old;
    expect.rip=TARGET;
    expect.gpr[4]-=8;
    assert_eq!(state,expect);
    assert_eq!(grant_frontier(&action,&mut memory,&mut state,1),
        Err(FrontierGrantError::WrongRip{expected:ENTRY,actual:TARGET}));
}

#[test]
fn fault_precedes_publication_and_capacity_is_not_a_guest_fault() {
    let image=fixture(&CALL);
    let call=checked(&image,CALL.len());
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    memory.write_exact(STACK.end-4,&[7,8,9,10]).unwrap();
    let mut state=memory.initial_state();
    state.gpr[4]=STACK.end+4;
    let original=state.clone();
    let cut=grant_frontier(&call,&mut memory,&mut state,1).unwrap();
    assert_eq!((cut.stop,cut.used,cut.retired,cut.work.wasm_calls),
        (FrontierStop::Memory(Fault{address:STACK.end,access:Access::Write,cause:FaultCause::Unmapped}),1,0,1));
    assert_eq!(state,original);
    assert_eq!(memory.read::<4>(STACK.end-4).unwrap(),[7,8,9,10]);
    let mut limited=Memory::prepare(&image,request(),0).unwrap();
    let mut state=limited.initial_state();
    let original=state.clone();
    assert_eq!(grant_frontier(&call,&mut limited,&mut state,1),Err(FrontierGrantError::Capacity));
    assert_eq!(state,original);
    assert_eq!(limited.dirty_pages(),0);
}

#[test]
fn exact_bytes_artifact_and_owner_are_checked_before_any_mutation() {
    let image=fixture(&CALL);
    let other=fixture(&CALL);
    let mut other_mem=Memory::prepare(&other,request(),2).unwrap();
    let mut state=other_mem.initial_state();
    let call=checked(&image,CALL.len());
    assert_eq!(grant_frontier(&call,&mut other_mem,&mut state,1),Err(FrontierGrantError::WrongCodeOwner));
    assert_eq!(other_mem.dirty_pages(),0);
    let m=call.meaning();
    let art=compile(&x86::frontier_source(m).unwrap()).unwrap();
    let changed=x86::Meaning {flow:Flow::Direct(TARGET+1),..m};
    assert!(matches!(frontier::verify(&image,ENTRY,CALL.len(),changed,&art),Err(FrontierError::Candidate)));
    let mut corrupt=art;
    corrupt.kernel.extend_from_slice(&[0,2,1,120]); // Valid inert custom section, not the checked code.
    assert!(matches!(frontier::verify(&image,ENTRY,CALL.len(),m,&corrupt),Err(FrontierError::Transfer(_))));
}

#[test]
fn jump_uses_the_same_transfer_and_neither_reads_nor_writes_stack() {
    let image=fixture(&[0xeb,0xfe]);
    let j=checked(&image,2);
    let mut memory=Memory::prepare(&image,request(),0).unwrap();
    let mut state=memory.initial_state();
    state.gpr[4]=u64::MAX; // It is not used by a jump.
    let before=state.clone();
    let cut=grant_frontier(&j,&mut memory,&mut state,1).unwrap();
    assert_eq!((cut.stop,cut.used,cut.retired,cut.work.wasm_calls),(FrontierStop::Continue,1,1,1));
    assert_eq!(state,before);
    assert_eq!(memory.dirty_pages(),0);
}

#[test]
fn mov_uses_the_current_owner_response_at_each_width_and_never_reuses_old_read() {
    for (wire,width) in [(&[0x66,0x8b,0x07][..],16),(&[0x8b,0x07],32),(&[0x48,0x8b,0x07],64)] {
        let image=fixture(wire);
        let load=checked(&image,wire.len());
        let mut memory=Memory::prepare(&image,request(),2).unwrap();
        let address=STACK.start+401;
        for input in [0xf00d_face_0123_4567u64,0x9876_abc0_ffff_0000] {
            memory.write_exact(address,&input.to_le_bytes()).unwrap();
            let mut state=memory.initial_state();
            let old=0xdeaf_dead_beef_feedu64;
            state.gpr[0]=old;
            state.gpr[7]=address;
            state.rflags=0xa07;
            let before=state.clone();
            let x=grant_frontier(&load,&mut memory,&mut state,1).unwrap();
            assert_eq!((x.used,x.retired,x.read_bytes,x.written_bytes,x.work.wasm_calls),
                (1,1,width/8,0,2));
            let mut expect=before;
            expect.rip+=wire.len() as u64;
            expect.gpr[0]=match width {
                16=>(old&!0xffff)|(input&0xffff),
                32=>input&0xffffffff,
                64=>input,
                _=>unreachable!(),
            };
            assert_eq!(state,expect);
        }
    }
}

#[test]
fn failed_read_commits_neither_destination_nor_result_projection() {
    let image=fixture(&[0x8b,0x07]);
    let load=checked(&image,2);
    let mut memory=Memory::prepare(&image,request(),2).unwrap();
    let mut state=memory.initial_state();
    state.gpr[7]=STACK.end-2;
    state.gpr[0]=0xfeed_abcd;
    let before=state.clone();
    let x=grant_frontier(&load,&mut memory,&mut state,1).unwrap();
    assert_eq!((x.stop,x.used,x.retired,x.read_bytes,x.work.wasm_calls),
        (FrontierStop::Memory(Fault{address:STACK.end,access:Access::Read,cause:FaultCause::Unmapped}),
            1,0,0,1));
    assert_eq!(state,before);
}

#[test]
fn store_projects_prestate_alias_and_only_writes_authorized_width() {
    let cases=[
        (&[0x66,0x89,0x00][..],0u64,2usize,true),
        (&[0x89,0x00],0,4,true),
        (&[0x48,0x89,0x00],0,8,true),
        (&[0x48,0xc7,0x00,0x00,0x00,0x00,0x80],0xffff_ffff_8000_0000,8,false),
    ];
    for (wire,data,width,alias) in cases {
        let image=fixture(wire);
        let store=checked(&image,wire.len());
        let mut memory=Memory::prepare(&image,request(),2).unwrap();
        let address=STACK.start+153;
        memory.write_exact(address-1,&[0x5a;10]).unwrap();
        let mut state=memory.initial_state();
        state.gpr[0]=address;
        let before=state.clone();
        let x=grant_frontier(&store,&mut memory,&mut state,1).unwrap();
        assert_eq!((x.used,x.retired,x.read_bytes,x.written_bytes,x.work.wasm_calls),
            (1,1,0,width as u8,1));
        let data=if alias {address} else {data};
        let got=memory.read::<10>(address-1).unwrap();
        assert_eq!(&got[1..1+width],&data.to_le_bytes()[..width]);
        assert!(got[..1].iter().chain(&got[1+width..]).all(|&b|b==0x5a));
        assert_eq!((state.rip,state.gpr,state.rflags),(ENTRY+wire.len() as u64,before.gpr,before.rflags));
    }
}
