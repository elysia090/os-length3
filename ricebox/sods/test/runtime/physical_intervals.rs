//! Ordinary guest-memory operations, distinct from the index-only fanout tests.
use sods::{
    memory::index::{SpanHandle, SpanIndex},
    memory::{EXECUTE, Memory, READ, WRITE},
    execution::instruction_rules::{DecodeError, RuleStore, Work},
};

fn prepare(mem: &Memory, index: &mut SpanIndex, rules: &mut RuleStore, pc: u64) -> SpanHandle {
    let s = rules.resolve(mem, pc, &mut Work::default()).unwrap();
    index
        .insert(pc, s.id, &s.sources[..usize::from(s.length)])
        .unwrap()
}
#[test]
fn physical_alias_write_and_private_mapping_revocation_have_different_domains() {
    let mut mem = Memory::default();
    let mut idx = SpanIndex::new(16);
    let mut rules = RuleStore::default();
    let frame = mem.new_frame(&[0xb8, 37, 0, 0, 0]); // mov eax,37
    mem.map(0x1000, frame, READ | EXECUTE, &mut idx).unwrap();
    mem.map(0x2000, frame, READ | WRITE | EXECUTE, &mut idx)
        .unwrap();
    let a = prepare(&mem, &mut idx, &mut rules, 0x1000);
    let b = prepare(&mem, &mut idx, &mut rules, 0x2000);
    mem.write(0x2020, 1, 1, &mut idx).unwrap(); // same cache line, outside both
    assert!(idx.get(a).is_some() && idx.get(b).is_some());
    mem.protect(0x1000, READ, &mut idx).unwrap();
    assert!(idx.get(a).is_none() && idx.get(b).is_some());
    assert!(
        matches!(rules.resolve(&mem,0x1000,&mut Work::default()),Err(DecodeError::Fault(f)) if f.present && f.address==0x1000 && f.access==EXECUTE)
    );
    mem.protect(0x1000, READ | EXECUTE, &mut idx).unwrap();
    let a = prepare(&mem, &mut idx, &mut rules, 0x1000);
    mem.write(0x2001, 1, 73, &mut idx).unwrap(); // shared physical immediate
    assert!(idx.get(a).is_none() && idx.get(b).is_none());
    assert_eq!(mem.fetch(0x1001).unwrap().0, 73);
    assert_eq!(idx.subscriptions(), 0);
}
#[test]
fn frame_slot_reuse_and_other_memory_do_not_inherit_execution_authority() {
    let (mut left, mut right) = (Memory::default(), Memory::default());
    let (mut li, mut ri) = (SpanIndex::new(8), SpanIndex::new(8));
    let mut rules = RuleStore::default();
    let a = left.new_frame(&[0x90]);
    let b = right.new_frame(&[0x90]);
    left.map(0x1000, a, READ | WRITE | EXECUTE, &mut li)
        .unwrap();
    right
        .map(0x1000, b, READ | WRITE | EXECUTE, &mut ri)
        .unwrap();
    assert_eq!(
        left.fetch(0x1000).unwrap().1.frame,
        right.fetch(0x1000).unwrap().1.frame
    );
    let l = prepare(&left, &mut li, &mut rules, 0x1000);
    let r = prepare(&right, &mut ri, &mut rules, 0x1000);
    let old_frame = left.fetch(0x1000).unwrap().1.frame;
    left.unmap(0x1000, &mut li);
    assert!(li.get(l).is_none() && ri.get(r).is_some());
    let new = left.new_frame(&[0x90]);
    assert_ne!(a, new);
    assert!(left.map(0x1000, a, READ | EXECUTE, &mut li).is_err());
    left.map(0x1000, new, READ | WRITE | EXECUTE, &mut li)
        .unwrap();
    assert_eq!(left.fetch(0x1000).unwrap().1.frame, old_frame);
    let n = prepare(&left, &mut li, &mut rules, 0x1000);
    assert_ne!(l, n);
    left.write(0x1000, 1, 0x90, &mut li).unwrap();
    assert!(li.get(l).is_none() && li.get(n).is_none() && ri.get(r).is_some());
}
#[test]
fn split_immediate_depends_on_the_second_physical_byte_range_and_its_mapping() {
    for revoke in [false, true] {
        let mut mem = Memory::default();
        let mut idx = SpanIndex::new(16);
        let mut rules = RuleStore::default();
        let mut code = [0; 4096];
        code[4095] = 0xb8;
        let f = mem.new_frame(&code);
        let g = mem.new_frame(&[37, 0, 0, 0]);
        mem.map(0x1000, f, READ | EXECUTE, &mut idx).unwrap();
        mem.map(0x2000, g, READ | EXECUTE, &mut idx).unwrap();
        mem.map(0x4000, g, READ | WRITE, &mut idx).unwrap();
        let h = prepare(&mem, &mut idx, &mut rules, 0x1fff);
        mem.write(0x4004, 1, 8, &mut idx).unwrap();
        assert!(idx.get(h).is_some());
        if revoke {
            mem.protect(0x2000, READ, &mut idx).unwrap();
            assert!(
                matches!(rules.resolve(&mem,0x1fff,&mut Work::default()),Err(DecodeError::Fault(f)) if f.address==0x2000 && f.access==EXECUTE && f.present)
            );
        } else {
            mem.write(0x4003, 1, 1, &mut idx).unwrap();
            assert_eq!(mem.fetch(0x2003).unwrap().0, 1);
        }
        assert!(idx.get(h).is_none());
        assert_eq!(idx.subscriptions(), 0);
    }
}
