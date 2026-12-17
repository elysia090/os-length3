const RAW: [u8; 4] = [0x0f, 0x11, 0x43, 0x10];

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod native {
    use super::{HIGH,LOW,RAW};
    use std::arch::global_asm;

    global_asm!(
        ".global sods_native_vector_store",
        "sods_native_vector_store:",
        "push rbx",
        "mov rbx, rdi",
        "movdqu xmm0, [rsi]",
        ".byte {b0}, {b1}, {b2}, {b3}",
        "pop rbx",
        "ret",
        b0 = const RAW[0], b1 = const RAW[1], b2 = const RAW[2], b3 = const RAW[3]
    );
    unsafe extern "C" {
        fn sods_native_vector_store(base: *mut u8, words: *const u8);
        fn fork() -> i32;
        fn mmap(address: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut u8;
        fn mprotect(address: *mut u8, len: usize, prot: i32) -> i32;
        fn munmap(address: *mut u8, len: usize) -> i32;
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
        fn _exit(code: i32) -> !;
    }

    #[test]
    fn native_exact_store_and_split_deny_canaries() {
        let mut value = [0;16];
        value[..8].copy_from_slice(&LOW.to_le_bytes());
        value[8..].copy_from_slice(&HIGH.to_le_bytes());
        let n = 8192;
        unsafe {
            let p = mmap(std::ptr::null_mut(), n, 3, 0x21, -1, 0);
            assert_ne!(p as usize, usize::MAX);
            for (start, deny) in [(2003, false), (4090, false), (4090, true), (4096, true)] {
                std::ptr::write_bytes(p, 0xa5, n);
                let child = fork();
                assert!(child >= 0);
                if child == 0 {
                    if deny && mprotect(p.add(4096), 4096, 1) != 0 { _exit(99); }
                    sods_native_vector_store(p.add(start - 16), value.as_ptr());
                    _exit(37);
                }
                let mut status = 0;
                assert_eq!(waitpid(child, &mut status, 0), child);
                if deny {
                    assert_eq!(status & 0x7f, 11, "native denial at {start}: {status}");
                } else {
                    assert_eq!(status, 37 << 8);
                }
                for (i, &byte) in std::slice::from_raw_parts(p, n).iter().enumerate() {
                    assert_eq!(byte, if !deny && (start..start+16).contains(&i) {
                        value[i-start]
                    } else { 0xa5 }, "start={start}, address={i}, denied={deny}");
                }
            }
            assert_eq!(munmap(p, n), 0);
        }
    }
}

use std::num::NonZeroU64;

use sods_verifieder::{
    compiler::{compile,elf::Image,x86},
    execution::{
        initial_stack::{AuxInputs,Request},
        linux_thread::{TaskState,Tid,UserTask},
        memory::{Access,Memory},
        x86::{FrontierGrantError,FrontierStop,State,XmmBank,XmmValue},
    },
    verifieder::frontier,
};

mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const ENTRY: u64 = 0x401000;
const STACK: u64 = 0x70000000;
const END: u64 = STACK + 8192;
const LOW: u64 = 0xfedc_ba98_7654_3210;
const HIGH: u64 = 0x0123_4567_89ab_cdef;

fn checked(image: &Image) -> frontier::Checked<'_> {
    let meaning = x86::meaning(&RAW, ENTRY).unwrap();
    let artifact = compile(&x86::frontier_source(meaning).unwrap()).unwrap();
    frontier::verify(image,ENTRY,RAW.len(),meaning,&artifact).unwrap()
}

fn task(image: &Image,address: u64, fill: u64, len: usize) -> UserTask<'_> {
    let mut memory = Memory::prepare(image,Request{
        stack:STACK..END,argv:&[b"movups"],environment:&[],executable_name:b"test",
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap();
    memory.write_exact(fill, &vec![0xa5;len]).unwrap();
    let mut gpr=std::array::from_fn(|i|0xfeed_beef_7700_1000 + i as u64);
    gpr[3] = address.wrapping_sub(16);
    gpr[4] = memory.initial_state().gpr[4];
    UserTask::from_live(memory, State{gpr,rip:ENTRY,rflags:0xad7},Tid::new(17).unwrap())
}

fn bank(high: XmmValue) -> XmmBank {
    XmmBank::Available(std::array::from_fn(|i| match i {
        0=>XmmValue::Known(LOW),1=>high,_=>XmmValue::Origin(i as u8),
    }))
}

#[test]
fn checked_store_publishes_both_words_together_and_only_when_funded() {
    let image=fixture(&RAW);
    let check=checked(&image);
    for address in [STACK+2003,STACK+4090] {
        let mut us=task(&image,address,address-4,24);
        let start=us.state().clone();
        let payload=bank(XmmValue::Known(HIGH));
        assert!(us.attach_xmm(payload));
        let zero=us.grant_frontier(&check,0).unwrap();
        assert_eq!((zero.used,zero.retired,zero.written_bytes,zero.stop),(0,0,0,FrontierStop::Budget));
        assert_eq!(us.state(),start);
        assert_eq!(us.memory().read::<24>(address-4).unwrap(),[0xa5;24]);
        let cut=us.grant_frontier(&check, u64::MAX).unwrap();
        assert_eq!((cut.used,cut.retired,cut.read_bytes,cut.written_bytes,cut.stop),(1,1,0,16,FrontierStop::Continue));
        assert_eq!(cut.undefined_rflags,0);
        assert_eq!(us.state(), TaskState{rip:ENTRY+4,..start});
        let mut want=[0xa5;24];
        want[4..12].copy_from_slice(&LOW.to_le_bytes());
        want[12..20].copy_from_slice(&HIGH.to_le_bytes());
        assert_eq!(us.memory().read::<24>(address-4).unwrap(),want);
        for i in 0..32 {
            assert_eq!(us.xmm().word(i),Some(match i {
                0=>XmmValue::Known(LOW),1=>XmmValue::Known(HIGH),_=>XmmValue::Origin(i as u8)
            }));
        }
    }
}

#[test]
fn checked_first_denied_byte_wins_over_opaque_data_and_preserves_every_prior_byte() {
    let image=fixture(&RAW);
    let check=checked(&image);
    for (address,first_denied) in [(END-6,END),(ENTRY,ENTRY)] {
        for high in [XmmValue::Known(HIGH),XmmValue::Origin(1)] {
            let mut us=task(&image,address,END-32,32);
            let start=us.state().clone();
            assert!(us.attach_xmm(bank(high)));
            let cut=us.grant_frontier(&check,1).unwrap();
            assert_eq!((cut.used,cut.retired,cut.read_bytes,cut.written_bytes),(1,0,0,0));
            let FrontierStop::Memory(fault)=cut.stop else {panic!("expected memory fault: {:?}",cut.stop)};
            assert_eq!((fault.address,fault.access),(first_denied,Access::Write));
            assert_eq!(us.state(),start);
            assert_eq!(us.xmm().word(1),Some(high));
            assert_eq!(us.memory().read::<32>(END-32).unwrap(),[0xa5;32]);
        }
    }
}

#[test]
fn unavailable_and_unresolved_banks_never_publish_a_partial_legal_store() {
    let image=fixture(&RAW);
    let check=checked(&image);
    for has_bank in [false,true] {
        let address=STACK+2003;
        let mut us=task(&image,address,address-4,24);
        let start=us.state().clone();
        if has_bank { assert!(us.attach_xmm(bank(XmmValue::Origin(1)))); }
        let zero=us.grant_frontier(&check,0).unwrap();
        assert_eq!((zero.used,zero.retired,zero.stop),(0,0,FrontierStop::Budget));
        for _ in 0..2 {
            let stop=us.grant_frontier(&check,1).unwrap_err();
            assert_eq!(stop,if has_bank {FrontierGrantError::UnresolvedXmm{word:1}}
                else {FrontierGrantError::OutsideXmmBank{rip:ENTRY}});
            assert_eq!(us.state(),start);
            assert_eq!(us.memory().read::<24>(address-4).unwrap(),[0xa5;24]);
            assert_eq!(us.xmm().word(1),has_bank.then_some(XmmValue::Origin(1)));
        }
    }
}

#[test]
fn byte_immediate_does_not_claim_the_adjacent_denied_page_or_need_a_vector_bank() {
    // MOV byte ptr [RBX+16],0x81: the last accessible byte must be
    // legal even when the very next byte is outside the mapping.
    let raw=[0xc6,0x43,0x10,0x81];
    let image=fixture(&raw);
    let effect=x86::meaning(&raw,ENTRY).unwrap();
    assert_eq!(effect.store.unwrap().width,x86::Width::Byte);
    let program=compile(&x86::frontier_source(effect).unwrap()).unwrap();
    let permit=frontier::verify(&image,ENTRY,raw.len(),effect,&program).unwrap();
    let mut owned=task(&image,END-1,END-4,4);
    let before=owned.state().clone();
    let cut=owned.grant_frontier(&permit,1).unwrap();
    assert_eq!((cut.used,cut.retired,cut.written_bytes),(1,1,1));
    assert_eq!(owned.state(),TaskState{rip:ENTRY+4,..before});
    assert_eq!(owned.memory().read::<4>(END-4).unwrap(),[0xa5,0xa5,0xa5,0x81]);

    // Do not reinterpret a legacy high-byte destination as a low GPR.
    assert!(x86::meaning(&[0xc6,0xc4,1],ENTRY).is_err());
    assert!(x86::meaning(&[0x40,0xc6,0xc4,1],ENTRY).is_ok());
}
