//! Execute the intersection of a checked path and the current grant.
//! The graph is consulted at an observable site or a cut. The interior cursor
//! is a slice iterator, including when execution starts with a single rule.
use super::{Engine, EntryProofState, Io, NodeId, Stop};
use crate::{
    arch::x86::step::{Family, Step},
    jit::region::Stamp,
    exec::rules::Rule,
};

#[derive(Clone, Copy)]
pub(super) enum Flow {
    // Ordinary fallthrough, call or return. Only a conditional branch has a second arm.
    Primary,
    Branch { cc: Option<u8>, target: u64 },
    Indirect,
    Boundary { continues: bool },
}

pub(super) struct Endpoint {
    pub flow: Flow,
    pub at: NodeId,
    pub pc: u64,
    pub next: u64,
    pub flags: u8,
    pub step: Result<Option<Stop>, Stop>,
}

impl Engine {
    #[inline(always)]
    pub(super) fn execute_prefix(
        &mut self, initial: &Rule, at: NodeId, end: NodeId, active: Stamp,
        io: &mut impl Io, left: &mut u32, floor: u32, remaining: u32,
    ) -> Endpoint {
        let start = at;
        let (column, mut entries) = self.window.graph.execution();
        let one;
        let steps = if at == NodeId::MAX {
            one = crate::jit::region::Row::new(self.cpu.pc, *initial);
            std::slice::from_ref(&one)
        } else {
            &column[at as usize..=end as usize]
        };
        let mut rows = steps.iter();
        let mut flow = Flow::Primary;
        while let Some(row) = rows.next() {
            let op = &row.step;
            match *op {
                Step::Branch { cc, target } => {
                    let at = end - rows.len() as u32;
                    let (pc, next) = (row.pc, row.next());
                    self.cpu.pc = if cc.is_none_or(|cc| self.cpu.condition(cc)) { target } else { next };
                    // Only forward direct branches have interior links.
                    // The other arm, an active entry proof or a promotion
                    // threshold ends the slice at this exact instruction.
                    if let Some(to) = rows.as_slice().first()
                        && self.cpu.pc == to.pc && self.entry_proof == EntryProofState::Off
                    {
                        debug_assert!(target > pc);
                        if entries.enter_next(at) {
                            if self.hot.observes(pc, target) {
                                self.hot.observe_branch(pc, target, self.cpu.pc == target,
                                    self.work.retired + u64::from(at - start) + 1);
                            }
                            continue;
                        }
                    }
                    return Endpoint {
                        flow: Flow::Branch { cc, target }, at, pc, next,
                        flags: crate::arch::x86::decode::RULE_CTRL, step: Ok(None),
                    };
                }
                Step::Load(_) | Step::Decoded(..) => {
                    // Only an observation needs the node ordinal. The PC is
                    // exact even on a fault half way through the grant.
                    let at = end - rows.len() as u32;
                    let (pc, next, flags) = (row.pc, row.next(), row.flags);
                    let mut core = crate::exec::interp::Core {
                        cpu: &mut self.cpu, memory: &mut self.memory, index: &mut self.index,
                        hot: &mut self.hot, environment: &mut self.environment,
                        static_process: self.static_process,
                    };
                    if let Step::Decoded(Family::Boundary, instruction) = *op {
                        debug_assert_eq!(at, end);
                        // A boundary cannot be joined to a preceding row. Settle
                        // its exact time before I/O, using the row we already have.
                        debug_assert_eq!(at, start);
                        let rule = Rule { instruction, length: row.length, flags };
                        if at != NodeId::MAX {
                            self.settle_to(left, floor + remaining - 1);
                        }
                        self.cpu.pc = pc;
                        let step = self.step_boundary(instruction, next, io);
                        let continues = matches!(step, Ok(None)) && at != NodeId::MAX
                            && self.outlives(rule, remaining - 1);
                        return Endpoint { flow: Flow::Boundary { continues }, at, pc, next, flags, step };
                    }
                    let result = match *op {
                        Step::Load(op) => core.load(op, next).map(|()| next),
                        Step::Decoded(family, ref ins) => core.apply_decoded(family, ins, next),
                        _ => unreachable!(),
                    };
                    match result {
                        Err(stop) => {
                            self.cpu.pc = pc;
                            return Endpoint { flow, at, pc, next, flags, step: Err(stop) };
                        }
                        Ok(dest) if at == end || active != Stamp::current(&self.memory, &self.index, pc) => {
                            self.cpu.pc = dest;
                            if matches!(op, Step::Decoded(_, crate::arch::x86::decode::Instruction::Indirect(..))) {
                                flow = Flow::Indirect;
                            }
                            return Endpoint { flow, at, pc, next, flags, step: Ok(None) };
                        }
                        Ok(dest) => debug_assert_eq!(dest, next),
                    }
                }
                action => action.apply_register(&mut self.cpu, row.next()),
            }
        }
        let row = steps.last().unwrap();
        let (pc, next) = (row.pc, row.next());
        self.cpu.pc = next;
        Endpoint { flow, at: end, pc, next, flags: row.flags, step: Ok(None) }
    }
}

impl Step {
    /// One already fetched instruction. A boundary is not attempted.
    /// The second result selects the alternate edge of a conditional.
    pub(crate) fn apply_prepared(&self, core: &mut crate::exec::interp::Core, next: u64)
        -> Option<Result<(u64, bool), Stop>>
    {
        Some(match *self {
            Step::Branch { cc, target } => {
                if cc.is_none_or(|cc| core.cpu.condition(cc)) { Ok((target, false)) }
                else { Ok((next, true)) }
            }
            Step::Decoded(Family::Boundary, _) => return None,
            Step::Decoded(family, ref decoded) => core.apply_decoded(family, decoded, next).map(|pc| (pc, false)),
            Step::Load(op) => core.load(op, next).map(|()| (next, false)),
            Step::Register(_) => { self.apply_register(core.cpu, next); Ok((next, false)) }
        })
    }

    #[inline(always)]
    pub(crate) fn apply_register(self, cpu: &mut crate::arch::x86::Cpu, next: u64) {
        let Step::Register(op) = self else { unreachable!() };
        op.apply(cpu, next);
    }
}

impl crate::exec::interp::Core<'_> {
    /// The graph and a cut in a validated binding use the same effects.
    /// Only the owner of the instruction sequence advances its cursor.
    #[inline(always)]
    pub(crate) fn apply_decoded(
        &mut self, action: Family, ins: &crate::arch::x86::decode::Instruction, next: u64,
    ) -> Result<u64, Stop> {
        match action {
            Family::Operands => self.transfer(ins, next)?,
            Family::Stack => return self.step_stack_ctrl(ins, next),
            Family::Vector => self.step_vector(ins, next)?,
            Family::Scalar => self.step_scalar_rest(ins, next)?,
            Family::Boundary => unreachable!(),
        }
        Ok(next)
    }
}
