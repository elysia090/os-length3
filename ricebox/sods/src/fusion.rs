//! Advisory observation of actual calls between bound, straight-line versions.
//! The default engine does not build this module. None of this state can make
//! code callable or change an instruction's fuel, output, or retirement.
mod policy;
#[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
mod splice;
#[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
pub(crate) use splice::{Attempt, Proposal, Upgrade};

use crate::{
    region::{ExitKind, Operation, Plan, Target},
    x86::{Instruction, Operand},
};
use std::{num::NonZeroU32, rc::Rc};

use policy::Edge;
pub(crate) use policy::{MAX_CANDIDATES, MAX_EDGES, Policy};

// Version identity is owner-local; a private recorder owns the namespace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Fragment {
    pub(crate) pc: u64,
    pub(crate) slot: u32,
    pub(crate) revision: u64,
    pub(crate) request: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct LinearEnd {
    instructions: u32,
    last: u64,
    exits: [Option<u64>; 2],
}

impl LinearEnd {
    pub(crate) fn certify(plan: &Plan) -> Option<Self> {
        let (last, prefix) = plan.operations.split_last()?;
        if plan.operations.first()?.pc != plan.entry || plan.operations.len() > 128 {
            return None;
        }
        let next_pc = |op: &Operation| {
            if !(1..=15).contains(&op.rule.length) {
                return None;
            }
            op.pc.checked_add(u64::from(op.rule.length))
        };
        let register_source =
            |operand| matches!(operand, Operand::Register(_) | Operand::Immediate(_));
        let pure = |op: &Operation| {
            crate::tier::supported(op.rule.instruction)
                && match op.rule.instruction {
                    Instruction::Nop | Instruction::Carry(_) | Instruction::Lea(..) => true,
                    Instruction::Mov(_, Operand::Register(_), operand)
                    | Instruction::Alu(_, _, Operand::Register(_), operand) => {
                        register_source(operand)
                    }
                    _ => false,
                }
        };
        for (i, op) in prefix.iter().enumerate() {
            let next = (i + 1) as u32;
            if !pure(op)
                || !matches!(op.taken, Target::Inside(to) if to == next)
                || next_pc(op)? != plan.operations[next as usize].pc
            {
                return None;
            }
        }
        let from_end = |target: Target, expected| match target {
            Target::Outside(exit)
                if exit.pc == expected
                    && matches!(exit.kind, ExitKind::Cold | ExitKind::Handoff) =>
            {
                Some(exit.pc)
            }
            _ => None,
        };
        let next = next_pc(last)?;
        let exits = match last.rule.instruction {
            Instruction::Jump(offset) => [
                Some(from_end(last.taken, next.checked_add_signed(offset)?)?),
                None,
            ],
            Instruction::Branch(_, offset) => {
                let taken = from_end(last.taken, next.checked_add_signed(offset)?)?;
                if taken == next {
                    return None;
                }
                [Some(taken), Some(from_end(last.fallthrough, next)?)]
            }
            _ if pure(last) => [Some(from_end(last.taken, next)?), None],
            _ => return None,
        };
        Some(Self {
            instructions: plan.operations.len() as u32,
            last: last.pc,
            exits,
        })
    }

    pub(crate) fn exit_to(self, pc: u64) -> Option<u8> {
        self.exits
            .iter()
            .position(|&exit| exit == Some(pc))
            .map(|i| i as u8)
    }

    // Called only after the table call, using the committed CPU and its actual
    // return count. A partial target can prove entry but not a new outgoing edge.
    pub(crate) fn invocation(
        self,
        fragment: Fragment,
        budget: u32,
        retired: u32,
        last: u64,
        next: u64,
    ) -> Option<Invocation> {
        let retired = NonZeroU32::new(retired)?;
        if retired.get() > budget || retired.get() > self.instructions {
            return None;
        }
        let exit = if retired.get() == self.instructions {
            if last != self.last {
                return None;
            }
            let arm = self.exit_to(next)?;
            (budget > retired.get()).then_some((arm, next))
        } else {
            if retired.get() != budget {
                return None;
            }
            None
        };
        Some(Invocation {
            fragment,
            retired,
            exit,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Invocation {
    fragment: Fragment,
    retired: NonZeroU32,
    exit: Option<(u8, u64)>,
}

#[derive(Clone)]
struct PolicyToken {
    owner: Rc<()>,
    generation: u64,
}

impl PolicyToken {
    fn matches(&self, other: &Self) -> bool {
        self.generation == other.generation && Rc::ptr_eq(&self.owner, &other.owner)
    }
}

struct PreviousExit {
    source: Fragment,
    arm: u8,
    destination: u64,
    units_after: u64,
    began_grant: bool,
}

pub(crate) struct Grant {
    token: PolicyToken,
    id: u64,
    first_units: Option<u64>,
    pending: Option<PreviousExit>,
}

enum Observation {
    Gap,
    Crossing { edge: Edge, began_grant: bool },
}

struct Event<'a> {
    serial: u64,
    token: &'a PolicyToken,
    grant: u64,
    observation: Observation,
}

pub(crate) struct Recorder {
    token: PolicyToken,
    policy: Policy,
    grant: u64,
    issued: u64,
    seen: u64,
    crossings: u64,
    forecast: u64,
}

impl Recorder {
    pub(crate) fn new(policy: Policy) -> Self {
        Self {
            token: PolicyToken {
                owner: Rc::new(()),
                generation: 1,
            },
            policy,
            grant: 0,
            issued: 0,
            seen: 0,
            crossings: 0,
            forecast: 0,
        }
    }

    pub(crate) fn install(&mut self, policy: Policy) -> bool {
        let Some(generation) = self.token.generation.checked_add(1) else {
            return false;
        };
        // A fresh policy is a loss of continuation, not a guest return or new
        // evidence. The existing watermarks and lifetime counters remain.
        self.token.generation = generation;
        self.policy = policy;
        true
    }

    pub(crate) fn begin(&mut self, budget: u32, first_units: u64) -> Option<Grant> {
        if budget == 0 {
            return None;
        }
        self.grant = self.grant.checked_add(1)?;
        self.policy.break_trace();
        Some(Grant {
            token: self.token.clone(),
            id: self.grant,
            first_units: Some(first_units),
            pending: None,
        })
    }

    fn receive(&mut self, event: Event<'_>) {
        if !self.token.matches(event.token)
            || event.grant != self.grant
            || event.serial <= self.seen
        {
            return;
        }
        let contiguous = self.seen.checked_add(1) == Some(event.serial);
        self.seen = event.serial;
        if !contiguous {
            self.policy.break_trace();
        }
        match event.observation {
            Observation::Gap => self.policy.break_trace(),
            Observation::Crossing { edge, began_grant } => {
                self.crossings += 1;
                if self.policy.record(edge, began_grant) {
                    self.forecast += 1;
                }
            }
        }
    }

    fn report(&mut self, grant: &Grant, observation: Observation) {
        let Some(serial) = self.issued.checked_add(1) else {
            self.policy.break_trace();
            return;
        };
        self.issued = serial;
        self.receive(Event {
            serial,
            token: &grant.token,
            grant: grant.id,
            observation,
        });
    }

    // Called after real invocations, not attempted code lookup/admission.
    // Intervening resident work appears as a units discontinuity, including
    // nonretiring REP work. Positive retired is required at both endpoints.
    pub(crate) fn dispatched(
        &mut self,
        grant: &mut Grant,
        before: u64,
        invocation: Option<Invocation>,
    ) {
        if !self.token.matches(&grant.token) || self.grant != grant.id {
            return;
        }
        let started = grant.first_units.take() == Some(before);
        let previous = grant.pending.take();
        let Some(invocation) = invocation else {
            if previous.is_some() {
                self.report(grant, Observation::Gap);
            }
            return;
        };
        if let Some(exit) = previous {
            if exit.destination == invocation.fragment.pc && exit.units_after == before {
                self.report(
                    grant,
                    Observation::Crossing {
                        edge: Edge {
                            from: exit.source,
                            arm: exit.arm,
                            to: invocation.fragment,
                        },
                        began_grant: exit.began_grant,
                    },
                );
            } else {
                self.report(grant, Observation::Gap);
            }
        }
        let Some(units_after) = before.checked_add(u64::from(invocation.retired.get())) else {
            self.policy.break_trace();
            return;
        };
        grant.pending = invocation.exit.map(|(arm, destination)| PreviousExit {
            source: invocation.fragment,
            arm,
            destination,
            units_after,
            began_grant: started,
        });
    }

    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    pub(crate) fn proposal(&self, index: usize) -> Option<Proposal> {
        Some(Proposal::new(
            self.token.clone(),
            self.policy.completed_path(index)?,
        ))
    }

    #[cfg(all(target_arch = "wasm32", feature = "fragment-fusion"))]
    pub(crate) fn authorizes(&self, proposal: &Proposal) -> bool {
        proposal.belongs_to(&self.token)
    }

    // Bounded snapshot for the isolated profile build only. Counts are never
    // fed into guest work meters or admitted to actual compilation.
    pub(crate) fn snapshot(&self) -> Vec<u64> {
        let mut words = vec![
            self.token.generation,
            self.grant,
            self.seen,
            self.crossings,
            self.forecast,
        ];
        self.policy.snapshot(&mut words);
        words
    }
}

#[cfg(test)]
#[path = "../test/unit/fusion.rs"]
mod tests;
