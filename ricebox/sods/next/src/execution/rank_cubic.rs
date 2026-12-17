//! A certified fold for degree-at-most-3 rows of mod-2 degree 2.
//! There is no fallback here. Failure to admit is different from no root.
type W = u128;

#[derive(Clone, Copy, Debug, Default)]
pub struct Work {
    pub setup: u32,
    pub valuations: u32,
    pub parities: u32,
    pub inverse_rounds: u32,
    pub newton_rounds: u32,
    pub horner_cells: u32,
    pub square_rounds: u32,
    pub residue_tests: u32,
    pub short_points: u32,
    pub projection_bits: usize,
}
impl Work {
    /// Structural work, not CPU cycles or retired guest instructions.
    pub fn units(self)->u32 {
        self.setup+self.valuations+self.parities+self.inverse_rounds+self.newton_rounds+
        self.horner_cells+self.square_rounds+self.residue_tests+self.short_points
    }
}
/// All paid allowed sizes, w<=64. Covers both quadratic branches even
/// though their maxima cannot both occur. Not borrowed from another route.
pub const MAX_WORK: u32 = 80;

#[derive(Clone, Copy, Debug)]
pub struct Fold { p: [W;4], n: usize }
#[derive(Clone, Copy, Debug)]
pub struct Rank { pub at: Option<W>, pub work: Work }

#[inline] fn mask(n:usize)->W { (1u128<<n)-1 }
#[inline] fn val(x:W,work:&mut Work)->usize {
    work.valuations+=1;
    x.trailing_zeros() as usize
}
#[inline] fn low(x:W,n:usize)->W { x&mask(n) }

/// Instantiate a verified coefficient plan. Before this call the
/// compiler proves uniformly on legal states that slots 0 and 1 are
/// divisible by 2^content, slot 2 has valuation exactly content, and
/// slot 3 is divisible by 2^(content+1). This is not a fallback guard.
/// Use the full 65-bit input shadow and project only after division.
pub(super) fn proved(a:[u64;4],shift:u32)->Fold {
    assert!((1..64).contains(&shift));
    let content=shift as usize;
    let [a,b,c,d]=a.map(|x|x as W);
    let p=[
        6*a,
        (6*b+2*d).wrapping_sub(3*c),
        (3*c).wrapping_sub(3*d),
        d,
    ].map(|x|low(x,65));
    debug_assert!(p[0]&mask(content)==0 && p[1]&mask(content)==0);
    debug_assert_eq!(p[2]&mask(content+1),1u128<<content);
    debug_assert_eq!(p[3]&mask(content+1),0);
    Fold{p:p.map(|x|x>>content),n:65-content}
}

impl Fold {
    pub fn first(self,start:W,end:W)->Rank {
        // Five conservative admission units (four coefficient slots
        // and one combined content/shape check) are included once.
        let mut work=Work{setup:5,..Work::default()};
        let mut r=First{start,end,hit:None,check:None};
        if start>=end {return Rank{at:None,work};}
        let [a,b,c,d]=self.p;
        let n=self.n;
        if end-start==1 || (start==0 && a==0) {
            work.horner_cells+=u32::from(start!=0)*3;
            let value=if start==0 {a}else{
                d.wrapping_mul(start).wrapping_add(c).wrapping_mul(start)
                    .wrapping_add(b).wrapping_mul(start).wrapping_add(a)
            }&mask(n);
            work.residue_tests+=1;
            return Rank{at:(value==0).then_some(start),work};
        }

        // Low witnesses before lifting. b odd: both parities agree.
        // b even: P(e+2Z)≡P(e) mod4 at its only candidate parity e.
        work.parities+=1;
        if (b&1==1 && a&1==1)
            || (b&1==0 && n>=2 && (a+(a&1)*(b+c+d))&3!=0) {
            return Rank{at:None,work};
        }
        // Each primitive monic quadratic root class modulo 2^(2h)
        // has stride at least 2^h. Thus a paid interval of length <=2^h
        // contains at most one point in each of the (at most two) classes.
        // The full input is evaluated only at those proved candidates.
        let h=(128-(end-start-1).leading_zeros())as usize;
        let need=(2*h).min(n);
        let low=if need<n {
            r.check=Some(&self);
            work.projection_bits=need;
            Fold{p:self.p.map(|x|x&mask(need)),n:need}
        }else{self};
        let ([a,b,c],n)=low.factor(&mut work);
        quad(a,b,c,n,&mut r,&mut work);
        debug_assert!(work.units()<=MAX_WORK);
        Rank{at:r.hit,work}
    }

    /// Primitive monomial quadratic [constant,linear,leading] at
    /// its exact shadow precision. Its roots are the original roots.
    /// A caller that handles admission separately accounts the 5 setup
    /// units itself; this method adds exactly the factor computation.
    pub fn factor(self,work:&mut Work)->([W;3],usize) {
        let [a,b,c,d]=self.p;
        let n=self.n;
        if d==0 {return ([a,b,c],n);}
        let v=val(d,work);
        let begin=n.min((2*v+val(b,work)).min(3*v+val(a,work)));
        let inv=inv_odd(c,n,work);
        let seed=d.wrapping_neg().wrapping_mul(inv);
        let y=lift([d,c,b,a],seed,inv,begin,n,work);
        let b=low(b.wrapping_add(y.wrapping_mul(a)),n);
        let c=low(c.wrapping_add(y.wrapping_mul(b)),n);
        debug_assert_eq!(low(d.wrapping_add(y.wrapping_mul(c)),n),0);
        debug_assert!(y&1==0 && c&1==1);

        // P=(1-yX)(a+bX+cX²), and 1-yX is odd for every integer X.
        ([a,b,c],n)
    }
}

struct First<'a> { start: W,end: W,hit: Option<W>,check:Option<&'a Fold> }
impl First<'_> {
    #[inline] fn issue(&mut self,r:W,bits:usize,work:&mut Work) {
        work.residue_tests+=1;
        let gap=r.wrapping_sub(self.start)&mask(bits);
        if let Some(hit)=self.start.checked_add(gap).filter(|&x|x<self.end) {
            if let Some(p)=self.check {
                debug_assert!(!hit.checked_add(1u128<<bits).is_some_and(|z|z<self.end));
                work.short_points+=1;
                let [a,b,c,d]=p.p;
                let value=if hit==0 {a}else{
                    work.horner_cells+=3;
                    if p.n<=64 {
                        let x=hit as u64;
                        (d as u64).wrapping_mul(x).wrapping_add(c as u64)
                            .wrapping_mul(x).wrapping_add(b as u64)
                            .wrapping_mul(x).wrapping_add(a as u64)as W
                    }else{
                        d.wrapping_mul(hit).wrapping_add(c).wrapping_mul(hit)
                            .wrapping_add(b).wrapping_mul(hit).wrapping_add(a)
                    }
                };
                if low(value,p.n)!=0 {return;}
            }
            self.end=hit;
            self.hit=Some(hit);
        }
    }
}

#[inline]
fn quad(a:W,b:W,c:W,n:usize,out:&mut First,work:&mut Work) {
    work.parities+=1;
    if b&1!=0 {
        if a&1!=0{return;}
        // One simple even root suffices: reflection about -b/(2c)
        // is the integral map X -> -b/c-X.
        let root=lift([a,b,c],0,1,1,n,work);
        let other=b.wrapping_neg().wrapping_mul(inv_odd(c,n,work)).wrapping_sub(root);
        out.issue(root,n,work);
        out.issue(other,n,work);
        return;
    }
    let h=b>>1;
    let s=low(h.wrapping_mul(h).wrapping_sub(a.wrapping_mul(c)),n);
    if s==0{
        let bits=n.div_ceil(2);
        out.issue(h.wrapping_neg().wrapping_mul(inv_odd(c,bits,work)),bits,work);
        return;
    }
    let e=val(s,work);
    if e&1!=0{return;}
    let j=e/2;
    let q=n-e;
    let u=s>>e;
    work.parities+=1;
    if low(u,q.min(3))!=1{return;}
    if q<=3 {
        let bits=j+1;
        let r=(1u128<<j).wrapping_sub(h).wrapping_mul(inv_odd(c,bits,work));
        out.issue(r,bits,work);
        return;
    }
    let bits=j+q-1;
    let inv=inv_odd(c,bits,work);
    let y=if u==1{1}else{sqrt_odd(u,q,work)};
    let z=(y<<j).wrapping_mul(inv);
    let t=h.wrapping_neg().wrapping_mul(inv);
    out.issue(t.wrapping_add(z),bits,work);
    out.issue(t.wrapping_sub(z),bits,work);
}

trait Ring:Copy {
    fn from(x:W)->Self;
    fn word(self)->W;
    fn add(self,b:Self)->Self;
    fn sub(self,b:Self)->Self;
    fn mul(self,b:Self)->Self;
    fn half(self)->Self;
}
macro_rules! ring {
    ($t:ty) => {
        impl Ring for $t {
            #[inline] fn from(x:W)->Self{x as Self}
            #[inline] fn word(self)->W{self as W}
            #[inline] fn add(self,b:Self)->Self{self.wrapping_add(b)}
            #[inline] fn sub(self,b:Self)->Self{self.wrapping_sub(b)}
            #[inline] fn mul(self,b:Self)->Self{self.wrapping_mul(b)}
            #[inline] fn half(self)->Self{self>>1}
        }
    }
}
ring!(u64);
ring!(u128);

#[inline]
fn inv_odd(c:W,n:usize,work:&mut Work)->W {
    if c==1{return 1;}
    if n<=64 {inv_ring::<u64>(c,n,work)}else{inv_ring::<u128>(c,n,work)}
}
#[inline(always)]
fn inv_ring<R:Ring>(c:W,n:usize,work:&mut Work)->W{
    let c=R::from(c);
    let mut u=c; // odd c*c ≡ 1 mod 8
    let mut valid=3;
    while valid<n {
        u=u.mul(R::from(2).sub(c.mul(u)));
        valid*=2;
        work.inverse_rounds+=1;
    }
    u.word()
}

#[inline]
fn lift<const L:usize>(p:[W;L],y:W,u:W,bits:usize,n:usize,work:&mut Work)->W{
    if n<=64 {lift_ring::<u64,L>(p,y,u,bits,n,work)}
    else{lift_ring::<u128,L>(p,y,u,bits,n,work)}
}
#[inline(always)]
fn lift_ring<R:Ring,const L:usize>(p:[W;L],y:W,u:W,mut bits:usize,n:usize,work:&mut Work)->W{
    let p=p.map(R::from);
    let (mut y,mut u)=(R::from(y),R::from(u));
    while bits<n {
        let (mut f,mut g)=(p[L-1],R::from(0));
        for i in (0..L-1).rev() {
            g=g.mul(y).add(f);
            f=f.mul(y).add(p[i]);
        }
        u=u.mul(R::from(2).sub(g.mul(u)));
        y=y.sub(u.mul(f));
        bits*=2;
        work.newton_rounds+=1;
        work.horner_cells+=(L-1)as u32;
    }
    low(y.word(),n)
}
#[inline]
fn sqrt_odd(u:W,q:usize,work:&mut Work)->W{
    if q<=64 {sqrt_ring::<u64>(u,q,work)}else{sqrt_ring::<u128>(u,q,work)}
}
#[inline(always)]
fn sqrt_ring<R:Ring>(u:W,q:usize,work:&mut Work)->W{
    let u=R::from(u);
    let (mut y,mut j)=(R::from(1),2);
    while j<q-1 {
        let e=u.mul(y).mul(y).sub(R::from(1));
        y=y.sub(e.half().mul(y));
        j=2*j-1;
        work.square_rounds+=1;
    }
    u.mul(y).word()
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word64_shadow_keeps_bit_64_before_dividing() {
        let p=proved([1,u64::MAX,2,48],1);
        assert_eq!(p.first(0,1).at,None);
        let got=p.first(0,2);
        assert_eq!(got.at,Some(1));
        assert!(got.work.units()<=MAX_WORK);
    }

    #[test]
    fn repeated_root_short_window_rechecks_exact_values() {
        // (X-4)^2(1+2X). The approximate class is not a true root
        // until its candidate is evaluated at the original precision.
        let p=Fold{p:[16,24,241,2],n:8};
        assert_eq!(p.first(2,4).at,None);
        assert_eq!(p.first(2,6).at,Some(4));
        assert_eq!(p.first(5,6).at,None);
    }

    #[test]
    fn verified_cubic_shape_allows_zero_top_coefficient_at_runtime() {
        let p=proved([1,u64::MAX,2,0],1);
        assert_eq!(p.first(0,2).at,Some(1));
        assert_eq!(p.first(2,1u128<<32).at,None);
        assert_eq!(p.first(2,(1u128<<32)+2).at,Some((1u128<<32)+1));
    }
}
