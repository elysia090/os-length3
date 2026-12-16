mod multiway_fixture;
mod x86_reference;
use multiway_fixture::{CODE,HEAD,LO,fixture};
use x86_reference::flags;
use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::{elf::Image,x86::counted_read as source},
    execution::{
        initial_stack::{AuxInputs,Request},memory::{Access,Fault,FaultCause,Memory},
        counted_read::{self as run,Stop},x86::State,
    },
    verifieder::counted_read as check,
};
const STACK:u64=0x70000000;
const START:u64=STACK+0x100;
const END:u64=STACK+8192;
const SITES:[u64;11]=[7,10,12,14,17,19,22,24,30,0,4];

fn owner(image:&Image)->Memory<'_> {
    Memory::prepare(image, Request{stack:STACK..END,argv:&[b"multi"],environment:&[],
        executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}
fn verify<'a>(image:&'a Image,wire:&[u8])->check::Checked<'a> {
    let a=source::compile_at(wire,LO,HEAD).unwrap();
    check::verify_at(image,LO,wire.len(),HEAD,&a).unwrap()
}

fn reference(memory:&Memory<'_>,x:&mut State,budget:u64)->(u64,u64,u64,Stop,u64) {
    let mut used=0;let mut retired=0;let mut reads=0;let mut undefined=0;
    let mut stop=Stop::Budget;
    while used<budget {
        used+=1;
        x.rip=match x.rip-LO {
            7=>{x.rflags=flags(x.rflags,x.gpr[2],x.gpr[2],64,false,true);undefined=16;LO+10}
            10=>if x.rflags&64!=0 {stop=Stop::Exhausted;LO+69}else{LO+12},
            12=>{
                reads+=1;
                match memory.read::<4>(x.gpr[0]) {
                    Ok(b)=>{x.gpr[1]=u32::from_le_bytes(b) as u64;LO+14}
                    Err(fault)=>{stop=Stop::Memory(fault);break;}
                }
            }
            14=>{x.rflags=flags(x.rflags,x.gpr[1],2,32,true,false);undefined=0;LO+17}
            17=>if x.rflags&64!=0 {stop=Stop::Found;LO-24}else{LO+19},
            19=>{x.rflags=flags(x.rflags,x.gpr[1],7,32,true,false);undefined=0;LO+22}
            22=>if x.rflags&64!=0 {stop=Stop::Found;LO-3}else{LO+24},
            24=>{x.rflags=flags(x.rflags,x.gpr[1],0x6474e551,32,true,false);undefined=0;LO+30}
            30=>if x.rflags&64==0 {LO}else{stop=Stop::Found;LO+32},
            0=>{x.rflags=flags(x.rflags,x.gpr[2],1,64,true,false);undefined=0;
                x.gpr[2]=x.gpr[2].wrapping_sub(1);LO+4}
            4=>{x.rflags=flags(x.rflags,x.gpr[0],x.gpr[7],64,false,false);undefined=0;
                x.gpr[0]=x.gpr[0].wrapping_add(x.gpr[7]);HEAD}
            _=>unreachable!(),
        };
        retired+=1;
        if stop!=Stop::Budget {break;}
    }
    (used,retired,reads,stop,undefined)
}

#[test]
fn ordered_multiway_exact_for_every_entry_budget_prior_value_and_direction() {
    let image=fixture(&CODE);let p=verify(&image,&CODE);
    let data=[0,1,2,4,7,0x6474e551,0x6474e552,0xffff_ffffu32];
    assert_eq!(p.entries(),SITES.map(|at|at+LO));
    let mut mem=owner(&image);
    mem.write_exact(START,&data.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>()).unwrap();
    for at in SITES {
        for (first,stride) in [(START,4),(START+4,8),(START+28,u64::MAX-3),(START+16,0),(END-2,4)] {
            for count in [0,3,13] {
                for init in [2,0xad7] {
                    let mut initial=State{rip:LO+at,gpr:[0xdeadbeefcafed0;16],rflags:init};
                    initial.gpr[0]=first;initial.gpr[2]=count;initial.gpr[7]=stride;
                    for total in 0..36 {
                        let mut want=initial.clone();
                        let expected=reference(&mem,&mut want,total);
                        let mut x=initial.clone();
                        let c=run::grant(&p,&mem,&mut x,total).unwrap();
                        assert_eq!((c.used,c.retired,c.read_attempts,c.stop,c.undefined_rflags),expected,
                            "start={initial:?} budget={total}");
                        let undefined=expected.4;
                        want.rflags&=!undefined;x.rflags&=!undefined;
                        assert_eq!(x,want,"start={initial:?} budget={total}");
                        let mut x=initial.clone();
                        let a=run::grant(&p,&mem,&mut x,total/2).unwrap();
                        let b=(a.stop==Stop::Budget).then(||run::grant(&p,&mem,&mut x,total-total/2).unwrap());
                        x.rflags&=!undefined;
                        assert_eq!(x,want);
                        assert_eq!((a.used+b.map_or(0,|b|b.used),a.retired+b.map_or(0,|b|b.retired),
                            a.read_attempts+b.map_or(0,|b|b.read_attempts),b.map_or(a.stop,|b|b.stop)),
                            (expected.0,expected.1,expected.2,expected.3));
                    }
                }
            }
        }
    }
}

#[test]
fn earlier_equal_guard_wins_and_an_old_reply_cannot_escape_the_carry_law() {
    let mut two=CODE;two[21]=2;
    let im=fixture(&two);let p=verify(&im,&two);
    let mut mem=owner(&im);mem.write_exact(START,&2u32.to_le_bytes()).unwrap();
    let mut x=State{rip:HEAD,gpr:[0;16],rflags:2};x.gpr[0]=START;x.gpr[2]=2;x.gpr[7]=4;
    let too_soon=run::grant(&p,&mem,&mut x,4).unwrap();
    assert_eq!((too_soon.stop,x.rip,x.gpr[1]),(Stop::Budget,LO+17,2));
    let exit=run::grant(&p,&mem,&mut x,1).unwrap();
    assert_eq!((exit.stop,exit.read_attempts,x.rip),(Stop::Found,0,LO-24));
    let mut rejected=CODE;rejected[6]=0xc8; // quiet carry uses the prior loaded RCX
    let im=fixture(&rejected);
    let a=source::compile_at(&rejected,LO,HEAD).unwrap();
    assert!(matches!(check::verify_at(&im,LO,rejected.len(),HEAD,&a),
        Err(check::Error::Difference{law:check::Law::Carry,..})));
}

#[test]
fn budget_clipping_retains_latest_key_and_first_failed_read() {
    let im=fixture(&CODE);let p=verify(&im,&CODE);let mut mem=owner(&im);
    mem.write_exact(END-4,&0x6474e552u32.to_le_bytes()).unwrap();
    let mut initial=State{rip:HEAD,gpr:[0xfe;16],rflags:2};
    initial.gpr[0]=END-4;initial.gpr[2]=2;initial.gpr[7]=4;
    let mut x=initial.clone();
    let q=run::grant(&p,&mem,&mut x,11).unwrap();
    assert_eq!((q.used,q.retired,q.read_attempts,x.rip,x.gpr[1],x.gpr[2]),(11,11,1,HEAD,0x6474e552,1));
    let c=run::grant(&p,&mem,&mut initial,99).unwrap();
    assert_eq!((c.used,c.retired,c.read_attempts,initial.rip,initial.gpr[1],c.stop),
        (14,13,2,LO+12,0x6474e552,
         Stop::Memory(Fault{address:END,access:Access::Read,cause:FaultCause::Unmapped})));
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
std::arch::global_asm!(
    ".global sods_oracle_multiway",
    "sods_oracle_multiway:",
    "mov r9,rcx",
    "mov rax,rdi",
    "mov rdi,rdx",
    "mov rdx,rsi",
    "mov rcx,0x12345678",
    "jmp sods_mw_head",
    "sods_mw_dyn:",
    "mov r10,-24",
    "jmp sods_mw_collect",
    "sods_mw_tls_record:",
    "mov r10,-3",
    "jmp sods_mw_collect",
    ".org sods_mw_dyn+21,0x90",
    "jmp sods_mw_tls_record",
    ".org sods_mw_dyn+24,0x90",
    "sods_mw_lo:",
    ".byte 0x48,0x83,0xea,0x01,0x48,0x01,0xf8",
    "sods_mw_head:",
    ".byte 0x48,0x85,0xd2,0x74,0x39,0x8b,0x08,0x83,0xf9,0x02,0x74,0xd5",
    ".byte 0x83,0xf9,0x07,0x74,0xe5,0x81,0xf9,0x51,0xe5,0x74,0x64,0x75,0xe0",
    "mov r10,32",
    "jmp sods_mw_collect",
    ".org sods_mw_lo+69,0x90",
    "mov r10,69",
    "sods_mw_collect:",
    "mov [r9],rax",
    "mov [r9+8],rcx",
    "mov [r9+16],rdx",
    "pushfq",
    "pop qword ptr [r9+24]",
    "mov [r9+32],r10",
    "ret",
);
#[cfg(all(target_arch="x86_64",target_os="linux"))]
unsafe extern "C" {
    fn sods_oracle_multiway(start:*const u32,n:u64,stride:u64,out:*mut u64);
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn exact_native_rotated_classifier_matches_priority_flags_and_live_last_key() {
    let image=fixture(&CODE);let p=verify(&image,&CODE);
    let rows=[0xffff_ff00,6,2,7,0x6474e551,1,0x6474e552,0xffff_ffffu32];
    let mut mem=owner(&image);
    mem.write_exact(START,&rows.into_iter().flat_map(u32::to_le_bytes).collect::<Vec<_>>()).unwrap();
    for i in 0..rows.len() {
        for n in 0..=3 {
            for (stride,valid) in [(0,true),(4,i+n<=rows.len()),(u64::MAX-3,n<=i+1)] {
                if !valid {continue;}
                let mut native=[0u64;5];
                let pointer=rows.as_ptr().wrapping_add(i);
                // The raw loop has a bounded number of in-bounds Dword
                // reads and writes only the supplied five-word result.
                unsafe{sods_oracle_multiway(pointer,n as u64,stride,native.as_mut_ptr());}
                let mut x=State{rip:HEAD,gpr:[0;16],rflags:0x202};
                x.gpr[0]=START+4*i as u64;x.gpr[1]=0x12345678;x.gpr[2]=n as u64;x.gpr[7]=stride;
                let c=run::grant(&p,&mem,&mut x,u64::MAX).unwrap();
                assert_eq!((x.gpr[0].wrapping_sub(START),x.gpr[1],x.gpr[2],x.rip),
                    (native[0].wrapping_sub(rows.as_ptr() as u64),native[1],native[2],LO.wrapping_add(native[4])));
                assert_eq!(x.rflags&0x8d5&!c.undefined_rflags,native[3]&0x8d5&!c.undefined_rflags);
            }
        }
    }
}
