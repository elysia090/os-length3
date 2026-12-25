//! Reconstruct a short binding from the owner's rule IDs or the Image's
//! existing, stamp-checked content directory. Directory hits carry no grant.
use super::*;
use crate::jit::template::{LIMIT, Shape};

impl Engine {
    pub(super) fn restore_template(&mut self, entry: u64) -> bool {
        let Some(offset) = self.relative_pc(entry) else {
            return false;
        };
        let Some((id, shape, prior)) = self.code.template_for(entry, self.catalog.plan_at(offset))
        else {
            return false;
        };
        let Some(plan) = self
            .bind_template(entry, shape, prior)
            .filter(|plan| Shape::of(plan) == Some(shape))
        else {
            if self.catalog.request().is_none() {
                self.learning_rejected += 1;
                self.code.forget_shape(entry);
                self.catalog.forget_plan(offset, id);
            }
            return false;
        };
        self.code.reuse_shape(plan, id, shape)
    }

    fn bind_template(
        &mut self,
        entry: u64,
        shape: Shape,
        prior: Option<[u32; LIMIT]>,
    ) -> Option<Plan> {
        let mut pc = entry;
        let mut operations = Vec::with_capacity(shape.len());
        let mut ids = [0; LIMIT];
        // Fetch all needed content before acquiring a single placement. A
        // directory turn here must not itself charge or retire a guest unit.
        for i in 0..shape.len() {
            let id = if let Some(keys) = prior {
                keys[i]
            } else {
                let offset = self.relative_pc(pc)?;
                if self.catalog.next_content(offset) {
                    return None;
                }
                self.catalog.rule_at(offset)?
            };
            let rule = self.rules.rule(id);
            operations.push(shape.operation(i, pc, rule)?);
            ids[i] = id;
            pc = pc.checked_add(u64::from(rule.length))?;
        }
        let mut dependencies = Vec::with_capacity(shape.len());
        for (op, id) in operations.iter().zip(ids) {
            let (_, handle) = self.resolve(op.pc).ok()?;
            // Rule IDs are append-only within an owner and identify exact
            // decoded bytes. Rechecking just the instruction class is not enough.
            if self.index.get(handle) != Some(id) {
                return None;
            }
            dependencies.push(handle);
        }
        Some(Plan {
            entry,
            operations,
            dependencies,
            handoffs: 0, fanout: Vec::new(), tree: false,
        })
    }
}
