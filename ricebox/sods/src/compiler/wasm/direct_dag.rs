//! A single-entry loop scheduled in topological order between header visits.
//! The same edges drive a full grant and an exact cut. A cursor chooses its
//! starting label once; execution thereafter follows direct branches.
use super::*;
use crate::region::Operation;

mod countdown;

pub(super) struct Dag {
    order: Vec<usize>,
    rank: Vec<usize>,
    longest: Vec<i32>,
    incoming_flags: Vec<u64>,
    branch_on_result: Vec<bool>,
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
// A header edge ends the paid lap, so all flags are observable there.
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
        if n == 0 || n > crate::region::REGION_LIMIT || p.operations[0].pc != p.entry {
            return None;
        }
        // An internal branch must either join the lap or leave it early.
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
        // An ALU result is still in RESULT at a sole, immediate JZ/JNZ
        // successor. Other predecessors (including a branch to that Jcc)
        // must see architectural flags instead.
        let mut branch_on_result = vec![false; n];
        for o in &p.operations {
            if matches!(o.rule.instruction, Instruction::Alu(..))
                && let Target::Inside(j) = o.taken
                && deg[j as usize] == 1
            {
                let j = j as usize;
                let branch = &p.operations[j];
                if matches!(branch.rule.instruction, Instruction::Branch(4 | 5, _))
                    && matches!(branch.taken, Target::Inside(a) if a != 0)
                    && matches!(branch.fallthrough, Target::Inside(b) if b != 0)
                {
                    branch_on_result[j] = true;
                }
            }
        }
        let mut order = Vec::with_capacity(n);
        order.push(0usize);
        let mut head = 0;
        while let Some(&i) = order.get(head) {
            head += 1;
            let (out, c) = edges(&p.operations[i]);
            for t in &out[..c] {
                if let Target::Inside(j) = *t {
                    if j > 0 {
                        let d = &mut deg[j as usize];
                        *d -= 1;
                        if *d == 0 {
                            order.push(j as usize);
                        }
                    }
                }
            }
        }
        if order.len() != n {
            return None;
        }
        // Kahn's traversal consumed the input counts. Reuse their storage.
        let mut rank = deg;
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
            branch_on_result,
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
    // A whole traversal prepays its longest path; an observed traversal
    // debits each instruction. Both use the same forward label distances.
    fn edge(&self, b: &mut Bytes, p: &Plan, i: usize, t: Target, whole: bool) {
        let k = self.rank[i];
        let inside = usize::from(matches!(p.operations[i].rule.instruction, Instruction::Branch(..)));
        let labels = self.order.len() - 1 - k + inside;
        if whole {
            Self::adjust(b, self.longest[i] - 1 - Self::potential(&self.longest, t));
        }
        let depth = match t {
            Target::Inside(0) => {
                b.local(START);
                b.set(PC);
                if !whole {
                    b.i32(0);
                    b.set(INDEX);
                }
                labels + usize::from(!whole)
            }
            Target::Inside(w) => self.rank[w as usize] - k - 1 + inside,
            Target::Outside(e) => {
                b.location(e.pc, p.entry);
                b.set(PC);
                labels + 2 + usize::from(whole)
            }
        };
        if depth != 0 || !matches!(t, Target::Inside(j) if j != 0) {
            b.op(0x0c);
            b.u(depth as u64);
        }
    }

    pub(super) fn emit(mut self, b: &mut Bytes, p: &Plan, scoped: Option<usize>, cursor: bool) {
        b.op(0x02);
        b.byte(0x40); // publish
        b.op(0x03);
        b.byte(0x40); // header
        b.op(0x02);
        b.byte(0x40); // cut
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
        let batch = self.countdown(p);
        let final_carry = batch.and_then(|_| self.delay_carry(p));
        b.op(0x03);
        b.byte(0x40);
        b.local(LEFT);
        b.i32(self.longest[0]);
        b.op(0x49);
        b.op(0x0d);
        b.u(1);
        if let Some((counter, width)) = batch {
            self.precharge(b, counter, width);
            b.op(0x03);
            b.byte(0x40); // Every precharged path reaches the same DEC.
        } else {
            Self::adjust(b, -self.longest[0]);
        }
        self.traverse(b, p, scoped, true, batch.is_some(), final_carry);
        b.op(0x0b); // full laps
        b.op(0x0b); // cut

        b.local(LEFT);
        b.op(0x45);
        b.op(0x0d);
        b.u(1); // at a header with no remaining grant
        b.op(0x02);
        b.byte(0x40); // invalid cursor
        self.traverse(b, p, scoped, false, false, None);
        b.op(0x0b);
        b.op(0x00); // only the invalid cursor can reach this trap
        b.op(0x0b); // header
        b.op(0x0b); // publish
    }

    fn traverse(
        &self, b: &mut Bytes, p: &Plan, scoped: Option<usize>, whole: bool,
        counted: bool, final_carry: Option<(Alu, Width)>,
    ) {
        // A counted body opens its JNZ label only after the payload loop.
        // An observed cut can enter at any operation, including the header.
        let n = self.order.len();
        for _ in 0..n - usize::from(whole) - usize::from(counted) {
            b.op(0x02);
            b.byte(0x40);
        }
        if !whole {
            b.local(INDEX);
            b.op(0x0e);
            b.u(n as u64);
            for &label in &self.rank {
                b.u(label as u64);
            }
            b.u(n as u64);
        }
        for (k, &i) in self.order.iter().enumerate() {
            if !whole || k > 0 {
                b.op(0x0b);
            }
            let o = &p.operations[i];
            let labels = (self.order.len() - 1 - k) as u32;
            if counted && labels == 1 {
                b.local(SCRATCH);
                b.i32(1);
                b.op(0x6b);
                b.op(0x22);
                b.u(SCRATCH.into());
                b.op(0x0d);
                b.u(0);
                b.op(0x0b); // Leave the batch and execute its real DEC/JNZ once.
                if let Some((op, width)) = final_carry {
                    publish_arithmetic(b, op, width, CF);
                }
                b.op(0x02);
                b.byte(0x40);
            }
            if !whole && k != 0 {
                b.local(LEFT);
                b.op(0x45);
                b.op(0x04);
                b.byte(0x40);
                b.location(o.pc, p.entry);
                b.set(PC);
                b.op(0x0c);
                b.u(u64::from(labels + 3));
                b.op(0x0b);
            }
            if let Some((a, w)) = memory_operand(o.rule.instruction) {
                guarded_operand(
                    b,
                    a,
                    w,
                    o.pc.wrapping_add(o.rule.length as u64),
                    p.entry,
                    scoped==Some(i),
                    |b| {
                        if whole {
                            Self::adjust(b, self.longest[i]);
                        }
                        b.location(o.pc, p.entry);
                        b.set(PC);
                        b.op(0x0c);
                        b.u(u64::from(labels + 3 + u32::from(whole) + u32::from(scoped == Some(i))));
                    },
                );
            }
            if !whole {
                emit_pure(b, o, p.entry);
                Self::adjust(b, -1);
            } else if let Instruction::Alu(op, width, dst, src) = o.rule.instruction {
                let writes = if matches!(op, Alu::Inc | Alu::Dec) {
                    ARITHMETIC & !CF
                } else {
                    ARITHMETIC
                };
                // Skip only the Jcc's own demand. Either arm can still
                // observe ZF, e.g. before a guarded read, or consume CF.
                let live = match o.taken {
                    Target::Inside(j) if self.branch_on_result[j as usize] =>
                        flags_after(&self.incoming_flags, &p.operations[j as usize]),
                    _ => flags_after(&self.incoming_flags, o),
                } & writes;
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
            if !whole || needs_last(p, o) {
                b.location(o.pc, p.entry);
                b.set(LAST);
            }
            if let Instruction::Branch(cc, _) = o.rule.instruction {
                if whole && self.branch_on_result[i] {
                    b.local(RESULT);
                    b.op(0x50); // i64.eqz
                    if cc == 5 {
                        b.op(0x45);
                    }
                } else {
                    condition(b, cc);
                }
                b.op(0x04);
                b.byte(0x40);
                self.edge(b, p, i, o.taken, whole);
                b.op(0x05);
                self.edge(b, p, i, o.fallthrough, whole);
                b.op(0x0b);
            } else {
                self.edge(b, p, i, o.taken, whole);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../test/unit/compiler/wasm/direct_dag_compare_status.rs"]
mod compare_status_tests;
