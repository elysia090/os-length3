//! A bounded rewrite of already-linked plans. There is no new instruction
//! executor and no speculation about the unselected arm of a branch.
use super::{Edge, Fragment, LinearEnd, PolicyToken};
use crate::{
    region::{ExitKind, Plan, Target},
    x86::Instruction,
};

pub(crate) struct Proposal {
    token: PolicyToken,
    edges: Box<[Edge]>,
}

impl Proposal {
    pub(super) fn new(token: PolicyToken, edges: Box<[Edge]>) -> Self {
        Self { token, edges }
    }

    pub(super) fn belongs_to(&self, token: &PolicyToken) -> bool {
        self.token.matches(token)
    }

    pub(crate) fn root(&self) -> u64 {
        self.edges[0].from.pc
    }

    pub(crate) fn versions(&self) -> impl Iterator<Item = Fragment> + '_ {
        self.edges
            .iter()
            .map(|edge| edge.from)
            .chain(self.edges.last().map(|edge| edge.to))
    }

    pub(crate) fn assemble<'a>(
        &self,
        plans: impl Iterator<Item = (&'a Plan, LinearEnd)>,
    ) -> Option<Plan> {
        let mut plans = plans;
        let mut result = Plan {
            entry: self.root(),
            operations: Vec::new(),
            dependencies: Vec::new(),
            handoffs: 0,
        };
        // A small explicit check rejects repeated/overlapping instruction
        // starts, including cycles or an x86 middle-entry alias.
        let mut ranges = Vec::new();
        for (i, fragment) in self.versions().enumerate() {
            let (plan, end) = plans.next()?;
            let start = result.operations.len();
            let next_start = start.checked_add(plan.operations.len())?;
            if plan.entry != fragment.pc
                || plan.operations.len() != plan.dependencies.len()
                || next_start > 128
            {
                return None;
            }
            let rebase = |target| match target {
                Target::Inside(offset) => Target::Inside(start as u32 + offset),
                Target::Outside(_) => target,
            };
            for op in &plan.operations {
                ranges.push((op.pc, op.pc.checked_add(u64::from(op.rule.length))?));
                result.operations.push(crate::region::Operation {
                    taken: rebase(op.taken),
                    fallthrough: rebase(op.fallthrough),
                    ..*op
                });
            }
            result
                .dependencies
                .extend(plan.dependencies.iter().copied());
            if let Some(edge) = self.edges.get(i) {
                if end.exit_to(edge.to.pc) != Some(edge.arm) {
                    return None;
                }
                let terminal = result.operations.last_mut()?;
                let chosen = if edge.arm == 0 {
                    &mut terminal.taken
                } else if edge.arm == 1
                    && matches!(terminal.rule.instruction, Instruction::Branch(..))
                {
                    &mut terminal.fallthrough
                } else {
                    return None;
                };
                if !matches!(*chosen, Target::Outside(exit) if exit.pc == edge.to.pc) {
                    return None;
                }
                *chosen = Target::Inside(next_start as u32);
            }
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|pair| pair[0].1 > pair[1].0) || plans.next().is_some() {
            return None;
        }
        result.handoffs = result
            .operations
            .iter()
            .map(|op| {
                let handoff = |t| {
                    usize::from(
                        matches!(t, Target::Outside(exit) if exit.kind == ExitKind::Handoff),
                    )
                };
                handoff(op.taken)
                    + if matches!(op.rule.instruction, Instruction::Branch(..)) {
                        handoff(op.fallthrough)
                    } else {
                        0
                    }
            })
            .sum();
        Some(result)
    }
}

pub(crate) struct Attempt {
    pub(crate) proposal: Proposal,
    pub(crate) request: u64,
    pub(crate) units: u64,
}

// A single optional attempt in this diagnostic owner. A refusal does not
// create another request; ordinary entries are still available.
#[derive(Default)]
pub(crate) enum Upgrade {
    #[default]
    Idle,
    Armed(Proposal),
    Awaiting(Attempt),
    Finished,
}

impl Upgrade {
    pub(crate) fn capture_at(&mut self, pc: u64) -> Option<Proposal> {
        if !matches!(self, Self::Armed(p) if p.root() == pc) {
            return None;
        }
        let Self::Armed(proposal) = std::mem::replace(self, Self::Finished) else {
            unreachable!()
        };
        Some(proposal)
    }

    pub(crate) fn awaiting(&self) -> Option<u64> {
        match self {
            Self::Awaiting(attempt) => Some(attempt.request),
            _ => None,
        }
    }

    pub(crate) fn settle(&mut self, request: u64) -> Option<Attempt> {
        if self.awaiting() != Some(request) {
            return None;
        }
        let Self::Awaiting(attempt) = std::mem::replace(self, Self::Finished) else {
            unreachable!()
        };
        Some(attempt)
    }

    pub(crate) fn invalidate_arm(&mut self) {
        if matches!(self, Self::Armed(_)) {
            *self = Self::Idle;
        }
    }
}
