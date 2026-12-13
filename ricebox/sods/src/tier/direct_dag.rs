//! A single-entry loop whose internal edges are acyclic after removing returns
//! to the header. Both arms stay in the same Wasm function; a middle entry
//! still acquires its own validated plan as before. No physical address,
//! ownership permission or memory value is speculated.
use super::*;
use crate::region::Operation;
use std::collections::VecDeque;

pub(super) struct Dag {
    order: Vec<usize>,
    rank: Vec<usize>,
    longest: Vec<i32>,
}
fn edges(op: &Operation) -> ([Target; 2], usize) {
    (
        [op.taken, op.fallthrough],
        if matches!(op.rule.instruction, Instruction::Branch(_, _)) {
            2
        } else {
            1
        },
    )
}
// Crossing the loop header can dispatch to the short-budget engine. Only an
// internal non-header target is known to continue this precharged fast lap.
fn same_lap(p: &Plan, t: Target) -> Option<&Operation> {
    match t {
        Target::Inside(n) if n != 0 => p.operations.get(n as usize),
        _ => None,
    }
}

// Every defined arithmetic lane is replaced before another observation.
// A logical op can leave AF undefined, INC/DEC preserve CF, and ADC/SBB
// consume it: none qualify as an unconditional kill here.
fn overwrites_status(p: &Plan, t: Target) -> bool {
    same_lap(p, t).is_some_and(|o| matches!(o.rule.instruction,
        Instruction::Alu(Alu::Add | Alu::Sub | Alu::Compare | Alu::Neg, _,
            Operand::Register(_), Operand::Register(_) | Operand::Immediate(_))
    ))
}

fn fast_compare_lanes(p: &Plan, o: &Operation) -> Option<u64> {
    if !matches!(o.rule.instruction,
        Instruction::Alu(Alu::Test | Alu::Compare, _, Operand::Register(_),
            Operand::Register(_) | Operand::Immediate(_))
    ) {
        return None;
    }
    let branch = same_lap(p, o.taken)?;
    let Instruction::Branch(cc, _) = branch.rule.instruction else { return None };
    (overwrites_status(p, branch.taken) && overwrites_status(p, branch.fallthrough))
        .then(|| condition_lanes(cc))
}

impl Dag {
    pub(super) fn recognize(p: &Plan) -> Option<Self> {
        let n = p.operations.len();
        if n == 0 || n > 128 || p.operations[0].pc != p.entry {
            return None;
        }
        // Straight register loops already have a smaller compiler. Leave linear
        // fragments, stores, callback effects and non-header cycles unchanged.
        let mut join_branch = false;
        let mut back = false;
        let mut deg = vec![0usize; n];
        for o in &p.operations {
            if !pure_or_guarded(o.rule.instruction) {
                return None;
            }
            let (out, c) = edges(o);
            if c == 2
                && matches!((out[0],out[1]),(Target::Inside(a),Target::Inside(b)) if a!=0 && b!=0 && a!=b)
            {
                join_branch = true;
            }
            for t in &out[..c] {
                if let Target::Inside(j) = *t {
                    if j == 0 {
                        back = true;
                    } else {
                        *deg.get_mut(j as usize)? += 1;
                    }
                }
            }
        }
        if !back || !join_branch || deg[1..].contains(&0) {
            return None;
        }
        let mut q = VecDeque::from([0]);
        let mut order = Vec::with_capacity(n);
        while let Some(i) = q.pop_front() {
            order.push(i);
            let (out, c) = edges(&p.operations[i]);
            for t in &out[..c] {
                if let Target::Inside(j) = *t {
                    if j > 0 {
                        let d = &mut deg[j as usize];
                        *d -= 1;
                        if *d == 0 {
                            q.push_back(j as usize);
                        }
                    }
                }
            }
        }
        if order.len() != n {
            return None;
        }
        let mut rank = vec![0; n];
        let mut longest = vec![0; n];
        for (idx, &i) in order.iter().enumerate().rev() {
            rank[i] = idx;
            let (out, c) = edges(&p.operations[i]);
            longest[i] = 1 + out[..c]
                .iter()
                .map(|&t| Self::potential(&longest, t))
                .max()?;
        }
        Some(Self {
            order,
            rank,
            longest,
        })
    }
    fn potential(p: &[i32], t: Target) -> i32 {
        match t {
            Target::Inside(w) if w != 0 => p[w as usize],
            _ => 0,
        }
    }
    // At instruction v, *architectural* remaining = LEFT + longest[v].
    // A guard refusal refunds the whole unsettled suffix. A successful edge
    // refunds only the skipped distance. The header return is an END of this
    // lap (potential 0); the next lap buys a fresh longest path.
    fn adjust(b: &mut Bytes, d: i32) {
        if d != 0 {
            b.local(LEFT);
            b.i32(d);
            b.op(0x6a);
            b.set(LEFT);
        }
    }
    fn edge(&self, b: &mut Bytes, p: &Plan, i: usize, k: usize, t: Target, inside: u32) {
        let labels = (self.order.len() - 1 - k) as u32;
        Self::adjust(b, self.longest[i] - 1 - Self::potential(&self.longest, t));
        match t {
            Target::Inside(0) => {
                b.local(START);
                b.set(PC);
                b.op(0x0c);
                b.u(u64::from(labels + inside));
            }
            Target::Inside(w) => {
                let dist = self.rank[w as usize] - k - 1;
                if dist != 0 {
                    b.op(0x0c);
                    b.u(dist as u64 + u64::from(inside));
                }
            }
            Target::Outside(e) => {
                b.location(e.pc, p.entry);
                b.set(PC);
                b.op(0x0c);
                b.u(u64::from(labels + inside + 2));
            }
        }
    }
    /// The caller encloses this and the unchanged short-grant compiler in a
    /// shared exit. No new public function, import, frame or instance is needed.
    pub(super) fn fast(&self, b: &mut Bytes, p: &Plan, scoped: Option<usize>, cursor: bool) {
        b.op(0x02);
        b.byte(0x40); // br to short-grant fallback
        if cursor {
            // An interior continuation has not bought a full header lap.
            b.local(INDEX);
            b.op(0x0d);
            b.u(0);
        }
        // Honor the same observation boundary even when tracing is requested.
        b.local(FLAGS);
        b.i64(1 << 8);
        b.op(0x83);
        b.op(0x50);
        b.op(0x45);
        b.op(0x0d);
        b.u(0);
        b.op(0x03);
        b.byte(0x40);
        b.local(LEFT);
        b.i32(self.longest[0]);
        b.op(0x49);
        b.op(0x0d);
        b.u(1);
        Self::adjust(b, -self.longest[0]);
        for _ in 1..self.order.len() {
            b.op(0x02);
            b.byte(0x40);
        }
        for (k, &i) in self.order.iter().enumerate() {
            if k > 0 {
                b.op(0x0b);
            }
            let o = &p.operations[i];
            let labels = (self.order.len() - 1 - k) as u32;
            if let Some((a, w)) = memory_operand(o.rule.instruction) {
                guarded_operand(
                    b,
                    a,
                    w,
                    o.pc.wrapping_add(o.rule.length as u64),
                    p.entry,
                    scoped==Some(i),
                    |b| {
                        Self::adjust(b, self.longest[i]);
                        b.location(o.pc, p.entry);
                        b.set(PC);
                        b.op(0x0c);
                        b.u(u64::from(labels + 3 + u32::from(scoped==Some(i)))); // crossing guard if, loop, fallback, exit
                    },
                );
            }
            // There is no budget cut, fault, or observable read between this
            // comparison and either proved overwrite. Keep the ordinary
            // emitter everywhere else, including the short-grant path.
            if let (Some(lanes), Instruction::Alu(op, width, dst, src)) =
                (fast_compare_lanes(p, o), o.rule.instruction)
            {
                arithmetic(b, op, width, dst, src, lanes);
            } else {
                emit_pure(b, o, p.entry);
            }
            b.location(o.pc, p.entry);
            b.set(LAST);
            if let Instruction::Branch(cc, _) = o.rule.instruction {
                condition(b, cc);
                b.op(0x04);
                b.byte(0x40);
                self.edge(b, p, i, k, o.taken, 1);
                b.op(0x05);
                self.edge(b, p, i, k, o.fallthrough, 1);
                b.op(0x0b);
            } else {
                self.edge(b, p, i, k, o.taken, 0);
            }
        }
        b.op(0x0b);
        b.op(0x0b);
    }
}


#[cfg(test)]
#[path = "../../test/unit/tier/direct_dag_compare_status.rs"]
mod compare_status_tests;
