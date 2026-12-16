use super::*;
use crate::compiler::x86::{SegmentRegister::Cs,SynchronousFault};
use boot::{DescriptorError,GateError,ProtectedEntry,capability::Rule,tests::{CMD,INIT,kernel}};

const START:u32=0x01000000;
const PTR:u32=0x22000;
const IDT:u32=0x24000;
const VECTOR:u8=6;
const GATE:u32=IDT+8*VECTOR as u32;
const SELECTOR:u16=8;
const DESC:u32=0x7008;
const TARGET:u32=0x01004567;
const ORIGIN:u32=START+17;
const CODE:[u8;8]=[0xff,0xff,0,0,0,0x9b,0xcf,0];
const BEFORE_FLAGS:u32=0x0c97;
const CAUSE:SynchronousFault=SynchronousFault::InvalidOpcode;

fn code(top:u32,unknown_flags:bool,last:u8)->Vec<u8> {
    let mut program=vec![0x0f,0x01,0x1d]; // LIDT [disp32] in Protected32
    program.extend_from_slice(&PTR.to_le_bytes());
    program.extend_from_slice(if unknown_flags {&[0x31,0xc0,0x90,0x90,0x90]} else {&[0xb8,0x42,0,0,0]});
    program.push(0xbc); // MOV ESP,imm32
    program.extend_from_slice(&top.to_le_bytes());
    assert_eq!(START+program.len() as u32,ORIGIN);
    program.extend_from_slice(&[0x0f,last]);
    let mut image=kernel();
    image[5*512..5*512+program.len()].copy_from_slice(&program);
    image
}

fn install(owner:&mut ProtectedOwner<'_>,base:u32,limit:u16,access:u8) {
    let mut ptr=[0;6];
    ptr[..2].copy_from_slice(&limit.to_le_bytes());
    ptr[2..].copy_from_slice(&base.to_le_bytes());
    owner.write(PTR,&ptr).unwrap();
    let [l0,l1,h0,h1]=TARGET.to_le_bytes();
    let [s0,s1]=SELECTOR.to_le_bytes();
    owner.write(GATE,&[l0,l1,s0,s1,0,access,h0,h1]).unwrap();
    owner.write(DESC,&CODE).unwrap();
}

fn begin(image:&[u8])->ProtectedOwner<'_> {
    let mut owner=ProtectedOwner::attach(boot::admit(image,&INIT,CMD).unwrap());
    owner.state.rflags=BEFORE_FLAGS;
    owner
}

fn table_cut(owner:&mut ProtectedOwner<'_>,base:u32,limit:u16) {
    let cut=owner.run(8192);
    assert_eq!((cut.eip,cut.retired,cut.read,cut.written,cut.stop),
        (START+7,1,6,0,Stop::System));
    assert_eq!(owner.state().idtr,(base,limit));
}

#[test]
fn fully_funded_ud_delivers_exact_frame_without_retiring_dropped_opcode() {
    for top in [0x40000,0x41005] {
        let image=code(top,false,0x0b);
        for kind in [0xe,0xf] {
            for dpl in 0..4 {
                for fuel in [0,1,2,3,8192] {
                    let mut owner=begin(&image);
                    install(&mut owner,IDT,55,0x80|(dpl<<5)|kind);
                    owner.write(TARGET,&[0x90,0xf4]).unwrap();
                    let start=top-12;
                    owner.write(start-1,&[0x77;14]).unwrap();
                    table_cut(&mut owner,IDT,55);
                    let before=owner.state();
                    let first=owner.run(fuel);
                    if fuel<3 {
                        assert_eq!((first.used,first.retired,first.stop),(fuel,fuel,Stop::Budget));
                        let mut untouched=[0;14];
                        owner.read(start-1,&mut untouched).unwrap();
                        assert_eq!(untouched,[0x77;14]);
                    }
                    let (cut,previous)=if fuel<3 {(owner.run(8192),fuel)} else {(first,0)};
                    assert_eq!((cut.eip,cut.used,cut.retired,cut.total_retired,cut.kernel_calls,cut.read,cut.written,cut.stop),
                        (TARGET,3-previous,2-previous,3,1,16,12,Stop::Exception {cause:CAUSE,origin:ORIGIN}));
                    let mut stack=[0;14];
                    owner.read(start-1,&mut stack).unwrap();
                    assert_eq!((stack[0],stack[13]),(0x77,0x77));
                    assert_eq!(u32::from_le_bytes(stack[1..5].try_into().unwrap()),ORIGIN);
                    assert_eq!(u32::from_le_bytes(stack[5..9].try_into().unwrap()),0x10);
                    assert_eq!(u32::from_le_bytes(stack[9..13].try_into().unwrap()),BEFORE_FLAGS|0x10000);
                    let cs=owner.state().segments.get(Cs).unwrap();
                    let mut expected=ProtectedEntry {eip:TARGET,..before};
                    expected.gpr[0]=0x42;
                    expected.gpr[4]=start;
                    expected.segments.loaded(Cs,boot::Segment {selector:SELECTOR,..before.segments.get(Cs).unwrap()});
                    assert_eq!(owner.state(),expected);
                    assert_eq!(cs.selector,SELECTOR);
                    assert!(!owner.capability_evidence().includes(Rule::SynchronousExceptions));
                    let none=owner.run(0);
                    assert_eq!((none.eip,none.retired,none.total_retired,none.stop),(TARGET,0,3,Stop::Budget));
                    let next=owner.run(1);
                    assert_eq!((next.eip,next.retired,next.total_retired,next.stop),(TARGET+1,1,4,Stop::Budget));
                }
            }
        }
    }
}

#[test]
fn limit_presence_selector_and_stack_denials_publish_no_delivery_state() {
    for case in 0..13 {
        let top=match case {
            8=>11,9=>0xa0001,10=>GATE+12,11=>DESC+12,12=>ORIGIN+2,
            _=>0x40000,
        };
        let idtr=if case==6 {0xa0000} else {IDT};
        let limit=if case==0 {54} else {55};
        let image=code(top,false,0x0b);
        let mut owner=begin(&image);
        install(&mut owner,idtr,limit,0x8e);
        let reason=match case {
            0=>DeliveryError::Gate(GateError::Limit),
            1=>{
                owner.write(GATE+5,&[0x0e]).unwrap();
                DeliveryError::Gate(GateError::NotPresent)
            }
            2=>{
                owner.write(GATE+4,&[1]).unwrap();
                DeliveryError::Gate(GateError::Format)
            }
            3=>{
                owner.write(GATE+2,&[0,0]).unwrap();
                DeliveryError::Code(DescriptorError::Selector)
            }
            4=>{
                owner.write(DESC+5,&[0x1b]).unwrap();
                DeliveryError::Code(DescriptorError::Profile)
            }
            5=>{
                owner.write(DESC+5,&[0x9a]).unwrap();
                DeliveryError::CodeAccessedBit
            }
            6=>DeliveryError::GateRam(Fault::OutsideRam),
            7=>{
                owner.state.gdtr.0=0xa0000;
                DeliveryError::CodeRam(Fault::OutsideRam)
            }
            8|9=>DeliveryError::StackExtent(top),
            10=>DeliveryError::FrameAliases(DeliveryRange::Gate),
            11=>DeliveryError::FrameAliases(DeliveryRange::CodeDescriptor),
            12=>DeliveryError::FrameAliases(DeliveryRange::FaultBytes),
            _=>unreachable!(),
        };
        table_cut(&mut owner,idtr,limit);
        let mut expected=owner.state();
        let stack=top.checked_sub(12).map(|at|{
            let mut bytes=[0;12];
            (at,owner.read(at,&mut bytes),bytes)
        });
        let mut gate=[0;8];
        let mut desc=[0;8];
        owner.read(GATE,&mut gate).unwrap();
        owner.read(DESC,&mut desc).unwrap();
        let cut=owner.run(8192);
        let stop=Stop::ExceptionDenied {cause:CAUSE,reason};
        assert_eq!((cut.eip,cut.used,cut.retired,cut.total_retired,cut.read,cut.written,cut.stop),
            (ORIGIN,3,2,3,0,0,stop),"case {case}");
        expected.eip=ORIGIN;
        expected.gpr[0]=0x42;
        expected.gpr[4]=top;
        assert_eq!(owner.state(),expected,"case {case}");
        if let Some((at,status,bytes))=stack {
            let mut actual=[0;12];
            assert_eq!(owner.read(at,&mut actual),status);
            assert_eq!(actual,bytes);
        }
        let mut raw=[0;8];
        owner.read(GATE,&mut raw).unwrap();
        assert_eq!(raw,gate);
        owner.read(DESC,&mut raw).unwrap();
        assert_eq!(raw,desc);
        let repeat=owner.run(1);
        assert_eq!((repeat.eip,repeat.used,repeat.retired,repeat.total_retired,repeat.stop),
            (ORIGIN,1,0,3,stop));
    }
}

#[test]
fn undefined_arithmetic_status_is_not_committed_to_memory_as_a_known_bit() {
    let image=code(0x40000,true,0x0b);
    let mut owner=begin(&image);
    install(&mut owner,IDT,55,0x8e);
    owner.write(0x40000-12,&[0x71;12]).unwrap();
    table_cut(&mut owner,IDT,55);
    let cut=owner.run(32);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.undefined_rflags,cut.read,cut.written,cut.stop),
        (ORIGIN,6,5,0x10,0,0,Stop::ExceptionDenied {cause:CAUSE,reason:DeliveryError::UnknownFlags(0x10)}));
    assert_eq!(owner.state().gpr[0],0);
    let mut frame=[0;12];
    owner.read(0x40000-12,&mut frame).unwrap();
    assert_eq!(frame,[0x71;12]);
}

#[test]
fn unsupported_opcode_and_active_shadow_do_not_fabricate_other_delivery() {
    let image=code(0x40000,false,0x0c);
    let mut owner=begin(&image);
    install(&mut owner,IDT,55,0x8e);
    table_cut(&mut owner,IDT,55);
    let cut=owner.run(8192);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.written,cut.stop),
        (ORIGIN,2,2,0,Stop::OutsideOpcode {byte:0x0f}));

    let mut image=code(0x40000,false,0x0b);
    image[5*512+7..5*512+16].copy_from_slice(&[0xb8,0x18,0,0,0,0x8e,0xd0,0x0f,0x0b]);
    let mut owner=begin(&image);
    install(&mut owner,IDT,55,0x8e);
    table_cut(&mut owner,IDT,55);
    let enables=owner.run(8192);
    assert_eq!((enables.eip,enables.retired,enables.ss_shadow),(START+14,2,true));
    let s=owner.state();
    let denied=owner.run(1);
    assert_eq!((denied.eip,denied.used,denied.retired,denied.ss_shadow,denied.stop),
        (s.eip,1,0,true,Stop::ExceptionDenied {cause:CAUSE,reason:DeliveryError::InterruptShadow}));
    assert_eq!(owner.state(),s);
}

#[test]
fn identical_proven_faults_with_different_live_gates_dispatch_at_different_cuts() {
    let image=code(0x40000,false,0x0b);
    let mut previous=None;
    for target in [TARGET,TARGET+0x50] {
        let mut owner=begin(&image);
        install(&mut owner,IDT,55,0x8e);
        let [l0,l1,h0,h1]=target.to_le_bytes();
        // The live table, rather than the fault opcode or a host callback,
        // chooses a different next PC without changing the fault frame.
        owner.write(GATE,&[l0,l1,8,0,0,0x8e,h0,h1]).unwrap();
        table_cut(&mut owner,IDT,55);
        assert_eq!(owner.run(2).eip,ORIGIN);
        let before=owner.state();
        let got=owner.run(1);
        assert_eq!((got.eip,got.retired,got.stop),(target,0,Stop::Exception {cause:CAUSE,origin:ORIGIN}));
        let mut frame=[0;12];
        owner.read(0x40000-12,&mut frame).unwrap();
        if let Some((before0,old_target,frame0))=previous {
            assert_eq!((before,frame),(before0,frame0));
            assert_ne!(target,old_target);
        }
        previous=Some((before,target,frame));
    }
}
