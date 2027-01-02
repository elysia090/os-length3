//! A function table slot may outlive its placement. Compare the complete
//! relative trace, never a hash alone. Every use still binds new permissions.
use crate::jit::region::{Head, Operation, Plan, Target};
use std::rc::Rc;

pub(super) struct Resident {
    entry: u64,
    direct: bool,
    handoffs: usize,
    ops: Box<[Operation]>,
    pub(super) heads: Vec<Head>,
    tree: bool,
    pub(super) slot: Rc<u32>,
    pub(super) cursor: bool,
}

impl Resident {
    // Select a bounded set by relative layout. The full comparison below
    // authorizes reuse even if two different layouts select the same set.
    pub(super) fn bucket(plan: &Plan) -> usize {
        let mut key = plan.entry & 4095;
        for op in &plan.operations {
            key = key.wrapping_mul(16777619) ^ op.pc.wrapping_sub(plan.entry) ^ u64::from(op.rule.length);
        }
        (key ^ (key >> 32)) as usize % 256
    }

    pub(super) fn new(plan: &Plan, direct: bool, heads: &[Head], slot: Rc<u32>, cursor: bool) -> Self {
        Self { entry: plan.entry, direct, handoffs: plan.handoffs, ops: plan.operations.as_slice().into(),
            heads: heads.to_vec(), tree: plan.tree, slot, cursor }
    }

    pub(super) fn accepts(&self, plan: &Plan, direct: bool) -> bool {
        let delta = i128::from(plan.entry) - i128::from(self.entry);
        let same_pc = |a: u64, b: u64| i128::from(b) - i128::from(a) == delta;
        let same_target = |a, b| match (a, b) {
            (Target::Inside(i), Target::Inside(j)) => i == j,
            (Target::Outside(x), Target::Outside(y)) => x.kind == y.kind && same_pc(x.pc, y.pc),
            _ => false,
        };
        // A body with constant addresses does not move.
        (delta == 0 || self.heads.is_empty() || !Plan::absolute(self.entry))
            && self.direct == direct && self.tree == plan.tree && self.handoffs == plan.handoffs && self.ops.len() == plan.operations.len()
            && self.ops.iter().zip(&plan.operations).all(|(x, y)| x.rule == y.rule && same_pc(x.pc, y.pc)
                && same_target(x.taken, y.taken) && same_target(x.fallthrough, y.fallthrough))
    }
}

impl super::Code {
    pub(crate) fn image_bucket(plan: &Plan) -> usize { Resident::bucket(plan) }

    /// Relocate an already emitted trace before its first scalar lap.
    /// A physical entry is just a hint. Every covered instruction must
    /// have the same rule in a committed immutable executable mapping.
    pub(crate) fn image_plan(
        &self, pc: u64, board: &crate::system::pc::Board, rules: &crate::exec::rules::RuleStore,
        index: &mut crate::mem::index::SpanIndex, epoch: u64,
    ) -> Option<Plan> {
        let at = board.image_pc(pc)?;
        let bucket = rules.image_entries.get(at)? as usize;
        if self.pending.is_some() || self.entry(pc).is_some() { return None; }
        let saved = self.resident.get(bucket)?.iter().rev()
            .find(|r| r.direct == self.direct_loops && r.entry & 4095 == pc & 4095)?;
        let delta = i128::from(pc) - i128::from(saved.entry);
        let shift = |address| u64::try_from(i128::from(address) + delta).ok();
        let relocate = |mut edge: Target| {
            if let Target::Outside(ref mut out) = edge { out.pc = shift(out.pc)?; }
            Some(edge)
        };
        let mut ops = Vec::with_capacity(saved.ops.len());
        let mut deps = Vec::with_capacity(saved.ops.len());
        let mut page = (pc >> 12, at & !4095);
        let mut anchor = None;
        for op in &saved.ops {
            let target = shift(op.pc)?;
            self.offset(target)?;
            if target >> 12 != page.0 {
                page = (target >> 12, board.image_pc(target)? & !4095);
                anchor = None;
            }
            let key = page.1 | (target as u32 & 4095);
            let id = rules.image.get(key)?;
            if rules.rule(id) != op.rule { return None; }
            let handle = match anchor {
                Some(h) => index.on_page(h, target, key, id, op.rule.length)?,
                None => index.place_image(target, key, id, op.rule.length, epoch)?,
            };
            anchor = Some(handle);
            deps.push(handle);
            ops.push(Operation { pc: target, rule: op.rule,
                taken: relocate(op.taken)?, fallthrough: relocate(op.fallthrough)? });
        }
        Some(Plan { entry: pc, operations: ops, dependencies: deps, handoffs: saved.handoffs, fanout: Vec::new(), tree: saved.tree })
    }
}
