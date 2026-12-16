//! Small finite word actions shared by the source constructor and wire checker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Op { Add, Sub, Mul, And, Or, Xor, Shl, ShrS }

impl Op {
    pub(crate) fn apply(self, x:u64, y:u64)->u64 {
        match self {
            Self::Add=>x.wrapping_add(y),
            Self::Sub=>x.wrapping_sub(y),
            Self::Mul=>x.wrapping_mul(y),
            Self::And=>x&y,
            Self::Or=>x|y,
            Self::Xor=>x^y,
            Self::Shl=>x<<(y&63),
            Self::ShrS=>((x as i64)>>(y&63)) as u64,
        }
    }

    pub(crate) fn commutative(self)->bool {
        matches!(self,Self::Add|Self::Mul|Self::And|Self::Or|Self::Xor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Term { Input(u32), Constant(u64), Binary(Op,u32,u32) }

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) terms:Vec<Term>,
    pub(crate) outputs:Vec<u32>,
}

/// Lexicographic interval table: [0,1], [0,2], ..., [1,2], ... .
pub(crate) fn interval_index(len:usize,start:usize,end:usize)->usize {
    debug_assert!(start<end && end<=len);
    let triangle=|n:usize|if n%2==0 {(n/2)*(n+1)} else {n*((n+1)/2)};
    triangle(len)-triangle(len-start)+(end-start-1)
}
