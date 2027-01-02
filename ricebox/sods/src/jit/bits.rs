//! Local integer operations. Inputs are captured before either output is
//! written, including aliases of CL and high-byte destinations.
use super::*;
use crate::arch::x86::decode::{BitOp, Shift};

/// Truncating signed product. Below 64 bits the full product fits in one
/// word. For 64 bits a wrapped result cannot divide back to the original
/// operand. Exclude both trapping divisors before using Wasm div_s.
pub(super) fn multiply(b: &mut Bytes, w: Width, r: Register, lhs: Operand, rhs: Operand, live: u64) {
    use crate::ir::PRODUCT_FLAGS;
    if live & PRODUCT_FLAGS == 0 {
        b.value(lhs, w);
        b.value(rhs, w);
        b.op(0x7e);
        b.write(r, w);
        return;
    }
    for (src, slot) in [(lhs, A), (rhs, B)] {
        b.value(src, w);
        b.sign_extend(w);
        b.set(slot);
    }
    b.local(A);
    b.local(B);
    b.op(0x7e);
    b.set(RESULT);
    b.local(FLAGS);
    b.i64(!PRODUCT_FLAGS);
    b.op(0x83);
    if w == Width::Qword {
        b.local(B);
        b.i64(1);
        b.op(0x7c);
        b.i64(1);
        b.op(0x58); // unsigned B + 1 <= 1 iff B is -1 or 0
        b.op(0x04);
        b.byte(0x7f);
        b.local(RESULT);
        b.i64(i64::MIN as u64);
        b.op(0x51); // only MIN * -1 can wrap here
        b.op(0x05);
        b.local(RESULT);
        b.local(B);
        b.op(0x7f); // div_s
        b.local(A);
        b.op(0x52);
        b.op(0x0b);
    } else {
        b.local(RESULT);
        b.sign_extend(w);
        b.local(RESULT);
        b.op(0x52);
    }
    b.op(0xad);
    b.i64(PRODUCT_FLAGS);
    b.op(0x7e);
    b.op(0x84);
    b.set(FLAGS);
    b.local(RESULT);
    b.write(r, w);
}

/// The status of a shift by a nonzero count from its operand in A, the
/// count in B and the result: nothing before the shift enters it.
pub(super) fn publish_shift(b: &mut Bytes, op: Shift, w: Width, live: u64) {
    if live == 0 { return; }
    let top = u64::from(w.bits() - 1);
    publish_arithmetic(b, Alu::Test, w, live);
    if live & (CF | OF) == 0 || op == Shift::Arithmetic && live & CF == 0 { return; }
    b.local(FLAGS);
    // The last bit shifted out, including sign fill past a narrow lane.
    b.flag(live & CF, |b| {
        b.local(A);
        b.local(B);
        b.i64(1);
        b.op(0x7d);
        b.op(match op { Shift::Left => 0x86, Shift::Right => 0x88, _ => 0x87 });
        if op == Shift::Left {
            b.i64(top);
            b.op(0x88);
        }
        b.i64(1);
        b.op(0x83);
    });
    if op != Shift::Arithmetic {
        b.flag(live & OF, |b| {
            b.local(A);
            if op == Shift::Left {
                b.local(A);
                b.i64(1);
                b.op(0x86);
                b.op(0x85);
            }
            b.i64(top);
            b.op(0x88);
            b.i64(1);
            b.op(0x83);
            b.i64(11);
            b.op(0x86);
        });
    }
    b.set(FLAGS);
}

/// Shift a register by a nonzero constant and leave operand, count and
/// result for `publish_shift`.
pub(super) fn shift_result(b: &mut Bytes, op: Shift, w: Width, r: Register, n: u8) {
    b.value(Operand::Register(r), w);
    if op == Shift::Arithmetic { b.sign_extend(w); }
    b.op(0x22);
    b.u(A.into());
    b.i64(n.into());
    b.op(0x22);
    b.u(B.into());
    b.op(match op { Shift::Left => 0x86, Shift::Right => 0x88, _ => 0x87 });
    b.mask(w);
    b.set(RESULT);
    b.local(RESULT);
    b.write(r, w);
}

/// Keep the low-width result in RESULT. Count and value are i64. A shift
/// by zero still performs the ordinary destination write (including the
/// dword zero extension), but leaves all status bits untouched.
pub(super) fn shift(
    b: &mut Bytes, op: Shift, w: Width, dst: Operand, count: Operand, fill: Option<Register>, live: u64,
) {
    use Shift::*;
    let mask = if w == Width::Qword { 63 } else { 31 };
    let top = u64::from(w.bits() - 1);
    // Without a flag consumer the host shift already handles count zero.
    if fill.is_none() && live == 0 && matches!(op, Left | Right | Arithmetic)
        && let Operand::Register(r) = dst
    {
        b.value(Operand::Register(r), w);
        if op == Arithmetic { b.sign_extend(w); }
        b.value(count, Width::Byte);
        if w != Width::Qword { b.i64(mask); b.op(0x83); }
        b.op(match op { Left => 0x86, Right => 0x88, _ => 0x87 });
        b.write(r, w);
        return;
    }
    b.value(dst, w);
    b.set(A);
    b.value(count, Width::Byte);
    b.i64(mask);
    b.op(0x83);
    b.set(B);
    b.local(B);
    b.op(0x50); // eqz
    b.op(0x04);
    b.byte(0x40);
    b.local(A);
    b.set(RESULT);
    b.op(0x05);

    b.local(A);
    match op {
        RotateLeft | RotateRight => {
            // Rotating periodically repeated lanes rotates each lane.
            if w != Width::Qword {
                b.i64(u64::MAX / w.mask());
                b.op(0x7e);
            }
            b.local(B);
            b.op(if op == RotateLeft { 0x89 } else { 0x8a });
            b.mask(w);
            b.set(RESULT);
        }
        Left | Right | Arithmetic => {
            if op == Arithmetic {
                b.sign_extend(w);
                b.op(0x22);
                b.u(A.into());
            }
            let opcode = match op { Left => 0x86, Right => 0x88, _ => 0x87 };
            b.local(B);
            b.op(opcode);
            // SHLD/SHRD fill the vacated bits from the other register.
            // The zero-count arm above also avoids a full-width shift.
            if let Some(src) = fill {
                b.value(Operand::Register(src), w);
                b.i64(u64::from(w.bits()));
                b.local(B);
                b.op(0x7d);
                b.op(if op == Left { 0x88 } else { 0x86 });
                b.op(0x84);
            }
            b.mask(w);
            b.set(RESULT);
        }
    }
    if live != 0 && fill.is_none() && matches!(op, Left | Right | Arithmetic) {
        publish_shift(b, op, w, live);
    } else if live != 0 {
        match op {
            RotateLeft | RotateRight => {
                b.local(RESULT);
                if op == RotateRight {
                    b.i64(top);
                    b.op(0x88);
                }
            }
            Left | Right | Arithmetic => {
                publish_arithmetic(b, Alu::Test, w, PF | SF | ZF);
                // Last bit shifted out, including sign fill past a narrow lane.
                b.local(A);
                b.local(B);
                b.i64(1);
                b.op(0x7d);
                b.op(match op { Left => 0x86, Right => 0x88, _ => 0x87 });
                if op == Left {
                    b.i64(top);
                    b.op(0x88);
                }
            }
        }
        b.i64(1);
        b.op(0x83);
        b.set(CARRY);
        set_flag(b, CF, CARRY);
        // Only count one defines OF. Every other count preserves the old bit.
        b.local(B);
        b.i64(1);
        b.op(0x51);
        b.op(0x04);
        b.byte(0x40);
        b.local(FLAGS);
        b.i64(!OF);
        b.op(0x83);
        if op != Arithmetic {
            b.local(if op == Right { A } else { RESULT });
            if op == Right && fill.is_some() {
                b.local(RESULT);
                b.op(0x85); // SHRD observes a change of sign.
            }
            b.i64(top);
            b.op(0x88);
            if op == RotateRight {
                b.local(RESULT);
                b.i64(top - 1);
                b.op(0x88);
                b.op(0x85);
                b.i64(1);
                b.op(0x83);
            } else if op != Right {
                b.local(CARRY);
                b.op(0x85);
            }
            b.i64(11);
            b.op(0x86);
            b.op(0x84);
        }
        b.set(FLAGS);
        b.op(0x0b);
    }
    b.op(0x0b);
    if let Operand::Register(r) = dst {
        b.local(RESULT);
        b.write(r, w);
    }
}

fn set_flag(b: &mut Bytes, mask: u64, value: u32) {
    b.local(FLAGS);
    b.i64(!mask);
    b.op(0x83);
    b.local(value);
    b.op(0x84);
    b.set(FLAGS);
}

pub(super) fn test(b: &mut Bytes, op: BitOp, w: Width, dst: Operand, src: Operand) {
    b.value(dst, w);
    b.set(A);
    b.i64(1);
    b.value(src, w);
    b.i64(u64::from(w.bits() - 1));
    b.op(0x83);
    b.op(0x86);
    b.set(B);
    b.local(A);
    b.local(B);
    b.op(0x83);
    b.op(0x50);
    b.op(0x45);
    b.op(0xad);
    b.set(CARRY);
    set_flag(b, CF, CARRY);
    if op != BitOp::Test {
        b.local(A);
        b.local(B);
        match op {
            BitOp::Set => b.op(0x84),
            BitOp::Reset => { b.i64(u64::MAX); b.op(0x85); b.op(0x83); }
            BitOp::Complement => b.op(0x85),
            BitOp::Test => unreachable!(),
        }
        match dst {
            Operand::Register(r) => b.write(r, w),
            Operand::Memory(_) => b.set(RESULT),
            Operand::Immediate(_) => unreachable!(),
        }
    }
}

/// BSF and BSR keep the selected lane when the source is zero. POPCNT
/// writes zero and clears the other arithmetic flags.
pub(super) fn scan(b: &mut Bytes, reverse: Option<bool>, w: Width, r: Register, src: Operand) {
    b.value(src, w);
    b.set(A);
    b.local(A);
    b.op(0x50);
    b.op(0xad);
    b.i64(6);
    b.op(0x86);
    b.set(B);
    set_flag(b, if reverse.is_some() { ZF } else { ARITHMETIC }, B);
    if let Some(back) = reverse {
        b.value(Operand::Register(r), w);
        if back { b.i64(63); }
        b.local(A);
        b.op(if back { 0x79 } else { 0x7a });
        if back { b.op(0x7d); }
        b.local(A);
        b.op(0x50);
        b.op(0x1b);
    } else {
        b.local(A);
        b.op(0x7b);
    }
    b.write(r, w);
}
