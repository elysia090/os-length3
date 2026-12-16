//! Emit the fixed-workspace matrix kernel. The Verifieder checks its bytes independently.
pub(crate) mod word;

use crate::model::Algebra;

use super::WORD_BYTES;

fn uleb(mut n: usize, out: &mut Vec<u8>) {
    loop {
        let bits = (n & 127) as u8;
        n >>= 7;
        out.push(bits | if n == 0 { 0 } else { 128 });
        if n == 0 {
            return;
        }
    }
}

fn frame(bytes: &[u8], out: &mut Vec<u8>) {
    uleb(bytes.len(), out);
    out.extend_from_slice(bytes);
}

fn section(id: u8, bytes: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    frame(bytes, out);
}

// Coefficients, input, and destination are disjoint regions of one fixed
// page. Static dimensions, rather than the guest rank, bound this kernel.
pub(super) fn kernel(d: usize, algebra: &Algebra) -> Vec<u8> {
    let (product, sum) = match algebra {
        Algebra::Affine => (0x7e, 0x7c), // i64.mul, i64.add
        Algebra::BitLinear => (0x83,0x85), // i64.and, i64.xor
        Algebra::Or => (0x83, 0x84),     // i64.and, i64.or
    };
    let mut body = vec![0]; // no locals
    for r in 0..d {
        body.extend_from_slice(&[0x20, 0, 0x42, 0]); // dst; zero accumulator
        for c in 0..d {
            body.extend_from_slice(&[0x20, 1, 0x29, 3]);
            uleb(WORD_BYTES * c, &mut body);
            body.extend_from_slice(&[0x20, 2, 0x29, 3]);
            uleb(WORD_BYTES * (r * d + c), &mut body);
            body.extend_from_slice(&[product, sum]);
        }
        body.extend_from_slice(&[0x37, 3]);
        uleb(WORD_BYTES * r, &mut body);
    }
    body.push(0x0b);
    let mut code = vec![1];
    frame(&body, &mut code);
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    section(1, &[1, 0x60, 3, 0x7f, 0x7f, 0x7f, 0], &mut out);
    section(3, &[1, 0], &mut out);
    section(5, &[1, 1, 1, 1], &mut out);
    section(7, b"\x02\x06memory\x02\0\x05apply\0\0", &mut out);
    section(10, &code, &mut out);
    out
}
