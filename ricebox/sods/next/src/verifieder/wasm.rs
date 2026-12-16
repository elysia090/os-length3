//! Check the kernel independently of the compiler and lower it once.
use crate::execution::wasm::Kernel;
use crate::model::Algebra;

use super::{Error, WORD_BYTES};

/// Check the exact byte envelope, not the validity of an arbitrary Wasm.
pub(super) fn check(claim: &[u8], d: usize, algebra: Algebra) -> Result<(Vec<u8>, Kernel), Error> {
    let mut expected = b"\x00asm\x01\x00\x00\x00".to_vec();
    put_section(&mut expected, 1, &[1,0x60,3,0x7f,0x7f,0x7f,0]);
    put_section(&mut expected, 3, &[1,0]);
    put_section(&mut expected, 5, &[1,1,1,1]);
    put_section(&mut expected, 7, b"\x02\x06memory\x02\x00\x05apply\x00\x00");
    let operations: [u8;2] = match algebra {
        Algebra::Affine => [0x7e,0x7c],
        Algebra::Or => [0x83,0x84],
        Algebra::BitLinear => [0x83,0x85],
    };
    let mut instructions = vec![0]; // locals vector length
    for r in 0..d {
        instructions.extend([0x20,0,0x42,0]);
        for c in 0..d {
            instructions.extend([0x20,1,0x29,3]);
            put_unsigned(&mut instructions, WORD_BYTES*c);
            instructions.extend([0x20,2,0x29,3]);
            put_unsigned(&mut instructions, WORD_BYTES*(r*d+c));
            instructions.extend(operations);
        }
        instructions.extend([0x37,3]);
        put_unsigned(&mut instructions, WORD_BYTES*r);
    }
    instructions.push(0x0b);
    let mut code = vec![1];
    put_unsigned(&mut code, instructions.len());
    code.extend(instructions);
    put_section(&mut expected, 10, &code);
    if expected.len() != claim.len() {
        return Err(Error::KernelShape);
    }
    if let Some(i) = expected.iter().zip(claim).position(|(a,b)| a != b) {
        return Err(Error::KernelByte(i));
    }
    let lowered = Kernel::load(&expected, d, algebra).map_err(|_| Error::KernelShape)?;
    Ok((expected, lowered))
}

fn put_unsigned(out: &mut Vec<u8>, mut n: usize) {
    loop {
        let low = (n & 127) as u8;
        n >>= 7;
        out.push(low | if n == 0 { 0 } else { 128 });
        if n == 0 { break; }
    }
}

fn put_section(out: &mut Vec<u8>, id: u8, body: &[u8]) {
    out.push(id);
    put_unsigned(out, body.len());
    out.extend_from_slice(body);
}
