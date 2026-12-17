use sods_verifieder::{
    compiler::{
        compile,
        elf::{DynamicError, Image, ImageError, LoadError, RangeError},
        x86::{self, DecodeError},
    },
    execution::x86::{Boundary, State, bind},
    verifieder::elf::{EntryError, verify_entry},
};

const PH: usize = 0x80;
const TEXT_AT: usize = 0x1020;
const TEXT: u64 = 0x401020;
const DATA: u64 = 0x404000;
const CODE: &[u8] = &[
    0x90,                         // nop
    0x48, 0x8d, 0x0d, 7, 0, 0, 0, // lea 7(%rip),%rcx
    0x48, 0x89, 0xc8,             // mov %rcx,%rax
];

fn put<const N: usize>(bytes: &mut [u8], at: usize, value: [u8; N]) {
    bytes[at..at + N].copy_from_slice(&value);
}

fn segment(bytes: &mut [u8], index: usize, flags: u32, fields: [u64; 5]) {
    let p = PH + index * 56;
    put(bytes, p, 1u32.to_le_bytes());
    put(bytes, p + 4, flags.to_le_bytes());
    for (i, value) in [8, 16, 32, 40, 48].into_iter().zip(fields) {
        put(bytes, p + i, value.to_le_bytes());
    }
}

fn fixture(memory: usize) -> Vec<u8> {
    let mut bytes = vec![0; 0x2004];
    put(&mut bytes, 0, *b"\x7fELF\x02\x01\x01");
    put(&mut bytes, 16, 2u16.to_le_bytes());
    put(&mut bytes, 18, 62u16.to_le_bytes());
    put(&mut bytes, 20, 1u32.to_le_bytes());
    put(&mut bytes, 24, TEXT.to_le_bytes());
    put(&mut bytes, 32, (PH as u64).to_le_bytes());
    // This is PT_LOAD admission, not a section-table reader.
    put(&mut bytes, 40, u64::MAX.to_le_bytes());
    put(&mut bytes, 52, 64u16.to_le_bytes());
    put(&mut bytes, 54, 56u16.to_le_bytes());
    put(&mut bytes, 56, 2u16.to_le_bytes());
    put(&mut bytes, 60, 47u16.to_le_bytes());
    segment(&mut bytes, 0, 5, [TEXT_AT as u64, TEXT, CODE.len() as u64, memory as u64, 4096]);
    segment(&mut bytes, 1, 6, [0x2000, DATA, 4, 16, 4096]);
    bytes[TEXT_AT..TEXT_AT + CODE.len()].copy_from_slice(CODE);
    put(&mut bytes, 0x2000, *b"data");
    bytes
}

#[test]
fn executable_slice_is_exactly_a_single_file_backed_rx_range() {
    let with_zeros = Image::parse(fixture(CODE.len() + 8)).unwrap();
    let code_end = TEXT + CODE.len() as u64;
    assert_eq!(with_zeros.entry(), TEXT);
    let [text, data] = with_zeros.loads() else { panic!("exact two loads") };
    assert_eq!(text.addresses, TEXT..code_end + 8);
    assert_eq!(text.file, TEXT_AT..TEXT_AT + CODE.len());
    assert!(text.permissions.read() && text.permissions.execute() && !text.permissions.write());
    assert_eq!(data.addresses, DATA..DATA + 16);
    assert_eq!(data.file, 0x2000..0x2004);
    assert!(data.permissions.read() && data.permissions.write() && !data.permissions.execute());
    let mut cases = 0;
    for start in TEXT - 1..=code_end + 9 {
        for length in 0..=CODE.len() + 1 {
            let want = if length == 0 {
                Err(RangeError::Empty)
            } else if start < TEXT || start >= code_end + 8 {
                Err(RangeError::Outside { at: start })
            } else if start + length as u64 > code_end {
                Err(RangeError::ZeroFill { at: start.max(code_end) })
            } else {
                let i = (start - TEXT) as usize;
                Ok(&CODE[i..i + length])
            };
            let got = with_zeros.executable(start, length);
            if let Ok(code) = &got {
                assert_eq!(code.base(), start);
            }
            assert_eq!(got.as_ref().map(|code| code.bytes()).map_err(|error| *error), want);
            cases += 1;
        }
    }
    assert_eq!(cases, 286);
    assert_eq!(with_zeros.executable(DATA, 1).unwrap_err(), RangeError::NonExecutable { at: DATA });
    assert_eq!(with_zeros.executable(u64::MAX, 5).unwrap_err(), RangeError::AddressOverflow);
    let no_bss = Image::parse(fixture(CODE.len())).unwrap();
    assert_eq!(
        no_bss.entry_code(CODE.len() + 1).unwrap_err(),
        RangeError::CrossSegment { at: code_end },
    );
}

#[test]
fn layout_errors_are_reported_before_authorizing_entry() {
    for (slot, value, error) in [
        (8, u64::MAX - 2, LoadError::FileBounds),
        (16, u64::MAX - 2, LoadError::AddressBounds),
        (16, (1 << 47) - 4096, LoadError::AddressBounds),
        (32, 99, LoadError::FileLargerThanMemory),
        (48, 1 << 23, LoadError::Alignment),
        (48, 3, LoadError::Alignment),
        (8, TEXT_AT as u64 + 1, LoadError::Alignment),
    ] {
        let mut bytes = fixture(16);
        put(&mut bytes, 24, 0u64.to_le_bytes());
        put(&mut bytes, PH + slot, value.to_le_bytes());
        assert_eq!(
            Image::parse(bytes).unwrap_err(),
            ImageError::Segment { index: 0, error },
        );
    }
    for (flags, error) in [(7u32, LoadError::WriteExecute), (13, LoadError::Flags(13))] {
        let mut bytes = fixture(16);
        put(&mut bytes, PH + 4, flags.to_le_bytes());
        assert_eq!(Image::parse(bytes).unwrap_err(), ImageError::Segment { index: 0, error });
    }
    for (offset, address, error) in [
        (0x101e, TEXT - 2, LoadError::OutOfOrder),
        (0x1022, TEXT + 2, LoadError::Overlap),
        (0x1040, TEXT + 0x20, LoadError::SharedPage),
    ] {
        let mut bytes = fixture(16);
        segment(&mut bytes, 1, 6, [offset, address, 4, 16, 4096]);
        assert_eq!(Image::parse(bytes).unwrap_err(), ImageError::Segment { index: 1, error });
    }
    // Adjacent byte windows of even the same permissions on one page
    // must not be admitted as independent Linux page mappings.
    let mut adjacent = fixture(16);
    segment(&mut adjacent, 1, 5, [TEXT_AT as u64 + 16, TEXT + 16, 1, 1, 4096]);
    assert_eq!(Image::parse(adjacent).unwrap_err(), ImageError::Segment {
        index: 1, error: LoadError::SharedPage,
    });
    let mut truncated = fixture(16);
    truncated.pop();
    assert_eq!(Image::parse(truncated).unwrap_err(),
        ImageError::Segment { index: 1, error: LoadError::FileBounds });
}

#[test]
fn adjacent_pages_are_admitted_without_widening_either_executable_scope() {
    let mut bytes = fixture(16);
    const PAGE_END: u64 = 0x402000;
    const PAYLOAD: usize = 0x2000 - TEXT_AT;
    segment(&mut bytes, 0, 5, [TEXT_AT as u64, TEXT, PAYLOAD as u64, PAYLOAD as u64, 4096]);
    segment(&mut bytes, 1, 5, [0x2000, PAGE_END, 4, 4, 4096]);
    let image = Image::parse(bytes).unwrap();
    assert_eq!(image.entry_code(PAYLOAD).unwrap().bytes().len(), PAYLOAD);
    assert_eq!(image.entry_code(PAYLOAD + 1).unwrap_err(),
        RangeError::CrossSegment { at: PAGE_END });
    assert_eq!(image.executable(PAGE_END, 4).unwrap().bytes(), b"data");
}

#[test]
fn layout_keeps_distinct_va_authority_for_the_same_file_bytes() {
    let mut bytes = fixture(16);
    segment(&mut bytes, 1, 4, [TEXT_AT as u64, DATA + 0x20, CODE.len() as u64, 16, 4096]);
    let image = Image::parse(bytes).unwrap();
    assert_eq!(image.loads()[0].file, image.loads()[1].file);
    assert_eq!(image.entry_code(CODE.len()).unwrap().bytes(), CODE);
    assert_eq!(image.executable(DATA + 0x20, 1).unwrap_err(),
        RangeError::NonExecutable { at: DATA + 0x20 });

    let mut bytes = fixture(16);
    // Executable permission does not depend on an ELF read flag.
    put(&mut bytes, PH + 4, 1u32.to_le_bytes());
    let image = Image::parse(bytes).unwrap();
    assert!(!image.loads()[0].permissions.read());
    assert_eq!(image.entry_code(CODE.len()).unwrap().bytes(), CODE);
}

#[test]
fn malformed_input_and_unsupported_header_kinds_fail_closed() {
    let bytes = fixture(16);
    for size in 0..64 {
        assert_eq!(Image::parse(bytes[..size].to_vec()).unwrap_err(), ImageError::Header);
    }
    for size in 64..PH + 112 {
        assert_eq!(Image::parse(bytes[..size].to_vec()).unwrap_err(), ImageError::ProgramHeaders);
    }
    for count in [0u16, u16::MAX] {
        let mut bytes = fixture(16);
        put(&mut bytes, 56, count.to_le_bytes());
        assert_eq!(Image::parse(bytes).unwrap_err(), ImageError::ProgramHeaders);
    }
    for offset in [0u64, 63, u64::MAX - 20] {
        let mut bytes = fixture(16);
        put(&mut bytes, 32, offset.to_le_bytes());
        assert_eq!(Image::parse(bytes).unwrap_err(), ImageError::ProgramHeaders);
    }
    for (kind, machine) in [(1u16, 62u16), (2, 183)] {
        let mut bytes = fixture(16);
        put(&mut bytes, 16, kind.to_le_bytes());
        put(&mut bytes, 18, machine.to_le_bytes());
        assert_eq!(Image::parse(bytes).unwrap_err(), ImageError::Unsupported { kind, machine });
    }
    for kind in [2u32, 7, 0x6474_e553] {
        let mut bytes = fixture(16);
        put(&mut bytes, PH + 56, kind.to_le_bytes());
        assert_eq!(
            Image::parse(bytes).unwrap_err(),
            ImageError::UnsupportedHeader { index: 1, kind },
        );
    }
    for flags in [1u32, 2, 6, 7] {
        let mut bytes = fixture(16);
        put(&mut bytes, PH + 56, 0x6474_e551u32.to_le_bytes());
        put(&mut bytes, PH + 60, flags.to_le_bytes());
        let actual = Image::parse(bytes);
        if flags & 1 == 0 { assert_eq!(actual.unwrap().loads().len(), 1); }
        else { assert_eq!(actual.unwrap_err(), ImageError::Stack { index: 1, flags }); }
    }
    let mut no_load = fixture(16);
    put(&mut no_load, PH, 0u32.to_le_bytes());
    put(&mut no_load, PH + 56, 0u32.to_le_bytes());
    assert_eq!(Image::parse(no_load).unwrap_err(), ImageError::NoLoad);
}

#[test]
fn first_entry_byte_must_exist_and_authorize_execution() {
    for (pc, cause) in [
        (TEXT - 1, RangeError::Outside { at: TEXT - 1 }),
        (TEXT + 16, RangeError::Outside { at: TEXT + 16 }),
        (TEXT + 11, RangeError::ZeroFill { at: TEXT + 11 }),
        (DATA, RangeError::NonExecutable { at: DATA }),
        (u64::MAX, RangeError::AddressOverflow),
    ] {
        let mut bytes = fixture(16);
        put(&mut bytes, 24, pc.to_le_bytes());
        assert_eq!(Image::parse(bytes).unwrap_err(), ImageError::Entry(cause));
    }
}

#[test]
fn entry_authority_pins_bytes_ip_and_first_failure_before_candidate() {
    let image = Image::parse(fixture(16)).unwrap();
    let scope = image.entry_code(CODE.len()).unwrap().translate().unwrap();
    let candidate = compile(scope.source()).unwrap();
    // A candidate for exactly the same bytes at a different PC would
    // introduce a different RIP-relative constant; it cannot bind here.
    let shifted = x86::decode(CODE, TEXT + 1).unwrap();
    let shifted = compile(shifted.source()).unwrap();
    assert!(matches!(
        verify_entry(&image, CODE.len(), &shifted), Err(EntryError::Candidate(_)),
    ));
    assert_eq!(
        verify_entry(&image, CODE.len() + 1, &shifted).unwrap_err(),
        EntryError::Authority(RangeError::ZeroFill { at: TEXT + CODE.len() as u64 }),
    );
    assert!(matches!(
        verify_entry(&image, 2, &shifted),
        Err(EntryError::Translation(DecodeError::Truncated { pc, .. })) if pc == TEXT + 1,
    ));
    let mut mutated = fixture(16);
    mutated[TEXT_AT] = 0xcc; // Architecturally meaningful but not admitted.
    let different = Image::parse(mutated).unwrap();
    assert!(matches!(
        verify_entry(&different, CODE.len(), &candidate),
        Err(EntryError::Translation(DecodeError::OutsideProfile { pc, .. })) if pc == TEXT,
    ));

    let verified = verify_entry(&image, CODE.len(), &candidate).unwrap();
    let offsets = [0u64, 1, 8, 11];
    for i in 0..3 {
        for budget in 0..=5 {
            let mut state = State { rip: TEXT + offsets[i], gpr: [99; 16], rflags: 0x202 };
            let mut run = bind(&verified, &state).unwrap();
            let end = (i + budget).min(3);
            for insn in i..end {
                match insn {
                    0 => {}
                    1 => state.gpr[1] = TEXT + 8 + 7,
                    2 => state.gpr[0] = state.gpr[1],
                    _ => unreachable!(),
                }
            }
            state.rip = TEXT + offsets[end];
            let cut = run.grant(budget as u64);
            assert_eq!(cut.state, state);
            assert_eq!(cut.used, (end - i) as u64);
            assert_eq!(cut.retired, cut.used);
            assert_eq!(cut.boundary, if end == 3 { Boundary::ScopeEnd } else { Boundary::Budget });
        }
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn binutils_real_static_elf_authorizes_entry_and_matches_native_result() {
    use std::{fs, path::PathBuf, process::Command};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    fn command(cmd: &mut Command) -> String {
        let got = cmd.output().unwrap();
        assert!(got.status.success(), "{cmd:?}: {}", String::from_utf8_lossy(&got.stderr));
        String::from_utf8(got.stdout).unwrap()
    }

    let dir = std::env::temp_dir().join(format!("sods-elf-plan-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dir = Temp(dir);
    fs::write(dir.0.join("start.s"), r#"
        .global _start, scope_end
        .text
    _start:
        lea 37,%rax
        mov %rax,%rdi
        nop
    scope_end:
        mov $60,%eax
        syscall
        .section .note.GNU-stack,"",@progbits
    "#).unwrap();
    command(Command::new("as").current_dir(&dir.0).args(["--64", "start.s", "-o", "start.o"]));
    command(Command::new("ld").current_dir(&dir.0).args([
        "-m", "elf_x86_64", "-static", "--build-id=none", "-o", "start", "start.o",
    ]));
    let labels = command(Command::new("nm").current_dir(&dir.0).args(["-n", "start"]));
    let symbol = |name| {
        let fields = labels.lines()
            .filter_map(|line| line.split_whitespace().collect::<Vec<_>>().try_into().ok())
            .find(|[_, _, label]: &[&str; 3]| *label == name).unwrap();
        u64::from_str_radix(fields[0], 16).unwrap()
    };
    let start = symbol("_start");
    let end = symbol("scope_end");
    let image = Image::parse(fs::read(dir.0.join("start")).unwrap()).unwrap();
    assert_eq!(image.entry(), start);
    let length = usize::try_from(end - start).unwrap();
    let code = image.entry_code(length).unwrap().translate().unwrap();
    let candidate = compile(code.source()).unwrap();
    let verified = verify_entry(&image, length, &candidate).unwrap();
    let mut run = bind(&verified, &State { rip: start, gpr: [0x1234; 16], rflags: 0x202 }).unwrap();
    let native = Command::new(dir.0.join("start")).output().unwrap();
    assert_eq!(native.status.code(), Some(37));
    assert!(native.stdout.is_empty() && native.stderr.is_empty());
    let cut = run.grant(3);
    assert_eq!((cut.used, cut.retired, cut.boundary), (3, 3, Boundary::ScopeEnd));
    assert_eq!(cut.state.rip, end);
    assert_eq!(cut.state.gpr[7], native.status.code().unwrap() as u64);
    assert_eq!(cut.state.rflags, 0x202);
    // Linux can fetch the full next MOV. The declared one-byte suffix is
    // not a complete instruction and must never extend the certified scope.
    assert!(matches!(
        verify_entry(&image, length + 1, &candidate),
        Err(EntryError::Translation(DecodeError::Truncated { pc, .. })) if pc == end,
    ));
}

const TEST_BIAS: u64 = 0x400000;
const DYNAMIC_AT: usize = 0x2020;
const RELA_AT: usize = 0x20c0;

fn dynamic(bytes: &mut [u8], row: usize, tag: u64, value: u64) {
    put(bytes, DYNAMIC_AT + row * 16, tag.to_le_bytes());
    put(bytes, DYNAMIC_AT + row * 16 + 8, value.to_le_bytes());
}

fn pie_fixture() -> Vec<u8> {
    let mut bytes = fixture(16);
    bytes.resize(0x2200, 0);
    put(&mut bytes, 16, 3u16.to_le_bytes());
    put(&mut bytes, 24, (TEXT - TEST_BIAS).to_le_bytes());
    put(&mut bytes, 56, 3u16.to_le_bytes());
    segment(&mut bytes, 0, 5, [TEXT_AT as u64, TEXT - TEST_BIAS, CODE.len() as u64, 16, 4096]);
    segment(&mut bytes, 1, 6, [0x2000, DATA - TEST_BIAS, 0x200, 0x220, 4096]);
    segment(&mut bytes, 2, 6, [DYNAMIC_AT as u64, 0x4020, 96, 96, 8]);
    put(&mut bytes, PH + 2 * 56, 2u32.to_le_bytes());
    for (i, (tag, value)) in [
        (7, 0x40c0), (8, 24), (9, 24), (0x6fff_fff9, 1), (0x6fff_fffb, 0x0800_0000), (0, 0),
    ].into_iter().enumerate() {
        dynamic(&mut bytes, i, tag, value);
    }
    put(&mut bytes, RELA_AT, 0x4108u64.to_le_bytes());
    put(&mut bytes, RELA_AT + 8, 8u64.to_le_bytes());
    put(&mut bytes, RELA_AT + 16, 0x1020u64.to_le_bytes());
    bytes
}

#[test]
fn static_pie_relative_targets_and_code_follow_exact_explicit_bias() {
    assert_eq!(Image::parse(pie_fixture()).unwrap_err(),
        ImageError::Bias { kind: 3, requested: None });
    assert_eq!(Image::parse_at(pie_fixture(), Some(TEST_BIAS + 1)).unwrap_err(),
        ImageError::Bias { kind: 3, requested: Some(TEST_BIAS + 1) });
    assert_eq!(Image::parse_at(fixture(16), Some(TEST_BIAS)).unwrap_err(),
        ImageError::Bias { kind: 2, requested: Some(TEST_BIAS) });

    let normal = Image::parse_at(pie_fixture(), Some(TEST_BIAS)).unwrap();
    let shifted = Image::parse_at(pie_fixture(), Some(2 * TEST_BIAS)).unwrap();
    assert_eq!((normal.entry(), shifted.entry()), (TEXT, TEXT + TEST_BIAS));
    assert_eq!(normal.load_bias(), TEST_BIAS);
    assert_eq!(normal.relative_relocations(), 1);
    assert_eq!(shifted.relative_relocations(), 1);
    assert_eq!(normal.entry_code(CODE.len()).unwrap().bytes(), CODE);
    assert_eq!(shifted.entry_code(CODE.len()).unwrap().bytes(), CODE);
    assert_eq!(shifted.entry_code(CODE.len()).unwrap().base(), TEXT + TEST_BIAS);

    let source = normal.entry_code(CODE.len()).unwrap().translate().unwrap();
    let candidate = compile(source.source()).unwrap();
    assert!(matches!(verify_entry(&shifted, CODE.len(), &candidate), Err(EntryError::Candidate(_))));
    let checked = verify_entry(&normal, CODE.len(), &candidate).unwrap();
    let mut run = bind(&checked, &State { rip: normal.entry(), gpr: [99; 16], rflags: 0x202 }).unwrap();
    let cut = run.grant(3);
    assert_eq!((cut.state.rip, cut.state.gpr[0], cut.used, cut.retired),
        (TEXT + CODE.len() as u64, TEXT + 15, 3, 3));
}

#[test]
fn pie_admission_does_not_trust_external_loaders_or_text_writes() {
    let accept = |bytes| Image::parse_at(bytes, Some(TEST_BIAS));
    let mut interp = pie_fixture();
    put(&mut interp, PH + 2 * 56, 3u32.to_le_bytes());
    assert_eq!(accept(interp).unwrap_err(), ImageError::Interpreter { index: 2 });
    for (row, tag, value, expected) in [
        (0, 1, 0, DynamicError::Dependency),
        (0, 22, 0, DynamicError::TextRelocation),
        (0, 30, 4, DynamicError::TextRelocation),
        (0, 36, 0x40c0, DynamicError::Tag(36)),
        (0, 8, 24, DynamicError::Tag(8)),
        (0, 7, 0x3000, DynamicError::Table),
        (2, 9, 0, DynamicError::Table),
        (3, 0x6fff_fff9, 2, DynamicError::Table),
        (4, 0x6fff_fffb, 0, DynamicError::NotPie),
        (5, 21, 0, DynamicError::Unclosed),
    ] {
        let mut bytes = pie_fixture();
        dynamic(&mut bytes, row, tag, value);
        assert_eq!(accept(bytes).unwrap_err(), ImageError::Dynamic(expected));
    }
    for info in [37u64, (1 << 32) | 8] {
        let mut bytes = pie_fixture();
        put(&mut bytes, RELA_AT + 8, info.to_le_bytes());
        assert_eq!(accept(bytes).unwrap_err(), ImageError::Dynamic(DynamicError::Record { index: 0, info }));
    }
    for address in [0x1020u64, 0x421c, 0x3000] {
        let mut bytes = pie_fixture();
        put(&mut bytes, RELA_AT, address.to_le_bytes());
        assert_eq!(accept(bytes).unwrap_err(), ImageError::Dynamic(DynamicError::Destination {
            index: 0, address: TEST_BIAS + address,
        }));
    }
    let mut bytes = pie_fixture();
    put(&mut bytes, PH + 2 * 56 + 8, (DYNAMIC_AT as u64 + 16).to_le_bytes());
    assert_eq!(accept(bytes).unwrap_err(), ImageError::Dynamic(DynamicError::Header));

    let mut bytes = pie_fixture();
    put(&mut bytes, 56, 4u16.to_le_bytes());
    segment(&mut bytes, 3, 4, [0x2100, 0x4100, 32, 32, 8]);
    put(&mut bytes, PH + 3 * 56, 0x6474_e553u32.to_le_bytes());
    put(&mut bytes, 0x2100, 4u32.to_le_bytes());
    put(&mut bytes, 0x2104, 16u32.to_le_bytes());
    put(&mut bytes, 0x2108, 5u32.to_le_bytes());
    put(&mut bytes, 0x210c, *b"GNU\0");
    put(&mut bytes, 0x2110, 0xc000_0002u32.to_le_bytes()); // X86_FEATURE_1_AND, including CET.
    put(&mut bytes, 0x2114, 4u32.to_le_bytes());
    put(&mut bytes, 0x2118, 3u32.to_le_bytes());
    assert_eq!(accept(bytes).unwrap_err(), ImageError::Property { index: 3 });
}

#[test]
#[ignore = "requires SODS_BASH_ELF, the pinned static Bash fixture"]
fn pinned_real_bash_file_provides_rebased_executable_entry() {
    use std::{fs, process::Command};
    let path = std::env::var_os("SODS_BASH_ELF").expect("set SODS_BASH_ELF");
    let sha = Command::new("sha256sum").arg(&path).output().unwrap();
    assert!(sha.status.success());
    assert_eq!(sha.stdout.get(..64).unwrap(),
        b"b1579dd0f80f0a7afa772bfe389d73ce1b5c1e4c7e548dd839782f3bac82d95f");
    let bytes = fs::read(path).unwrap();
    let entry_bytes = [0x48, 0x31, 0xed, 0x48, 0x89, 0xe7, 0x48, 0x8d, 0x35, 0xec, 0x83, 0x17, 0x00,
        0x48, 0x83, 0xe4, 0xf0, 0xe8, 0x0b, 0x00, 0x00, 0x00];
    for bias in [TEST_BIAS, 2 * TEST_BIAS] {
        let image = Image::parse_at(bytes.clone(), Some(bias)).unwrap();
        assert_eq!(image.entry(), bias + 0x1695f);
        assert_eq!(image.relative_relocations(), 3518);
        assert_eq!(image.loads().len(), 4);
        let phdr = image.program_headers().unwrap();
        assert_eq!((phdr.address, phdr.entry_size, phdr.count), (bias + 64, 56, 11));
        let code = image.entry_code(entry_bytes.len()).unwrap();
        assert_eq!(code.base(), image.entry());
        assert_eq!(code.bytes(), entry_bytes);
        assert_eq!(image.executable(bias + 0x18ed58, 1).unwrap_err(),
            RangeError::NonExecutable { at: bias + 0x18ed58 });
    }
}
