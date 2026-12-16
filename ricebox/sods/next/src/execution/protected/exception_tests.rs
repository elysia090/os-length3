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

const RF:u32=1<<16;

fn stack_words(owner:&ProtectedOwner<'_>,sp:u32)->[u32;3] {
    let mut bytes=[0;12];
    owner.read(sp,&mut bytes).unwrap();
    std::array::from_fn(|i|u32::from_le_bytes(bytes[4*i..4*i+4].try_into().unwrap()))
}

fn set_stack_words(owner:&mut ProtectedOwner<'_>,sp:u32,words:[u32;3]) {
    let bytes=words.map(u32::to_le_bytes).concat();
    owner.write(sp,&bytes).unwrap();
}

#[test]
fn delivered_ud_and_real_handler_return_share_the_owned_cross_page_frame() {
    // MOV EAX,[ESP]; ADD EAX,2; MOV [ESP],EAX; IRETD. Changing the saved
    // PC is part of this ordinary synthetic handler, not a host edit.
    let handler=[0x8b,0x04,0x24,0x83,0xc0,2,0x89,0x04,0x24,0xcf];
    for top in [0x40000,0x41005] {
        let image=code(top,false,0x0b);
        for gate in [0x8e,0x8f] {
            for fuel in [1,2,3,8192] {
                let mut owner=begin(&image);
                install(&mut owner,IDT,55,gate);
                owner.write(TARGET,&handler).unwrap();
                owner.write(ORIGIN+2,&[0x90,0x90,0xf4]).unwrap();
                owner.write(top-13,&[0x77;14]).unwrap();
                table_cut(&mut owner,IDT,55);
                let original=owner.state();
                let delivered=owner.run(8192);
                assert_eq!((delivered.eip,delivered.used,delivered.retired,delivered.total_retired,delivered.stop),
                    (TARGET,3,2,3,Stop::Exception {cause:CAUSE,origin:ORIGIN}));
                assert_eq!(stack_words(&owner,top-12),[ORIGIN,0x10,BEFORE_FLAGS|RF]);
                let mut bytes=(0,0);
                let mut instructions=0;
                let returned=loop {
                    let c=owner.run(fuel);
                    bytes.0+=c.read;
                    bytes.1+=c.written;
                    instructions+=c.retired;
                    assert_eq!(c.used,c.retired);
                    assert!(instructions<=4);
                    if c.eip==ORIGIN+2 {break c;}
                    assert!(c.retired>0);
                };
                assert_eq!((instructions,bytes,returned.read,returned.written,returned.total_retired),
                    (4,(24,4),20,0,7));
                assert_eq!(returned.stop,if fuel==1 {Stop::Budget} else {Stop::Control});
                let mut expected=ProtectedEntry {eip:ORIGIN+2,rflags:BEFORE_FLAGS|RF,..original};
                expected.gpr[0]=ORIGIN+2;
                expected.gpr[4]=top;
                assert_eq!(owner.state(),expected);
                assert_eq!(stack_words(&owner,top-12),[ORIGIN+2,0x10,BEFORE_FLAGS|RF]);
                let mut canaries=[0;2];
                for (i,addr) in [top-13,top].into_iter().enumerate() {
                    owner.read(addr,&mut canaries[i..i+1]).unwrap();
                }
                assert_eq!(canaries,[0x77,0x77]);
                assert_eq!((owner.run(0).flags,owner.state()),(BEFORE_FLAGS|RF,expected));
                let resume=owner.run(1);
                assert_eq!((resume.eip,resume.flags,resume.retired,resume.total_retired),
                    (ORIGIN+3,BEFORE_FLAGS,1,8));
                assert!(!owner.capability_evidence().includes(Rule::SynchronousExceptions));
            }
        }
    }
}

#[test]
fn iret_restores_exact_writable_bits_and_ignores_only_the_high_selector_half() {
    use crate::verifieder::boot::FlagsError;
    let image=kernel();
    for bit in 0..32 {
        let lane=1u32<<bit;
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        let before=owner.state();
        let sp=before.gpr[4];
        owner.write(START,&[0x31,0xc0,0xcf]).unwrap(); // XOR makes live AF unknown.
        let mut descriptor=CODE;
        descriptor[6]|=0x10; // Distinguish the live descriptor from the cached original.
        owner.write(DESC,&descriptor).unwrap();
        set_stack_words(&mut owner,sp,[TARGET,0xa5f7_0008,lane]);
        let quiet=owner.run(1);
        assert_eq!((quiet.eip,quiet.undefined_rflags,quiet.retired),(START+2,0x10,1));
        let cut=owner.run(8);
        if matches!(bit,8|9|14|17|21) {
            let reason=if bit==21 {FlagsError::OutsideIdChange}
                else {FlagsError::OutsideControl {bits:lane}};
            assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.stop),
                (START+2,1,0,0,0,Stop::InterruptReturnDenied(InterruptReturnError::Flags(reason))));
            assert_eq!((owner.state().gpr[4],owner.state().segments),(sp,before.segments));
        } else {
            let changed=[0,2,4,6,7,10,11,12,13,16,18,19,20].contains(&bit);
            let expected=2|if changed {lane} else {0};
            assert_eq!((cut.eip,cut.flags,cut.undefined_rflags,cut.used,cut.retired,cut.read,cut.written,cut.stop),
                (TARGET,expected,0,1,1,20,0,Stop::Control),"bit {bit}");
            let code=owner.state().segments.get(Cs).unwrap();
            assert_eq!((code.selector,code.flags,owner.state().gpr[4]),(SELECTOR,0xd0,sp+12));
            assert_eq!(owner.state().segments.get(crate::compiler::x86::SegmentRegister::Ss),
                before.segments.get(crate::compiler::x86::SegmentRegister::Ss));
        }
        assert_eq!(stack_words(&owner,sp),[TARGET,0xa5f7_0008,lane]);
    }
}

#[test]
fn iret_refusal_never_publishes_only_part_of_the_return() {
    let image=kernel();
    for case in 0..11 {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.write(START,&[0xcf]).unwrap();
        owner.write(DESC,&CODE).unwrap();
        let sp=match case {6=>0x9fff9,7=>0xfffffff9,_=>owner.state().gpr[4]};
        let selector=match case {0=>0,1=>0xb,2=>0xc,_=>8};
        owner.state.gpr[4]=sp;
        let reason=match case {
            0..=2=>InterruptReturnError::Code(DescriptorError::Selector),
            3=>{
                owner.state.gdtr.1=14;
                InterruptReturnError::Code(DescriptorError::Limit)
            }
            4=>{
                owner.state.gdtr.0=0xa0000;
                InterruptReturnError::CodeRam
            }
            5=>{
                owner.write(DESC+5,&[0x9a]).unwrap();
                InterruptReturnError::CodeAccessedBit
            }
            6|7=>InterruptReturnError::StackExtent(sp),
            8=>{
                owner.state.ss_shadow=true;
                InterruptReturnError::InterruptShadow
            }
            9=>{
                owner.write(DESC+5,&[0x1b]).unwrap();
                InterruptReturnError::Code(DescriptorError::Profile)
            }
            10=>{
                owner.write(DESC+6,&[0xaf]).unwrap();
                InterruptReturnError::Code(DescriptorError::Profile)
            }
            _=>unreachable!(),
        };
        let words=[TARGET,selector,RF|0x412];
        let mapped=!matches!(case,6|7);
        if mapped {set_stack_words(&mut owner,sp,words);}
        let before=owner.state();
        let mut descriptor=[0;8];
        owner.read(DESC,&mut descriptor).unwrap();
        let pages=owner.private_pages();
        for fuel in [1,17] {
            let c=owner.run(fuel);
            assert_eq!((c.eip,c.used,c.retired,c.total_retired,c.read,c.written,c.stop),
                (START,1,0,0,0,0,Stop::InterruptReturnDenied(reason)),"case {case}");
            assert_eq!(owner.state(),before);
            if mapped {assert_eq!(stack_words(&owner,sp),words);}
            let mut unchanged=[0;8];
            owner.read(DESC,&mut unchanged).unwrap();
            assert_eq!((unchanged,owner.private_pages()),(descriptor,pages));
        }
    }
}

#[test]
fn restored_rf_survives_unfunded_or_refused_targets_but_not_an_ordinary_effect() {
    let image=kernel();
    for marker in [0xf4,0x9c,0xcf] {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        let sp=owner.state().gpr[4];
        owner.write(START,&[0xcf]).unwrap();
        owner.write(TARGET,&[marker]).unwrap();
        set_stack_words(&mut owner,sp,[TARGET,0x10,RF|0x402]);
        let returned=owner.run(1);
        assert_eq!((returned.eip,returned.flags,returned.retired,returned.stop),
            (TARGET,RF|0x402,1,Stop::Budget));
        let next=owner.run(1);
        match marker {
            0x9c=>{
                assert_eq!((next.eip,next.flags,next.retired,next.read,next.written),(TARGET+1,0x402,1,0,4));
                assert_eq!(owner.state().gpr[4],sp+8);
                assert_eq!(stack_words(&owner,sp)[2],0x402);
            }
            0xcf=>{
                assert_eq!((next.eip,next.flags,next.retired,next.stop),(TARGET,RF|0x402,0,
                    Stop::InterruptReturnDenied(InterruptReturnError::Code(DescriptorError::Selector))));
            }
            _=>assert_eq!((next.eip,next.flags,next.used,next.retired,next.stop),(TARGET,RF|0x402,0,0,
                    Stop::OutsideOpcode {byte:marker})),
        }
    }
    let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
    let sp=owner.state().gpr[4];
    owner.write(START,&[0xcf]).unwrap();
    set_stack_words(&mut owner,sp,[0xa0000,0x10,RF|2]);
    assert_eq!((owner.run(8192).retired,owner.state().eip),(1,0xa0000));
    let denied=owner.run(1);
    assert_eq!((denied.eip,denied.flags,denied.retired,denied.stop),(0xa0000,RF|2,0,Stop::Fetch(Fault::OutsideRam)));
}

#[test]
fn rf_does_not_retire_a_restart_of_the_faulting_instruction() {
    let image=code(0x41005,false,0x0b);
    let mut owner=begin(&image);
    install(&mut owner,IDT,55,0x8f);
    owner.write(TARGET,&[0xcf]).unwrap(); // Leave saved EIP at UD2.
    table_cut(&mut owner,IDT,55);
    owner.run(8192);
    let first=stack_words(&owner,0x41005-12);
    let returned=owner.run(8192);
    assert_eq!((returned.eip,returned.flags,returned.retired),(ORIGIN,BEFORE_FLAGS|RF,1));
    let fault=owner.run(1);
    assert_eq!((fault.eip,fault.flags,fault.used,fault.retired,fault.total_retired,fault.stop),
        (TARGET,BEFORE_FLAGS,1,0,4,Stop::Exception {cause:CAUSE,origin:ORIGIN}));
    assert_eq!(stack_words(&owner,0x41005-12),first);
}

#[test]
fn prefixed_interrupt_returns_never_read_the_admitted_three_word_shape() {
    let image=kernel();
    for prefix in [0x66,0x67,0xf0] {
        let mut owner=ProtectedOwner::attach(boot::admit(&image,&INIT,CMD).unwrap());
        owner.write(START,&[prefix,0xcf]).unwrap();
        let before=owner.state();
        let words=[TARGET,0x10,RF|2];
        set_stack_words(&mut owner,before.gpr[4],words);
        let cut=owner.run(8);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.stop),
            (START,0,0,0,0,Stop::OutsideOpcode {byte:prefix}));
        assert_eq!(owner.state(),before);
        assert_eq!(stack_words(&owner,before.gpr[4]),words);
    }
}
