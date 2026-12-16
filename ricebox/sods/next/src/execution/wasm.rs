//! Lower the admitted (import-free, fixed-layout) Wasm body to the same
//! affine/OR transfer it denotes. No guest instruction or compiler IR
//! is accepted here: term offsets and operators are taken from code bytes.
use crate::model::Algebra;

#[derive(Debug)]
pub(crate) struct Kernel {
    rows: Vec<Output>,
    algebra: Algebra,
}
#[derive(Debug)]
struct Output {
    dst: usize,
    terms: Vec<(usize, usize)>,
}
#[derive(Debug, Clone, Copy)]
pub struct WireError;

type R<'a> = Result<&'a [u8], WireError>;
fn byte(xs: &mut &[u8]) -> Result<u8, WireError> {
    let (&b, rest) = xs.split_first().ok_or(WireError)?;
    *xs = rest;
    Ok(b)
}
fn expect(xs: &mut &[u8], prefix: &[u8]) -> Result<(), WireError> {
    if let Some(rest) = xs.strip_prefix(prefix) {
        *xs = rest;
        Ok(())
    } else {
        Err(WireError)
    }
}
fn u32_leb(xs: &mut &[u8]) -> Result<usize, WireError> {
    let mut out = 0u32;
    for i in 0..5 {
        let b = byte(xs)?;
        if i == 4 && b > 15 { return Err(WireError); }
        out |= u32::from(b & 127) << (7*i);
        if b < 128 { return usize::try_from(out).map_err(|_| WireError); }
    }
    Err(WireError)
}
fn address(x: &mut &[u8], max: usize) -> Result<usize, WireError> {
    let bytes = u32_leb(x)?;
    if bytes % 8 != 0 || bytes/8 >= max { return Err(WireError); }
    Ok(bytes/8)
}
fn code(mut bytes: &[u8]) -> R<'_> {
    expect(&mut bytes, &[0,97,115,109,1,0,0,0])?;
    while !bytes.is_empty() {
        let id = byte(&mut bytes)?;
        let len = u32_leb(&mut bytes)?;
        if len > bytes.len() { return Err(WireError); }
        let (payload, rest) = bytes.split_at(len);
        bytes = rest;
        if id == 10 { return Ok(payload); }
    }
    Err(WireError)
}
impl Kernel {
    pub(crate) fn load(bytes: &[u8], d: usize, algebra: Algebra) -> Result<Self,WireError> {
        let mut section = code(bytes)?;
        if u32_leb(&mut section)? != 1 { return Err(WireError); }
        let count = u32_leb(&mut section)?;
        if count != section.len() { return Err(WireError); }
        let mut body = section;
        expect(&mut body, &[0])?; // one function, no locally declared words
        let ops = match algebra { Algebra::Affine => [0x7e,0x7c], Algebra::Or => [0x83,0x84], Algebra::BitLinear => [0x83,0x85] };
        let mut rows = Vec::with_capacity(d);
        for output in 0..d {
            expect(&mut body, &[0x20,0,0x42,0])?;
            let mut terms = Vec::with_capacity(d);
            for col in 0..d {
                expect(&mut body, &[0x20,1,0x29,3])?;
                let src = address(&mut body,d)?;
                expect(&mut body, &[0x20,2,0x29,3])?;
                let coeff = address(&mut body,d*d)?;
                expect(&mut body,&ops)?;
                if src != col || coeff != output*d+col { return Err(WireError); }
                terms.push((src,coeff));
            }
            expect(&mut body,&[0x37,3])?;
            let dst = address(&mut body,d)?;
            if dst != output { return Err(WireError); }
            rows.push(Output {dst,terms});
        }
        expect(&mut body, &[0x0b])?;
        if !body.is_empty() { return Err(WireError); }
        Ok(Self { rows, algebra })
    }

    pub(crate) fn apply(&self, matrix:&[u64], input:&[u64]) -> Vec<u64> {
        let mut result=vec![0;self.rows.len()];
        let unit_word=self.algebra.identity();
        let word=|i| if i==input.len() { unit_word } else { input[i] };
        // The validated Wasm spans are disjoint. Reading the source and
        // coefficient arrays directly eliminates the Wasm memory copies.
        match self.algebra {
            Algebra::Affine => for Output {dst,terms} in &self.rows {
                result[*dst]=terms.iter().fold(0u64,|a,&(w,c)| a.wrapping_add(word(w).wrapping_mul(matrix[c])));
            },
            Algebra::Or => for Output {dst,terms} in &self.rows {
                result[*dst]=terms.iter().fold(0u64,|a,&(w,c)| a | (word(w)&matrix[c]));
            },
            Algebra::BitLinear => for Output {dst,terms} in &self.rows {
                result[*dst]=terms.iter().fold(0u64,|a,&(w,c)| a ^ (word(w)&matrix[c]));
            },
        }
        let unit=result.pop();
        debug_assert_eq!(unit,Some(unit_word));
        result
    }
}
