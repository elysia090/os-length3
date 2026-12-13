//! Coalesce only complete register laps at a taken JNZ. Keep the original
//! entry and outgoing edges for every PC, including the interior of a lap.
use super::*;

// Per object, including growth in the body-length prefixes. A packet may
// carry two copies of the bodies; neither requires an extra relocation.
pub(super) const MAX_EXTRA: usize = 4096;

// Keep the bounded body walk off the ordinary edge emitter.
#[inline(never)]
pub(super) fn emit(
    b: &mut Bytes,
    graph: &BTreeMap<u64, RuleRecord>,
    ids: &BTreeMap<u64, u32>,
    head: u64,
    branch: u64,
    branch_rule: &crate::rule::Rule,
    room: &mut usize,
) {
    let mut ops = Vec::new();
    let mut reads = 0;
    let mut writes = 0;
    // A scheduled PC is not enough: each arithmetic operation must also
    // have its own authorized entry and its exact sequential successor.
    let mut pc = head;
    while pc < branch {
        let Some(&r) = graph.get(&pc) else { return };
        let Instruction::Alu(
            Alu::Add | Alu::Sub | Alu::Dec,
            _,
            dst @ Operand::Register(_),
            src @ (Operand::Register(_) | Operand::Immediate(_)),
        ) = r.rule.instruction else { return };
        let [Some(next), None] = successors(pc, r) else { return };
        if !ids.contains_key(&pc)
            || next <= pc
            || next > branch
            || ops.len() + 1 >= register_block::MAX_LENGTH
        {
            return;
        }
        let target = Target::Inside(ops.len() as u32 + 1);
        ops.push(Operation { pc, rule: r.rule, taken: target, fallthrough: target });
        writes |= mask(dst);
        reads |= mask(src);
        pc = next;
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
    let Some(latch) = register_block::DecLatch::for_entry(&ops) else { return };

    // The enclosing JNZ has already consumed one instruction and given
    // the watch policy first refusal. FLAGS still holds the branch input.
    let start = b.0.len();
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

    // A Wasm body length grows by at most four ULEB bytes. No fixups
    // were emitted, so rejecting the suffix restores the exact old edge.
    if let Some(left) = room.checked_sub(b.0.len() - start + 4) {
        *room = left;
    } else {
        b.0.truncate(start);
        *room = 0;
    }
}
