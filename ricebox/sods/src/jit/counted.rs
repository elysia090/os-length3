//! An inner loop of additions, closed at its latch: the laps left follow
//! from the registers, so all but the last take a few operations on the
//! live locals. The last lap runs as it is, for the flags and for what it
//! computes anew.
use super::{module::{Bytes, LEFT, REGS}};
use crate::{
    arch::x86::decode::{Operand, Width},
    exec::stream::cells::count::{Change, Counted, Sum},
};

/// A sum of multiples of the live registers.
fn sum(b: &mut Bytes, s: Sum) {
    b.i64(s.1);
    for (r, &k) in s.0.iter().enumerate().filter(|(_, k)| **k != 0) {
        b.local(REGS + r as u32);
        if k != 1 {
            b.i64(k);
            b.op(0x7e);
        }
        b.op(0x7c);
    }
}

/// Emit the closed laps. What follows, up to two ends, runs when the
/// credit, or the bound of the form, does not hold them.
pub(super) fn begin(b: &mut Bytes, c: &Counted, laps: u32, held: usize) {
    let scaled = |s: Sum, k: u64| (s.0.map(|t| t.wrapping_mul(k)), s.1.wrapping_mul(k));
    // All laps but the last one.
    sum(b, scaled(c.difference, c.step.wrapping_neg()));
    b.mask(c.width);
    b.op(0x22);
    b.u(laps.into());
    b.i64(2);
    b.0.extend([0x5a, 0x04, 0x40]); // i64.ge_u
    b.local(laps);
    b.i64(c.most());
    b.op(0x54); // i64.lt_u
    if let Some((first, limit, cc)) = c.order {
        let dword = c.width == Width::Dword;
        sum(b, first);
        if dword { b.op(0xa7); }
        match limit {
            Operand::Register(r) => b.local(REGS + u32::from(r.index)),
            Operand::Immediate(v) => b.i64(v),
            Operand::Memory(_) => unreachable!("the limit of a closed loop is a word"),
        }
        if dword { b.op(0xa7); }
        b.op(match (cc, dword) {
            (3, true) => 0x4f,
            (6, true) => 0x4d,
            (13, true) => 0x4e,
            (_, true) => 0x4c,
            (3, false) => 0x5a,
            (6, false) => 0x58,
            (13, false) => 0x59,
            (_, false) => 0x57,
        });
        b.op(0x71);
    }
    b.local(laps);
    b.i64(c.length.into());
    b.op(0x7e);
    b.i64(held as u64);
    b.op(0x7c);
    b.credit();
    b.0.extend([0xad, 0x54, 0x71, 0x04, 0x40]); // the laps and what is held fit the credit
    // A register that gains others needs their words at the start.
    for first in [false, true] {
        for r in 0..16 {
            let Change::Gains(g, simple) = c.change[r] else { continue };
            if simple != first { continue; }
            b.local(REGS + r as u32);
            sum(b, g);
            b.local(laps);
            b.0.extend([0x7e, 0x7c]);
            for z in (0..16).filter(|&z| g.0[z] != 0) {
                let Change::Gains(h, _) = c.change[z] else { continue };
                sum(b, scaled(h, g.0[z]));
                // n (n - 1) / 2: the bound keeps the product whole.
                b.local(laps);
                b.local(laps);
                b.i64(1);
                b.0.extend([0x7d, 0x7e]);
                b.i64(1);
                b.0.extend([0x88, 0x7e, 0x7c]);
            }
            if c.narrow & 1 << r != 0 { b.mask(Width::Dword); }
            b.set(REGS + r as u32);
        }
    }
    b.credit();
    b.local(laps);
    b.op(0xa7);
    b.i32(c.length as i32);
    b.0.extend([0x6c, 0x6b]);
    b.set(LEFT);
    if let Some(batch) = b.1.batch { batch.retain(b, held); }
    b.op(0x05);
}
