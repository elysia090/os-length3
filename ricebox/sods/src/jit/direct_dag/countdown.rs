//! Prepay complete, unobserved iterations of a register-only DEC/JNZ graph.
use super::*;

impl Dag {
    // Every path must avoid memory and the counter, then reach DEC
    // before the sole JNZ back to the header.
    // No flag may survive the header to its first use in the next lap.
    pub(super) fn countdown(&self, p: &Plan) -> Option<(Register, Width)> {
        let [body @ .., dec, back] = self.order.as_slice() else {
            return None;
        };
        let latch = &p.operations[*dec];
        let branch = &p.operations[*back];
        let Instruction::Alu(
            Alu::Dec,
            width @ (Width::Dword | Width::Qword),
            Operand::Register(counter),
            Operand::Immediate(1),
        ) = latch.rule.instruction else {
            return None;
        };
        if counter.high
            || counter.index >= 16
            || self.incoming_flags[0] != 0
            || !matches!(latch.taken, Target::Inside(i) if i as usize == *back)
            || !matches!(branch.rule.instruction, Instruction::Branch(5, _))
            || !matches!(branch.taken, Target::Inside(0))
            || !matches!(branch.fallthrough, Target::Outside(_))
        {
            return None;
        }
        let independent = |operand| match operand {
            Operand::Register(r) => r.index != counter.index,
            Operand::Immediate(_) => true,
            Operand::Memory(_) => false,
        };
        for &i in body {
            let op = &p.operations[i];
            match op.rule.instruction {
                Instruction::Alu(_, _, dst, src) | Instruction::Mov(_, dst, src)
                    if independent(dst) && independent(src) => {}
                Instruction::Lea(_, r, a) if r.index != counter.index
                    && a.base != Some(counter.index) && a.index != Some(counter.index) => {}
                Instruction::Jump(_) | Instruction::Branch(..)
                | Instruction::Nop | Instruction::Carry(_) => {}
                _ => return None,
            }
            let (out, n) = edges(op);
            for &t in &out[..n] {
                let Target::Inside(j) = t else { return None };
                if j == 0 || j as usize == *back {
                    return None;
                }
            }
        }
        Some((counter, width))
    }

    // A, B, RESULT and CARRY retain the last ALU inputs across jumps.
    // Delay CF until the batch ends only if every live path leaves the
    // same producer shape there. Inputs may differ from arm to arm.
    pub(super) fn delay_carry(&mut self, p: &Plan) -> Option<(Alu, Width)> {
        let [body @ .., dec, _] = self.order.as_slice() else { return None };
        let mut producer = None;
        for &i in body {
            let op = &p.operations[i];
            if flags_after(&self.incoming_flags, op) & CF == 0 {
                continue;
            }
            match op.rule.instruction {
                Instruction::Jump(_) | Instruction::Branch(..) | Instruction::Nop => {}
                Instruction::Alu(alu, width, ..) if !matches!(alu, Alu::Inc | Alu::Dec) => {
                    let shape = (alu, width);
                    if producer.replace(shape).is_some_and(|prev| prev != shape) {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        let shape = producer?;
        // Keep any earlier demands, such as an ADC or a JB on either arm.
        self.incoming_flags[*dec] = 0;
        for &i in body.iter().rev() {
            let op = &p.operations[i];
            let live = flags_after(&self.incoming_flags, op);
            self.incoming_flags[i] = flags_before(op.rule.instruction, live);
        }
        Some(shape)
    }

    // The caller proved that the longest path is affordable. The existing
    // edge refunds account for shorter paths, leaving their exact balance
    // available at the closing JNZ for another batch or an observed prefix.
    pub(super) fn precharge(&self, b: &mut Bytes, counter: Register, width: Width) {
        let cost = self.longest[0];
        let register = REGS + u32::from(counter.index);
        let trips = countdown_trips(b, register, width, cost);
        b.local(trips);
        b.op(0xa7);
        b.set(SCRATCH); // Pure GPR plans do not use the read slot.
        b.local(LEFT);
        b.local(SCRATCH);
        b.i32(cost);
        b.op(0x6c);
        b.op(0x6b);
        b.set(LEFT);

        // Advance to the input of the last DEC. Its original instruction
        // supplies every arithmetic flag except CF, preserved from the arm.
        b.local(register);
        b.local(SCRATCH);
        b.i32(1);
        b.op(0x6b);
        b.op(0xad);
        b.op(0x7d);
        b.write(counter, width);
    }
}
