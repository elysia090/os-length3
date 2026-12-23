//! Coalesce only complete register laps at a taken JNZ. Keep the original
//! entry and outgoing edges for every PC, including the interior of a lap.
use super::*;

const COST: i32 = 3; // Immediate producer, DEC, JNZ.

// A taken JNZ already authenticates head and branch. Certify both actual
// fallthrough successors by their own decoded lengths and owner slots.
fn constant_step(
    graph: &BTreeMap<u64, RuleRecord>,
    ids: &BTreeMap<u64, u32>,
    head: u64,
    branch: u64,
) -> Option<(u32, u32, Width, u64)> {
    let producer = graph.get(&head)?.rule;
    let Instruction::Alu(
        op @ (Alu::Add | Alu::Sub),
        Width::Qword,
        Operand::Register(dst),
        Operand::Immediate(step),
    ) = producer.instruction else { return None };
    let pc = head.checked_add(u64::from(producer.length))?;
    let dec = graph.get(&pc)?.rule;
    let Instruction::Alu(
        Alu::Dec,
        width @ (Width::Qword | Width::Dword),
        Operand::Register(counter),
        Operand::Immediate(1),
    ) = dec.instruction else { return None };
    if !ids.contains_key(&pc)
        || pc.checked_add(u64::from(dec.length))? != branch
        || counter.index == dst.index
        || dst.high || counter.high
        || counter.index >= 16 || dst.index >= 16
    {
        return None;
    }
    let delta = if op == Alu::Sub { step.wrapping_neg() } else { step };
    Some((
        REGS + u32::from(dst.index),
        REGS + u32::from(counter.index),
        width,
        delta,
    ))
}

#[derive(Default)]
pub(super) struct Bodies {
    chain_ends: BTreeMap<u64, u64>,
    chain: Vec<Operation>,
    steps: Vec<u32>,
    private: u32,
    code: Bytes,
}

impl Bodies {
    pub(super) fn append(self, code: &mut Bytes) -> u32 {
        code.0.extend_from_slice(&self.code.0);
        self.private
    }

    // All sites with the same accumulator and counter share the entire
    // bulk update. It is a private direct Wasm callee, never a table slot.
    fn step_body(&mut self, starts: u32, dst: u32, counter: u32, width: Width) -> u32 {
        // The ISA has sixteen GPRs and two legal counter widths.
        // Relative function zero is the read import, never a candidate.
        const GPRS: u32 = FLAGS - REGS;
        let key = ((dst - REGS) * GPRS + counter - REGS) * 2 + u32::from(width == Width::Dword);
        if self.steps.is_empty() {
            self.steps.resize((GPRS * GPRS * 2) as usize, 0);
        }
        let slot = &mut self.steps[key as usize];
        if *slot != 0 { return *slot; }
        self.private += 1;
        let id = starts + self.private;
        *slot = id;
        self.define_step(dst, counter, width);
        id
    }

    #[inline(never)]
    fn define_step(&mut self, dst: u32, counter: u32, width: Width) {
        let mut body = Bytes::default();
        let b = &mut body;
        prologue(b);
        b.load(136);
        b.i64(1 << 8);
        b.op(0x83);
        b.op(0x50);
        b.op(0x45);
        b.op(0x04); // TF: return without coalescing.
        b.byte(0x40);
        b.local(1);
        b.op(0x0f);
        b.op(0x0b);
        load_registers(b, (1 << (dst - REGS)) | (1 << (counter - REGS)));
        b.local(1);
        b.set(LEFT);
        let trips = countdown_trips(b, counter, width, COST);
        b.local(trips);
        b.i64(1);
        b.op(0x7d);
        b.set(trips);
        b.local(CPU);
        b.local(dst);
        b.local(trips);
        b.0.extend_from_slice(&[0x20, 0, 0x29, 3, 8]); // Frame.scratch
        b.op(0x7e);
        b.op(0x7c);
        store(b, (dst - REGS) * 8);
        b.local(CPU);
        b.local(counter);
        b.local(trips);
        b.op(0x7d);
        if width == Width::Dword {
            b.op(0xa7);
            b.op(0xad);
        }
        store(b, (counter - REGS) * 8);
        b.local(LEFT);
        b.local(trips);
        b.op(0xa7);
        b.i32(COST);
        b.op(0x6c);
        b.op(0x6b);
        b.op(0x0b);
        self.code.u(body.0.len() as u64);
        self.code.0.extend_from_slice(&body.0);
    }

    // Every step has a single forward successor, so it can reach only
    // one terminal JNZ. That JNZ has one taken header. The emitted bodies are
    // therefore disjoint in the admitted start set, even with interior entries.
    // At most two copies of each payload are needed (bulk and final lap).
    #[inline(never)]
    pub(super) fn emit(
        &mut self,
        b: &mut Bytes,
        graph: &BTreeMap<u64, RuleRecord>,
        ids: &BTreeMap<u64, u32>,
        head: u64,
        branch: u64,
        branch_rule: &crate::execution::instruction_rules::Rule,
        fixes: Option<&mut Vec<u32>>,
    ) {
        if let Some((dst, counter, width, delta)) = constant_step(graph, ids, head, branch) {
            // One complete final lap always runs at the original labels.
            b.local(1);
            b.i32(2 * COST);
            b.op(0x4f);
            b.op(0x04);
            b.byte(0x40);
            // Frame scratch is private to this straight-line, read-free call.
            // The producer, DEC and branch on the final lap execute at the
            // original direct labels, retaining exact flags and cut semantics.
            b.local(0);
            b.0.extend_from_slice(&[0x20, 0, 0x29, 3, 8]); // preserve scratch
            b.local(0);
            b.i64(delta);
            store(b, 8);
            b.local(0);
            b.local(1);
            b.op(0x10);
            if let Some(fixes) = fixes { fixes.push(b.0.len() as u32); }
            let id = self.step_body(ids.len() as u32, dst, counter, width);
            b.0.extend_from_slice(&index(id));
            b.set(1);
            store(b, 8);
            b.op(0x0b);
            return;
        }
        self.emit_chain(b, graph, ids, head, branch, branch_rule);
    }

    #[inline(never)]
    fn emit_chain(
        &mut self,
        b: &mut Bytes,
        graph: &BTreeMap<u64, RuleRecord>,
        ids: &BTreeMap<u64, u32>,
        head: u64,
        branch: u64,
        branch_rule: &crate::execution::instruction_rules::Rule,
    ) {
        let ops = &mut self.chain;
        ops.clear();
        let mut reads = 0;
        let mut writes = 0;
        // A scheduled PC is not enough: each step must also have its
        // own authorized entry and its exact, strictly forward successor.
        let mut pc = head;
        while pc != branch {
            if let Some(&end) = self.chain_ends.get(&pc) && end != branch {
                pc = end;
                break;
            }
            let Some(&r) = graph.get(&pc) else { break };
            match r.rule.instruction {
                Instruction::Alu(
                    Alu::Add | Alu::Sub | Alu::Dec,
                    _,
                    dst @ Operand::Register(_),
                    src @ (Operand::Register(_) | Operand::Immediate(_)),
                ) => {
                    writes |= mask(dst);
                    reads |= mask(src);
                }
                step if register_block::preserves_registers_and_flags(step) => {}
                _ => break,
            }
            let [Some(next), None] = successors(pc, r) else { break };
            if !ids.contains_key(&pc) || next <= pc {
                break;
            }
            let target = Target::Inside(ops.len() as u32 + 1);
            ops.push(Operation { pc, rule: r.rule, taken: target, fallthrough: target });
            pc = next;
        }
        if pc != branch {
            // Many unrelated branches may target the same prefix or suffix.
            // Record its actual end, not a blanket rejection: another JNZ
            // (including one beyond an overlapping decode) may be that end.
            for op in ops {
                self.chain_ends.insert(op.pc, pc);
            }
            return;
        }
        // The enclosing branch is already admitted. Its fallthrough leaves
        // this local loop, not necessarily the enclosing static object.
        let next = branch.wrapping_add(u64::from(branch_rule.length));
        ops.push(Operation {
            pc: branch,
            rule: *branch_rule,
            taken: Target::Inside(0),
            fallthrough: Target::Outside(Exit { pc: next, kind: ExitKind::Cold }),
        });
        let Some(latch) = register_block::DecLatch::for_entry(ops) else { return };

        // The enclosing JNZ has already consumed one instruction and given
        // the watch policy first refusal. FLAGS still holds the branch input.
        emit_lap(b, latch, reads, writes);
    }
}

#[inline(never)]
fn emit_lap(b: &mut Bytes, latch: register_block::DecLatch<'_>, reads: u32, mut writes: u32) {
    latch.eligible(b, 1);
    b.op(0x04);
    b.byte(0x40);
    load_registers(b, reads | writes);
    b.local(1);
    b.set(LEFT);
    latch.laps(b);
    latch.publish(b);
    while writes != 0 {
        let r = writes.trailing_zeros();
        b.local(CPU);
        b.local(REGS + r);
        store(b, 8 * r);
        writes &= writes - 1;
    }
    b.local(CPU);
    b.local(FLAGS);
    store(b, 136);
    b.local(LEFT);
    b.set(1);
    // Terminal DEC: leave the enclosing JNZ and take the original fallthrough.
    // Otherwise the original header handles even an empty remaining grant.
    condition(b, 4);
    b.op(0x0d);
    b.u(1);
    b.op(0x0b);
}
