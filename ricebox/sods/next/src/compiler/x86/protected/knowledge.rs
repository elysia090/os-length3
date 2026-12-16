//! A Long64 row may observe only the known projection of its inputs.
//! Upper bits absent from the handoff are never given architectural values.

use crate::model::{Algebra, Cell};
use super::{FLAG_SNAPSHOT, Layout, Flags, Meaning, RegisterWrite, Width};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct KnownWord {
    pub low_bits:u8,
    /// Only the lowest low_bits bits are disclosed; the rest are unknown.
    pub value:u64,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct Known([u8;16]);

impl Known {
    pub(crate) fn handoff()->Self {
        let mut bits=[0;16];
        bits[..8].fill(32);
        Self(bits)
    }

    pub(crate) fn read(self,input:&[u64],at:usize)->KnownWord {
        KnownWord {low_bits:self.0[at],value:project_word(input[at],self.0[at])}
    }

    pub(crate) fn written(&mut self,write:RegisterWrite) {
        let bits=written_bits(write.width);
        let at=write.register.index();
        self.0[at]=self.0[at].max(bits);
    }

    pub(super) fn observes(self,cell:&Cell,algebra:Algebra,at:usize,bits:u8)->bool {
        output(cell,at).is_some_and(|row|self.available(row,algebra)>=bits)
    }

    // A homogeneous row is exact at least through these low bits under
    // independent completions of each unknown architectural input.
    fn available(self,row:&[u64],algebra:Algebra)->u8 {
        self.0.into_iter().zip(row.iter().copied()).map(|(bits,c)|{
            let count=match algebra {
                Algebra::Affine=>(u32::from(bits)+c.trailing_zeros()).min(64),
                Algebra::BitLinear=>(c & !project_word(u64::MAX,bits)).trailing_zeros(),
                _=>unreachable!("boot has two transfer bases"),
            };
            count as u8
        }).min().unwrap_or(64)
    }
}

fn written_bits(width:Width)->u8 {
    // A Dword write in Long64 also defines the high 32 bits as zero.
    if width==Width::Word {16} else {64}
}

fn project_word(word:u64,bits:u8)->u64 {
    if bits==64 {word} else {word & ((1u64<<bits)-1)}
}

fn output(cell:&Cell,at:usize)->Option<&[u64]> {
    let d=Layout::Wide.words()+1;
    match cell {
        Cell::Write { dst,row } if *dst==at=>Some(row),
        Cell::Transfer {matrix}=>matrix.get(at*d..(at+1)*d),
        _=>None,
    }
}

pub(super) fn prove(m:Meaning,algebra:Algebra,cell:&Cell,before:Known)->Option<Known> {
    let require=|at,bits|before.observes(cell,algebra,at,bits).then_some(());
    let flags=Layout::Wide.slot(FLAG_SNAPSHOT);
    match m.flags {
        Flags::Preserve=>(),
        Flags::Logic {width,..}=>require(flags,width.bits() as u8)?,
        Flags::Arithmetic {width,..}=>{
            require(flags,width.bits() as u8)?;
            require(flags+1,width.bits() as u8)?;
        }
    }
    let mut after=before;
    for w in m.writes.into_iter().flatten() {
        require(w.register.index(),written_bits(w.width))?;
        after.written(w);
    }
    Some(after)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_coefficient_has_an_exact_distinguishing_low_bit() {
        let coefficients=[0,1,2,3,u32::MAX as u64,1<<32,(1<<32)|1,1<<63,u64::MAX];
        for algebra in [Algebra::Affine,Algebra::BitLinear] {
            for bits in [0,16,32,63,64] {
                for coef in coefficients {
                    let row=[coef];
                    let mut k=Known([64;16]);
                    k.0[0]=bits;
                    let unknown=!project_word(u64::MAX,bits);
                    let witness=match algebra {
                        Algebra::Affine if bits<64=>(1u64<<bits).wrapping_mul(coef),
                        Algebra::BitLinear=>unknown&coef,
                        _=>0,
                    };
                    let first=k.available(&row,algebra);
                    assert_eq!(u32::from(first),witness.trailing_zeros());
                    assert_eq!(project_word(witness,first),0);
                    if first<64 {assert_ne!(project_word(witness,first+1),0);}
                }
            }
        }
    }
}
