//! Exercise the regular decoder, graph planner and Wasm emitter. The Node
//! observer receives only guest bytes and emitted modules, never computed flags.
use crate::{
    cache::SpanIndex,
    memory::{EXECUTE, Memory, READ},
    region::Graph,
    rule::{RuleStore, Work},
};
use std::{
    fmt::Write as _,
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

const ENTRY: u64 = 0x50_0000;

fn guest_bytes(cc: u8, reads_memory: bool) -> Vec<u8> {
    // The native oracle assembles these instructions independently and checks
    // the entire byte sequence. The seventeenth case changes only the first
    // operand and uses JNE; it must stay on the general memory path.
    let mut bytes = if reads_memory {
        vec![0x48, 0x03, 0x06] // add (%rsi),%rax
    } else {
        vec![0x48, 0x83, 0xc0, 0x01] // add $1,%rax
    };
    bytes.extend_from_slice(&[
        0x48, 0xff, 0xc3, // inc %rbx
        0x48, 0x11, 0xfa, // adc %rdi,%rdx
        0x49, 0x83, 0xe8, 0x0f, // sub $15,%r8
        0x4d, 0x19, 0xca, // sbb %r9,%r10
        0x4c, 0x01, 0xd0, // add %r10,%rax
        0x49, 0xff, 0xcb, // dec %r11
        0x4d, 0x39, 0xec, // cmp %r13,%r12
    ]);
    let displacement = -((bytes.len() + 2) as i8);
    bytes.extend_from_slice(&[0x70 + cc, displacement as u8]);
    bytes
}

fn compile(bytes: &[u8], count: usize) -> Vec<u8> {
    let mut memory = Memory::default();
    let mut spans = SpanIndex::new(count.max(32));
    let frame = memory.new_frame(bytes);
    memory
        .map(ENTRY, frame, READ | EXECUTE, &mut spans)
        .unwrap();
    let mut rules = RuleStore::default();
    let mut work = Work::default();
    let mut graph = Graph::new(ENTRY, 4096);
    let mut pc = ENTRY;
    let mut observed = Vec::new();
    for _ in 0..count {
        let found = rules.resolve(&memory, pc, &mut work).unwrap();
        let span = spans
            .insert(pc, found.id, &found.sources[..usize::from(found.length)])
            .unwrap();
        observed.push((pc, rules.rule(found.id), span));
        pc += u64::from(found.length);
    }
    assert_eq!(pc - ENTRY, bytes.len() as u64);
    for _ in 0..3 {
        for (i, &(pc, rule, span)) in observed.iter().enumerate() {
            let block = graph.admit(pc, rule, span).unwrap();
            let next = if i + 1 == count {
                ENTRY
            } else {
                observed[i + 1].0
            };
            graph.retired(block, next);
        }
    }
    let plan = graph.plan(ENTRY, &spans, |_| false).unwrap();
    assert_eq!(plan.operations.len(), count);
    plan.compile().unwrap()
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(2 * bytes.len());
    for b in bytes {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

#[test]
fn register_loop_prefixes() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/runtime/register-loop/check.mjs");
    let mut visitor = Command::new(std::env::var_os("NODE").unwrap_or_else(|| "node".into()))
        .arg(script)
        .stdin(Stdio::piped())
        .spawn()
        .expect("Node.js is required to execute the actual generated WebAssembly");
    let mut stdin = visitor.stdin.take().unwrap();
    for row in 0..17 {
        let bytes = guest_bytes(if row == 16 { 5 } else { row }, row == 16);
        writeln!(stdin, "{row} {} {}", hex(&bytes), hex(&compile(&bytes, 9))).unwrap();
    }
    drop(stdin);
    assert!(visitor.wait().unwrap().success(), "prefix observer failed");
}

#[test]
fn grouped_loop_covers_every_supported_length() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/runtime/register-loop/grouped.mjs");
    let mut observer = Command::new(std::env::var_os("NODE").unwrap_or_else(|| "node".into()))
        .arg(script)
        .stdin(Stdio::piped())
        .spawn()
        .expect("Node.js is required to execute the actual generated WebAssembly");
    let mut stdin = observer.stdin.take().unwrap();
    for count in 2..=64 {
        let mut bytes = [0x48, 0x83, 0xc0, 0x01].repeat(count - 1); // add $1,%rax
        let displacement = -(i32::try_from(bytes.len()).unwrap() + 6);
        bytes.extend_from_slice(&[0x0f, 0x85]); // jnz back to the loop entry
        bytes.extend_from_slice(&displacement.to_le_bytes());
        writeln!(stdin, "{count} {}", hex(&compile(&bytes, count))).unwrap();
    }
    drop(stdin);
    assert!(
        observer.wait().unwrap().success(),
        "grouped prefix observer failed"
    );
}

/// Observe actual emitted code, not translated Rust counters. In particular the
/// final INC/DEC needs an independent carry source, including on a short grant
/// and a taken edge back into another ADC.
#[test]
fn deferred_flag_observations() {
    const ADD: &[u8] = &[0x48, 0x83, 0xc0, 0x01]; // add $1,%rax
    const ADC: &[u8] = &[0x48, 0x83, 0xd0, 0x00]; // adc $0,%rax
    const SBB: &[u8] = &[0x48, 0x83, 0xda, 0x00]; // sbb $0,%rdx
    const INC: &[u8] = &[0x48, 0xff, 0xc3]; // inc %rbx
    const DEC: &[u8] = &[0x49, 0xff, 0xcb]; // dec %r11
    let scripts: &[(&str, Vec<&[u8]>, u8)] = &[
        ("overwritten", vec![ADD; 47], 5),
        ("carry_saved", vec![ADC, INC, DEC], 6),
        ("carry_read", vec![INC, ADD, SBB], 5),
        ("borrow_preserved", vec![SBB, INC], 0),
        ("carry_unchanged", vec![INC, DEC, INC], 2),
        ("parity_consumer", vec![ADD, ADC, DEC], 10),
    ];
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/runtime/register-loop/flags.mjs");
    let mut observer = Command::new(std::env::var_os("NODE").unwrap_or_else(|| "node".into()))
        .arg(script)
        .stdin(Stdio::piped())
        .spawn()
        .expect("Node.js runs emitted Wasm");
    let mut stdin = observer.stdin.take().unwrap();
    for (name, operations, cc) in scripts {
        let mut bytes = operations.concat();
        let displacement = -(i32::try_from(bytes.len()).unwrap() + 6);
        bytes.extend_from_slice(&[0x0f, 0x80 + cc]);
        bytes.extend_from_slice(&displacement.to_le_bytes());
        writeln!(
            stdin,
            "{name} {}",
            hex(&compile(&bytes, operations.len() + 1))
        )
        .unwrap();
    }
    drop(stdin);
    assert!(observer.wait().unwrap().success(), "flag observer failed");
}

#[test]
fn counted_register_loop_prefixes() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/runtime/register-loop/counted.mjs");
    let mut node = Command::new(std::env::var_os("NODE").unwrap_or_else(|| "node".into()))
        .arg(script)
        .stdin(Stdio::piped())
        .spawn()
        .expect("Node.js executes the generated Wasm");
    let mut input = node.stdin.take().unwrap();
    let fixtures: &[(&str, &[u8], &[u8], u8)] = &[
        ("add1", &[0x48, 0x83, 0xc0, 1], &[0x48, 0xff, 0xc9], 0x75),
        (
            "substep",
            &[0x48, 0x83, 0xc0, 0xff],
            &[0x48, 0xff, 0xc9],
            0x75,
        ),
        ("zero", &[0x48, 0x83, 0xc0, 0], &[0x48, 0xff, 0xc9], 0x75),
        (
            "min",
            &[0x49, 0x81, 0xc4, 0, 0, 0, 0x80],
            &[0x49, 0xff, 0xca],
            0x75,
        ),
        (
            "max",
            &[0x49, 0x81, 0xc4, 0xff, 0xff, 0xff, 0x7f],
            &[0x49, 0xff, 0xca],
            0x75,
        ),
        ("inc", &[0x49, 0xff, 0xc3], &[0x48, 0xff, 0xcb], 0x75),
        ("alias", &[0x48, 0x83, 0xc0, 1], &[0x48, 0xff, 0xc8], 0x75),
        ("jz", &[0x48, 0x83, 0xc0, 1], &[0x48, 0xff, 0xc9], 0x74),
        ("adc", &[0x48, 0x83, 0xd0, 1], &[0x48, 0xff, 0xc9], 0x75),
        ("narrow", &[0x83, 0xc0, 1], &[0x48, 0xff, 0xc9], 0x75),
    ];
    for &(name, first, dec, cc) in fixtures {
        let mut code = [first, dec].concat();
        let length = code.len() + 2;
        code.extend_from_slice(&[cc, 0u8.wrapping_sub(length as u8)]);
        writeln!(input, "{name} {} {}", hex(&code), hex(&compile(&code, 3))).unwrap();
    }
    drop(input);
    assert!(node.wait().unwrap().success());
}
