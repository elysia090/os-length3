//! Defer flags through faultable moves. A successful move cannot observe
//! status. A fault, watch or short grant uses the same cold materializer.
//! The ALU operands remain in A/B/RESULT until a full overwrite. No
//! recipe survives a region return, including a tail transfer.
use super::*;

pub(super) struct Status {
    tag: u32,
    // None preserves the incoming recipe. Zero means the producer
    // overwrites it. A positive index identifies a deferred formula.
    kind: Vec<Option<u8>>,
    forms: Vec<(Alu, Width)>,
}

// Only operations that preserve the three ALU locals and never consume
// flags. Narrow register writes use RESULT as a merge temporary.
fn transparent(ins: Instruction, live: u64) -> bool {
    use Instruction::*;
    matches!(ins, Nop | Jump(_) | Mov(_, Operand::Memory(_), _)
        | Mov(Width::Qword | Width::Dword, ..)
        | Extend(Width::Qword | Width::Dword, ..)
        | Lea(Width::Qword | Width::Dword, ..))
        || live == 0 && matches!(ins, Instruction::Shift(
            crate::arch::x86::decode::Shift::Left | crate::arch::x86::decode::Shift::Right | crate::arch::x86::decode::Shift::Arithmetic,
            Width::Qword | Width::Dword, ..))
}

fn recipe(ins: Instruction) -> Option<(Alu, Width)> {
    let Instruction::Alu(op, width, ..) = ins else { return None };
    if owner_effect(ins).is_some() { return None; }
    let op = match op {
        Alu::Compare | Alu::Sub | Alu::Neg => Alu::Sub,
        Alu::Test | Alu::And | Alu::Or | Alu::Xor => Alu::Test,
        Alu::Add => Alu::Add,
        _ => return None,
    };
    Some((op, width))
}

impl Status {
    pub(super) fn analyze(plan: &Plan, labels: &Labels, demand: &[u64], tag: u32) -> Self {
        let ins = |i: usize| plan.operations[i].rule.instruction;
        let mut kind = vec![None; demand.len()];
        let mut forms = Vec::new();
        let mut accepts = vec![false; labels.starts.len() - 1];
        // A backedge can enter a block with a known first overwrite.
        // A cycle of only transparent blocks conservatively keeps flags.
        for (j, r) in labels.starts.windows(2).enumerate().rev() {
            let block = &labels.order[r[0]..r[1]];
            let tail = &plan.operations[*block.last().unwrap()];
            accepts[j] = match block.iter().find(|&&i| !transparent(ins(i), demand[i])) {
                Some(&i) => recipe(ins(i)).is_some(),
                None => match tail.taken {
                    Target::Inside(k) => accepts[labels.rank[k as usize] as usize],
                    Target::Outside(_) => true,
                },
            };
        }
        let accepts = |edge| match edge {
            Target::Inside(i) => accepts[labels.rank[i as usize] as usize],
            Target::Outside(_) => true,
        };
        for r in labels.starts.windows(2) {
            let block = &labels.order[r[0]..r[1]];
            let tail = &plan.operations[*block.last().unwrap()];
            let mut safe = accepts(tail.taken);
            let mut next = None;
            for &i in block.iter().rev() {
                let op = ins(i);
                if let Some(form) = recipe(op) {
                    if let Some(cc) = next && let Instruction::Alu(alu, ..) = op {
                        safe &= BranchFlags::supports(alu, cc);
                    }
                    kind[i] = Some(if safe && demand[i] != 0 {
                        // At most three formulas times four operand widths.
                        match forms.iter().position(|&f| f == form) {
                            Some(k) => k as u8 + 1,
                            None => { forms.push(form); forms.len() as u8 }
                        }
                    } else { 0 });
                    safe = true;
                } else if let Instruction::Branch(cc, _) = op {
                    safe &= accepts(tail.fallthrough);
                    next = Some(cc);
                    continue;
                } else if next.is_some() || !transparent(op, demand[i]) {
                    safe = false;
                }
                next = None;
            }
        }
        Self { tag, kind, forms }
    }

    pub(super) fn delayed(&self, i: usize) -> bool {
        self.kind[i].is_some_and(|k| k != 0)
    }
    pub(super) fn record(&self, b: &mut Bytes, i: usize) {
        if !self.forms.is_empty() && let Some(k) = self.kind[i] {
            b.i32(i32::from(k));
            b.set(self.tag);
        }
    }
    pub(super) fn finish(self, b: &mut Bytes) {
        for (j, (op, width)) in self.forms.into_iter().enumerate() {
            b.local(self.tag);
            b.i32(j as i32 + 1);
            b.0.extend([0x46, 0x04, 0x40]);
            publish_arithmetic(b, op, width, ARITHMETIC);
            b.op(0x0b);
        }
    }
}
