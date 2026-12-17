use std::{collections::BTreeMap, num::NonZeroU64};

use sods_verifieder::{
    compiler::{compile, elf::Image},
    execution::{initial_stack::{AuxInputs, InitialStack, Request, StackError, prepare}, x86::{Boundary, bind}},
    verifieder::elf::verify_entry,
};

const STACK: std::ops::Range<u64> = 0x7000_0000..0x7000_2000;
const ARGS: &[&[u8]] = &[b"argv-zero", b"hello"];
const ENV: &[&[u8]] = &[b"SODS=yes"];
const EXECFN: &[u8] = b"/guest/file";
const RANDOM: [u8; 16] = *b"0123456789abcdef";

fn request<'a>(argv: &'a [&'a [u8]], environment: &'a [&'a [u8]], executable_name: &'a [u8])
    -> Request<'a>
{
    Request {
        stack: STACK, argv, environment, executable_name,
        aux: AuxInputs {
            uid: 1, euid: 2, gid: 3, egid: 4, secure: true,
            clock_ticks: NonZeroU64::new(100).unwrap(), hwcap: 8, hwcap2: 16, random: RANDOM,
        },
    }
}

fn fixture(header_alias: Option<bool>) -> Image {
    let mut raw = vec![0; 0x1001];
    raw[..9].copy_from_slice(b"\x7fELF\x02\x01\x01\0\0");
    raw[16..18].copy_from_slice(&2u16.to_le_bytes());
    raw[18..20].copy_from_slice(&62u16.to_le_bytes());
    raw[20..24].copy_from_slice(&1u32.to_le_bytes());
    raw[24..32].copy_from_slice(&0x401000u64.to_le_bytes());
    raw[32..40].copy_from_slice(&64u64.to_le_bytes());
    raw[52..54].copy_from_slice(&64u16.to_le_bytes());
    raw[54..56].copy_from_slice(&56u16.to_le_bytes());
    let loads = match header_alias {
        None => vec![(0x401000u64, 0x1000u64, 1u64, 5u32)],
        Some(aliased) => {
            let mut loads = vec![(0x400000, 0, 0x200, 4), (0x401000, 0x1000, 1, 5)];
            if aliased {
                loads.push((0x402000, 0, 0x200, 4));
            }
            loads
        }
    };
    raw[56..58].copy_from_slice(&(loads.len() as u16).to_le_bytes());
    for (i, (pc, at, size, flags)) in loads.into_iter().enumerate() {
        let start = 64 + i * 56;
        raw[start..start + 4].copy_from_slice(&1u32.to_le_bytes());
        raw[start + 4..start + 8].copy_from_slice(&flags.to_le_bytes());
        for (field, n) in [(8, at), (16, pc), (32, size), (40, size), (48, 4096)] {
            raw[start + field..start + field + 8].copy_from_slice(&n.to_le_bytes());
        }
    }
    raw[0x1000] = 0x90;
    Image::parse(raw).unwrap()
}

struct Parsed<'a> {
    args: Vec<&'a [u8]>,
    env: Vec<&'a [u8]>,
    aux: BTreeMap<u64, u64>,
    end_of_words: usize,
}

fn parse(s: &InitialStack) -> Parsed<'_> {
    let bytes = s.initialized_bytes();
    let mut words = bytes.chunks_exact(8).map(|word| u64::from_le_bytes(word.try_into().unwrap()));
    let argc = words.next().unwrap();
    let text = |p| {
        let tail = &bytes[usize::try_from(p - s.rsp()).unwrap()..];
        &tail[..tail.iter().position(|&b| b == 0).unwrap()]
    };
    let args = words.by_ref().take_while(|&p| p != 0).map(text).collect::<Vec<_>>();
    assert_eq!(args.len() as u64, argc);
    let env = words.by_ref().take_while(|&p| p != 0).map(text).collect::<Vec<_>>();
    let mut aux = BTreeMap::new();
    loop {
        let tag = words.next().unwrap();
        let field = words.next().unwrap();
        if tag == 0 {
            assert_eq!(field, 0);
            break;
        }
        assert!(aux.insert(tag, field).is_none());
    }
    let end_of_words = (args.len() + env.len() + 3 + 2 * (aux.len() + 1)) * 8;
    Parsed { args, env, aux, end_of_words }
}

#[test]
fn cells_pointers_terminators_and_initial_state_are_exact() {
    let image = fixture(Some(false));
    let stack = prepare(&image, request(ARGS, ENV, EXECFN)).unwrap();
    assert_eq!(stack.reservation(), STACK);
    assert_eq!(stack.rsp() % 16, 0);
    assert_eq!(stack.rsp() + stack.initialized_bytes().len() as u64, STACK.end);
    let got = parse(&stack);
    assert_eq!(got.args, ARGS);
    assert_eq!(got.env, ENV);
    let bytes = stack.initialized_bytes();
    let random = STACK.end - RANDOM.len() as u64;
    let execfn = random - EXECFN.len() as u64 - 1;
    assert_eq!(
        got.aux, BTreeMap::from([
            (3, 0x400040), (4, 56), (5, 2), (6, 4096), (7, 0), (8, 0), (9, 0x401000),
            (11, 1), (12, 2), (13, 3), (14, 4), (16, 8), (17, 100), (23, 1), (25, random),
            (26, 16), (31, execfn),
        ]),
    );
    let first = usize::try_from(u64::from_le_bytes(bytes[8..16].try_into().unwrap()) - stack.rsp()).unwrap();
    assert!(bytes[got.end_of_words..first].iter().all(|&b| b == 0));
    assert_eq!(&bytes[(random - stack.rsp()) as usize..], RANDOM);
    assert_eq!(
        &bytes[(execfn - stack.rsp()) as usize..(random - stack.rsp()) as usize],
        b"/guest/file\0",
    );
    let state = stack.state();
    assert_eq!((state.rip, state.gpr[4], state.gpr[2], state.rflags), (image.entry(), stack.rsp(), 0, 0x202));

    let scope = image.entry_code(1).unwrap().translate().unwrap();
    let candidate = compile(scope.source()).unwrap();
    let checked = verify_entry(&image, 1, &candidate).unwrap();
    let cut = bind(&checked, &state).unwrap().grant(1);
    assert_eq!((cut.used, cut.retired, cut.boundary), (1, 1, Boundary::ScopeEnd));
    assert_eq!(cut.state.gpr, state.gpr);
}

#[test]
fn malformed_inputs_fail_without_a_stack() {
    let image = fixture(Some(false));
    let mut unaligned = request(ARGS, ENV, EXECFN);
    unaligned.stack.start += 1;
    assert_eq!(prepare(&image, unaligned).unwrap_err(), StackError::Bounds);
    let mut alias = request(ARGS, ENV, EXECFN);
    alias.stack = 0x401000..0x402000;
    assert_eq!(prepare(&image, alias).unwrap_err(), StackError::Overlap);
    for image in [fixture(None), fixture(Some(true))] {
        assert_eq!(prepare(&image, request(ARGS, ENV, EXECFN)).unwrap_err(), StackError::NoProgramHeaders);
    }
    assert_eq!(prepare(&image, request(&[], ENV, EXECFN)).unwrap_err(), StackError::NoArguments);
    assert_eq!(prepare(&image, request(ARGS, ENV, b"bad\0path")).unwrap_err(), StackError::EmbeddedNul);
    assert_eq!(prepare(&image, request(&[b"a\0b"], ENV, EXECFN)).unwrap_err(), StackError::EmbeddedNul);
    let oversized = vec![b'a'; 8192];
    assert_eq!(prepare(&image, request(&[&oversized], ENV, EXECFN)).unwrap_err(), StackError::Capacity);
}

#[test]
#[ignore = "requires SODS_BASH_ELF, the pinned static Bash fixture"]
fn actual_bash_metadata_feeds_static_start_and_checked_entry_cut() {
    let raw = std::fs::read(std::env::var_os("SODS_BASH_ELF").expect("set SODS_BASH_ELF")).unwrap();
    let image = Image::parse_at(raw, Some(0x400000)).unwrap();
    let argv = &[&b"bash"[..], b"--noprofile", b"--norc", b"-c", b"printf x; exit 37"];
    let stack = prepare(&image, request(argv, &[], b"/bin/bash")).unwrap();
    let parsed = parse(&stack);
    assert_eq!(parsed.args, argv);
    assert!(parsed.env.is_empty());
    assert_eq!((parsed.aux[&3], parsed.aux[&4], parsed.aux[&5], parsed.aux[&9]),
        (0x400040, 56, 11, 0x41695f));
    let scope = image.entry_code(3).unwrap().translate().unwrap();
    let candidate = compile(scope.source()).unwrap();
    let checked = verify_entry(&image, 3, &candidate).unwrap();
    let cut = bind(&checked, &stack.state()).unwrap().grant(1);
    assert_eq!((cut.state.rip, cut.state.gpr[5], cut.state.gpr[4], cut.retired),
        (0x416962, 0, stack.rsp(), 1));
    assert_eq!(cut.boundary, Boundary::ScopeEnd);
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
#[test]
fn normalized_static_stack_words_agree_with_native_linux() {
    use std::{fs, os::unix::process::CommandExt, path::PathBuf, process::Command};

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    let dir = std::env::temp_dir().join(format!("sods-stack-oracle-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dir = Temp(dir);
    fs::write(dir.0.join("entry.s"), r#"
        .global _start
        .text
    _start:
        mov %rsp,%r9            # kernel-supplied stack
        sub $88,%rsp            # independent observation buffer
        mov (%r9),%r8
        mov %r8,0(%rsp)
        mov 8(%r9),%rcx
        movzbq (%rcx),%rax
        mov %rax,8(%rsp)
        mov 16(%r9),%rcx
        movzbq (%rcx),%rax
        mov %rax,16(%rsp)
        lea 16(%r9,%r8,8),%rsi # envp starts after argc, argv, NULL
        mov (%rsi),%rcx
        movzbq (%rcx),%rax
        mov %rax,24(%rsp)
        and $15,%r9
        mov %r9,32(%rsp)
        movq $-1,40(%rsp)
        movq $-1,48(%rsp)
        movq $-1,56(%rsp)
        movq $-1,64(%rsp)
        movq $-1,72(%rsp)
        movq $-1,80(%rsp)
    1:
        add $8,%rsi
        cmpq $0,-8(%rsi)
        jne 1b
    2:
        mov (%rsi),%rax
        mov 8(%rsi),%rdx
        add $16,%rsi
        test %rax,%rax
        jz 9f
        cmp $3,%rax
        jne 3f
        mov %rdx,40(%rsp)
    3:
        cmp $4,%rax
        jne 4f
        mov %rdx,48(%rsp)
    4:
        cmp $5,%rax
        jne 5f
        mov %rdx,56(%rsp)
    5:
        cmp $6,%rax
        jne 6f
        mov %rdx,64(%rsp)
    6:
        cmp $7,%rax
        jne 7f
        mov %rdx,72(%rsp)
    7:
        cmp $9,%rax
        jne 2b
        mov %rdx,80(%rsp)
        jmp 2b
    9:
        mov $1,%eax
        mov $1,%edi
        mov %rsp,%rsi
        mov $88,%edx
        syscall
        mov $60,%eax
        mov $37,%edi
        syscall
        .section .note.GNU-stack,"",@progbits
    "#).unwrap();
    for (tool, args) in [
        ("as", &["--64", "entry.s", "-o", "entry.o"][..]),
        ("ld", &["-m", "elf_x86_64", "-static", "--build-id=none", "-o", "entry", "entry.o"][..]),
    ] {
        let out = Command::new(tool).current_dir(&dir.0).args(args).output().unwrap();
        assert!(out.status.success(), "{tool}: {}", String::from_utf8_lossy(&out.stderr));
    }
    let path = dir.0.join("entry");
    let native = Command::new(&path).arg0("argv-zero").arg("hello")
        .env_clear().env("SODS", "yes").output().unwrap();
    assert_eq!(native.status.code(), Some(37));
    assert_eq!(native.stdout.len(), 88);
    assert!(native.stderr.is_empty());
    let expected: Vec<_> = native.stdout.chunks_exact(8)
        .map(|word| u64::from_le_bytes(word.try_into().unwrap())).collect();
    let image = Image::parse(fs::read(path).unwrap()).unwrap();
    let stack = prepare(&image, request(ARGS, ENV, EXECFN)).unwrap();
    let stack_words = parse(&stack);
    let actual = [
        stack_words.args.len() as u64,
        stack_words.args[0][0] as u64,
        stack_words.args[1][0] as u64,
        stack_words.env[0][0] as u64,
        stack.rsp() & 15,
        stack_words.aux[&3],
        stack_words.aux[&4],
        stack_words.aux[&5],
        stack_words.aux[&6],
        stack_words.aux[&7],
        stack_words.aux[&9],
    ];
    assert_eq!(actual.as_slice(), expected);
}
