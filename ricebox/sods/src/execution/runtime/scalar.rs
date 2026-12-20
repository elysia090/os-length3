//! Execute the intersection of a checked fallthrough and the current grant.
//! The graph is consulted at an observable site or a cut. The interior cursor
//! is a slice iterator, including when execution starts with a single rule.
use super::{Engine, Io, NodeId, Stop};
use crate::{
    cpu::{effect::RegisterEffect, step::Step},
    region::Stamp,
    rule::Rule,
};

#[derive(Clone, Copy)]
pub(super) enum Flow {
    // Ordinary fallthrough, call or return. Only a conditional branch has a second arm.
    Primary,
    Branch { cc: Option<u8>, target: u64 },
    Indirect,
    Boundary,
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
        &mut self, initial: &Rule, at: NodeId, end: NodeId, active: Stamp, io: &mut impl Io,
    ) -> Endpoint {
        let graph = &self.window.graph;
        let entry = self.cpu.pc;
        let site = |id| if id == NodeId::MAX { (entry, initial) } else { graph.site(id) };
        let one;
        let steps = if at == NodeId::MAX {
            one = Step::new(entry, initial);
            std::slice::from_ref(&one)
        } else {
            graph.steps(at, end)
        };
        let mut rows = steps.iter();
        let mut flow = Flow::Primary;
        while let Some(op) = rows.next() {
            match *op {
                Step::Branch { cc, pc, len, target } => {
                    debug_assert_eq!(rows.len(), 0);
                    let next = pc.wrapping_add(u64::from(len));
                    self.cpu.pc = if cc.is_none_or(|cc| self.cpu.condition(cc)) { target } else { next };
                    return Endpoint {
                        flow: Flow::Branch { cc, target }, at: end, pc, next,
                        flags: crate::x86::RULE_CTRL, step: Ok(None),
                    };
                }
                Step::Operands | Step::Stack | Step::Vector | Step::Scalar | Step::Boundary => {
                    // Only an observation needs the node ordinal. The PC is
                    // exact even on a fault half way through the grant.
                    let at = end - rows.len() as u32;
                    let (pc, rule) = site(at);
                    let next = pc.wrapping_add(u64::from(rule.length));
                    let flags = rule.flags;
                    let mut core = crate::execute::Core {
                        cpu: &mut self.cpu, memory: &mut self.memory, index: &mut self.index,
                        hot: &mut self.hot, environment: &self.environment,
                        static_process: self.static_process,
                    };
                    if matches!(op, Step::Boundary) {
                        debug_assert_eq!(at, end);
                        self.cpu.pc = pc;
                        let step = self.step_boundary(rule.instruction, next, io);
                        return Endpoint { flow: Flow::Boundary, at, pc, next, flags, step };
                    }
                    let result = core.apply_step(*op, &rule.instruction, next);
                    match result {
                        Err(stop) => {
                            self.cpu.pc = pc;
                            return Endpoint { flow, at, pc, next, flags, step: Err(stop) };
                        }
                        Ok(dest) if at == end || active != Stamp::current(&self.memory, &self.index) => {
                            self.cpu.pc = dest;
                            if matches!(rule.instruction, crate::x86::Instruction::Indirect(..)) {
                                flow = Flow::Indirect;
                            }
                            return Endpoint { flow, at, pc, next, flags, step: Ok(None) };
                        }
                        Ok(dest) => debug_assert_eq!(dest, next),
                    }
                }
                action => action.apply_register(&mut self.cpu),
            }
        }
        let (pc, rule) = site(end);
        let next = pc.wrapping_add(u64::from(rule.length));
        self.cpu.pc = next;
        Endpoint { flow, at: end, pc, next, flags: rule.flags, step: Ok(None) }
    }
}

impl Step {
    #[inline(always)]
    fn apply_register(self, cpu: &mut crate::cpu::Cpu) {
        match self {
            Step::Nop => {}
            Step::Carry(on) => {
                RegisterEffect::Carry(on).apply(cpu, 0);
            }
            Step::ByteSwap(w, r) => {
                let bytes = cpu.read(r, w).swap_bytes();
                cpu.write(r, w, bytes >> (64 - w.bits()));
            }
            Step::Move(w, dst, v) => {
                RegisterEffect::Move(w, dst, v).apply(cpu, 0);
            }
            Step::Arithmetic(op, w, dst, v) => {
                RegisterEffect::Arithmetic(op, w, dst, v).apply(cpu, 0);
            }
            Step::Address(w, dst, a, next) => {
                RegisterEffect::Address(w, dst, a).apply(cpu, next);
            }
            _ => unreachable!(),
        }
    }
}

impl crate::execute::Core<'_> {
    /// The graph and a cut in a validated binding use the same effects.
    /// Only the owner of the instruction sequence advances its cursor.
    #[inline(always)]
    pub(crate) fn apply_step(
        &mut self, action: Step, ins: &crate::x86::Instruction, next: u64,
    ) -> Result<u64, Stop> {
        match action {
            Step::Operands => ins.transfer(self.cpu, self.memory, self.index, next)?,
            Step::Stack => return self.step_stack_ctrl(ins, next),
            Step::Vector => self.step_vector(ins, next)?,
            Step::Scalar => self.step_scalar_rest(ins, next)?,
            action => action.apply_register(self.cpu),
        }
        Ok(next)
    }
}
