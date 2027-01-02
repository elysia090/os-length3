//! Packed integer operations use identical lanes in MMX and XMM registers.
use crate::arch::x86::decode::{Shift, VectorOp};

fn lane(bytes: &[u8]) -> u64 {
    let mut buf = [0; 8];
    buf[..bytes.len()].copy_from_slice(bytes);
    u64::from_le_bytes(buf)
}

fn signed(value: u64, bits: u32) -> i64 {
    ((value << (64 - bits)) as i64) >> (64 - bits)
}

pub(crate) fn shift<const N: usize>(kind: Shift, width: u8, input: [u8; N], count: u8) -> [u8; N] {
    let mut out = [0; N];
    let n = usize::from(width);
    if n == 16 {
        let by = usize::from(count).min(N);
        if kind == Shift::Left {
            out[by..].copy_from_slice(&input[..N - by]);
        } else {
            out[..N - by].copy_from_slice(&input[by..]);
        }
    } else {
        let bits = 8 * u32::from(width);
        let count = u32::from(count);
        for (dst, src) in out.chunks_exact_mut(n).zip(input.chunks_exact(n)) {
            let value = lane(src);
            let result = match kind {
                Shift::Arithmetic => (signed(value, bits) >> count.min(bits - 1)) as u64,
                _ if count >= bits => 0,
                Shift::Left => value << count,
                _ => value >> count,
            };
            dst.copy_from_slice(&result.to_le_bytes()[..n]);
        }
    }
    out
}

pub(crate) fn binary<const N: usize>(op: VectorOp, a: [u8; N], b: [u8; N]) -> [u8; N] {
    use VectorOp::*;
    let mut out = [0; N];
    match op {
        MulUnsignedDwords => {
            for (i, dst) in out.chunks_exact_mut(8).enumerate() {
                let low = 8 * i..8 * i + 4;
                dst.copy_from_slice(&(lane(&a[low.clone()]) * lane(&b[low])).to_le_bytes());
            }
        }
        PackUnsignedBytes | PackSignedBytes | PackSignedWords => {
            let n = if matches!(op, PackSignedWords) { 2 } else { 1 };
            let lanes = a.chunks_exact(2 * n).chain(b.chunks_exact(2 * n));
            for (dst, src) in out.chunks_exact_mut(n).zip(lanes) {
                let v = signed(lane(src), 16 * n as u32);
                let value = match op {
                    PackUnsignedBytes => v.clamp(0, 255),
                    PackSignedBytes => v.clamp(-128, 127),
                    _ => v.clamp(-32768, 32767),
                };
                dst.copy_from_slice(&value.to_le_bytes()[..n]);
            }
        }
        UnpackLow(n) | UnpackHigh(n) => {
            let n = usize::from(n);
            let first = if matches!(op, UnpackHigh(_)) { N / 2 } else { 0 };
            for (i, dst) in out.chunks_exact_mut(2 * n).enumerate() {
                let at = first + i * n;
                dst[..n].copy_from_slice(&a[at..at + n]);
                dst[n..].copy_from_slice(&b[at..at + n]);
            }
        }
        Equal(n) | Greater(n) | Add(n) | Sub(n) => {
            let bits = 8 * u32::from(n);
            let n = usize::from(n);
            for (i, dst) in out.chunks_exact_mut(n).enumerate() {
                let at = i * n;
                let x = lane(&a[at..at + n]);
                let y = lane(&b[at..at + n]);
                let value = match op {
                    Equal(_) => u64::from(x == y).wrapping_neg(),
                    Greater(_) => u64::from(signed(x, bits) > signed(y, bits)).wrapping_neg(),
                    Add(_) => x.wrapping_add(y),
                    _ => x.wrapping_sub(y),
                };
                dst.copy_from_slice(&value.to_le_bytes()[..n]);
            }
        }
        Xor | And | AndNot | Or | MinU8 | MaxU8 => {
            for i in 0..N {
                out[i] = match op {
                    Xor => a[i] ^ b[i],
                    And => a[i] & b[i],
                    AndNot => !a[i] & b[i],
                    MinU8 => a[i].min(b[i]),
                    MaxU8 => a[i].max(b[i]),
                    _ => a[i] | b[i],
                };
            }
        }
    }
    out
}
