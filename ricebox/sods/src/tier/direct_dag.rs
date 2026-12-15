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
    incoming_flags: Vec<u64>,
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

// Full laps have no budget cut between internal operations. Work backwards
// from each possible observation, including a failed read before its ALU.
fn flags_before(instruction: Instruction, live: u64) -> u64 {
    if memory_operand(instruction).is_some() {
        return ARITHMETIC;
    }
    match instruction {
        Instruction::Branch(cc, _) => live | condition_lanes(cc),
        Instruction::Carry(_) => live & !CF,
        Instruction::Alu(Alu::Inc | Alu::Dec, ..) => live & CF,
        Instruction::Alu(Alu::Adc | Alu::Sbb, ..) => CF,
        Instruction::Alu(..) => 0,
        _ => live,
    }
}

fn flags_after(incoming: &[u64], op: &Operation) -> u64 {
    let (out, n) = edges(op);
    out[..n].iter().fold(0, |live, edge| {
        live | match *edge {
            Target::Inside(i) if i != 0 => incoming[i as usize],
            _ => ARITHMETIC,
        }
    })
}

fn needs_last(plan: &Plan, op: &Operation) -> bool {
    let (out, n) = edges(op);
    out[..n].iter().any(|&edge| {
        same_lap(plan, edge).is_none_or(|next| memory_operand(next.rule.instruction).is_some())
    })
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
        let mut side_exit = false;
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
            if c == 2 && matches!((out[0], out[1]),
                (Target::Inside(i), Target::Outside(_)) |
                (Target::Outside(_), Target::Inside(i)) if i != 0)
            {
                side_exit = true;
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
        if !back || deg[1..].contains(&0) {
            return None;
        }
        // A branch that leaves the plan can terminate any lap. Its internal
        // edge needs the same precharge/refund as one arm of a diamond.
        if !join_branch && !(side_exit && p.operations.iter().all(|o| register_only(o.rule.instruction))) {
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
        let mut incoming_flags = vec![0; n];
        for (idx, &i) in order.iter().enumerate().rev() {
            rank[i] = idx;
            let op = &p.operations[i];
            incoming_flags[i] = flags_before(op.rule.instruction, flags_after(&incoming_flags, op));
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
            incoming_flags,
        })
    }
    // A JZ/JNZ with one exit has a unique continuing arm. Its cost is the
    // maximum by construction, so bypassing the branch needs no refund.
    fn continuation(&self, branch: &Operation, writes: u64) -> Option<(usize, bool)> {
        let Instruction::Branch(cc @ (4 | 5), _) = branch.rule.instruction else {
            return None;
        };
        let (target, on_zero) = match (branch.taken, branch.fallthrough) {
            (Target::Inside(i), Target::Outside(_)) => (i as usize, cc == 4),
            (Target::Outside(_), Target::Inside(i)) => (i as usize, cc == 5),
            _ => return None,
        };
        (self.incoming_flags[target] & writes == 0).then_some((target, on_zero))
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
            if let Instruction::Alu(op, width, dst, src) = o.rule.instruction {
                let writes = if matches!(op, Alu::Inc | Alu::Dec) {
                    ARITHMETIC & !CF
                } else {
                    ARITHMETIC
                };
                let live = flags_after(&self.incoming_flags, o) & writes;
                // Use the actual producer result before expanding flags. A
                // header re-entry must also afford another complete lap.
                if let Some(branch) = same_lap(p, o.taken)
                    && let Some((target, on_zero)) = self.continuation(branch, writes)
                {
                    arithmetic(b, op, width, dst, src, 0);
                    b.local(RESULT);
                    b.op(0x50); // i64.eqz
                    if !on_zero {
                        b.op(0x45);
                    }
                    let depth = if target == 0 {
                        b.local(LEFT);
                        b.i32(self.longest[0]);
                        b.op(0x4f); // i32.ge_u
                        b.op(0x71);
                        labels
                    } else {
                        (self.rank[target] - k - 1) as u32
                    };
                    b.op(0x0d);
                    b.u(depth.into());
                    publish_arithmetic(b, op, width, live);
                } else {
                    arithmetic(b, op, width, dst, src, live);
                }
            } else {
                emit_pure(b, o, p.entry);
            }
            if needs_last(p, o) {
                b.location(o.pc, p.entry);
                b.set(LAST);
            }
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
