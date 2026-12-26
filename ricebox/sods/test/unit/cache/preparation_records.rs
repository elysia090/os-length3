use super::*;
use crate::{
    mem::{EXECUTE, READ},
    exec::{Engine, Io, Stop},
};
struct Output;
impl Io for Output {
    fn write(&mut self, _: u32, b: &[u8]) -> i64 {
        b.len() as i64
    }
}

#[test]
fn every_instruction_travels_as_its_own_bytes() {
    // One of each kind, with the prefixes and operand forms that change it.
    for bytes in [
        &[0x90][..], &[0xb8, 37, 0, 0, 0], &[0x48, 0x8b, 0x44, 0x8b, 0x10], &[0x8b, 0x05, 1, 2, 3, 4],
        &[0x64, 0x67, 0x48, 0x8b, 0x03], &[0x66, 0x90], &[0x40, 0x88, 0xf0], &[0xf0, 0x0f, 0xb1, 0x0b],
        &[0x0f, 0xbc, 0xc1], &[0x0f, 0xba, 0xe0, 5], &[0x0f, 0xaf, 0xc1], &[0xf7, 0xf1], &[0xc1, 0xe0, 3],
        &[0x0f, 0xa4, 0xc8, 3], &[0xeb, 0xfe], &[0x0f, 0x85, 1, 0, 0, 0], &[0xe8, 1, 0, 0, 0],
        &[0xff, 0xd0], &[0xc2, 8, 0], &[0x50], &[0x8f, 0x00], &[0x0f, 0x05], &[0xf9], &[0xfd],
        &[0xf3, 0x48, 0xa5], &[0xc9], &[0x9c], &[0x66, 0x0f, 0x6f, 0x00], &[0x66, 0x0f, 0x70, 0xc1, 0x1b],
        &[0xf2, 0x0f, 0x2a, 0xc0], &[0xf2, 0x0f, 0x58, 0xc1], &[0x0f, 0xae, 0x18],
        // Byte swap, population count, carry rotation, LOOP, MMX and x87.
        &[0x48, 0x0f, 0xc8], &[0xf3, 0x0f, 0xb8, 0xc1], &[0xf5], &[0xd1, 0xd0], &[0xe2, 0xfe],
        &[0x0f, 0x6f, 0xc1], &[0xd9, 0xe8], &[0x0f, 0xa2],
    ] {
        let e = engine(bytes, &[], READ | EXECUTE);
        let decoded = rules::decode_for_entry(&e.memory, 0, &mut Default::default())
            .unwrap_or_else(|e| panic!("{bytes:x?}: {e:?}"));
        assert_eq!(decoded.bytes.as_slice(), bytes);
        let sent = record_bytes(&decoded);
        assert_eq!(&sent[1..], bytes);
        assert_eq!(read_record(&sent), Some(decoded), "{bytes:x?}");
        for end in 0..sent.len() {
            assert_eq!(read_record(&sent[..end]), None, "accepted a prefix of {bytes:x?}");
        }
    }
    // A record is one whole instruction, with nothing left over.
    assert_eq!(read_record(&[RULE_SCOPE | 2, 0x90, 0x90]), None);
    assert_eq!(read_record(&[RULE_SCOPE]), None);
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
    assert_eq!(e.run(3, &mut Output), Stop::Budget);
    assert_eq!((e.cpu.pc, e.cpu.registers[0]), (4100, 37));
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
    // The plan of the MOV that spans both pages, as a compiler would retain it.
    let record = *records.iter().find(|r| r.bytes.as_slice() == [0xb8, 37, 0, 0, 0]).unwrap();
    let leaves = Target::Outside(Exit { pc: 4100, kind: ExitKind::Cold });
    let operation = Operation { pc: 4095, rule: record.rule, taken: leaves, fallthrough: leaves };
    let plan = plan_bytes(&PlanRecord { entry: 4095, operations: vec![(operation, record)], handoffs: 0,
        fanout: Vec::new(), tree: false, heads: Vec::new() });
    assert!(!rules.is_empty());
    assert!(!plan.is_empty());
    (first, second, rules, plan)
}
#[test]
fn private_recipe_retention_does_not_create_an_address_catalog() {
    let mut first = vec![0; 4096];
    // mov ecx,-1; dec ecx; jnz. A long loop earns a plan of its own.
    first[..9].copy_from_slice(&[0xb9, 0xff, 0xff, 0xff, 0xff, 0xff, 0xc9, 0x75, 0xfc]);
    let mut e = engine(&first, &[], READ | EXECUTE);
    assert!(!e.retain_private_recipes());
    e.static_process();
    assert!(e.retain_private_recipes());
    assert!(!e.observe_learning(false));
    assert!(!e.catalog_resume_consuming(1, 2, 3));
    assert!(e.compile_entries());
    assert!(matches!(e.run(100_000, &mut Output), Stop::PreparationRequested { .. }));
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
fn a_plan_keeps_its_entries_and_indirect_targets_at_any_length() {
    let (_, _, _, plan) = source();
    let mut record = read_plan(&plan).unwrap();
    let operation = record.operations[0];
    // Longer than any single lap that was once allowed to travel.
    for pc in 1..400 {
        record.operations.push((Operation { pc: 8192 + pc, ..operation.0 }, operation.1));
    }
    record.fanout = vec![(3, 399), (3, 0)];
    record.tree = true;
    record.heads = vec![Head { ordinal: 0, offset: 0, open: true }, Head { ordinal: 399, offset: 7, open: false }];
    let sent = plan_bytes(&record);
    let read = read_plan(&sent).unwrap();
    assert_eq!(plan_bytes(&read), sent);
    assert_eq!(read.operations.len(), 400);
    let restored = read.plan();
    assert_eq!((restored.fanout, restored.tree), (record.fanout.clone(), true));
    assert_eq!(read.heads.iter().map(|h| (h.ordinal, h.offset, h.open)).collect::<Vec<_>>(), [(0, 0, true), (399, 7, false)]);
    for end in 0..sent.len() {
        assert!(read_plan(&sent[..end]).is_none());
    }
    record.fanout = vec![(3, 400)];
    assert!(read_plan(&plan_bytes(&record)).is_none(), "a target outside the plan");
    record.fanout.clear();
    record.heads[1].ordinal = 400;
    assert!(read_plan(&plan_bytes(&record)).is_none(), "an entry outside the plan");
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
