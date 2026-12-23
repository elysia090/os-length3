use super::*;
use crate::{
    mem::{EXECUTE, READ},
    exec::{Engine, Io, Stop},
};
use std::collections::BTreeSet;
struct Output;
impl Io for Output {
    fn write(&mut self, _: u32, b: &[u8]) -> i64 {
        b.len() as i64
    }
}

#[test]
fn every_instruction_tag_roundtrips_all_fields() {
    let r = Register {
        index: 13,
        high: false,
    };
    let a = Address {
        base: Some(11),
        index: Some(14),
        scale: 3,
        displacement: -12345,
        rip: false,
        segment: crate::arch::x86::decode::Segment::Fs,
        narrow: true,
    };
    let x = Operand::Register(r);
    let y = Operand::Memory(a);
    let z = Operand::Immediate(0xfedcba9876543210);
    // Structural values exercise the wire vocabulary. These are never
    // inserted into a runtime or claimed as independently decoded x86.
    let values = vec![
        Instruction::Nop,
        Instruction::BitScan(true, Width::Qword, r, y),
        Instruction::BitTest(BitOp::Complement, Width::Word, y, z),
        Instruction::VectorLoad(15, y, true),
        Instruction::VectorShuffle(2, 14, 15, 0x1b),
        Instruction::VectorSelect(true, 15, 14, 0xa5),
        Instruction::VectorShift(Shift::Right, 16, 14, 0x91),
        Instruction::VectorStore(y, 14, true),
        Instruction::VectorScalar(true, Width::Qword, 15, x),
        Instruction::VectorLow(false, 13, y),
        Instruction::VectorHalf(false, true, 12, y),
        Instruction::VectorBinary(VectorOp::UnpackHigh(8), 15, y),
        Instruction::VectorMask(r, 14),
        Instruction::Mov(Width::Byte, x, z),
        Instruction::Exchange(Width::Word, x, y),
        Instruction::CompareExchange(Width::Dword, y, r),
        Instruction::ExchangeAdd(Width::Qword, y, r),
        Instruction::Extend(Width::Qword, Width::Byte, true, r, y),
        Instruction::ExtendHigh(Width::Word),
        Instruction::Conditional(15, Width::Dword, r, y),
        Instruction::Set(14, x),
        Instruction::Multiply(Width::Qword, r, y, z),
        Instruction::WideMultiply(true, Width::Word, y),
        Instruction::Divide(true, Width::Dword, y),
        Instruction::Shift(Shift::RotateRight, Width::Byte, y, z),
        Instruction::DoubleShift(true, Width::Qword, y, r, z),
        Instruction::Lea(Width::Dword, r, a),
        Instruction::Alu(Alu::Sbb, Width::Qword, y, z),
        Instruction::Jump(-137),
        Instruction::Branch(15, -513),
        Instruction::Call(-712),
        Instruction::Indirect(true, y),
        Instruction::Return(0x1234),
        Instruction::Push(Width::Word, x),
        Instruction::Pop(Width::Word, y),
        Instruction::Syscall,
        Instruction::Carry(true),
        Instruction::Direction(true),
        Instruction::String {
            op: StringOp::Scan,
            width: Width::Dword,
            repeat: 0xf2,
            narrow: true,
            segment: crate::arch::x86::decode::Segment::Fs,
        },
        Instruction::Leave(Width::Word),
        Instruction::PushFlags(Width::Word),
    ];
    let mut tags = BTreeSet::new();
    for value in values {
        let mut bytes = Vec::new();
        value.put(&mut bytes);
        assert!(tags.insert(bytes[0]));
        let mut input = Reader {
            bytes: &bytes,
            at: 0,
        };
        assert_eq!(Instruction::get(&mut input), Some(value));
        assert!(input.finished());
    }
    assert_eq!(tags.len(), 41);
    for n in [1, 2, 4, 8] {
        for v in [
            VectorOp::UnpackLow(n),
            VectorOp::UnpackHigh(n),
            VectorOp::Equal(n),
            VectorOp::Greater(n),
            VectorOp::Sub(n),
            VectorOp::Add(n),
        ] {
            let mut b = Vec::new();
            v.put(&mut b);
            assert_eq!(VectorOp::get(&mut Reader { bytes: &b, at: 0 }), Some(v));
        }
    }
    for v in [
        Alu::Add,
        Alu::Or,
        Alu::Adc,
        Alu::Sbb,
        Alu::And,
        Alu::Sub,
        Alu::Xor,
        Alu::Compare,
        Alu::Test,
        Alu::Inc,
        Alu::Dec,
        Alu::Neg,
        Alu::Not,
    ] {
        let mut b = Vec::new();
        v.put(&mut b);
        assert_eq!(Alu::get(&mut Reader { bytes: &b, at: 0 }), Some(v));
    }
}
fn source() -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
    let mut first = vec![0; 4096];
    // mov eax,4095; jmp rax. The selected MOV starts on the final byte.
    first[..7].copy_from_slice(&[0xb8, 0xff, 0x0f, 0, 0, 0xff, 0xe0]);
    first[4095] = 0xb8;
    let second = vec![37, 0, 0, 0];
    let mut e = engine(&first, &second, READ | EXECUTE);
    assert!(e.observe_learning(false));
    assert!(e.compile_entries());
    assert_eq!(e.run(2, &mut Output), Stop::Budget);
    assert!(matches!(e.run(1, &mut Output), Stop::PreparationRequested { .. }));
    // Collect actual PC/content observations without enabling consumption.
    // Only the setup transport changes; every full-span assertion below is
    // unchanged and still exercises the real receiving CPU and permissions.
    let events = e.catalog_export();
    assert_eq!(&events[..9], b"SDLEARN1\x03");
    let mut input = Reader {
        bytes: &events,
        at: 9,
    };
    let count = u32::get(&mut input).unwrap();
    let mut records = Vec::new();
    for _ in 0..count {
        let _pc = u32::get(&mut input).unwrap();
        let length = u32::get(&mut input).unwrap() as usize;
        records.push(read_record(input.take(length).unwrap()).unwrap());
    }
    assert!(input.finished());
    let rules = rules_bytes(&records);
    let plan = e.export_plan();
    assert!(!rules.is_empty());
    assert!(!plan.is_empty());
    (first, second, rules, plan)
}
#[test]
fn private_recipe_retention_does_not_create_an_address_catalog() {
    let mut first = vec![0; 4096];
    first[..7].copy_from_slice(&[0xb8, 0xff, 0x0f, 0, 0, 0xff, 0xe0]);
    first[4095] = 0xb8;
    let mut e = engine(&first, &[37, 0, 0, 0], READ | EXECUTE);
    assert!(!e.retain_private_recipes());
    e.static_process();
    assert!(e.retain_private_recipes());
    assert!(!e.observe_learning(false));
    assert!(!e.catalog_resume_consuming(1, 2, 3));
    assert!(e.compile_entries());
    assert_eq!(e.run(2, &mut Output), Stop::Budget);
    assert!(matches!(e.run(1, &mut Output), Stop::PreparationRequested { .. }));
    assert!(e.catalog_export().is_empty());
    assert!(!e.export_plan().is_empty());
}
fn engine(first: &[u8], second: &[u8], permissions: u8) -> Engine {
    let mut e = Engine::new(0, 8192);
    let f = e.new_frame(first);
    e.map(0, f, READ | EXECUTE).unwrap();
    let f = e.new_frame(second);
    e.map(4096, f, permissions).unwrap();
    e
}
#[test]
fn canonical_record_restore_checks_the_receivers_complete_span() {
    let (first, second, rules, plan) = source();
    let parsed = read_plan(&plan).unwrap();
    assert_eq!(plan_bytes(&parsed), plan);
    assert_eq!(parsed.operations.len(), 1);
    assert_eq!(parsed.operations[0].1.bytes.as_slice(), [0xb8, 37, 0, 0, 0]);
    let mut e = engine(&first, &second, READ | EXECUTE);
    e.cpu.pc = 4095;
    assert!(e.import_learning(0, &rules));
    assert!(e.import_learning(19, &plan));
    assert!(matches!(e.run(1, &mut Output), Stop::PreparationRequested { .. }));
    assert_eq!(e.pending_artifact(), 19);
    assert!(e.pending_bytes().is_empty());
    assert_eq!(e.work.decoded, 0);
    assert_eq!(e.code_work().builds, 0);
    assert_eq!(e.work.fetched, 5);
    assert_eq!(e.work.retired, 0);
    // Contents alone do not authorize the second page on another owner.
    let mut denied = engine(&first, &second, READ);
    denied.cpu.pc = 4095;
    assert!(denied.import_learning(0, &rules));
    assert!(denied.import_learning(19, &plan));
    assert_eq!(denied.run(0, &mut Output), Stop::Budget);
    assert_eq!(denied.learning_rejected(), 0);
    let Stop::Fault(f) = denied.run(1, &mut Output) else {
        panic!("execute permission was not checked")
    };
    assert_eq!(f.address, 4096);
    assert_eq!(f.access, EXECUTE);
    assert_eq!(denied.cpu.pc, 4095);
    assert_eq!(denied.work.retired, 0);
    assert_eq!(denied.pending_artifact(), 0);
    assert_eq!(denied.learning_rejected(), 1);
}
#[test]
fn retained_content_uses_the_current_request_and_failed_publication_does_not_retry() {
    let (first, second, rules, plan) = source();
    let mut e = engine(&first, &second, READ | EXECUTE);
    e.cpu.pc = 4095;
    assert!(e.import_learning(0, &rules));
    assert!(e.import_learning(19, &plan));
    assert!(matches!(e.run(1, &mut Output), Stop::PreparationRequested { .. }));
    let request = e.pending_request();
    assert!(!e.retain_preparation(request + 1, 19));
    assert!(!e.retain_preparation(request, 0));
    assert!(e.retain_preparation(request, 19));
    assert!(!e.bind(request + 1, 1, false));
    assert_eq!(e.pending_request(), request);
    // A normal replacement mapping has identical bytes, but the prepared
    // authorization is obsolete. Reject installation, then execute precisely.
    let frame = e.new_frame(&second);
    e.map(4096, frame, READ | EXECUTE).unwrap();
    assert!(!e.bind(request, 1, false));
    assert_eq!(e.pending_request(), 0);
    assert!(!e.retain_preparation(request, 19));
    assert_eq!(e.run(1, &mut Output), Stop::Budget);
    assert_eq!(e.cpu.pc, 4100);
    assert_eq!(e.cpu.registers[0], 37);
    assert_eq!(e.work.retired, 1);
    assert_eq!(e.code_work().builds, 0);
    assert_eq!(e.code_work().bindings, 0);
}
#[test]
fn ordinary_different_contents_reject_recipe_and_execute_the_current_instruction() {
    let (first, _, rules, plan) = source();
    let mut e = engine(&first, &[73, 0, 0, 0], READ | EXECUTE);
    e.cpu.pc = 4095;
    assert!(e.import_learning(0, &rules));
    assert!(e.import_learning(19, &plan));
    assert_eq!(e.run(1, &mut Output), Stop::Budget);
    assert_eq!(e.cpu.registers[0], 73);
    assert_eq!(e.cpu.pc, 4100);
    assert_eq!(e.work.retired, 1);
    assert_eq!(e.work.decoded, 1);
    assert_eq!(e.learning_rejected(), 1);
    assert_eq!(e.pending_artifact(), 0);
    assert_eq!(e.code_work().builds, 0);
}
#[test]
fn optional_reuse_decline_preserves_zero_fuel_and_advances_one_real_instruction() {
    let (first, second, rules, plan) = source();
    let mut e = engine(&first, &second, READ | EXECUTE);
    e.cpu.pc = 4095;
    assert!(e.import_learning(0, &rules));
    assert!(e.import_learning(19, &plan));
    assert!(matches!(e.run(1, &mut Output), Stop::PreparationRequested { .. }));
    let request = e.pending_request();
    assert!(!e.decline_preparation(request + 1));
    assert!(e.decline_preparation(request));
    assert_eq!(e.run(0, &mut Output), Stop::Budget);
    assert_eq!(e.cpu.pc, 4095);
    assert_eq!(e.work.retired, 0);
    assert_eq!(e.run(1, &mut Output), Stop::Budget);
    assert_eq!(e.cpu.pc, 4100);
    assert_eq!(e.cpu.registers[0], 37);
    assert_eq!(e.work.retired, 1);
    assert_eq!(e.code_work().bindings, 0);
    assert_eq!(e.code_work().builds, 0);
}
#[test]
fn record_transport_and_capacity_refusals_are_explicit() {
    let (first, second, rules, plan) = source();
    assert_eq!(rules_bytes(&read_rules(&rules).unwrap()), rules);
    for n in 0..plan.len() {
        assert!(read_plan(&plan[..n]).is_none());
    }
    for n in 0..rules.len() {
        assert!(read_rules(&rules[..n]).is_none());
    }
    let mut e = engine(&first, &second, READ | EXECUTE);
    let mut distinct = read_plan(&plan).unwrap();
    for id in 1..=MAX_PLANS as u32 {
        distinct.entry = u64::from(id);
        distinct.operations[0].0.pc = distinct.entry;
        assert!(e.import_learning(id, &plan_bytes(&distinct)));
    }
    distinct.entry = MAX_PLANS as u64 + 1;
    distinct.operations[0].0.pc = distinct.entry;
    assert!(!e.import_learning(MAX_PLANS as u32 + 1, &plan_bytes(&distinct)));
    assert_eq!(e.learning_rejected(), 1);
    let mut too_many = PROFILE.to_vec();
    0u8.put(&mut too_many);
    ((MAX_RULES + 1) as u32).put(&mut too_many);
    assert!(read_rules(&too_many).is_none());
    let mut wrong_profile = rules.clone();
    wrong_profile[7] = b'0';
    assert!(read_rules(&wrong_profile).is_none());
    for (bytes, is_plan) in [(&rules, false), (&plan, true)] {
        assert_eq!(&bytes[..8], b"S20JQ002");
        let mut prior = bytes.clone();
        prior[..8].copy_from_slice(b"S20JQ001");
        if is_plan {
            assert!(read_plan(&prior).is_none());
        } else {
            assert!(read_rules(&prior).is_none());
        }
    }
}

#[test]
fn shared_operand_codec_preserves_canonical_bytes_and_prefix_rejection() {
    let register = Register { index: 13, high: false };
    let address = Address {
        base: Some(11),
        index: Some(14),
        scale: 3,
        displacement: -12345,
        rip: false,
        segment: crate::arch::x86::decode::Segment::Fs,
        narrow: true,
    };
    let instruction = Instruction::Mov(Width::Qword, Operand::Register(register), Operand::Memory(address));
    let canonical = [
        13, 3, 0, 13, 0, 1, 1, 11, 1, 14, 3, 0xc7, 0xcf, 0xff, 0xff, 0, 1, 1,
    ];
    let mut bytes = Vec::new();
    instruction.put(&mut bytes);
    assert_eq!(bytes, canonical);
    let mut reader = Reader { bytes: &canonical, at: 0 };
    assert_eq!(Instruction::get(&mut reader), Some(instruction));
    assert!(reader.finished());
    for end in 0..canonical.len() {
        let mut reader = Reader { bytes: &canonical[..end], at: 0 };
        assert_eq!(Instruction::get(&mut reader), None, "accepted prefix {end}");
    }
    for (at, invalid) in [(0, 255), (4, 2), (5, 3), (6, 2), (7, 16), (9, 16), (10, 4), (15, 2), (16, 3), (17, 2)] {
        let mut damaged = canonical;
        damaged[at] = invalid;
        let mut reader = Reader { bytes: &damaged, at: 0 };
        assert_eq!(Instruction::get(&mut reader), None, "accepted field {at}");
    }
    bytes.clear();
    Operand::Immediate(0xfedcba9876543210).put(&mut bytes);
    assert_eq!(bytes, [2, 0x10, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe]);
}
