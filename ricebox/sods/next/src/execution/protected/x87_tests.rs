use super::*;
use boot::{GateError, X87Error, capability::Rule, tests::{CMD,INIT,kernel}};
use crate::compiler::x86::SynchronousFault;

const START:u32=0x0100_0000;
const EXPECTED:X87Control=X87Control {control:0x037f,status:0,undefined_status:0,tag:0xffff};
const CONDITIONS:u16=0x4700;
const EAX:u32=0x89ab_cdef;
const INIT87:[u8;2]=[0xdb,0xe3];
const STATUS_AX:[u8;2]=[0xdf,0xe0];
const CONTROL_EBX:[u8;2]=[0xd9,0x3b];

fn attach<'a>(image:&'a [u8],program:&[u8])->ProtectedOwner<'a> {
    let mut owner=ProtectedOwner::attach(boot::admit(image,&INIT,CMD).unwrap());
    owner.write(START,program).unwrap();
    owner
}

#[cfg(target_arch="x86_64")]
fn native_reset_projection()->(X87Control,u32,[u8;2]) {
    let mut saved=[0u8;108];
    let mut dirty=[0u8;28];
    let mut reset=[0u8;28];
    let mut reg=0u32;
    let mut control=[0u8;2];
    // Ordinary x87 operations on the current test thread. Save and later
    // restore the surrounding x87 state; no host control-register access.
    unsafe {
        core::arch::asm!(
            "fnsave [{saved}]","fld1","fnstenv [{dirty}]",
            "fninit","fnstenv [{reset}]",
            "fninit","mov eax, 0x89abcdef","fnstsw ax","mov [{reg}], eax",
            "fnstcw word ptr [{control}]","frstor [{saved}]",
            saved=in(reg) saved.as_mut_ptr(),dirty=in(reg) dirty.as_mut_ptr(),
            reset=in(reg) reset.as_mut_ptr(),reg=in(reg) &mut reg,
            control=in(reg) control.as_mut_ptr(),out("eax") _,
        )
    };
    let word=|x:&[u8],start:usize|u16::from_le_bytes(x[start..start+2].try_into().unwrap());
    assert_eq!(word(&dirty,4)&0x3800,0x3800); // Nonempty stack, TOP = 7.
    assert_ne!(word(&dirty,8),0xffff);
    (X87Control {control:word(&reset,0),status:word(&reset,4),
                 undefined_status:0,tag:word(&reset,8)},reg,control)
}

#[cfg(not(target_arch="x86_64"))]
fn native_reset_projection()->(X87Control,u32,[u8;2]) {
    (EXPECTED,EAX&0xffff0000,EXPECTED.control.to_le_bytes())
}

#[test]
fn x87_reset_and_both_observations_match_native_with_exact_split_and_ram_bytes() {
    let (native,reg,control)=native_reset_projection();
    assert_eq!(native,EXPECTED);
    let image=kernel();
    let mut program=INIT87.to_vec();
    program.push(0xb8);
    program.extend(EAX.to_le_bytes());
    program.extend(STATUS_AX);
    program.extend(CONTROL_EBX);
    for address in [0x38001,0x3ffff] {
        for fuel in [1,2,3,8192] {
            let mut owner=attach(&image,&program);
            owner.state.gpr[3]=address;
            owner.write(address-1,&[0x77,0xaa,0xbb,0x78]).unwrap();
            assert!(owner.x87_control().is_none());
            let before=owner.state();
            assert_eq!((owner.run(0).retired,owner.x87_control()),(0,None));
            let first=owner.run(fuel);
            assert_eq!((first.eip,first.retired,first.read,first.written),(START+2,1,0,0));
            assert_eq!(owner.x87_control(),Some(native));
            let read=owner.run(fuel);
            let read=if fuel==1 {
                assert_eq!((read.eip,read.retired),(START+7,1));
                owner.run(1)
            } else {read};
            assert_eq!((read.eip,read.total_retired,read.read,read.written),(START+9,3,0,0));
            assert_eq!(owner.state().gpr[0],reg);
            assert_eq!(owner.x87_control(),Some(X87Control {undefined_status:CONDITIONS,..native}));
            let written=owner.run(fuel);
            assert_eq!((written.eip,written.retired,written.total_retired,written.read,written.written),
                (START+11,1,4,0,2));
            let mut expected=ProtectedEntry {eip:START+11,..before};
            expected.gpr[0]=reg;
            assert_eq!(owner.state(),expected);
            let mut bytes=[0;4];
            owner.read(address-1,&mut bytes).unwrap();
            assert_eq!(bytes,[0x77,control[0],control[1],0x78]);
            assert!(!owner.capability_evidence().includes(Rule::FpModeGates));
            assert!(!owner.capability_evidence().includes(Rule::X87RegisterAndMemory));
        }
    }
}

#[test]
fn subsequent_status_needs_known_condition_bits_even_when_hardware_returns_one_value() {
    let image=kernel();
    for producer in [CONTROL_EBX,STATUS_AX] {
        let mut owner=attach(&image,&[INIT87,producer,STATUS_AX].concat());
        owner.state.gpr[3]=0x38000;
        owner.run(8192);
        owner.run(8192);
        let prior=owner.state();
        let x87=owner.x87_control();
        assert_eq!(x87.unwrap().undefined_status,CONDITIONS);
        let cut=owner.run(8192);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.total_retired,cut.written,cut.stop),
            (START+4,1,0,2,0,Stop::X87(X87Error::UnknownStatus(CONDITIONS))));
        assert_eq!((owner.state(),owner.x87_control()),(prior,x87));
    }
    for program in [STATUS_AX,CONTROL_EBX] {
        let mut owner=attach(&image,&program);
        owner.state.gpr[3]=0x38000;
        let prior=owner.state();
        let cut=owner.run(1);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.stop),
            (START,1,0,Stop::X87(X87Error::UnknownAtHandoff)));
        assert_eq!((owner.state(),owner.x87_control()),(prior,None));
    }
}

#[test]
fn denied_memory_does_not_unbind_the_old_status_or_partially_store_control() {
    let image=kernel();
    let mut owner=attach(&image,&[INIT87,CONTROL_EBX].concat());
    owner.state.gpr[3]=0x9ffff;
    owner.write(0x9ffff,&[0xa5]).unwrap();
    owner.run(8192);
    let before=owner.state();
    let pages=owner.private_pages();
    let cut=owner.run(8192);
    assert_eq!((cut.eip,cut.retired,cut.used,cut.written,cut.stop),
        (START+2,0,1,0,Stop::Data(Fault::OutsideRam)));
    assert_eq!((owner.state(),owner.x87_control(),owner.private_pages()),(before,Some(EXPECTED),pages));
    let mut edge=[0;1];
    owner.read(0x9ffff,&mut edge).unwrap();
    assert_eq!(edge,[0xa5]);
}

const IDTP:u32=0x22000;
const IDT:u32=0x24000;
const TARGET:u32=START+0x4567;
const CAUSE:SynchronousFault=SynchronousFault::DeviceNotAvailable;
const NM:u32=IDT+8*7;

fn setup_nm<'a>(image:&'a [u8],cr0:u32,op:&[u8],idt_limit:u16)->(ProtectedOwner<'a>,u32) {
    let mut program=vec![0x0f,0x01,0x1d];
    program.extend(IDTP.to_le_bytes()); // LIDT...
    program.push(0xb8);                 // MOV EAX, cr0
    program.extend(cr0.to_le_bytes());
    program.extend([0x0f,0x22,0xc0]);    // MOV CR0,EAX
    program.push(0x90);                  // A quiet funded prefix.
    let origin=START+program.len() as u32;
    program.extend(op);
    let mut owner=attach(image,&program);
    let mut pointer=idt_limit.to_le_bytes().to_vec();
    pointer.extend(IDT.to_le_bytes());
    owner.write(IDTP,&pointer).unwrap();
    let [l0,l1,h0,h1]=TARGET.to_le_bytes();
    owner.write(NM,&[l0,l1,0x10,0,0,0x8e,h0,h1]).unwrap();
    owner.write(TARGET,&[0x90]).unwrap();
    let idt=owner.run(8192);
    assert_eq!((idt.eip,idt.retired,idt.stop),(START+7,1,Stop::System));
    let cr=owner.run(8192);
    assert_eq!((cr.eip,cr.total_retired,cr.stop,owner.state().cr0),(origin-1,3,Stop::System,cr0));
    (owner,origin)
}

#[test]
fn known_cr0_decides_the_common_no_wait_gate_before_separate_status_or_memory_admission() {
    let image=kernel();
    let memory_outside=[0xd9,0x3d,0,0,0x0a,0]; // FNSTCW [0xa0000].
    for em in [0,4] {
        for ts in [0,8] {
            for mp in [0,2] {
                for ne in [0,32] {
                    let cr=0x11|em|ts|mp|ne;
                    for op in [&INIT87[..],&STATUS_AX[..],&memory_outside[..]] {
                        let (mut owner,origin)=setup_nm(&image,cr,op,63);
                        let old=owner.state();
                        let sp=old.gpr[4];
                        let cut=owner.run(8192);
                        if em|ts != 0 {
                            assert_eq!((cut.eip,cut.used,cut.retired,cut.total_retired,cut.read,cut.written,cut.stop),
                                (TARGET,2,1,4,16,12,Stop::Exception {cause:CAUSE,origin}));
                            let mut frame=[0;12];
                            owner.read(sp-12,&mut frame).unwrap();
                            let expected=[origin,0x10,old.rflags|0x10000].map(u32::to_le_bytes).concat();
                            assert_eq!(&frame[..],expected.as_slice());
                            assert_eq!((owner.state().gpr[4],owner.x87_control()),(sp-12,None));
                        } else if op==INIT87 {
                            assert_eq!((cut.eip,cut.used,cut.retired,cut.total_retired,cut.stop),
                                (origin+2,2,2,5,Stop::System));
                            assert_eq!(owner.x87_control(),Some(EXPECTED));
                        } else {
                            assert_eq!((cut.eip,cut.used,cut.retired,cut.written,cut.stop),
                                (origin,2,1,0,Stop::X87(X87Error::UnknownAtHandoff)));
                            assert!(owner.x87_control().is_none());
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn vector_seven_denial_and_outside_fp_encodings_are_distinct_cuts() {
    let image=kernel();
    let (mut denied,origin)=setup_nm(&image,0x19,&INIT87,62);
    let old=denied.state();
    let sp=old.gpr[4];
    denied.write(sp-13,&[0xab;14]).unwrap();
    let cut=denied.run(8192);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.total_retired,cut.read,cut.written,cut.stop),
        (origin,2,1,4,0,0,Stop::ExceptionDenied {cause:CAUSE,reason:DeliveryError::Gate(GateError::Limit)}));
    assert_eq!((denied.state(),denied.x87_control()),(ProtectedEntry {eip:origin,..old},None));
    let mut bytes=[0;14];
    denied.read(sp-13,&mut bytes).unwrap();
    assert_eq!(bytes,[0xab;14]);

    for op in [[0x9b,0xdb,0xe3],[0xdb,0xe2,0x90],[0x66,0xdb,0xe3]] { // WAIT, FNCLEX, and prefixed form.
        let (mut outside,origin)=setup_nm(&image,0x19,&op,63);
        let cut=outside.run(8192);
        assert_eq!((cut.eip,cut.used,cut.retired,cut.written,cut.stop),
            (origin,1,1,0,Stop::OutsideOpcode {byte:op[0]}));
        assert_eq!(outside.x87_control(),None);
    }
}

#[test]
fn a_real_handler_clears_ts_and_retries_the_same_faulting_x87_instruction() {
    let image=kernel();
    let (mut owner,origin)=setup_nm(&image,0x19,&INIT87,63);
    let stack=owner.state().gpr[4];
    // MOV EAX,0x11; MOV CR0,EAX; IRETD.
    owner.write(TARGET,&[0xb8,0x11,0,0,0,0x0f,0x22,0xc0,0xcf]).unwrap();
    let first=owner.run(8192);
    assert_eq!((first.eip,first.total_retired,first.stop),
        (TARGET,4,Stop::Exception {cause:CAUSE,origin}));
    assert_eq!(owner.x87_control(),None);
    let clear=owner.run(8192);
    assert_eq!((clear.eip,clear.retired,clear.total_retired,owner.state().cr0),(TARGET+8,2,6,0x11));
    let retry=owner.run(8192);
    assert_eq!((retry.eip,retry.retired,retry.total_retired,owner.state().gpr[4],retry.flags&0x10000),
        (origin,1,7,stack,0x10000));
    let reset=owner.run(1);
    assert_eq!((reset.eip,reset.retired,reset.total_retired,reset.flags&0x10000,owner.x87_control()),
        (origin+2,1,8,0,Some(EXPECTED)));
}
