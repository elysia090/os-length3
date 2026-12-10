use super::*;
use crate::{
    region::Exit,
    rule::Rule,
    x86::{Address, Register, Width},
};

fn outside(pc: u64) -> Target {
    Target::Outside(Exit {
        pc,
        kind: ExitKind::Cold,
    })
}
fn site(pc: u64, targets: [Option<u64>; 2]) -> (Fragment, LinearEnd) {
    (
        Fragment {
            pc,
            slot: pc as u32,
            revision: 1,
            request: pc,
        },
        LinearEnd {
            instructions: 1,
            last: pc,
            exits: targets,
        },
    )
}
type Site = (Fragment, LinearEnd);
fn go(r: &mut Recorder, g: &mut Grant, units: u64, s: Site, next: u64, budget: u32) {
    r.dispatched(g, units, s.1.invocation(s.0, budget, 1, s.0.pc, next));
}

#[test]
fn certify_only_the_actual_linear_path_and_arms() {
    let mut plan = Plan {
        entry: 10,
        operations: vec![
            Operation {
                pc: 10,
                rule: Rule {
                    instruction: Instruction::Nop,
                    length: 1,
                },
                taken: Target::Inside(1),
                fallthrough: Target::Inside(1),
            },
            Operation {
                pc: 11,
                rule: Rule {
                    instruction: Instruction::Branch(5, 20),
                    length: 2,
                },
                taken: outside(33),
                fallthrough: outside(13),
            },
        ],
        dependencies: vec![],
        handoffs: 0,
    };
    let layout = LinearEnd::certify(&plan).unwrap();
    let f = site(10, [None, None]).0;
    assert_eq!(layout.exit_to(33), Some(0));
    assert_eq!(layout.exit_to(13), Some(1));
    assert!(layout.invocation(f, 0, 0, 0, 10).is_none());
    assert!(
        layout.invocation(f, 3, 1, 10, 11).is_none(),
        "cannot claim a guard"
    );
    assert!(layout.invocation(f, 3, 2, 10, 33).is_none());
    assert!(layout.invocation(f, 2, 2, 11, 33).unwrap().exit.is_none());
    assert!(layout.invocation(f, 1, 1, 10, 11).unwrap().exit.is_none());
    assert_eq!(
        layout.invocation(f, 3, 2, 11, 13).unwrap().exit,
        Some((1, 13))
    );

    plan.operations[0].taken = Target::Inside(0);
    assert!(LinearEnd::certify(&plan).is_none());
    plan.operations[0].taken = Target::Inside(1);
    plan.operations[1].rule.instruction = Instruction::Branch(5, 0);
    plan.operations[1].taken = outside(13);
    assert!(
        LinearEnd::certify(&plan).is_none(),
        "cannot distinguish branch arms"
    );
    plan.operations[1].rule.instruction = Instruction::Branch(5, 20);
    plan.operations[1].taken = outside(33);
    plan.operations[0].rule.instruction = Instruction::Mov(
        Width::Qword,
        Operand::Register(Register {
            index: 0,
            high: false,
        }),
        Operand::Memory(Address {
            base: Some(0),
            index: None,
            scale: 0,
            displacement: 0,
            rip: false,
            fs: false,
            narrow: false,
        }),
    );
    assert!(LinearEnd::certify(&plan).is_none());
}

fn sites() -> [Site; 5] {
    [
        site(10, [Some(20), None]),
        site(20, [Some(30), Some(40)]),
        site(30, [Some(10), None]),
        site(40, [Some(10), None]),
        site(50, [Some(20), None]),
    ]
}

#[test]
fn marginals_and_overlapping_candidates_do_not_buy_the_same_edge_again() {
    let [a, b, c, d, x] = sites();
    let policy = Policy::new(vec![vec![a, b, c], vec![a, b], vec![b, c], vec![x, b]]).unwrap();
    let mut r = Recorder::new(policy);
    let mut g = r.begin(3, 99).unwrap();
    go(&mut r, &mut g, 99, a, 20, 3);
    go(&mut r, &mut g, 100, b, 40, 2);
    go(&mut r, &mut g, 101, d, 10, 1);
    assert_eq!(r.snapshot(), [1, 1, 2, 2, 1, 0, 1, 1, 0, 0, 0, 0, 0]);
    let mut g = r.begin(3, 102).unwrap();
    go(&mut r, &mut g, 102, x, 20, 3);
    go(&mut r, &mut g, 103, b, 30, 2);
    go(&mut r, &mut g, 104, c, 10, 1);
    assert_eq!(r.snapshot(), [1, 2, 4, 4, 2, 0, 1, 1, 0, 1, 0, 1, 1]);
    let mut g = r.begin(3, 105).unwrap();
    go(&mut r, &mut g, 105, a, 20, 3);
    go(&mut r, &mut g, 106, b, 30, 2);
    go(&mut r, &mut g, 107, c, 10, 1);
    assert_eq!(r.snapshot(), [1, 3, 6, 6, 4, 1, 3, 2, 0, 2, 0, 1, 1]);
}

#[test]
fn installing_only_changes_policy_and_does_not_reopen_a_serial_or_old_cut() {
    let [a, b, c, _, _] = sites();
    let policy = || Policy::new(vec![vec![a, b, c]]).unwrap();
    let mut r = Recorder::new(policy());
    assert!(r.begin(0, 0).is_none());
    let mut first = r.begin(3, 0).unwrap();
    go(&mut r, &mut first, 0, a, 20, 3);
    go(&mut r, &mut first, 1, b, 30, 2);
    assert_eq!(r.snapshot(), [1, 1, 1, 1, 1, 0, 1]);
    assert!(r.install(policy()));
    r.receive(Event {
        serial: 99,
        token: &first.token,
        grant: first.id,
        observation: Observation::Gap,
    });
    go(&mut r, &mut first, 2, c, 10, 1);
    assert_eq!(r.snapshot(), [2, 1, 1, 1, 1, 0, 0]);
    let mut second = r.begin(3, 2).unwrap();
    let edge = Edge {
        from: a.0,
        arm: 0,
        to: b.0,
    };
    r.receive(Event {
        serial: 1,
        token: &second.token,
        grant: second.id,
        observation: Observation::Crossing {
            edge,
            began_grant: true,
        },
    });
    assert_eq!(r.snapshot(), [2, 2, 1, 1, 1, 0, 0]);
    // Both guest numeric scope counters can coincide in independent runners.
    let mut other = Recorder::new(policy());
    assert!(other.install(policy()));
    drop(other.begin(1, 2).unwrap());
    let foreign = other.begin(3, 2).unwrap();
    assert_eq!(foreign.id, second.id);
    r.receive(Event {
        serial: 2,
        token: &foreign.token,
        grant: foreign.id,
        observation: Observation::Crossing {
            edge,
            began_grant: true,
        },
    });
    assert_eq!(r.snapshot(), [2, 2, 1, 1, 1, 0, 0]);
    go(&mut r, &mut second, 2, a, 20, 3);
    go(&mut r, &mut second, 3, b, 30, 2);
    go(&mut r, &mut second, 4, c, 10, 1);
    assert_eq!(r.snapshot(), [2, 2, 3, 3, 3, 1, 2]);
}

#[test]
fn grant_end_work_gap_decline_and_rebind_never_fabricate_an_entry() {
    let [a, b, c, _, _] = sites();
    let policy = || Policy::new(vec![vec![a, b, c], vec![b, c]]).unwrap();
    let mut r = Recorder::new(policy());
    let mut first = r.begin(1, 0).unwrap();
    go(&mut r, &mut first, 0, a, 20, 1);
    let mut second = r.begin(1, 1).unwrap();
    go(&mut r, &mut second, 1, b, 30, 1);
    assert_eq!(r.snapshot(), [1, 2, 0, 0, 0, 0, 0, 0, 0]);
    let mut gap = r.begin(6, 2).unwrap();
    go(&mut r, &mut gap, 2, a, 20, 6);
    go(&mut r, &mut gap, 4, b, 30, 4);
    go(&mut r, &mut gap, 5, c, 10, 3);
    assert_eq!(r.snapshot(), [1, 3, 2, 1, 0, 0, 0, 1, 0]);
    let mut decline = r.begin(6, 6).unwrap();
    go(&mut r, &mut decline, 6, a, 20, 6);
    r.dispatched(&mut decline, 7, None);
    go(&mut r, &mut decline, 8, b, 30, 4);
    go(&mut r, &mut decline, 9, c, 10, 3);
    assert_eq!(r.snapshot(), [1, 4, 4, 2, 0, 0, 0, 2, 0]);
    let mut replace = r.begin(3, 10).unwrap();
    let new_b = (
        Fragment {
            revision: 2,
            request: 101,
            ..b.0
        },
        b.1,
    );
    go(&mut r, &mut replace, 10, a, 20, 3);
    go(&mut r, &mut replace, 11, new_b, 30, 2);
    go(&mut r, &mut replace, 12, c, 10, 1);
    assert_eq!(r.snapshot(), [1, 5, 6, 4, 0, 0, 0, 2, 0]);
}

#[test]
fn capacity_refuses_invalid_policies_and_ordinals_never_wrap() {
    let [a, b, c, _, _] = sites();
    assert!(Policy::new(vec![vec![a, c]]).is_none());
    assert!(Policy::new(vec![vec![a, b]; MAX_CANDIDATES + 1]).is_none());
    assert!(Policy::new(vec![vec![a; MAX_EDGES + 2]]).is_none());
    let mut r = Recorder::new(Policy::new(vec![vec![a, b]]).unwrap());
    let mut g = r.begin(3, 0).unwrap();
    go(&mut r, &mut g, 0, a, 20, 3);
    r.issued = u64::MAX;
    go(&mut r, &mut g, 1, b, 30, 2);
    assert_eq!(r.snapshot(), [1, 1, 0, 0, 0, 0, 0]);
    r.token.generation = u64::MAX;
    assert!(!r.install(Policy::new(vec![]).unwrap()));
    r.grant = u64::MAX;
    assert!(r.begin(1, 2).is_none());
}

#[test]
fn shared_prefix_and_suffix_totals_match_all_literal_windows() {
    let [a, b, c, d, x] = sites();
    let paths = vec![
        vec![a, b, c],
        vec![a, b, d],
        vec![x, b],
        vec![b, c, a, b],
        vec![c, a, b, c],
        vec![a, b],
        vec![b, d, a],
        vec![d, a, b, d],
    ];
    let mut p = Policy::new(paths.clone()).unwrap();
    let edge = |from: Site, to: Site| Edge {
        from: from.0,
        arm: from.1.exit_to(to.0.pc).unwrap(),
        to: to.0,
    };
    let mut expected = [0; 8];
    for choices in 0..256 {
        let mut from = if choices & 1 == 0 { a } else { x };
        let mut trace = Vec::new();
        for i in 0..24 {
            let to = match from.0 {
                f if f == a.0 || f == x.0 => b,
                f if f == b.0 => {
                    if choices & (1 << (i / 3)) != 0 {
                        c
                    } else {
                        d
                    }
                }
                _ => a,
            };
            let crossing = edge(from, to);
            assert!(
                !p.record(crossing, false),
                "occurrence collection alone cannot pay"
            );
            trace.push(crossing);
            from = to;
        }
        for (index, path) in paths.iter().enumerate() {
            let keys: Vec<_> = path.windows(2).map(|pair| edge(pair[0], pair[1])).collect();
            expected[index] += trace
                .windows(keys.len())
                .filter(|&w| w == keys.as_slice())
                .count() as u64;
        }
        p.break_trace();
    }
    let mut snapshot = vec![];
    p.snapshot(&mut snapshot);
    assert_eq!(
        snapshot,
        expected
            .into_iter()
            .flat_map(|n| [n, 0])
            .collect::<Vec<_>>()
    );
}
