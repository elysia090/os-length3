//! Exercise the regular decoder, graph planner and Wasm emitter. The Node
//! observer receives only guest bytes and emitted modules, never computed flags.
use crate::{
    mem::index::SpanIndex,
    mem::{EXECUTE, Memory, READ},
    jit::region::{Graph, Plan},
    jit::SpanKernel,
    exec::rules::{RuleStore, Work},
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

fn observed_plan(bytes: &[u8], count: usize, allow_local: bool) -> Plan {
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
    let plan = graph
        .plan_with_local(ENTRY, &spans, allow_local, None, |_| false)
        .unwrap();
    assert_eq!(plan.operations.len(), count);
    plan
}

fn compile(bytes: &[u8], count: usize) -> Vec<u8> {
    observed_plan(bytes, count, false).compile().unwrap()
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
fn register_loop_covers_every_supported_length() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("test/runtime/register-loop/prefixes.mjs");
    let mut observer = Command::new(std::env::var_os("NODE").unwrap_or_else(|| "node".into()))
        .arg(script)
        .stdin(Stdio::piped())
        .spawn()
        .expect("Node.js is required to execute the actual generated WebAssembly");
    let mut stdin = observer.stdin.take().unwrap();
    for count in 2..=crate::jit::region::REGION_LIMIT {
        let mut bytes = [0x48, 0x83, 0xc0, 0x01].repeat(count - 1); // add $1,%rax
        let displacement = -(i32::try_from(bytes.len()).unwrap() + 6);
        bytes.extend_from_slice(&[0x0f, 0x85]); // jnz back to the loop entry
        bytes.extend_from_slice(&displacement.to_le_bytes());
        writeln!(stdin, "{count} {}", hex(&compile(&bytes, count))).unwrap();
    }
    drop(stdin);
    assert!(
        observer.wait().unwrap().success(),
        "register prefix observer failed"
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

// The ordinary SDK emits this exact stack-import peer for a word copy. Its
// run/resume exports share the same body and zero fuel never enters stack.
const SPAN_PEER: &[u8; 88] = b"\x00\x61\x73\x6d\x01\x00\x00\x00\x01\x0e\x02\x60\x02\x7f\x7f\x01\
    \x7f\x60\x03\x7f\x7e\x7e\x01\x7f\x02\x10\x01\x06\x65\x6e\x67\x69\
    \x6e\x65\x05\x73\x74\x61\x63\x6b\x00\x01\x03\x02\x01\x00\x07\x10\
    \x02\x03\x72\x75\x6e\x00\x01\x06\x72\x65\x73\x75\x6d\x65\x00\x01\
    \x0a\x16\x01\x14\x00\x20\x01\x45\x04\x40\x41\x00\x0f\x0b\x20\x00\
    \x20\x01\xad\x42\x00\x10\x00\x0b";

#[test]
fn word_span_keeps_the_exact_peer_but_rejects_a_false_edge() {
    let bytes = [
        0x48, 0x8b, 0x06, // mov (%rsi), %rax
        0x48, 0x89, 0x07, // mov %rax, (%rdi)
        0x48, 0x83, 0xc6, 0x08, // add $8, %rsi
        0x48, 0x83, 0xc7, 0x08, // add $8, %rdi
        0xff, 0xc9, // dec %ecx
        0x75, 0xee, // jnz to the first load
    ];
    let mut plan = observed_plan(&bytes, 6, true);
    for direct in [false, true] {
        assert!(matches!(plan.span_kernel(direct), Some(SpanKernel::Words(s)) if s.destination().is_some()));
        for cursor in [false, true] {
            assert_eq!(
                plan.compile_with_loops(direct, cursor).as_deref(),
                Some(SPAN_PEER.as_slice())
            );
        }
    }
    let branch = plan.operations.last_mut().unwrap();
    branch.taken = branch.fallthrough;
    assert!(plan.span_kernel(true).is_none());
    // Losing the proof must also remove the span import. The generic
    // region can still perform each individual store through its owner.
    let ordinary = plan.compile_with_loops(true, true).unwrap();
    assert_ne!(ordinary.as_slice(), SPAN_PEER);
    assert!(ordinary.windows(6).any(|name| name == b"effect"));
    assert!(!ordinary.windows(5).any(|name| name == b"stack"));
}

#[test]
fn a_word_copy_must_use_each_pointer_before_its_own_advance() {
    use crate::arch::x86::decode::{Address, Alu, Instruction, Operand, Width};
    let bytes = [
        0x48, 0x8b, 0x06,       // mov (%rsi), %rax
        0x48, 0x8d, 0x76, 0x08, // lea 8(%rsi), %rsi
        0x48, 0x89, 0x07,       // mov %rax, (%rdi)
        0x48, 0x83, 0xc7, 0x08, // add $8, %rdi
        0xff, 0xc9, 0x75, 0xee, // dec %ecx; jnz to the first load
    ];
    let mut plan = observed_plan(&bytes, 6, true);
    assert!(matches!(plan.span_kernel(true), Some(SpanKernel::Words(s)) if s.destination().is_some()));
    let Instruction::Lea(w, r, addr) = plan.operations[1].rule.instruction else { unreachable!() };
    let destination_update = plan.operations[3].rule.instruction;
    let mut reject = |instruction| {
        plan.operations[1].rule.instruction = instruction;
        assert!(plan.span_kernel(true).is_none());
    };
    reject(destination_update); // destination advanced before store
    reject(Instruction::Lea(Width::Dword, r, addr));
    reject(Instruction::Lea(w, r, Address { displacement: 4, ..addr }));
    reject(Instruction::Lea(w, r, Address { base: Some(7), ..addr }));
    reject(Instruction::Lea(w, r, Address { index: Some(2), ..addr }));
    reject(Instruction::Lea(w, r, Address { narrow: true, ..addr }));
    reject(Instruction::Alu(Alu::Add, w, Operand::Register(r), Operand::Immediate(4)));
    plan.operations[1].rule.instruction = Instruction::Lea(w, r, addr);
    plan.operations[3].rule.instruction = Instruction::Lea(w, r, addr); // source advanced twice
    assert!(plan.span_kernel(true).is_none());
}

#[test]
fn word_sum_needs_the_loaded_value_and_its_own_full_width_pointer() {
    use crate::arch::x86::decode::{Address, Alu, Instruction, Operand, Register, Width};
    let bytes = [
        0x48, 0x8b, 0x16,       // mov (%rsi), %rdx
        0x48, 0x8d, 0x76, 0x08, // lea 8(%rsi), %rsi
        0x48, 0x01, 0xd0,       // add %rdx, %rax
        0xff, 0xc9, 0x75, 0xf2, // dec %ecx; jnz to the load
    ];
    let mut plan = observed_plan(&bytes, 5, false);
    assert!(matches!(plan.span_kernel(true), Some(SpanKernel::Words(s)) if s.destination().is_none()));
    assert!(plan.span_kernel(false).is_none());
    let Instruction::Lea(w, pointer, a) = plan.operations[1].rule.instruction else { unreachable!() };
    let Instruction::Alu(_, _, acc, word) = plan.operations[2].rule.instruction else { unreachable!() };
    let s = Register { index: 7, high: false };
    let mut reject = |phase: usize, instruction| {
        let original = std::mem::replace(&mut plan.operations[phase].rule.instruction, instruction);
        assert!(plan.span_kernel(true).is_none());
        plan.operations[phase].rule.instruction = original;
    };
    reject(1, Instruction::Lea(Width::Dword, pointer, a));
    reject(1, Instruction::Lea(w, pointer, Address { narrow: true, ..a }));
    reject(1, Instruction::Lea(w, pointer, Address { displacement: 16, ..a }));
    reject(1, Instruction::Lea(w, pointer, Address { index: Some(s.index), ..a }));
    reject(1, Instruction::Lea(w, pointer, Address { base: Some(s.index), ..a }));
    reject(2, Instruction::Alu(Alu::Add, w, acc, Operand::Register(s)));
    reject(2, Instruction::Alu(Alu::Add, w, Operand::Register(pointer), word));
    plan.operations[2].taken = plan.operations[4].taken;
    assert!(plan.span_kernel(true).is_none());
}

#[test]
fn scalar_fp_does_not_bypass_direct_negotiation() {
    let bytes = [
        0xf2, 0x0f, 0x58, 0xc1, // addsd %xmm1, %xmm0
        0xff, 0xc9, // dec %ecx
        0x75, 0xf8, // jnz to the first add
    ];
    let plan = observed_plan(&bytes, 3, true);
    assert!(matches!(plan.span_kernel(true), Some(SpanKernel::FloatTape(shape)) if shape.floating));
    for cursor in [false, true] {
        assert_eq!(
            plan.compile_with_loops(true, cursor).as_deref(),
            Some(SPAN_PEER.as_slice())
        );
        assert!(plan.compile_with_loops(false, cursor).is_none());
    }
}

#[test]
fn a_byte_fill_offers_its_laps_to_process_memory() {
    // mov %al,(%rdi); inc %rdi; dec %ecx; jnz: the INC's flags are dead.
    let bytes = [0x88, 0x07, 0x48, 0xff, 0xc7, 0xff, 0xc9, 0x75, 0xf7];
    let plan = observed_plan(&bytes, 4, false);
    let lap = crate::exec::stream::Lap::at(&plan, 3).expect("a stream lap");
    assert!(matches!(lap, crate::exec::stream::Lap::Words(_)));
    let offer = lap.offer(false).expect("an offer without word pages");
    assert!(offer.span.is_none());
}

#[test]
fn probe_cmp() {
    let bytes = [0x0f, 0xb6, 0x06, 0x3a, 0x07, 0x75, 0x0a, 0x48, 0xff, 0xc6, 0x48, 0xff, 0xc7, 0xff, 0xc9, 0x75, 0xef];
    let plan = observed_plan(&bytes, 7, false);
    for (i, op) in plan.operations.iter().enumerate() { eprintln!("{i} {:?} {:?} {:?}", op.rule.instruction, op.taken, op.fallthrough); }
    let lap = crate::exec::stream::Lap::at(&plan, 6);
    eprintln!("lap {}", lap.is_some());
}
