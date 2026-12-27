use super::*;
use crate::{
    mem::index::ByteSource,
    jit::region::{Exit, ExitKind, Operation, Plan, Target},
    exec::rules::Rule,
};

fn switch(e: &mut Engine, high: u64) {
    e.cpu.pc = high << 32;
    e.rebase(e.rules.mode);
}

fn install(e: &mut Engine, function: u32, offset: u16) -> SpanHandle {
    let pc = e.window.base + u64::from(offset);
    let byte = ByteSource { frame: function, mapping: 0, offset };
    let h = e.index.insert(pc, 0, &[byte]).unwrap();
    let next = Target::Outside(Exit { pc: pc + 1, kind: ExitKind::Cold });
    assert!(e.code.prepare(Plan {
        entry: pc, handoffs: 0, fanout: Vec::new(), tree: false, dependencies: vec![h],
        operations: vec![Operation {
            pc, rule: Rule::new(Instruction::Nop, 1), taken: next, fallthrough: next,
        }],
    }));
    assert!(e.code.bind(e.code.request(), function, &mut e.index, &e.memory, false));
    h
}

#[test]
fn window_pressure_keeps_more_bindings_and_breaks_ties_by_age() {
    let mut e = Engine::new(0, u32::MAX);
    let h = install(&mut e, 10, 0);
    for i in 1..4 { install(&mut e, 10 + i, i as u16); }
    switch(&mut e, 1);
    install(&mut e, 14, 0);
    let capacity = Window::PARKED as u64;
    for i in 2..=capacity { switch(&mut e, i); }
    assert_eq!(e.code.released(), None);
    // Scores by age start at 5, 4, 4. The older of the tied ranges goes.
    switch(&mut e, capacity + 1);
    assert_eq!(e.recent.len(), Window::PARKED);
    assert_eq!(e.code.released(), Some(14));
    assert_eq!(e.code.released(), None);
    switch(&mut e, capacity + 2);
    assert_eq!(e.code.released(), None);
    e.index.invalidate(h);
    switch(&mut e, 0);
    assert_eq!(e.code.live_entries(), 4);
    assert!(!e.code.ready(0, &e.index, &e.memory));
    assert!(e.code.ready(1, &e.index, &e.memory));
    assert_eq!(e.code.live_entries(), 3);
    assert_eq!(e.code.released(), Some(10));
    assert_eq!(e.code.released(), None);
}

#[test]
fn a_link_into_another_window_names_no_entry_of_this_one() {
    let mut e = Engine::new(0, u32::MAX);
    install(&mut e, 10, 0);
    let foreign = (1 << 32) + 5;
    // In range the number names an unrelated entry, else none at all.
    for id in [0, 9] {
        e.code.remember_foreign(foreign, id);
        assert!(!e.code.ready(foreign, &e.index, &e.memory));
        assert!(!e.code.covers(foreign, 0, foreign));
    }
    assert!(e.code.ready(0, &e.index, &e.memory));
}

#[test]
fn start_hints_round_to_link_words_and_skip_one_growth() {
    use super::prepare::StartHint;
    use crate::{jit::region::STARTS_PER_WORD, support::limits::START_LIMIT};
    let word = STARTS_PER_WORD;
    let limit = START_LIMIT as u32;
    for starts in 0..=limit + 1 {
        if starts <= 2 * word {
            assert_eq!(StartHint::new(starts), None);
            continue;
        }
        let StartHint { after, count } = StartHint::new(starts).unwrap();
        assert!(count.is_multiple_of(word));
        assert!(count <= limit && count >= starts.min(limit) && count - starts.min(limit) < word);
        assert!(after.is_power_of_two() && after >= word);
        assert!(2 * after < count && count <= 4 * after);
    }
    assert_eq!(StartHint::new(u32::MAX), StartHint::new(limit));
}

#[test]
fn start_hints_wait_for_demand_and_never_admit_code() {
    let mut e = Engine::new(0, 4096);
    let frame = e.memory.new_frame(&[0x90; 4096]);
    e.memory.map(0, frame, crate::mem::EXECUTE, &mut e.index).unwrap();
    e.hint_starts(u32::MAX);
    assert!(e.start_hint.is_none());
    e.static_process();
    e.hint_starts(4096);
    let hint = e.start_hint.unwrap();
    assert_eq!(e.index.live(), 0);
    assert_eq!(e.work.fetched, 0);
    let trigger = u64::from(hint.after);
    for pc in 0..trigger - 1 {
        e.resolve(pc).unwrap();
    }
    assert_eq!(e.start_hint, Some(hint));
    e.resolve(trigger - 1).unwrap();
    assert!(e.start_hint.is_none());
    assert_eq!(e.work.unique_starts, trigger);
    assert_eq!(e.index.live(), trigger as usize);
    assert_eq!(e.region_work().admitted, 0);
    e.work.units = 1;
    e.hint_starts(5000);
    assert!(e.start_hint.is_none());
}
