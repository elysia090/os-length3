use std::num::NonZeroU64;

use sods_verifieder::{
    compiler::elf::Image,
    execution::{
        initial_stack::{AuxInputs, Request},
        memory::{Access, Chunk, Data, DeniedWord, Fault, FaultCause, IndexedZero, MapError, Memory, Pattern, ReadRunError, Write, WriteError},
    },
};

const RX: u64 = 0x401020;
const RW: u64 = 0x402020;
const ALIAS: u64 = 0x405020;
const STACK: std::ops::Range<u64> = 0x70000000..0x70002000;

fn request() -> Request<'static> {
    Request {
        stack: STACK,
        argv: &[b"bash", b"--noprofile", b"--norc", b"-c", b"printf x; exit 37"],
        environment: &[b"LC_ALL=C"],
        executable_name: b"/bin/bash",
        aux: AuxInputs {
            uid: 0, euid: 0, gid: 0, egid: 0, secure: false,
            clock_ticks: NonZeroU64::new(100).unwrap(),
            hwcap: 0, hwcap2: 0, random: *b"0123456789abcdef",
        },
    }
}

fn fixture() -> Vec<u8> {
    let mut raw = vec![0; 0x3008];
    let mut put = |at, field: &[u8]| raw[at..at + field.len()].copy_from_slice(field);
    put(0, b"\x7fELF\x02\x01\x01\0\0");
    put(16, &2u16.to_le_bytes());
    put(18, &62u16.to_le_bytes());
    put(20, &1u32.to_le_bytes());
    put(24, &RX.to_le_bytes());
    put(32, &64u64.to_le_bytes());
    put(52, &64u16.to_le_bytes());
    put(54, &56u16.to_le_bytes());
    put(56, &5u16.to_le_bytes());
    for (i, (address, file, payload, whole, access)) in [
        (0x400000, 0, 0x200, 0x200, 4u32),
        (RX, 0x1020, 8, 8, 5),
        (RW, 0x2020, 0x60, 0x1600, 6),
        (0x404000, 0x3000, 0, 0x1000, 6),
        (ALIAS, 0x2020, 0x60, 0x60, 4),
    ].into_iter().enumerate() {
        let at = 64 + i * 56;
        put(at, &1u32.to_le_bytes());
        put(at + 4, &access.to_le_bytes());
        for (field, n) in [(8, file), (16, address), (32, payload), (40, whole), (48, 4096)] {
            put(at + field, &n.to_le_bytes());
        }
    }
    put(0x101f, &[0xa1]);
    put(0x1020, &[0x90; 8]);
    put(0x1028, &[0xa2]);
    put(0x201f, &[0xb1]);
    put(0x2020, b"data");
    put(0x207f, &[0xb2]);
    put(0x2080, &[0xb3, 0xb4]); // file after the BSS segment's own payload
    put(0x3000, &[0xcc]); // p_filesz=0 must not borrow this
    raw
}

#[test]
fn pre_entry_mapping_has_linux_page_rounding_file_prefix_and_bss_zeros() {
    let image = Image::parse(fixture()).unwrap();
    let m = Memory::prepare(&image, request(), 2).unwrap();
    assert!(m.belongs_to(&image));
    assert_eq!(m.fetch::<1>(RX - 1), Ok([0xa1]));
    assert_eq!(m.fetch::<8>(RX), Ok([0x90; 8]));
    assert_eq!(m.fetch::<1>(RX + 8), Ok([0xa2]));
    assert!(image.executable(RX - 1, 1).is_err());
    assert!(image.executable(RX + 8, 1).is_err());
    assert_eq!(m.read::<1>(RW - 1), Ok([0xb1]));
    assert_eq!(m.read::<4>(RW), Ok(*b"data"));
    assert_eq!(m.read::<4>(RW + 0x5f), Ok([0xb2, 0, 0, 0]));
    assert_eq!(m.read::<8>(0x403ffc), Ok([0; 8])); // RW BSS to adjacent pure BSS
    assert_eq!(m.read::<1>(0x404000), Ok([0]));
    assert_eq!(m.read::<1>(ALIAS + 0x60), Ok([0xb3])); // no BSS in this same-file alias
    let sp = m.initial_state().gpr[4];
    assert_eq!(m.read::<8>(sp), Ok(5u64.to_le_bytes()));
    assert_eq!(m.read::<8>(sp - 8), Ok([0; 8]));
    assert_eq!(m.read::<16>(STACK.end - 16), Ok(*b"0123456789abcdef"));
    assert_eq!(m.dirty_pages(), 0);
}

#[test]
fn memory_is_owner_local_and_only_written_pages_materialize() {
    let image = Image::parse(fixture()).unwrap();
    let equivalent = Image::parse(fixture()).unwrap();
    let mut m = Memory::prepare(&image, request(), 2).unwrap();
    let sibling = Memory::prepare(&image, request(), 2).unwrap();
    assert!(!m.belongs_to(&equivalent));
    m.write_exact(RW, b"ABCD").unwrap();
    assert_eq!(m.read::<4>(RW), Ok(*b"ABCD"));
    assert_eq!(m.read::<4>(ALIAS), Ok(*b"data"));
    assert_eq!(sibling.read::<4>(RW), Ok(*b"data"));
    assert_eq!(m.dirty_pages(), 1);
    let rsp = m.initial_state().gpr[4];
    m.write_exact(rsp - 8, &0x416975u64.to_le_bytes()).unwrap();
    assert_eq!(m.read::<8>(rsp - 8), Ok(0x416975u64.to_le_bytes()));
    assert_eq!(m.read::<8>(rsp), Ok(5u64.to_le_bytes()));
    assert_eq!(m.dirty_pages(), 2);
    assert_eq!(sibling.dirty_pages(), 0);
}

#[test]
fn access_and_batch_failures_preserve_every_byte_and_report_the_first_denied_one() {
    let image = Image::parse(fixture()).unwrap();
    let mut m = Memory::prepare(&image, request(), 4).unwrap();
    let fault = |address, access, cause| Fault { address, access, cause };
    assert_eq!(m.fetch::<1>(RW), Err(fault(RW, Access::Execute, FaultCause::Permission)));
    assert_eq!(m.fetch::<1>(STACK.start), Err(fault(STACK.start, Access::Execute, FaultCause::Permission)));
    assert_eq!(m.fetch::<4>(0x401ffe), Err(fault(0x402000, Access::Execute, FaultCause::Permission)));
    assert_eq!(m.check(u64::MAX, 3, Access::Read), Err(fault(u64::MAX, Access::Read, FaultCause::OutsideUser)));
    assert!(m.check(u64::MAX, 0, Access::Write).is_ok());
    let mut out = [0x9a; 8];
    assert_eq!(m.read_into(0x405ffc, &mut out), Err(fault(0x406000, Access::Read, FaultCause::Unmapped)));
    assert_eq!(out, [0x9a; 8]);
    let bad = WriteError::Fault(fault(0x405000, Access::Write, FaultCause::Permission));
    assert_eq!(
        m.write_all(&[Write { address: RW, bytes: b"ABCD" }, Write { address: 0x404ffe, bytes: b"ABCD" }]),
        Err(bad),
    );
    assert_eq!(m.dirty_pages(), 0);
    assert_eq!(m.read::<4>(RW), Ok(*b"data"));
    assert_eq!(m.read::<2>(0x404ffe), Ok([0; 2]));
    assert_eq!(m.write_exact(RX, b"x"),
        Err(WriteError::Fault(fault(RX, Access::Write, FaultCause::Permission))));
    m.write_all(&[Write{address:0x403ffe,bytes:b"ABCDEF"}, Write{address:0x404000,bytes:b"XYZ"}]).unwrap();
    assert_eq!(m.read::<6>(0x403ffe), Ok(*b"ABXYZF"));
    assert_eq!(m.dirty_pages(), 2);
}

#[test]
fn new_page_capacity_is_a_separate_atomic_failure() {
    let image = Image::parse(fixture()).unwrap();
    let mut m = Memory::prepare(&image, request(), 1).unwrap();
    m.write_exact(RW, b"X").unwrap();
    assert_eq!(
        m.write_all(&[Write{address:RW,bytes:b"Y"},Write{address:0x403000,bytes:b"Z"}]),
        Err(WriteError::Capacity),
    );
    assert_eq!(m.read::<4>(RW), Ok(*b"Xata"));
    assert_eq!(m.read::<1>(0x403000), Ok([0]));
    assert_eq!(m.dirty_pages(), 1);
    assert_eq!(m.write_exact(RW + 1, b"Y"), Ok(()));
    assert_eq!(m.read::<4>(RW), Ok(*b"XYta"));
}

#[test]
fn protection_modes_beyond_the_native_profile_are_visible_rejections() {
    let mut bytes = fixture();
    let rx = 64 + 56;
    bytes[rx + 40..rx + 48].copy_from_slice(&9u64.to_le_bytes());
    let image = Image::parse(bytes).unwrap();
    assert!(matches!(Memory::prepare(&image, request(), 2), Err(MapError::ReadOnlyBss{index:1})));
    let mut bytes = fixture();
    bytes[rx + 4..rx + 8].copy_from_slice(&1u32.to_le_bytes());
    let image = Image::parse(bytes).unwrap();
    assert!(matches!(Memory::prepare(&image, request(), 2), Err(MapError::Protection{index:1})));
}

#[test]
#[ignore = "requires SODS_BASH_ELF, the pinned static Bash fixture"]
fn actual_bash_pre_relocation_bytes_and_stack_share_one_memory_owner() {
    let raw = std::fs::read(std::env::var_os("SODS_BASH_ELF").expect("set SODS_BASH_ELF")).unwrap();
    let image = Image::parse_at(raw.clone(), Some(0x400000)).unwrap();
    let mut m = Memory::prepare(&image, request(), 1).unwrap();
    let code = image.entry_code(22).unwrap();
    assert_eq!(m.fetch::<22>(image.entry()).unwrap(), code.bytes());
    assert_eq!(m.read::<7>(0x400000), Ok(*b"\x7fELF\x02\x01\x01"));
    let load = &image.loads()[3];
    let bss = load.addresses.start + load.file.len() as u64;
    assert_eq!(m.read::<256>(bss), Ok([0; 256]));
    assert_eq!(m.check(bss, 1, Access::Write), Ok(()));
    assert_eq!(m.check(bss, 1, Access::Execute),
        Err(Fault{address:bss,access:Access::Execute,cause:FaultCause::Permission}));
    let first_relative_target = 0x589dd0;
    let observed = m.read::<8>(first_relative_target).unwrap();
    assert_eq!(observed, raw[0x188dd0..0x188dd8]);
    assert_ne!(u64::from_le_bytes(observed), 0x416ce0); // no RELATIVE application
    let rsp = m.initial_state().gpr[4];
    assert_eq!(m.read::<8>(rsp), Ok(5u64.to_le_bytes()));
    assert_eq!(m.dirty_pages(), 0);
    m.write_exact(rsp - 8, &0x416975u64.to_le_bytes()).unwrap();
    assert_eq!(m.read::<8>(rsp - 8), Ok(0x416975u64.to_le_bytes()));
    assert_eq!(m.read::<8>(rsp), Ok(5u64.to_le_bytes()));
    assert_eq!(m.dirty_pages(), 1);
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[test]
fn actual_linux_maps_the_same_file_tail_bss_and_across_bss_pages() {
    use std::{fs, path::PathBuf, process::Command};
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    let dir = std::env::temp_dir().join(format!("sods-memory-oracle-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dir = Temp(dir);
    fs::write(dir.0.join("memory.s"), r#"
        .global _start, initial_data, initial_bss
        .data
    initial_data: .ascii "tail"
        .bss
        .balign 4096
    initial_bss: .skip 8192
        .text
    _start:
        mov $1,%eax
        mov $1,%edi
        lea initial_data(%rip),%rsi
        mov $16,%edx
        syscall
        mov $1,%eax
        mov $1,%edi
        lea initial_bss+4092(%rip),%rsi
        mov $12,%edx
        syscall
        mov $60,%eax
        mov $37,%edi
        syscall
        .section .note.GNU-stack,"",@progbits
    "#).unwrap();
    let command = |tool, args: &[&str]| {
        let out = Command::new(tool).current_dir(&dir.0).args(args).output().unwrap();
        assert!(out.status.success(), "{tool}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    };
    command("as", &["--64", "memory.s", "-o", "memory.o"]);
    command("ld", &["-m", "elf_x86_64", "-static", "--build-id=none", "-o", "memory", "memory.o"]);
    let labels = command("nm", &["-n", "memory"]);
    let label = |name| {
        let [n, _, _] = labels.lines()
            .filter_map(|l| l.split_whitespace().collect::<Vec<_>>().try_into().ok())
            .find(|[_, _, id]: &[&str; 3]| *id == name).unwrap();
        u64::from_str_radix(n, 16).unwrap()
    };
    let native = Command::new(dir.0.join("memory")).output().unwrap();
    assert_eq!(native.status.code(), Some(37));
    assert_eq!(native.stdout.len(), 28);
    assert!(native.stderr.is_empty());
    let elf = Image::parse(fs::read(dir.0.join("memory")).unwrap()).unwrap();
    let memory = Memory::prepare(&elf, request(), 0).unwrap();
    assert_eq!(memory.read::<16>(label("initial_data")).unwrap(), native.stdout[..16]);
    assert_eq!(memory.read::<12>(label("initial_bss") + 4092).unwrap(), native.stdout[16..]);
    assert_eq!(memory.dirty_pages(), 0);
}

fn reference_zero(m: &Memory<'_>, end: u64, at: u64, limit: u64) -> Option<IndexedZero> {
    if at & 7 != 0 || at < m.initial_state().gpr[4] || at >= end {
        return None;
    }
    let covered = limit.min((end - at) / 8);
    let first = (0..covered).find(|&rank| {
        m.read::<8>(at + 8 * rank).unwrap() == [0; 8]
    });
    Some(IndexedZero { covered, first })
}

#[test]
fn indexed_zero_is_exact_for_every_start_and_funded_cut_of_an_initial_stack() {
    let elf = Image::parse(fixture()).unwrap();
    let mut memory = Memory::prepare(&elf, request(), 4).unwrap();
    let start = memory.initial_state().gpr[4];
    let words = (STACK.end - start) / 8;
    assert_eq!(words,56);
    let check = |m: &Memory<'_>| {
        for address in ((start - 16)..=STACK.end + 16).step_by(8) {
            for limit in 0..=words + 1 {
                assert_eq!(m.first_indexed_zero(address,limit), reference_zero(m,STACK.end,address,limit),
                    "address={address:#x} limit={limit}");
            }
        }
    };
    check(&memory);
    for at in start..start + 8 {
        if at & 7 != 0 {
            assert_eq!(memory.first_indexed_zero(at,3),None);
        }
    }
    assert_eq!(memory.first_indexed_zero(u64::MAX & !7,5),None);
    // Edit the high byte of a zero and the low byte of the next qword.
    memory.write_all(&[
        Write{address:start+16,bytes:&[0;16]},
        Write{address:start+23,bytes:&[0x80,0x01]},
        Write{address:start+24,bytes:&[0x00]},
    ]).unwrap();
    check(&memory);
    let mut bits = 0x3e77_0c3f_c0d5_88edu64;
    for _ in 0..128 {
        bits ^= bits << 13;
        bits ^= bits >> 7;
        bits ^= bits << 17;
        let offset = bits % (STACK.end - start - 18);
        let bytes = if bits & 1 == 0 { [0;18] } else { [1;18] };
        memory.write_exact(start + offset, &bytes[..(bits % 19) as usize]).unwrap();
        let query = start + 8 * ((bits >> 12) % words);
        let limit = (bits >> 37) % (words+3);
        assert_eq!(memory.first_indexed_zero(query,limit),reference_zero(&memory,STACK.end,query,limit));
    }
    check(&memory);
}

#[test]
fn summary_levels_and_partial_writes_across_page_seams_remain_exact() {
    let elf = Image::parse(fixture()).unwrap();
    let text = vec![b'x';72*1024+9];
    let mut req = request();
    let argv: &[&[u8]] = &[&text];
    req.argv = argv;
    req.stack = STACK.start..STACK.start + 0x20000;
    let end = req.stack.end;
    let mut m = Memory::prepare(&elf, req,64).unwrap();
    let start = m.initial_state().gpr[4];
    let words = (end - start)/8;
    assert!(words > 8192);
    m.write_exact(start,&vec![1;(end - start) as usize]).unwrap();
    assert_eq!(m.first_indexed_zero(start,u64::MAX),Some(IndexedZero{covered:words,first:None}));
    for at in [63,64,4095,4096,8191,8192,words-1] {
        m.write_exact(start + 8*at,&[0;8]).unwrap();
    }
    for relative in [0,1,62,63,64,65,3901,4095,4096,4097,8191,8192,8193,words-1] {
        for limit in [0,1,2,63,64,65,4096,8192,u64::MAX] {
            let at = start + 8*relative;
            assert_eq!(m.first_indexed_zero(at,limit),reference_zero(&m,end,at,limit),
                "relative={relative} limit={limit}");
        }
    }
    // Crossing byte writes change the high byte of one qword and the low
    // byte of the next, despite belonging to distinct COW guest pages.
    let seam = (start & !4095) + 4096;
    m.write_exact(seam-8,&[0;16]).unwrap();
    assert_eq!(m.first_indexed_zero(seam-8,2),Some(IndexedZero{covered:2,first:Some(0)}));
    m.write_exact(seam-1,&[1,2]).unwrap();
    assert_eq!(m.first_indexed_zero(seam-8,2),Some(IndexedZero{covered:2,first:None}));
    m.write_exact(seam-1,&[0,0]).unwrap();
    assert_eq!(m.first_indexed_zero(seam-8,2),Some(IndexedZero{covered:2,first:Some(0)}));
    m.write_all(&[Write{address:seam-1,bytes:&[1,2]},Write{address:seam,bytes:&[0]}]).unwrap();
    assert_eq!(m.first_indexed_zero(seam-8,2),Some(IndexedZero{covered:2,first:Some(1)}));
    m.write_exact(start,&vec![1;(end - start) as usize]).unwrap();
    assert_eq!(m.first_indexed_zero(start,u64::MAX),Some(IndexedZero{covered:words,first:None}));
}

#[test]
fn index_is_neither_updated_on_failure_nor_extended_by_ordinary_writes() {
    let elf = Image::parse(fixture()).unwrap();
    let text = vec![b'x';6000];
    let mut req = request();
    let argv: &[&[u8]] = &[&text];
    req.argv = argv;
    let mut m = Memory::prepare(&elf, req,1).unwrap();
    let start = m.initial_state().gpr[4];
    let later = (start & !4095) + 4096;
    let reference = |m: &Memory<'_>| {
        [1, 10, u64::MAX].map(|limit| m.first_indexed_zero(start,limit))
    };
    let before = reference(&m);
    assert_eq!(m.write_all(&[Write{address:start,bytes:&[0;8]},Write{address:later,bytes:&[0;8]}]),
        Err(WriteError::Capacity));
    assert_eq!(m.dirty_pages(),0);
    assert_eq!(reference(&m),before);
    let bad = m.write_all(&[Write{address:start,bytes:&[0;8]},Write{address:RX,bytes:&[0]}]);
    assert!(matches!(bad,Err(WriteError::Fault(Fault{address:RX,..}))));
    assert_eq!(reference(&m),before);
    m.write_exact(u64::MAX,&[]).unwrap();
    assert_eq!(reference(&m),before);
    m.write_exact(start-8,&[0;8]).unwrap();
    assert_eq!(m.first_indexed_zero(start-8,3),None);
    assert_eq!(reference(&m),before);
    m.write_exact(start,&[0;8]).unwrap();
    assert_eq!(m.first_indexed_zero(start,1),Some(IndexedZero{covered:1,first:Some(0)}));
}

#[test]
fn arbitrary_pattern_phases_and_cut_lengths_match_explicit_byte_oracle() {
    let elf=Image::parse(fixture()).unwrap();
    let mut memory=Memory::prepare(&elf,request(),4).unwrap();
    let start=0x402ffd;
    let maximum=0x405000-start-1; // leave a trailing canary in a writable page
    for period in [1usize,2,3,7,8,17,257,2048,4095,4096,4097,5000] {
        let bytes:Vec<_>=(0..period).map(|i| (i.wrapping_mul(37)^41) as u8).collect();
        for phase in [0,1,period as u64-1,u64::MAX-3] {
            let pattern=Pattern::new(&bytes,phase).unwrap();
            for n in [0,1,2,period as u64-1,period as u64,period as u64+1,
                4095,4096,4097,maximum] {
                assert!(n<=maximum);
                let left=memory.read::<1>(start-1).unwrap();
                let right=memory.read::<1>(start+n).unwrap();
                memory.write_pattern(start,n,pattern).unwrap();
                let expected:Vec<_>=(0..n).map(|i| {
                    let index=(u128::from(phase)+u128::from(i))%period as u128;
                    bytes[index as usize]
                }).collect();
                let mut got=vec![0xaa;n as usize];
                memory.read_into(start,&mut got).unwrap();
                assert_eq!(got,expected,"period={period} phase={phase} bytes={n}");
                assert_eq!(memory.read::<1>(start-1).unwrap(),left);
                assert_eq!(memory.read::<1>(start+n).unwrap(),right);
            }
        }
    }
    assert_eq!(memory.dirty_pages(),3);
}

#[test]
fn literal_and_pattern_chunks_share_atomic_order_and_update_the_zero_index() {
    let elf=Image::parse(fixture()).unwrap();
    let mut memory=Memory::prepare(&elf,request(),1).unwrap();
    let rsp=memory.initial_state().gpr[4];
    let a=Pattern::new(&[1,2,3],1).unwrap();
    let zero=Pattern::new(&[0],u64::MAX).unwrap();
    memory.write_chunks(&[
        Chunk{address:rsp,data:Data::Bytes(&[0;24])},
        Chunk{address:rsp+6,data:Data::Pattern{pattern:a,length:12}},
        Chunk{address:rsp+8,data:Data::Bytes(&[0;8])},
    ]).unwrap();
    let mut want=[0;24];
    for (i,value) in want[6..18].iter_mut().enumerate() {
        *value=[2,3,1][i%3];
    }
    want[8..16].fill(0);
    assert_eq!(memory.read::<24>(rsp).unwrap(),want);
    assert_eq!(memory.first_indexed_zero(rsp,3),Some(IndexedZero{covered:3,first:Some(1)}));
    memory.write_pattern(rsp,8,zero).unwrap();
    assert_eq!(memory.first_indexed_zero(rsp,3),Some(IndexedZero{covered:3,first:Some(0)}));
    assert_eq!(memory.dirty_pages(),1);
}

#[test]
fn periodic_guest_lengths_check_authority_before_capacity_or_publication() {
    let elf=Image::parse(fixture()).unwrap();
    let mut memory=Memory::prepare(&elf,request(),1).unwrap();
    let rsp=memory.initial_state().gpr[4];
    let stripe=Pattern::new(&[0,3,7],u64::MAX).unwrap();
    assert!(Pattern::new(&[],0).is_none());
    let before=memory.read::<24>(rsp).unwrap();
    let index=memory.first_indexed_zero(rsp,3);
    memory.write_pattern(u64::MAX,0,stripe).unwrap();
    assert_eq!(memory.dirty_pages(),0);
    let transaction=[
        Chunk{address:rsp,data:Data::Pattern{pattern:stripe,length:24}},
        Chunk{address:0x404ffe,data:Data::Pattern{pattern:stripe,length:u64::MAX}},
    ];
    let denied=Fault{address:0x405000,access:Access::Write,cause:FaultCause::Permission};
    assert_eq!(memory.check_span(0x404ffe,u64::MAX,Access::Write),Err(denied));
    assert_eq!(memory.write_chunks(&transaction),Err(WriteError::Fault(denied)));
    assert_eq!(memory.read::<24>(rsp).unwrap(),before);
    assert_eq!(memory.first_indexed_zero(rsp,3),index);
    assert_eq!(memory.dirty_pages(),0);
    let capacity=[
        Chunk{address:rsp,data:Data::Bytes(&[0;8])},
        Chunk{address:0x404000,data:Data::Pattern{pattern:stripe,length:16}},
    ];
    assert_eq!(memory.write_chunks(&capacity),Err(WriteError::Capacity));
    assert_eq!(memory.read::<24>(rsp).unwrap(),before);
    assert_eq!(memory.read::<16>(0x404000).unwrap(),[0;16]);
    assert_eq!(memory.first_indexed_zero(rsp,3),index);
    assert_eq!(memory.dirty_pages(),0);
}

fn first_scalar_denied(
    memory:&Memory<'_>, first:u64, stride:u64, bound:u64,
)->Result<Option<DeniedWord>,ReadRunError>{
    if bound>0&&stride==0 {return Err(ReadRunError::ZeroStride);}
    for rank in 0..bound {
        let address=rank.checked_mul(stride).and_then(|n|first.checked_add(n))
            .filter(|p|p.checked_add(8).is_some()).ok_or(ReadRunError::Wrap{rank})?;
        if let Err(fault)=memory.read::<8>(address) {
            return Ok(Some(DeniedWord{rank,fault}));
        }
    }
    Ok(None)
}

#[test]
fn stride_can_skip_an_unmapped_gap_without_concealing_the_next_denial() {
    let mut raw=fixture();
    let last_load_vaddr=64+4*56+16;
    raw[last_load_vaddr..last_load_vaddr+8].copy_from_slice(&0x406020u64.to_le_bytes());
    let elf=Image::parse(raw).unwrap();
    let m=Memory::prepare(&elf,request(),0).unwrap();
    let start=0x404ff8;
    assert_eq!(m.first_denied_qword(start,0x1008,2),Ok(None));
    assert_eq!(
        m.first_denied_qword(start,0x1008,3),
        Ok(Some(DeniedWord{rank:2,fault:Fault{
            address:0x407008,access:Access::Read,cause:FaultCause::Unmapped,
        }})),
    );
    assert_eq!(m.first_denied_qword(start+1,0x1008,2),Ok(Some(DeniedWord{rank:0,fault:Fault{
        address:0x405000,access:Access::Read,cause:FaultCause::Unmapped,
    }})));
    assert_eq!(m.dirty_pages(),0);
}

#[test]
fn adjacent_readable_permissions_allow_an_unaligned_cross_extent_word() {
    let elf=Image::parse(fixture()).unwrap();
    let m=Memory::prepare(&elf,request(),0).unwrap();
    assert_eq!(m.first_denied_qword(0x401fff,4096,4),Ok(None)); // RX→RW→RW→R seams
    let mut raw=fixture();
    let last_load_flags=64+4*56+4;
    raw[last_load_flags..last_load_flags+4].fill(0);
    let elf=Image::parse(raw).unwrap();
    let m=Memory::prepare(&elf,request(),0).unwrap();
    assert_eq!(m.first_denied_qword(0x404fef,9,2),Ok(None));
    assert_eq!(m.first_denied_qword(0x404fef,9,3),Ok(Some(DeniedWord{rank:2,fault:Fault{
        address:0x405001,access:Access::Read,cause:FaultCause::Permission,
    }})));
    assert_eq!(m.first_denied_qword(0x404ff1,9,2),Ok(Some(DeniedWord{rank:1,fault:Fault{
        address:0x405000,access:Access::Read,cause:FaultCause::Permission,
    }})));
}

#[test]
fn enormous_permission_runs_clip_before_wrap_or_copying_data() {
    const END:u64=(1u64<<47)-4096;
    let elf=Image::parse(fixture()).unwrap();
    let mut req=request();
    req.stack=STACK.start..END;
    let m=Memory::prepare(&elf,req,0).unwrap();
    let from=STACK.start+15;
    let first_denied=(END-from-8)/8+1;
    assert!(first_denied>1_000_000_000_000);
    assert_eq!(m.first_denied_qword(from,8,first_denied),Ok(None));
    assert_eq!(m.first_denied_qword(from,8,u64::MAX),Ok(Some(DeniedWord{rank:first_denied,fault:Fault{
        address:END,access:Access::Read,cause:FaultCause::OutsideUser,
    }})));
    assert_eq!(m.first_denied_qword(u64::MAX,0,0),Ok(None));
    assert_eq!(m.first_denied_qword(u64::MAX,0,1),Err(ReadRunError::ZeroStride));
    assert_eq!(m.first_denied_qword(u64::MAX-4,16,1),Err(ReadRunError::Wrap{rank:0}));
    assert_eq!(m.first_denied_qword(0x400000,u64::MAX,1),Ok(None));
    assert_eq!(m.first_denied_qword(0x400000,u64::MAX,2),Err(ReadRunError::Wrap{rank:1}));
    assert_eq!(m.first_denied_qword(0x406000,u64::MAX,u64::MAX),Ok(Some(DeniedWord{
        rank:0,fault:Fault{address:0x406000,access:Access::Read,cause:FaultCause::Unmapped},
    })));
    assert_eq!(m.dirty_pages(),0);
}

#[test]
fn permission_frontiers_agree_with_scalar_owner_reads_across_mapping_shapes() {
    let alias=64+4*56;
    let mut count=0;
    for changes in [0u8,1,2,3] {
        let mut raw=fixture();
        if changes&1!=0 {raw[alias+16..alias+24].copy_from_slice(&0x406020u64.to_le_bytes());}
        if changes&2!=0 {raw[alias+4..alias+8].fill(0);}
        let elf=Image::parse(raw).unwrap();
        let m=Memory::prepare(&elf,request(),0).unwrap();
        for edge in [4096,0x400000,0x401000,0x402000,0x404000,0x405000,0x406000,
            0x407000,STACK.start,STACK.end,(1u64<<47)-4096,u64::MAX-20]
        {
            for from in edge-7..=edge+7 {
                for step in [0,1,3,7,8,9,16,63,4093,4096,4104,8192,u64::MAX] {
                    for bound in [0,1,2,5,17,65] {
                        assert_eq!(m.first_denied_qword(from,step,bound),
                            first_scalar_denied(&m,from,step,bound),
                            "shape={changes} addr={from:#x} stride={step} bound={bound}");
                        count+=1;
                    }
                }
            }
        }
    }
    assert_eq!(count,56_160);
}

#[test]
#[ignore = "requires SODS_BASH_ELF, the pinned static Bash fixture"]
fn actual_bash_dynamic_table_has_an_owner_permission_frontier_before_stack() {
    let raw=std::fs::read(std::env::var_os("SODS_BASH_ELF").expect("set SODS_BASH_ELF")).unwrap();
    let elf=Image::parse_at(raw,Some(0x400000)).unwrap();
    assert_eq!(elf.entry(),0x41695f);
    let m=Memory::prepare(&elf,request(),0).unwrap();
    let expected=DeniedWord{rank:5675,fault:Fault{
        address:0x5a5008,access:Access::Read,cause:FaultCause::Unmapped,
    }};
    let start=0x58ed58; // this independent fixture's PT_DYNAMIC
    assert_eq!(m.first_denied_qword(start,16,u64::MAX),Ok(Some(expected)));
    assert_eq!(first_scalar_denied(&m,start,16,7000),Ok(Some(expected)));
    assert_eq!(m.first_denied_qword(start,16,expected.rank),Ok(None));
    assert!(expected.fault.address < m.initial_state().gpr[4]);
    assert_eq!(m.dirty_pages(),0);
}

#[test]
fn sparse_projection_uses_one_existing_owner_publication() {
    let image = Image::parse(fixture()).unwrap();
    let base = 0x403ffeu64;
    let projected = [Some(0xac), None, Some(0x52)];
    let writes: Vec<_> = projected.iter().enumerate().filter_map(|(i, value)| {
        value.as_ref().map(|byte| Write { address: base+i as u64, bytes: std::slice::from_ref(byte) })
    }).collect();
    let mut owner = Memory::prepare(&image, request(), 2).unwrap();
    owner.write_exact(base+1, &[0x39]).unwrap();
    owner.write_all(&writes).unwrap();
    assert_eq!(owner.read::<5>(base-1), Ok([0,0xac,0x39,0x52,0]));
    assert_eq!(owner.dirty_pages(), 2);

    let mut limited = Memory::prepare(&image, request(), 1).unwrap();
    assert_eq!(limited.write_all(&writes), Err(WriteError::Capacity));
    assert_eq!(limited.read::<5>(base-1), Ok([0;5]));
    assert_eq!(limited.dirty_pages(), 0);

    let mut denied = Memory::prepare(&image, request(), 0).unwrap();
    let tail = [Write { address: base, bytes: &[0xac] },
                Write { address: 0x405000, bytes: &[0x52] }];
    assert_eq!(denied.write_all(&tail), Err(WriteError::Fault(Fault {
        address: 0x405000, access: Access::Write, cause: FaultCause::Permission
    })));
    assert_eq!(denied.read::<5>(base-1), Ok([0;5]));
    assert_eq!(denied.dirty_pages(), 0);
}

#[test]
fn sparse_keep_span_does_not_materialize_or_require_write_access() {
    let image = Image::parse(fixture()).unwrap();
    let mut owner = Memory::prepare(&image, request(), 2).unwrap();
    let writes = [
        Write { address: 0x404fff, bytes: &[0xac] },
        // The read-only file page and unmapped gap in between are Keep.
        Write { address: STACK.start, bytes: &[0x52] },
    ];
    assert_eq!(owner.check(0x405000, 1, Access::Write), Err(Fault {
        address: 0x405000, access: Access::Write, cause: FaultCause::Permission
    }));
    owner.write_all(&writes).unwrap();
    assert_eq!(owner.read::<1>(0x404fff), Ok([0xac]));
    assert_eq!(owner.read::<4>(ALIAS), Ok(*b"data"));
    assert_eq!(owner.read::<1>(STACK.start), Ok([0x52]));
    assert_eq!(owner.dirty_pages(), 2);
}
