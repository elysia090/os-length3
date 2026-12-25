//! Close a register-only diamond across directly reachable, live plan fragments.
use super::{handoff_lap::JoinedLap, *};
use crate::jit::region::{Exit, ExitKind};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Location {
    entry: u64,
    index: usize,
}

type Observed<'a> = (&'a Plan, Location);

pub(super) fn join<'a>(
    root: u64,
    closing: u64,
    mut lookup: impl FnMut(u64) -> Option<&'a Plan>,
) -> Option<JoinedLap> {
    let first = lookup(root)?;
    let mut work = vec![(first, Location { entry: root, index: 0 })];
    let mut sources = vec![root];
    let mut operations: BTreeMap<u64, (Operation, crate::mem::index::SpanHandle, Location, &Plan)> =
        BTreeMap::new();
    let mut aliases = BTreeSet::new();
    let mut has_branch = false;
    let mut side_exit = None;
    while let Some((p, here)) = work.pop() {
        if p.entry != here.entry || p.operations.len() != p.dependencies.len() {
            return None;
        }
        let o = *p.operations.get(here.index)?;
        if here.index == 0 && o.pc != here.entry {
            return None;
        }
        let prior = operations.get(&o.pc);
        if let Some((_, _, location, _)) = prior {
            if *location == here || !aliases.insert(here) {
                continue;
            }
        } else if operations.len() == crate::jit::region::REGION_LIMIT {
            return None;
        }
        if o.pc < root || o.pc > closing {
            return None;
        }
        let next = o.pc.checked_add(u64::from(o.rule.length))?;
        if next == o.pc {
            return None;
        }
        let (taken_pc, conditional) = match o.rule.instruction {
            Instruction::Branch(_, d) => (next.wrapping_add(d as u64), true),
            Instruction::Jump(d) => (next.wrapping_add(d as u64), false),
            i if crate::jit::register_only(i) => (next, false),
            _ => return None,
        };
        let taken = continuation(p, o.taken, closing)?;
        let fallthrough = if conditional { Some(continuation(p, o.fallthrough, closing)?) } else { None };
        if taken.0 != taken_pc || fallthrough.is_some_and(|(pc, _)| pc != next) {
            return None;
        }
        let dependency = p.dependencies[here.index];
        if let Some((previous, handle, _, source)) = prior {
            // A live fragment may contain another fragment's entry. Share its
            // instruction only when both origins prove the same owner byte
            // dependency and continuation. Still walk both origins below.
            if previous.rule != o.rule || *handle != dependency
                || continuation(source, previous.taken, closing)? != taken
                || (conditional && Some(continuation(source, previous.fallthrough, closing)?) != fallthrough)
            {
                return None;
            }
        }

        if o.pc == closing {
            if !matches!(o.rule.instruction, Instruction::Branch(5, _)) || taken_pc != root
                || !matches!(o.taken, Target::Outside(e) if matches!(e.kind, ExitKind::Cold | ExitKind::Handoff))
                || !matches!(o.fallthrough, Target::Outside(e) if matches!(e.kind, ExitKind::Cold | ExitKind::Handoff))
            {
                return None;
            }
        } else {
            let mut follow = |target, at| -> Option<()> {
                if at <= o.pc || at > closing {
                    return None;
                }
                let child: Observed<'a> = match target {
                    Target::Inside(i) => (p, Location { entry: here.entry, index: i as usize }),
                    Target::Outside(e) if matches!(e.kind, ExitKind::Cold | ExitKind::Handoff) => {
                        let p = lookup(at)?;
                        if p.operations.first()?.pc != at {
                            return None;
                        }
                        if !sources.contains(&at) {
                            sources.push(at);
                        }
                        (p, Location { entry: at, index: 0 })
                    }
                    _ => return None,
                };
                work.push(child);
                Some(())
            };
            if taken_pc > closing {
                // Preserve the source edge, not a speculative execution right
                // for its destination. The countdown proof is checked below.
                if !matches!(o.rule.instruction, Instruction::Branch(4, _))
                    || !matches!(o.taken, Target::Outside(e) if matches!(e.kind, ExitKind::Cold | ExitKind::Handoff))
                    || side_exit.is_some_and(|pc| pc != o.pc)
                {
                    return None;
                }
                side_exit = Some(o.pc);
            } else {
                follow(o.taken, taken_pc)?;
            }
            if conditional {
                follow(o.fallthrough, next)?;
                has_branch |= taken_pc != next;
            }
        }
        operations.entry(o.pc).or_insert((o, dependency, here, p));
    }
    if !has_branch || sources.len() < 2 {
        return None;
    }
    let mut plan = Plan {
        entry: root,
        operations: Vec::with_capacity(operations.len()),
        dependencies: Vec::with_capacity(operations.len()),
        handoffs: 0, fanout: Vec::new(), tree: false,
    };
    let positions: BTreeMap<_, _> = operations.keys().enumerate().map(|(i, &pc)| (pc, i as u32)).collect();
    let mut previous_end = root;
    for &(o, dep, _, original) in operations.values() {
        if o.pc < previous_end {
            return None;
        }
        previous_end = o.pc.checked_add(u64::from(o.rule.length))?;
        let internal = |target| {
            let pc = match target {
                Target::Inside(i) => original.operations.get(i as usize)?.pc,
                Target::Outside(e) => e.pc,
            };
            positions.get(&pc).copied().map(Target::Inside)
        };
        let taken = if side_exit == Some(o.pc) {
            plan.handoffs += usize::from(matches!(o.taken, Target::Outside(e) if e.kind == ExitKind::Handoff));
            o.taken
        } else {
            internal(o.taken)?
        };
        let fallthrough = if o.pc == closing {
            plan.handoffs += usize::from(matches!(o.fallthrough, Target::Outside(e) if e.kind == ExitKind::Handoff));
            o.fallthrough
        } else if matches!(o.rule.instruction, Instruction::Branch(..)) {
            internal(o.fallthrough)?
        } else {
            Target::Outside(Exit { pc: previous_end, kind: ExitKind::Cold })
        };
        plan.operations.push(Operation { taken, fallthrough, ..o });
        plan.dependencies.push(dep);
    }

    let (last, before) = plan.operations.split_last()?;
    let (dec, payload) = before.split_last()?;
    let Instruction::Alu(Alu::Dec, width @ (Width::Dword | Width::Qword),
        Operand::Register(counter), Operand::Immediate(1)) = dec.rule.instruction else { return None };
    // Every returning path ends at DEC/JNZ, and no other instruction can
    // modify this counter. No branch may bypass DEC and enter JNZ directly.
    let backedge = positions[&closing];
    if last.pc != closing || dec.pc.checked_add(u64::from(dec.rule.length))? != closing
        || !matches!(dec.taken, Target::Inside(i) if i == backedge)
        || payload.iter().any(|o| {
            let writes_counter = match o.rule.instruction {
                Instruction::Alu(Alu::Compare | Alu::Test, ..) => false,
                Instruction::Alu(_, _, Operand::Register(r), _)
                | Instruction::Mov(_, Operand::Register(r), _)
                | Instruction::Lea(_, r, _) => r.index == counter.index,
                Instruction::Branch(..) | Instruction::Jump(..) | Instruction::Nop | Instruction::Carry(_) => false,
                _ => true,
            };
            writes_counter
                || matches!(o.taken, Target::Inside(i) if i == backedge)
                || matches!(o.rule.instruction, Instruction::Branch(..)) && matches!(o.fallthrough, Target::Inside(i) if i == backedge)
        })
    {
        return None;
    }
    let exit_compare = if let Some(pc) = side_exit {
        let index = positions[&pc] as usize;
        let guard = payload.get(index)?;
        let cmp = payload.get(index.checked_sub(1)?)?;
        let Instruction::Alu(Alu::Compare, w, Operand::Register(r), Operand::Immediate(value)) =
            cmp.rule.instruction else { return None };
        // The JE must be reached only through this compare. A jump to JE
        // from another arm would consume unrelated flags. An interior cursor
        // still executes JE itself, not the admission-time forecast.
        let enters_guard = |t| matches!(t, Target::Inside(i) if i as usize == index);
        if w != width || r != counter || !enters_guard(cmp.taken)
            || (value ^ value as i32 as u64) & width.mask() != 0
            || !matches!(guard.taken, Target::Outside(e) if e.pc > previous_end)
            || payload.iter().any(|op| op.pc != cmp.pc && (enters_guard(op.taken)
                || matches!(op.rule.instruction, Instruction::Branch(..)) && enters_guard(op.fallthrough)))
        {
            return None;
        }
        Some(value as i32)
    } else {
        None
    };
    crate::jit::direct_dag::Dag::recognize(&plan)?;
    Some(JoinedLap { plan, source_entries: sources,
        countdown: HandoffCountdown::guarded(counter.index, width, exit_compare) })
}

// An internal ordinal and an inter-fragment edge can name the same joined
// continuation. A real exit keeps its kind, not just its destination PC.
fn continuation(plan: &Plan, target: Target, closing: u64) -> Option<(u64, Option<ExitKind>)> {
    match target {
        Target::Inside(i) => Some((plan.operations.get(i as usize)?.pc, None)),
        Target::Outside(e) if e.pc <= closing && matches!(e.kind, ExitKind::Cold | ExitKind::Handoff) =>
            Some((e.pc, None)),
        Target::Outside(e) => Some((e.pc, Some(e.kind))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mem::index::{ByteSource, SpanIndex}, exec::rules::Rule};

    #[test]
    fn joins_both_arms_but_rejects_a_counter_write_and_false_edges() {
        let mut spans = SpanIndex::new(32);
        let r = |index| Operand::Register(Register { index, high: false });
        let immediate = Operand::Immediate(1);
        let alu = |op, dst| Instruction::Alu(op, Width::Dword, r(dst), immediate);
        let external = |pc| Target::Outside(Exit { pc, kind: ExitKind::Handoff });
        let mut plan = |entry, rows: &[(u64, u8, Instruction, Target, Target)]| {
            let mut operations = Vec::new();
            let mut dependencies = Vec::new();
            for &(pc, length, insn, taken, fallthrough) in rows {
                operations.push(Operation { pc, rule: Rule::new(insn, length), taken, fallthrough });
                let fetch: Vec<_> = (0..length).map(|i| ByteSource {
                    frame: 0, offset: pc as u16 + u16::from(i), mapping: 0,
                }).collect();
                dependencies.push(spans.insert(pc, 0, &fetch).unwrap());
            }
            Plan { entry, operations, dependencies, handoffs: 1, fanout: Vec::new(), tree: false }
        };
        let mut plans = [
            plan(0x20, &[
                (0x20, 2, alu(Alu::Test, 0), Target::Inside(1), external(0x22)),
                (0x22, 2, Instruction::Branch(4, 12), external(0x30), external(0x24)),
            ]),
            plan(0x24, &[
                (0x24, 3, alu(Alu::Add, 0), Target::Inside(1), external(0x27)),
                (0x27, 2, Instruction::Jump(23), external(0x40), external(0x29)),
            ]),
            plan(0x30, &[
                (0x30, 3, alu(Alu::Add, 3), Target::Inside(1), external(0x33)),
                (0x33, 2, Instruction::Jump(11), external(0x40), external(0x35)),
            ]),
            plan(0x40, &[
                (0x40, 2, alu(Alu::Dec, 1), Target::Inside(1), external(0x42)),
                (0x42, 2, Instruction::Branch(5, -36), external(0x20), external(0x44)),
            ]),
        ];
        let splice = |plans: &[Plan]| join(0x20, 0x42, |pc| plans.iter().find(|p| p.entry == pc));
        let joined = splice(&plans).unwrap();
        assert_eq!(joined.plan.operations.len(), 8);
        assert_eq!(joined.source_entries.len(), 4);
        assert!(matches!(joined.plan.operations[1].taken, Target::Inside(4)));
        assert!(matches!(joined.plan.operations[1].fallthrough, Target::Inside(2)));
        let compiled = joined.plan.compile_with_loops(true, true).unwrap();
        assert!(splice(&plans[..3]).is_none());

        // The even fragment can already contain the shared tail. Its DEC
        // targets a different ordinal but has the same decoded destination.
        let mut overlap = plans.clone();
        let tail = overlap[3].clone();
        overlap[2].operations[1].taken = Target::Inside(2);
        overlap[2].operations.extend(tail.operations);
        overlap[2].operations[2].taken = Target::Inside(3);
        overlap[2].dependencies.extend(tail.dependencies);
        let shared = splice(&overlap).unwrap();
        assert_eq!(shared.plan.operations.len(), 8);
        assert_eq!(shared.source_entries.len(), 4);
        assert_eq!(shared.plan.dependencies, joined.plan.dependencies);
        assert_eq!(shared.plan.compile_with_loops(true, true), Some(compiled));

        let dependency = overlap[2].dependencies[2];
        overlap[2].dependencies[2] = overlap[1].dependencies[0];
        assert!(splice(&overlap).is_none(), "a different byte authority is not the same source");
        overlap[2].dependencies[2] = dependency;
        overlap[2].operations[2].rule = Rule::new(alu(Alu::Dec, 2), 2);
        assert!(splice(&overlap).is_none(), "the decoded rules must agree");
        overlap[2].operations[2].rule = overlap[3].operations[0].rule;
        overlap[2].operations[2].taken = Target::Inside(2);
        assert!(splice(&overlap).is_none(), "the decoded continuation is not the source ordinal");
        overlap[2].operations[2].taken = Target::Inside(3);
        overlap[2].operations[3].fallthrough = Target::Outside(Exit { pc: 0x44, kind: ExitKind::Cold });
        assert!(splice(&overlap).is_none(), "the terminal exit kind must agree");

        // Prefix the four original plans with a guarded branch. A handoff
        // that remains outside is not an execution source for this function.
        let mut guarded = plans.to_vec();
        guarded[3].operations[1].taken = external(0x1b);
        guarded[3].operations[1].rule = Rule::new(Instruction::Branch(5, -41), 2);
        guarded.push(plan(0x1b, &[
            (0x1b, 3, alu(Alu::Compare, 1), Target::Inside(1), external(0x1e)),
            (0x1e, 2, Instruction::Branch(4, 48), external(0x50), external(0x20)),
        ]));
        let guarded_join = |plans: &[Plan]| join(0x1b, 0x42, |pc| plans.iter().find(|p| p.entry == pc));
        let result = guarded_join(&guarded).unwrap();
        assert_eq!(result.plan.handoffs, 2);
        assert_eq!(result.source_entries.len(), 5);
        assert!(!result.source_entries.contains(&0x50));
        assert!(matches!(result.plan.operations[1].taken,
            Target::Outside(Exit { pc: 0x50, kind: ExitKind::Handoff })));
        guarded[4].operations[0].rule = Rule::new(alu(Alu::Compare, 3), 3);
        assert!(guarded_join(&guarded).is_none());
        guarded[4].operations[0].rule = Rule::new(alu(Alu::Compare, 1), 3);
        guarded[4].operations[1].taken = external(0x51);
        assert!(guarded_join(&guarded).is_none());

        plans[2].operations[0].rule = Rule::new(alu(Alu::Add, 1), 3);
        assert!(splice(&plans).is_none());
        plans[2].operations[0].rule = Rule::new(alu(Alu::Add, 3), 3);
        plans[0].operations[1].taken = external(0x24);
        assert!(splice(&plans).is_none());
    }
}
