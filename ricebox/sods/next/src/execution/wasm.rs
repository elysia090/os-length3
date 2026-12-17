//! Lower the admitted (import-free, fixed-layout) Wasm body to the same
//! affine/OR transfer it denotes. No guest instruction or compiler IR
//! is accepted here: term offsets and operators are taken from code bytes.
use crate::model::Algebra;
pub(crate) mod word;

#[derive(Debug)]
pub(crate) struct Kernel {
    dimension: usize,
    algebra: Algebra,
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
        for output in 0..d {
            expect(&mut body, &[0x20,0,0x42,0])?;
            for col in 0..d {
                expect(&mut body, &[0x20,1,0x29,3])?;
                let src = address(&mut body,d)?;
                expect(&mut body, &[0x20,2,0x29,3])?;
                let coeff = address(&mut body,d*d)?;
                expect(&mut body,&ops)?;
                if src != col || coeff != output*d+col { return Err(WireError); }
            }
            expect(&mut body,&[0x37,3])?;
            let dst = address(&mut body,d)?;
            if dst != output { return Err(WireError); }
        }
        expect(&mut body, &[0x0b])?;
        if !body.is_empty() { return Err(WireError); }
        Ok(Self { dimension:d, algebra })
    }

    pub(crate) fn apply(&self, matrix:&[u64], input:&[u64]) -> Vec<u64> {
        let d=self.dimension;
        debug_assert_eq!(input.len()+1,d);
        debug_assert_eq!(matrix.len(),d*d);
        let mut result=Vec::with_capacity(d-1);
        // The admitted offsets are exactly output d×d row order and
        // source column order, so there is no index list to retain.
        // The constant input is the algebra's unit. Its term can seed
        // the reduction, and the proven homogeneous output is internal.
        let payload=matrix[..d*(d-1)].chunks_exact(d);
        match self.algebra {
            Algebra::Affine => for row in payload {
                result.push(input.iter().zip(row).fold(row[d-1],|a,(&w,&c)| a.wrapping_add(w.wrapping_mul(c))));
            },
            Algebra::Or => for row in payload {
                result.push(input.iter().zip(row).fold(row[d-1],|a,(&w,&c)| a | (w&c)));
            },
            Algebra::BitLinear => for row in payload {
                result.push(input.iter().zip(row).fold(row[d-1],|a,(&w,&c)| a ^ (w&c)));
            },
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compiler::compile,model::{Cell,Phase,Source}};

    #[test]
    fn implicit_layout_matches_full_checked_row_reductions() {
        let mut state=0x9e3779b97f4a7c15u64;
        let mut next=|| {
            state^=state<<13; state^=state>>7; state^=state<<17; state
        };
        for algebra in [Algebra::Affine,Algebra::Or,Algebra::BitLinear] {
            let unit=algebra.identity();
            for d in [2,12,29] {
                let matrix=(0..d*d).map(|i|if i/d==i%d {unit} else {0}).collect();
                let source=Source{words:d-1,algebra,
                    phases:vec![Phase{next:Some(0),cells:vec![Cell::Transfer{matrix}]}]};
                let artifact=compile(&source).unwrap();
                let kernel=Kernel::load(&artifact.kernel,d,algebra).unwrap();
                for _ in 0..32 {
                    let mut matrix=(0..d*(d-1)).map(|_|next()).collect::<Vec<_>>();
                    matrix.resize(d*d,0);
                    matrix[d*d-1]=unit;
                    let input=(0..d-1).map(|_|next()).collect::<Vec<_>>();
                    let mut reference=matrix.chunks_exact(d).map(|row|{
                        row.iter().zip(input.iter().copied().chain([unit])).fold(0u64,|a,(&c,x)|{
                            match algebra {
                                Algebra::Affine=>a.wrapping_add(x.wrapping_mul(c)),
                                Algebra::Or=>a|(x&c),
                                Algebra::BitLinear=>a^(x&c),
                            }
                        })
                    }).collect::<Vec<_>>();
                    assert_eq!(reference.pop(),Some(unit));
                    assert_eq!(kernel.apply(&matrix,&input),reference);
                }
            }
        }
    }
}
