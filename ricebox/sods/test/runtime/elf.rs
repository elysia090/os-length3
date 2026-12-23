//! Independent ELF64 program-header fixtures. No compiler output or engine trace
//! defines the expected map: the table below is the entire input specification.
use sods::{
    memory::index::SpanIndex,
    process::elf::{ElfError, Image},
    memory::{EXECUTE, Memory, READ, WRITE},
};

#[derive(Clone, Copy)]
struct Header {
    flags: u32,
    offset: u64,
    address: u64,
    file_size: u64,
    memory_size: u64,
    align: u64,
}

fn put(bytes: &mut [u8], offset: usize, size: usize, value: u64) {
    bytes[offset..offset + size].copy_from_slice(&value.to_le_bytes()[..size]);
}

fn image(entry: u64, headers: &[Header], length: usize) -> Vec<u8> {
    let mut bytes = vec![0; length];
    bytes[..7].copy_from_slice(&[127, b'E', b'L', b'F', 2, 1, 1]);
    for (offset, size, value) in [
        (16, 2, 2),
        (18, 2, 62),
        (20, 4, 1),
        (24, 8, entry),
        (32, 8, 64),
        (52, 2, 64),
        (54, 2, 56),
        (56, 2, headers.len() as u64),
    ] {
        put(&mut bytes, offset, size, value);
    }
    for (n, h) in headers.iter().enumerate() {
        let p = 64 + n * 56;
        put(&mut bytes, p, 4, 1);
        put(&mut bytes, p + 4, 4, h.flags as u64);
        for (offset, value) in [
            (8, h.offset),
            (16, h.address),
            (32, h.file_size),
            (40, h.memory_size),
            (48, h.align),
        ] {
            put(&mut bytes, p + offset, 8, value);
        }
    }
    bytes
}

fn code() -> Header {
    Header {
        flags: 5,
        offset: 0,
        address: 0x400000,
        file_size: 512,
        memory_size: 512,
        align: 4096,
    }
}

fn install(bytes: Vec<u8>) -> Result<(Image, Memory, SpanIndex), ElfError> {
    let image = Image::parse(bytes)?;
    let mut memory = Memory::default();
    let mut index = SpanIndex::new(8);
    image.map(&mut memory, &mut index)?;
    Ok((image, memory, index))
}

#[test]
fn sections_are_unneeded_and_file_bss_holes_permissions_are_exact() {
    let headers = [
        code(),
        Header {
            flags: 6,
            offset: 0x1123,
            address: 0x402123,
            file_size: 19,
            memory_size: 4096 + 31,
            align: 4096,
        },
        Header {
            flags: 6,
            offset: u64::MAX, // A pure BSS segment reads no file offset.
            address: 0x405080,
            file_size: 0,
            memory_size: 64,
            align: 1,
        },
    ];
    let mut bytes = image(0x400180, &headers, 0x1140);
    bytes[0x180] = 0x90;
    for i in 0..19 {
        bytes[0x1123 + i] = 11 + i as u8;
    }
    let (parsed, mut memory, mut index) = install(bytes).unwrap();
    assert_eq!(parsed.entry, 0x400180);
    assert_eq!((parsed.phdr, parsed.phnum), (0x400040, 3));
    assert_eq!(memory.fetch(parsed.entry).unwrap().0, 0x90);
    for address in 0x402000..0x404000 {
        let expected = if (0x402123..0x402136).contains(&address) {
            11 + address - 0x402123
        } else {
            0
        };
        assert_eq!(memory.read(address, 1), Ok(expected), "{address:x}");
    }
    for address in 0x405000..0x406000 {
        assert_eq!(memory.read(address, 1), Ok(0));
    }
    let hole = memory.read(0x401000, 1).unwrap_err();
    assert_eq!(
        (hole.address, hole.access, hole.present),
        (0x401000, READ, false)
    );
    let write = memory.write(0x400180, 1, 1, &mut index).unwrap_err();
    assert_eq!((write.access, write.present), (WRITE, true));
    let execute = memory.fetch(0x402123).unwrap_err();
    assert_eq!((execute.access, execute.present), (EXECUTE, true));
    memory.write(0x402123, 8, 0x12345678, &mut index).unwrap();
    assert_eq!(memory.read(0x402123, 8), Ok(0x12345678));
}

#[test]
fn sixty_four_bit_addresses_and_adjacent_equal_permission_parts_remain_distinct() {
    let base = 0x100_0000_0000;
    let headers = [
        Header {
            address: base,
            ..code()
        },
        Header {
            flags: 6,
            offset: 512,
            address: base + 0x2000,
            file_size: 4,
            memory_size: 8,
            align: 1,
        },
        Header {
            flags: 6,
            offset: 516,
            address: base + 0x2008,
            file_size: 4,
            memory_size: 8,
            align: 1,
        },
    ];
    let mut bytes = image(base + 0x180, &headers, 520);
    bytes[512..].copy_from_slice(b"abcdefgh");
    let (parsed, memory, _) = install(bytes).unwrap();
    assert_eq!(parsed.entry, base + 0x180);
    assert_eq!(memory.read(base + 0x2000, 8), Ok(0x64636261));
    assert_eq!(memory.read(base + 0x2008, 8), Ok(0x68676665));
    assert!(!memory.mapped(0x2000));
}

#[test]
fn malformed_or_excluded_headers_refuse_without_installation() {
    let original = image(0x400180, &[code()], 512);
    let cases = [
        (16, 2, 1, ElfError::Unsupported), // ET_REL is not a process image.
        (18, 2, 3, ElfError::Format),      // Not AMD64.
        (24, 8, 0x400300, ElfError::NoEntry),
        (32, 8, u64::MAX, ElfError::Bounds),
        (56, 2, 0, ElfError::Bounds),
        (56, 2, 1025, ElfError::Bounds),
        (64, 4, 3, ElfError::Unsupported), // PT_INTERP has a separate contract.
        (68, 4, 6, ElfError::NoEntry),
        (72, 8, u64::MAX - 1, ElfError::Bounds),
        (80, 8, u64::MAX - 255, ElfError::Bounds),
        (96, 8, 513, ElfError::Bounds),
        (104, 8, 511, ElfError::Bounds),
        (112, 8, 3, ElfError::Layout),
    ];
    for (offset, size, value, expected) in cases {
        let mut bytes = original.clone();
        put(&mut bytes, offset, size, value);
        assert_eq!(Image::parse(bytes).err(), Some(expected), "field {offset}");
    }
    for end in [0, 6, 63, 64, 119, 511] {
        assert!(
            Image::parse(original[..end].to_vec()).is_err(),
            "length {end}"
        );
    }
}

#[test]
fn overlapping_extents_and_ambiguous_page_permissions_are_explicitly_excluded() {
    let next = Header {
        flags: 6,
        offset: 512,
        address: 0x4001ff,
        file_size: 1,
        memory_size: 1,
        align: 1,
    };
    assert_eq!(
        install(image(0x400180, &[code(), next], 513)).err(),
        Some(ElfError::Layout)
    );
    let next = Header {
        address: 0x400200,
        ..next
    };
    assert_eq!(
        install(image(0x400180, &[code(), next], 513)).err(),
        Some(ElfError::Layout)
    );
}

#[test]
fn loader_counts_copy_sites_separately_from_container_bss_and_page_initialization() {
    let headers = [
        code(),
        Header {
            flags: 6,
            offset: 0x1fff,
            address: 0x402fff,
            file_size: 3,
            memory_size: 4097,
            align: 4096,
        },
    ];
    let mut bytes = image(0x400180, &headers, 0x2002);
    bytes[0x1fff..].copy_from_slice(&[11, 12, 13]);
    let parsed = Image::parse(bytes).unwrap();
    let mut memory = Memory::default();
    let work = parsed.map(&mut memory, &mut SpanIndex::new(8)).unwrap();
    assert_eq!(work.elf_bytes, 0x2002);
    assert_eq!(work.owned_elf_copied, 0); // Native caller transferred ownership.
    assert_eq!(work.file_payload_copied, 515);
    assert_eq!(work.declared_bss, 4094);
    assert_eq!(work.composed_page_zeroed, 0); // No temporary page composition.
    assert_eq!(work.frame_allocated_zeroed, 3 * 4096);
    assert_eq!(work.frame_cleared, 0); // Fresh backing is zeroed exactly once.
    assert_eq!(work.frame_copied, 515); // Directly initialized payload, not full page copies.
    assert_eq!(memory.read(0x402fff, 3).unwrap(), 0x0d0c0b);
    assert_eq!(memory.read(0x403002, 8).unwrap(), 0);
}

#[test]
fn last_shared_page_conflict_does_not_replace_a_preexisting_mapping() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(8);
    let f = m.new_frame(&[0x7d]);
    m.map(0x400000, f, READ | EXECUTE, &mut index).unwrap();
    let lease = m.fetch(0x400000).unwrap().1;
    let watch = index.insert(0x400000, 9, &[lease]).unwrap();
    let a = Header { flags: 6, offset: 0, address: 0x404000,
        file_size: 0, memory_size: 8, align: 1 };
    let z = Header { flags: 4, address: a.address + 9, ..a };
    let parsed = Image::parse(image(0x400180, &[z, code(), a], 512)).unwrap();
    assert_eq!(parsed.map(&mut m, &mut index), Err(ElfError::Layout));
    assert_eq!(m.resident_frames(), 1);
    assert_eq!(m.fetch(0x400000).unwrap(), (0x7d, lease));
    assert!(index.authorize(watch, |_, s| s.frame == lease.frame && s.offset == lease.offset));
    assert!(!m.mapped(a.address));
}

#[test]
fn equal_permission_chain_deduplicates_boundary_pages_not_neighbor_aliases() {
    let mut m = Memory::default();
    let mut index = SpanIndex::new(8);
    let old = m.new_frame(&[0xa7]);
    for a in [0x400000,0x990000] {
        m.map(a,old,READ | EXECUTE,&mut index).unwrap();
    }
    let old_src = m.fetch(0x400000).unwrap().1;
    let alias_src = m.fetch(0x990000).unwrap().1;
    let old_watch = index.insert(0x400000,7,&[old_src]).unwrap();
    let alias_watch = index.insert(0x990000,8,&[alias_src]).unwrap();
    let part = Header { flags: 6, offset: 0, address: 0x402001,
        file_size:0, memory_size: 1, align:1 };
    let mut heads=vec![part,Header { address: 0x402010, ..part },code(),
        Header { address:0x402020, memory_size:4100, ..part },
        Header { address:0x404000,flags:4,..part },Header { address:0x409001,..part }];
    heads.reverse();
    let bytes=image(0x400180,&heads,512);
    let parsed=Image::parse(bytes).unwrap();
    let w=parsed.map(&mut m,&mut index).unwrap();
    assert_eq!((w.frame_allocated_zeroed,w.frame_cleared,w.frame_copied,
        w.declared_bss), (5*4096,0,512,4104));
    assert!(!index.authorize(old_watch, |_,_|true));
    assert!(index.authorize(alias_watch, |_,s|s.frame==alias_src.frame && s.offset==alias_src.offset));
    assert_eq!(m.fetch(0x990000).unwrap(),(0xa7,alias_src));
    assert!(m.check(0x402fff,2,WRITE).is_ok());
    assert!(m.check(0x404000,1,WRITE).is_err());
    assert!(!m.mapped(0x405000));
}

#[test]
fn file_and_zero_pages_of_an_unaligned_final_load_match_explicit_mappings() {
    for full_pages in [15, 16, 17, 65] {
        let base = 0x500000;
        let start = base + 0x123;
        let end = base + 4096 * (full_pages + 1) + 19;
        let last_file = end - 4096 - 37;
        let offset = 0x1123;
        let data = Header {
            flags: 6,
            offset,
            address: start,
            file_size: last_file - start + 1,
            memory_size: end - start,
            align: 4096,
        };
        let mut bytes = image(0x400180, &[code(), data], (offset + data.file_size) as usize);
        for (i, b) in bytes[offset as usize..].iter_mut().enumerate() {
            *b = (i % 251 + 1) as u8;
        }
        let parsed = Image::parse(bytes.clone()).unwrap();
        for pristine in [true, false] {
            let mut m = Memory::default();
            let mut index = SpanIndex::new(8);
            if !pristine {
                let spare = m.new_frame(&[9]);
                m.map(0x700000, spare, READ, &mut index).unwrap();
            }
            let work = parsed.map(&mut m, &mut index).unwrap();
            assert_eq!(work.file_payload_copied, 512 + data.file_size);
            assert_eq!(work.frame_copied, 512 + data.file_size);
            assert_eq!(work.declared_bss, data.memory_size - data.file_size);
            assert_eq!(work.frame_allocated_zeroed, 4096 * (full_pages + 3));
            assert_eq!(m.read(start - 1, 1), Ok(0));
            assert_eq!(m.read(start, 1), Ok(1));
            for at in (base + 4096..end).step_by(4096) {
                let expected = if at <= last_file {
                    bytes[(offset + at - start) as usize] as u64
                } else {
                    0
                };
                assert_eq!(m.read(at, 1), Ok(expected));
                assert!(m.fetch(at).unwrap_err().present);
            }
            assert_eq!(m.read(last_file, 2), Ok(*bytes.last().unwrap() as u64));
            assert_eq!(m.read(end - 8, 8), Ok(0));
            let at = base + 8192;
            m.protect(at, READ, &mut index).unwrap();
            assert!(m.write(at, 1, 17, &mut index).unwrap_err().present);
            m.write(at - 1, 1, 11, &mut index).unwrap();
            m.unmap(at + 4096, &mut index);
            assert!(!m.mapped(at + 4096));
            assert_eq!(m.read(at - 1, 1), Ok(11));
            assert!(m.mapped(at));
            assert!(m.mapped(at + 8192));
        }
    }
}

#[test]
fn sole_task_exit_preserves_registered_memory() {
    use sods::execution::runtime::{Engine, Io, Stop};

    #[derive(Default)]
    struct Output(Vec<Vec<u8>>);

    impl Io for Output {
        fn write(&mut self, fd: u32, bytes: &[u8]) -> i64 {
            assert_eq!(fd, 1);
            self.0.push(bytes.to_vec());
            bytes.len() as i64
        }
    }

    fn lea_rip(program: &mut Vec<u8>, entry: u64, register: u8, data: u64) {
        // REX.W + LEA + ModRM + disp32; RIP refers to the end of the instruction.
        let next_pc = entry + (program.len() + 3 + size_of::<i32>()) as u64;
        let disp = i32::try_from(data - next_pc).unwrap();
        program.extend([0x48, 0x8d, 0x05 | register << 3]);
        program.extend(disp.to_le_bytes());
    }

    fn mov_imm32(program: &mut Vec<u8>, register: u8, value: u32) {
        program.push(0xb8 + register);
        program.extend(value.to_le_bytes());
    }

    const EAX: u8 = 0;
    const EDX: u8 = 2;
    const ESI: u8 = 6;
    const EDI: u8 = 7;
    const SYSCALL: [u8; 2] = [0x0f, 0x05];
    const SET_TID_ADDRESS: u32 = 218;
    const SYS_WRITE: u32 = 1;
    const STATUS: u8 = 37;
    const WORD: u32 = 0x5152_5354;

    let text = code();
    let entry = text.address + 0x180;
    let data = Header {
        flags: 6,
        offset: 0x1000,
        address: 0x402000,
        file_size: size_of::<u32>() as u64,
        memory_size: size_of::<u32>() as u64,
        align: 0x1000,
    };
    for number in [60, 231] { // exit, exit_group
        let mut program = Vec::new();
        lea_rip(&mut program, entry, EDI, data.address);
        mov_imm32(&mut program, EAX, SET_TID_ADDRESS);
        program.extend(SYSCALL);
        mov_imm32(&mut program, EDI, 1);
        lea_rip(&mut program, entry, ESI, data.address);
        mov_imm32(&mut program, EDX, size_of::<u32>() as u32);
        mov_imm32(&mut program, EAX, SYS_WRITE);
        program.extend(SYSCALL);
        mov_imm32(&mut program, EDI, u32::from(STATUS));
        mov_imm32(&mut program, EAX, number);
        program.extend(SYSCALL);

        let mut elf = image(entry, &[text, data], (data.offset + data.file_size) as usize);
        let at = (entry - text.address) as usize;
        elf[at..at + program.len()].copy_from_slice(&program);
        elf[data.offset as usize..].copy_from_slice(&WORD.to_le_bytes());

        let mut engine = Engine::load(elf).unwrap();
        engine.start(&[b"tid".to_vec()], &[], [0; 16]).unwrap();
        let mut output = Output::default();
        // Retire LEA, MOV and set_tid_address before checking the registration result.
        assert_eq!(engine.run(3, &mut output), Stop::Budget);
        assert_eq!(engine.cpu.registers[usize::from(EDI)], data.address);
        assert_eq!(engine.cpu.registers[usize::from(EAX)], 1);
        assert!(output.0.is_empty());
        assert_eq!(engine.read_memory(data.address, size_of::<u32>()), Ok(u64::from(WORD)));

        // Five instructions for write and three for exit.
        assert_eq!(engine.run(8, &mut output), Stop::Exit(STATUS));
        assert_eq!(output.0, [WORD.to_le_bytes().to_vec()]);
        // Engine still owns this mapping. The transport's offered bytes have
        // already been copied and are not used to read the guest after exit.
        assert_eq!(engine.read_memory(data.address, size_of::<u32>()), Ok(u64::from(WORD)));
        assert_eq!(engine.run(1, &mut output), Stop::Exit(STATUS));
        assert_eq!(output.0.len(), 1);
    }
}
