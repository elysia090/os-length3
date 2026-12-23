//! A template names the immutable code shape. The receiving owner's existing
//! entry slot holds the short content key for placement revalidation. Never
//! store an owner's handle, guest address or executable slot in a template.
use super::*;
use crate::compiler::wasm::template::LIMIT;

#[derive(Clone, Copy)]
pub(super) struct Binding {
    artifact: u32,
    rule_ids: [u32; LIMIT],
}

impl Code {
    pub(crate) fn prepare_template(&mut self, plan: Plan, shape: Shape) -> bool {
        let bytes = shape.compile(&plan);
        self.request_build(plan, bytes, Some(shape))
    }
    pub(crate) fn pending_shape(&self) -> Option<Shape> {
        self.pending.as_ref()?.shape
    }
    pub(crate) fn learn_shape(&mut self, artifact: u32, shape: Shape) -> bool {
        if !self.templates_enabled || artifact == 0 {
            return false;
        }
        if let Some(known) = self.templates.get(&artifact) {
            return *known == shape;
        }
        if self.templates.len() + self.learned.len() >= crate::catalog::preparation_records::MAX_PLANS {
            return false;
        }
        self.templates.insert(artifact, shape);
        true
    }
    pub(crate) fn retain_shape(&mut self, artifact: u32, shape: Shape) -> bool {
        if self.pending_shape() != Some(shape) || !self.learn_shape(artifact, shape) {
            return false;
        }
        self.pending.as_mut().unwrap().artifact = artifact;
        true
    }
    pub(crate) fn template_for(
        &self,
        pc: u64,
        shared: Option<u32>,
    ) -> Option<(u32, Shape, Option<[u32; LIMIT]>)> {
        let prior = self
            .root(pc)
            .and_then(|i| self.entries[i as usize].binding);
        let artifact = prior.map(|b| b.artifact).or(shared)?;
        Some((
            artifact,
            *self.templates.get(&artifact)?,
            prior.map(|b| b.rule_ids),
        ))
    }
    pub(crate) fn forget_shape(&mut self, pc: u64) {
        if let Some(id) = self.root(pc) {
            self.entries[id as usize].binding = None;
        }
    }
    pub(crate) fn reuse_shape(&mut self, plan: Plan, artifact: u32, shape: Shape) -> bool {
        if self.templates.get(&artifact) != Some(&shape) {
            return false;
        }
        if !self.reuse(plan, artifact) {
            return false;
        }
        self.pending.as_mut().unwrap().shape = Some(shape);
        true
    }
}

impl Binding {
    pub(super) fn capture(p: &PreparationRequest, index: &SpanIndex) -> Option<Self> {
        if p.artifact == 0 || p.shape.is_none() {
            return None;
        }
        let mut rule_ids = [0; LIMIT];
        for (id, &h) in rule_ids.iter_mut().zip(&p.plan.dependencies) {
            *id = index.get(h)?;
        }
        Some(Self {
            artifact: p.artifact,
            rule_ids,
        })
    }
}

// The helper stages only input operands. The emitted body commits the result,
// flags and control transfer. A denied read leaves the precise resident path
// in charge at the current PC, exactly as the ordinary region read guard.
#[cfg(target_arch = "wasm32")]
pub(super) fn stage(frame: &mut CallFrame<'_>, index: u64, expected: u64) -> Option<()> {
    use crate::cpu::decode::{Instruction as I, Operand};
    let op = frame.version.plan.operations.get(usize::try_from(index).ok()?)?;
    let cpu = unsafe { &*frame.cpu };
    let i = op.rule.instruction;
    if op.pc != cpu.pc || u64::from(crate::compiler::wasm::template::tag(i)?) != expected {
        return None;
    }
    let next = op.pc.wrapping_add(u64::from(op.rule.length));
    let (dst, value) = match i {
        I::Nop => (0, 0),
        I::Branch(_, d) => (0, next.wrapping_add(d as u64)),
        I::Lea(_, r, mut a) => {
            a.segment = crate::cpu::decode::Segment::Flat;
            (r.index, cpu.address_with_stack(a, next, None))
        }
        I::Mov(w, Operand::Register(r), src) | I::Alu(_, w, Operand::Register(r), src) => {
            let v = match src {
                Operand::Register(s) => cpu.read(s, w),
                Operand::Immediate(v) => v & w.mask(),
                Operand::Memory(a) => unsafe { &*frame.memory }
                    .read(
                        cpu.address_with_stack(a, next, None),
                        (w.bits() / 8) as usize,
                    )
                    .ok()?,
            };
            (r.index, v)
        }
        _ => return None,
    };
    if dst >= 16 {
        return None;
    }
    frame.dst = u32::from(dst) * 8;
    frame.scratch = value;
    frame.next = next;
    frame.last_pc = op.pc;
    Some(())
}
