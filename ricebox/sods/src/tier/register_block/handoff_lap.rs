//! Join a closed register lap across explicit handoffs. The caller must supply
//! only plans from live versions of the same owner and recheck their tickets
//! before publication. This function establishes shape, not authority.
use super::*;
use crate::region::ExitKind;

pub(crate) struct JoinedLap {
    pub(crate) plan: Plan,
    pub(crate) source_entries: Vec<u64>,
    pub(crate) countdown: HandoffCountdown,
}

pub(crate) fn join<'a>(
    root: u64,
    closing_pc: Option<u64>,
    mut lookup: impl FnMut(u64) -> Option<&'a Plan>,
) -> Option<JoinedLap> {
    join_linear(root, closing_pc, &mut lookup)
        .or_else(|| super::handoff_diamond::join(root, closing_pc?, lookup))
}

fn join_linear<'a>(
    root: u64,
    closing_pc: Option<u64>,
    mut lookup: impl FnMut(u64) -> Option<&'a Plan>,
) -> Option<JoinedLap> {
    let mut plan = Plan {
        entry: root,
        operations: Vec::new(),
        dependencies: Vec::new(),
        handoffs: 0,
    };
    let mut source_entries = vec![root];
    let mut fragment = lookup(root)?;
    let mut operation_index = 0usize;
    let mut fragment_entry = root;
    let mut previous_end = root;
    loop {
        if fragment.entry != fragment_entry
            || fragment.operations.len() != fragment.dependencies.len()
            || plan.operations.len() == MAX_LENGTH
        {
            return None;
        }
        let op = *fragment.operations.get(operation_index)?;
        // No alias or out-of-order ranges; this keeps indexed exact cuts.
        if op.pc < previous_end || (operation_index == 0 && op.pc != fragment_entry) || op.rule.length == 0 {
            return None;
        }
        previous_end = op.pc.checked_add(u64::from(op.rule.length))?;
        plan.dependencies.push(fragment.dependencies[operation_index]);

        let next_in_joined_plan = Target::Inside((plan.operations.len() + 1) as u32);
        if let Instruction::Branch(..) = op.rule.instruction {
            let returns_to_header = match op.taken {
                Target::Outside(exit) if exit.pc == root => {
                    exit.kind == ExitKind::Handoff
                        || (exit.kind == ExitKind::Cold && closing_pc == Some(op.pc))
                }
                _ => false,
            };
            if !returns_to_header
                || !matches!(op.fallthrough, Target::Outside(e) if e.pc == previous_end)
                || source_entries.len() < 2
            {
                return None;
            }
            plan.handoffs = usize::from(matches!(
                op.fallthrough, Target::Outside(e) if e.kind == ExitKind::Handoff
            ));
            plan.operations.push(Operation { taken: Target::Inside(0), ..op });
            let chain = RegisterLoop::read_operations(root, &plan.operations, true)?;
            let countdown = dec_jnz::DecLatch::recognize(&chain)?.handoff_minimum()?;
            return Some(JoinedLap { plan, source_entries, countdown });
        }
        match op.taken {
            Target::Inside(i) => {
                operation_index = i as usize;
            }
            Target::Outside(exit)
                if exit.pc >= previous_end && (exit.kind == ExitKind::Handoff
                    || (exit.kind == ExitKind::Cold && closing_pc.is_some())) =>
            {
                fragment_entry = exit.pc;
                fragment = lookup(fragment_entry)?;
                source_entries.push(fragment_entry);
                operation_index = 0;
            }
            _ => return None,
        }
        plan.operations.push(Operation { taken: next_in_joined_plan, ..op });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cache::{ByteSource, SpanIndex}, region::Exit, rule::Rule};

    fn outside(pc: u64, kind: ExitKind) -> Target {
        Target::Outside(Exit { pc, kind })
    }
    fn example() -> [Plan; 3] {
        let mut index = SpanIndex::new(32);
        let reg = |index| Operand::Register(Register { index, high: false });
        let add = |a, b| Instruction::Alu(Alu::Add, Width::Qword, reg(a), reg(b));
        let dec = Instruction::Alu(Alu::Dec, Width::Dword, reg(1), Operand::Immediate(1));
        let mut block = |entry, ops: &[(u64, u8, Instruction, Target)]| {
            let mut plan = Plan { entry, operations: Vec::new(), dependencies: Vec::new(), handoffs: 1 };
            for &(pc, length, ins, taken) in ops {
                let source: Vec<_> = (0..length).map(|i| ByteSource { frame: 0, offset: pc as u16 + i as u16, mapping: 0 }).collect();
                plan.dependencies.push(index.insert(pc, 0, &source).unwrap());
                plan.operations.push(Operation { pc, rule: Rule::new(ins, length), taken, fallthrough: outside(pc + u64::from(length), ExitKind::Cold) });
            }
            plan
        };
        [
            block(0x20, &[(0x20, 3, add(0, 3), Target::Inside(1)), (0x23, 2, Instruction::Jump(11), outside(0x30, ExitKind::Handoff))]),
            block(0x30, &[(0x30, 3, add(3, 2), Target::Inside(1)), (0x33, 2, Instruction::Jump(11), outside(0x40, ExitKind::Handoff))]),
            block(0x40, &[(0x40, 3, add(2, 8), Target::Inside(1)), (0x43, 3, add(8, 0), Target::Inside(2)), (0x46, 2, dec, Target::Inside(3)),
                        (0x48, 2, Instruction::Branch(5, -42), outside(0x20, ExitKind::Handoff))]),
        ]
    }
    #[test]
    fn joins_real_direct_targets_and_keeps_dependencies() {
        let plans = example();
        let joined = join(0x20, None, |pc| plans.iter().find(|p| p.entry == pc)).unwrap();
        assert_eq!(joined.source_entries, [0x20, 0x30, 0x40]);
        let mut registers = [0; 16];
        registers[1] = 624;
        assert!(!joined.countdown.should_compile(&registers));
        registers[1] += 1;
        assert!(joined.countdown.should_compile(&registers));
        assert_eq!(joined.plan.dependencies, plans.iter().flat_map(|p| p.dependencies.iter().copied()).collect::<Vec<_>>());
        assert_eq!(joined.plan.handoffs, 0);
        let fused = joined.plan.compile_with_loops(true, true).unwrap();
        if let Some(out) = std::env::var_os("SODS_SPLICE_TEST_OUTPUT") {
            let out = std::path::PathBuf::from(out);
            std::fs::write(out.join("joined.wasm"), fused).unwrap();
            for (i, p) in plans.iter().enumerate() {
                for (j, op) in p.operations.iter().enumerate() {
                    let mut suffix = p.clone();
                    suffix.entry = op.pc;
                    suffix.dependencies.drain(..j);
                    suffix.operations.drain(..j);
                    for o in &mut suffix.operations {
                        if let Target::Inside(k) = &mut o.taken {
                            *k -= j as u32;
                        }
                    }
                    std::fs::write(out.join(format!("plan-{i}-{j}.wasm")), suffix.compile().unwrap()).unwrap();
                }
            }
        }
        assert!(join(0x20, None, |pc| plans[..2].iter().find(|p| p.entry == pc)).is_none());
    }

    #[test]
    fn rejects_missing_handoff_mismatched_edge_and_non_register_effect() {
        for action in 0..6 {
            let mut plans = example();
            match action {
                0 => plans[0].operations[1].taken = outside(0x30, ExitKind::Cold),
                1 => plans[1].operations[1].rule = Rule::new(Instruction::Jump(12), 2),
                2 => plans[1].operations[0].rule = Rule::new(Instruction::Syscall, 3),
                3 => plans[2].dependencies.pop().map(|_| ()).unwrap(),
                4 => plans[2].operations[3].taken = outside(0x30, ExitKind::Handoff),
                _ => plans[2].operations[3].fallthrough = outside(0x49, ExitKind::Cold),
            }
            assert!(join(0x20, None, |pc| plans.iter().find(|p| p.entry == pc)).is_none(), "case {action}");
        }
    }
}
