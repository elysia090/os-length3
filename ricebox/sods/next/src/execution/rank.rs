//! Exact first ranks for wrapping quadratic Newton observers.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ZeroRank {
    pub(crate) at: Option<u128>,
    pub(crate) work: u32,
}

pub(crate) fn first_zero(a: u64, b: u64, c: u64) -> ZeroRank {
    first_zero_width(a, b, c, 64)
}

// The work meter counts valuation tests, parity tests, bit lifts, Newton
// inverse rounds, and visited root cosets. It is not a count of guest work
// or a wall-time estimate.
fn first_zero_width(a: u64, b: u64, c: u64, width: u32) -> ZeroRank {
    debug_assert!(width <= 64);
    let (a, b, c) = (
        reduce(a.into(), width),
        reduce(b.into(), width),
        reduce(c.into(), width),
    );
    if a == 0 {
        return ZeroRank { at: Some(0), work: 0 };
    }

    // Clearing the denominator two requires one additional bit. The returned
    // rank is a natural number, not a word, even for a Word64 input.
    let (mut a, mut b, mut c, mut bits) = if c == 0 {
        (a, b, c, width)
    } else {
        (a << 1, reduce((b << 1).wrapping_sub(c), width + 1), c, width + 1)
    };
    let common = (a | b | c).trailing_zeros();
    a >>= common;
    b >>= common;
    c >>= common;
    bits -= common;

    let mut work = 1;
    let at = primitive_zero(a, b, c, bits, &mut work);
    ZeroRank { at, work }
}

// At least one coefficient is odd. A wrapping intermediate is used only
// where its low bits are inspected: every precision here is at most 65,
// and 2^128 is a multiple of every such power of two.
fn primitive_zero(a: u128, b: u128, c: u128, bits: u32, work: &mut u32) -> Option<u128> {
    if b & 1 != 0 {
        if c == 0 {
            return Some(reduce(a.wrapping_neg().wrapping_mul(inverse_odd(b, bits, work)), bits));
        }

        // The derivative b+2*c*t is odd. Every matching parity has one lift,
        // so the minimum of the matching representatives is the first rank.
        let mut first = None;
        for parity in [0u128, 1] {
            *work += 1;
            if (a + (b + c) * parity) & 1 != 0 {
                continue;
            }
            let mut t = parity;
            for k in 1..bits {
                let bit = 1u128 << k;
                let value = c.wrapping_mul(t).wrapping_add(b).wrapping_mul(t).wrapping_add(a);
                if value & bit != 0 {
                    t += bit;
                }
                *work += 1;
            }
            first = earlier(first, t);
        }
        return first;
    }
    if c & 1 == 0 {
        return None; // The constant term is odd.
    }

    // Multiplication by c is invertible. Complete the square:
    // (c*t+b/2)^2 = (b/2)^2 - c*a modulo 2^bits.
    let half = b >> 1;
    let square = reduce(half.wrapping_mul(half).wrapping_sub(c.wrapping_mul(a)), bits);
    let cosets = square_roots(square, bits, work);
    let mut first = None;
    let mut inverse = None;
    for (residue, precision) in cosets.into_iter().flatten() {
        let inv = *inverse.get_or_insert_with(|| inverse_odd(c, bits, work));
        let rank = reduce(residue.wrapping_sub(half).wrapping_mul(inv), precision);
        first = earlier(first, rank);
        *work += 1;
    }
    first
}

type Coset = (u128, u32);

// The result represents every root; it does not enumerate every root.
fn square_roots(square: u128, bits: u32, work: &mut u32) -> [Option<Coset>; 2] {
    if square == 0 {
        return [Some((0, bits.div_ceil(2))), None];
    }
    let even = square.trailing_zeros();
    *work += 1;
    if even % 2 != 0 {
        return [None, None];
    }
    let loss = even / 2;
    let k = bits - even;
    let unit = square >> even;
    if k <= 2 {
        return [(unit == 1).then_some((1u128 << loss, loss + 1)), None];
    }
    if unit & 7 != 1 {
        return [None, None];
    }

    // A root modulo eight is one. At j >= 3, adding 2^(j-1)
    // flips bit j of its square, leaving the verified lower bits unchanged.
    let mut root = 1u128;
    for j in 3..k {
        let bit = 1u128 << j;
        if root.wrapping_mul(root).wrapping_sub(unit) & bit != 0 {
            root += bit >> 1;
        }
        *work += 1;
    }

    // For odd y and root, exactly one of y-root and y+root has v2=1.
    // Thus a square root has y=±root modulo 2^(k-1).
    let precision = k - 1;
    [
        Some((root << loss, loss + precision)),
        Some((reduce(root.wrapping_neg(), precision) << loss, loss + precision)),
    ]
}

fn inverse_odd(a: u128, bits: u32, work: &mut u32) -> u128 {
    let (mut x, mut precision) = (1u128, 1);
    while precision < bits {
        precision = (2 * precision).min(bits);
        // The residual 1-a*x squares on each update.
        x = reduce(x.wrapping_mul(2u128.wrapping_sub(a.wrapping_mul(x))), precision);
        *work += 1;
    }
    x
}

fn reduce(x: u128, bits: u32) -> u128 {
    x & ((1u128 << bits) - 1)
}

fn earlier(previous: Option<u128>, candidate: u128) -> Option<u128> {
    Some(previous.map_or(candidate, |current| current.min(candidate)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Independent scalar oracle, used only for small-width test cases.
    fn searched(a: u64, b: u64, c: u64, width: u32) -> Option<u128> {
        let mask = (1u64 << width) - 1;
        let (mut value, mut delta) = (a & mask, b & mask);
        for n in 0..1u128 << (width + 1) {
            if value == 0 {
                return Some(n);
            }
            value = value.wrapping_add(delta) & mask;
            delta = delta.wrapping_add(c) & mask;
        }
        None
    }

    fn checked(a: u64, b: u64, c: u64, width: u32, expected: Option<u128>) {
        let ZeroRank { at, work } = if width == 64 {
            first_zero(a,b,c)
        } else {
            first_zero_width(a,b,c,width)
        };
        assert_eq!(at, expected, "a={a}, b={b}, c={c}, width={width}");
        assert!(work <= 2 * (width + 1) + 4, "work={work}, width={width}");
        if let Some(n) = at {
            // Halve a factor before multiplication so even the last possible
            // 65-bit rank has the correct low 64 binomial bits.
            let prev = n.wrapping_sub(1);
            let choose = if n & 1 == 0 { (n / 2).wrapping_mul(prev) }
                else { n.wrapping_mul(prev / 2) };
            let value = (a as u128)
                .wrapping_add(n.wrapping_mul(b.into()))
                .wrapping_add(choose.wrapping_mul(c.into()));
            assert_eq!(reduce(value,width), 0);
        }
    }

    #[test]
    fn every_small_quadratic() {
        let mut cases=0;
        for width in 0..=5 {
            let m=1u64 << width;
            for a in 0..m {
                for b in 0..m {
                    for c in 0..m {
                        checked(a,b,c,width,searched(a,b,c,width));
                        cases += 1;
                    }
                }
            }
        }
        assert_eq!(cases, 37_449);
    }

    #[test]
    fn wrapping_against_scalar_oracle() {
        let mut seed=0xd872_8fa1_7240_ae31u64;
        let mut next=|| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..2_000 {
            let width=6+(next()%7) as u32;
            let (a,b,c)=(next(),next(),next());
            checked(a,b,c,width,searched(a,b,c,width));
        }
    }

    #[test]
    fn linear_uses_the_same_entry() {
        checked(0,0,0,64,Some(0));
        checked(12,0,0,64,None);
        checked(1,2,0,64,None);
        checked(2,2,0,64,Some((1u128<<63)-1));
        checked(u64::MAX,1,0,64,Some(1));
    }

    #[test]
    fn a_matching_rank_can_exceed_u64() {
        // n(n-1) has valuation exactly 64 at the first match.
        checked(1u64<<63,0,1,64,Some(1u128<<64));
        // (n+1)(n+2)/2: the first even factor divisible by 2^65 is n+2.
        checked(1,2,1,64,Some((1u128<<65)-2));
    }

    #[test]
    fn two_parity_roots_or_mod_two_obstruction() {
        let r=(1u64<<62)+12_345;
        // n(n+1)=r(r+1): r and -r-1 are all roots, one of each parity.
        checked(r.wrapping_mul(r+1).wrapping_neg(),2,2,64,Some(r.into()));
        checked(1,2,2,64,None);
    }

    #[test]
    fn square_cosets_and_obstructions() {
        let (r, unit) = (0x7fed_cba9_8765_4321u64, 15u64);
        let base = r.wrapping_mul(r);
        let slope = 1u64.wrapping_sub(r.wrapping_mul(2));
        // unit*(n-r)^2=0 iff n-r = 0 modulo 2^32.
        checked(base.wrapping_mul(unit),slope.wrapping_mul(unit),2*unit,64,
            Some(reduce(r.into(),32)));
        // n-r = ±2^30 modulo 2^33 for (n-r)^2=2^60.
        let p=reduce((r+(1u64<<30)).into(),33);
        let q=reduce((r-(1u64<<30)).into(),33);
        checked(base.wrapping_sub(1u64<<60),slope,2,64,Some(p.min(q)));
        checked((-2i64) as u64,1,2,64,None); // n²=2, odd valuation.
        checked((-3i64) as u64,1,2,64,None); // n²=3, no odd square modulo eight.
    }

    #[test]
    fn deep_common_factor() {
        let k=1u64<<62;
        checked(k.wrapping_neg(),k,2*k,64,Some(1));
        checked((2*k).wrapping_neg(),k,2*k,64,None);
    }
}


/// Exact first equality for the synthesized one-word recurrence
/// z' = multiplier*z + increment (mod 2^64).
pub(crate) fn affine_first_zero(initial:u64,multiplier:u64,increment:u64)->ZeroRank {
    affine_hit(initial,multiplier,increment,0,64)
}

fn affine_hit(initial:u64,multiplier:u64,increment:u64,target:u64,w:u32)->ZeroRank {
    if w==0 {return ZeroRank{at:Some(0),work:0};}
    let mask=u64::MAX>>(64-w);
    let (initial,multiplier,increment,target)=(initial&mask,multiplier&mask,increment&mask,target&mask);
    if initial==target {return ZeroRank{at:Some(0),work:0};}
    if multiplier&1==1 {
        // The current low-bit orbit has period p and its hits are exactly
        // r mod p. On the next bit each fibre has two lifts; F^p fixes
        // both or swaps both. The candidates are therefore r and r+p.
        let (mut p,mut r)=(1u128,0u128);
        let (mut m,mut add)=(multiplier,increment);
        let mut value=initial;
        for bit in 0..w {
            let bit_mask=1u64<<bit;
            let shift=|x:u64|m.wrapping_mul(x).wrapping_add(add);
            let doubles=(shift(initial)^initial)&bit_mask!=0;
            if (value^target)&bit_mask!=0 {
                value=shift(value);
                if (value^target)&bit_mask!=0 {return ZeroRank{at:None,work:bit+1};}
                r+=p;
            }
            if doubles {
                add=shift(add);
                m=m.wrapping_mul(m);
                p*=2;
            }
        }
        return ZeroRank{at:Some(r),work:w};
    }

    // Translate to the unique fixed point. Unless the target is the fixed
    // point, valuations increase strictly and identify at most one rank.
    let odd=1u64.wrapping_sub(multiplier);
    let mut inverse=1u64;
    for _ in 0..6 {inverse=inverse.wrapping_mul(2u64.wrapping_sub(odd.wrapping_mul(inverse)));}
    let fixed=increment.wrapping_mul(inverse)&mask;
    let (x,y)=(initial.wrapping_sub(fixed)&mask,target.wrapping_sub(fixed)&mask);
    if x==0 {return ZeroRank{at:None,work:7};}
    let (start,step)=(x.trailing_zeros(),multiplier.trailing_zeros().min(w));
    if y==0 {return ZeroRank{at:Some(u128::from((w-start).div_ceil(step))),work:8};}
    let goal=y.trailing_zeros();
    if goal<start || (goal-start)%step!=0 {return ZeroRank{at:None,work:8};}
    let k=(goal-start)/step;
    let (mut remaining,mut a,mut product,mut work)=(k,multiplier,1u64,8);
    while remaining>0 {
        if remaining&1!=0 {product=product.wrapping_mul(a);}
        a=a.wrapping_mul(a);
        remaining>>=1;
        work+=1;
    }
    ZeroRank{at:(x.wrapping_mul(product)&mask==y).then_some(u128::from(k)),work}
}

#[cfg(test)]
mod affine_tests {
    use super::*;

    #[test]
    fn all_small_odd_and_even_affine_orbits() {
        let mut cases=0;
        for w in 0..=5 {
            let n=1u64<<w;
            for a in 0..n {
                for b in 0..n {
                    for x in 0..n {
                        for target in 0..n {
                            let mut current=x;
                            let want=(0..n).find(|_| {
                                let hit=current==target;
                                current=(a*current+b)&(n-1);
                                hit
                            }).map(u128::from);
                            let got=affine_hit(x,a,b,target,w);
                            assert_eq!(got.at,want,"w={w},a={a},b={b},x={x},target={target}");
                            assert!(got.work<=w.max(16));
                            cases+=1;
                        }
                    }
                }
            }
        }
        assert_eq!(cases,1_118_481);
    }

    #[test]
    fn large_odd_orbit_and_even_fixed_point() {
        assert_eq!(affine_hit(0,1,1,u64::MAX,64).at,Some(u128::from(u64::MAX)));
        assert_eq!(affine_hit(5,2,11,0u64.wrapping_sub(11),64).at,Some(60));
        assert_eq!(affine_first_zero(2,3,0).at,None);
    }
}
