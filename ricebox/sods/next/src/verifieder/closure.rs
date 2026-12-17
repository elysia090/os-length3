//! Derive the closed representation of an observed row, not a name for
//! an instruction family. Everything here is over Z/(2^64).
use crate::model::{Algebra, Matrix, Row};

use super::after_row;

/// A least-degree monic row relation along a checked, quiet phase cycle.
/// This only answers observations at a rank, not arbitrary first-hit queries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recurrence {
    dimension: usize,
    basis: Vec<Row>,
    relation: Row,
}

impl Recurrence {
    /// h, hT, ..., hT^(r-1), finite rows over the whole normalized entry state.
    pub fn basis(&self) -> &[Row] { &self.basis }

    /// hT^r = sum_i relation[i] · basis[i].
    pub fn coefficients(&self) -> &[u64] { &self.relation }

    pub fn at_rank(&self, mut rank:u64, state:&[u64]) -> Option<u64> {
        if state.len()+1!=self.dimension {return None;}
        let r=self.relation.len();
        if r==0 {return Some(0);}
        let mut weights=vec![0;r];
        weights[0]=1;
        let mut power=vec![0;r];
        if r==1 {power[0]=self.relation[0];} else {power[1]=1;}
        // Compute t^rank modulo the monic relation, in ring work independent
        // of the number of guest laps except for the rank's bit length.
        while rank>0 {
            if rank&1!=0 {weights=product(&weights,&power,&self.relation);}
            rank>>=1;
            if rank>0 {power=product(&power,&power,&self.relation);}
        }
        let mut out=0u64;
        for (&weight,row) in weights.iter().zip(&self.basis) {
            let value=dot(&row[..state.len()],state).wrapping_add(row[state.len()]);
            out=out.wrapping_add(weight.wrapping_mul(value));
        }
        Some(out)
    }
}

/// Exact two-sided answer for the full independent word payload domain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Factorization {
    /// Target value is the given affine expression of the known values.
    Factors { coefficients: Row, constant: u64 },
    /// Payloads 0 and delta agree on every known value but not the target.
    Collision { delta: Row },
}

/// Affine rows include the constant coordinate. The two worlds keep this
/// coordinate at one. Invalid row shapes return no mathematical answer.
pub fn factor_observation(known:&[Row],target:&[u64])->Option<Factorization> {
    let d=target.len();
    if d==0 || known.iter().any(|row|row.len()!=d) {return None;}
    let mut rows=known.to_vec();
    let mut constant=vec![0;d];
    constant[d-1]=1;
    rows.push(constant);
    match solve(&rows,&target.to_vec()) {
        Ok(mut coefficients)=>{
            if !(0..d).all(|j|rows.iter().zip(&coefficients).fold(0u64,|a,(row,&c)|
                a.wrapping_add(row[j].wrapping_mul(c)))==target[j]) {return None;}
            let constant=coefficients.pop()?;
            Some(Factorization::Factors {coefficients,constant})
        }
        Err(mut delta)=>{
            if delta.pop()?!=0 || known.iter().any(|row|dot(row,&delta)!=0)
                || dot(target,&delta)==0 {return None;}
            Some(Factorization::Collision {delta})
        }
    }
}

fn dot(a:&[u64],b:&[u64])->u64 {
    a.iter().zip(b).fold(0u64,|s,(&x,&y)|s.wrapping_add(x.wrapping_mul(y)))
}

fn product(a:&[u64],b:&[u64],rel:&[u64])->Vec<u64> {
    let r=rel.len();
    let mut p=vec![0u64;2*r-1];
    for (i,&a) in a.iter().enumerate() {
        for (j,&b) in b.iter().enumerate() {
            p[i+j]=p[i+j].wrapping_add(a.wrapping_mul(b));
        }
    }
    for k in (r..p.len()).rev() {
        let high=p[k];
        for (j,&c) in rel.iter().enumerate() {
            p[k-r+j]=p[k-r+j].wrapping_add(high.wrapping_mul(c));
        }
    }
    p.truncate(r);
    p
}

pub(super) fn derive(transfer:&Matrix,d:usize,seed:&Row)->Option<Recurrence> {
    if seed.iter().all(|&x|x==0) {
        return Some(Recurrence {dimension:d,basis:vec![],relation:vec![]});
    }
    let mut row=seed.clone();
    let mut basis=Vec::new();
    // Cayley–Hamilton over the commutative word ring supplies a monic
    // relation by order d. We do not assume field Gaussian division.
    for _ in 1..=d {
        let next=after_row(&row,transfer,d,Algebra::Affine);
        basis.push(row);
        if let Ok(relation)=solve(&basis,&next) {
            if relation.len()!=basis.len() || !next.iter().enumerate().all(|(j,&want)|
                (0..basis.len()).fold(0u64,|sum,i|
                    sum.wrapping_add(basis[i][j].wrapping_mul(relation[i])))==want)
            {return None;}
            return Some(Recurrence {dimension:d,basis,relation});
        }
        row=next;
    }
    None
}

fn inverse_odd(a:u64)->u64 {
    let mut x=1u64;
    for _ in 0..6 {x=x.wrapping_mul(2u64.wrapping_sub(a.wrapping_mul(x)));}
    x
}

/// Solve the column-span equation without dividing by a nonunit. Minimum
/// 2-adic valuation in each residual block gives an exact power-of-two
/// pivot; only its odd part is inverted. Row/column operations are
/// invertible, with back recorded for the column change of coordinates.
fn solve(columns:&[Row],target:&Row)->Result<Row,Row> {
    let (d,r)=(target.len(),columns.len());
    let mut a:Vec<Row>=(0..d).map(|j|columns.iter().map(|c|c[j]).collect()).collect();
    let mut rhs=target.clone();
    let mut left:Vec<Row>=(0..d).map(|i|(0..d).map(|j|u64::from(i==j)).collect()).collect();
    let mut back:Vec<Row>=(0..r).map(|i|(0..r).map(|j|u64::from(i==j)).collect()).collect();
    let mut answer=vec![0;r];
    let mut k=0;
    while k<d.min(r) {
        let Some((v,p,q))=(k..d).flat_map(|i|(k..r).map(move |j|(i,j)))
            .filter_map(|(i,j)|(a[i][j]!=0).then(||(a[i][j].trailing_zeros(),i,j)))
            .min() else {break;};
        a.swap(k,p);rhs.swap(k,p);left.swap(k,p);
        for row in &mut a {row.swap(k,q);}
        for row in &mut back {row.swap(k,q);}
        let inv=inverse_odd(a[k][k]>>v);
        for x in &mut a[k][k..] {*x=x.wrapping_mul(inv);}
        rhs[k]=rhs[k].wrapping_mul(inv);
        for x in &mut left[k] {*x=x.wrapping_mul(inv);}
        let (pivot,below)=a.split_at_mut(k+1);
        let pivot=&pivot[k];
        let (prefix,below_left)=left.split_at_mut(k+1);
        let proof=&prefix[k];
        for (i,row) in below.iter_mut().enumerate() {
            let multiple=row[k]>>v;
            if multiple==0 {continue;}
            for (x,&factor) in row[k..].iter_mut().zip(&pivot[k..]) {
                *x=x.wrapping_sub(multiple.wrapping_mul(factor));
            }
            let j=i+k+1;
            rhs[j]=rhs[j].wrapping_sub(multiple.wrapping_mul(rhs[k]));
            for (x,&coefficient) in below_left[i].iter_mut().zip(proof) {
                *x=x.wrapping_sub(multiple.wrapping_mul(coefficient));
            }
        }
        for j in k+1..r {
            let multiple=a[k][j]>>v;
            a[k][j]=0; // other rows in the pivot column are zero
            if multiple==0 {continue;}
            for row in &mut back {row[j]=row[j].wrapping_sub(multiple.wrapping_mul(row[k]));}
        }
        if rhs[k] & ((1u64<<v)-1)!=0 {
            // v>0: multiply this transformed row by a pivot annihilator.
            return Err(left[k].iter().map(|&x|x<<(64-v)).collect());
        }
        answer[k]=rhs[k]>>v;
        k+=1;
    }
    if let Some(i)=rhs[k..].iter().position(|&b|b!=0) {return Err(left[k+i].clone());}
    Ok(back.iter().map(|row|dot(row,&answer)).collect())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_pivots_and_unreachable_cosets() {
        assert!(solve(&[vec![2]],&vec![1]).is_err());
        assert_eq!(solve(&[vec![2]],&vec![2]),Ok(vec![1]));
        assert!(solve(&[vec![2,0],vec![1,2]],&vec![0,2]).is_err());
        let c=solve(&[vec![2,0],vec![1,2]],&vec![1,2]).unwrap();
        assert_eq!((c[0].wrapping_mul(2).wrapping_add(c[1]),c[1].wrapping_mul(2)),(1,2));
    }

    #[test]
    fn every_small_ring_two_column_membership() {
        // Embed Z/4 in the top two bits of the word. Use exhaustive independent
        // tuple enumeration, not the same modular elimination as the solver.
        let w=|x:u64|x<<62;
        for packed in 0..256 {
            let a=[(packed&3) as u64,((packed>>2)&3) as u64];
            let b=[((packed>>4)&3) as u64,((packed>>6)&3) as u64];
            let columns=[a.map(w).to_vec(),b.map(w).to_vec()];
            for i in 0..4 {
                for j in 0..4 {
                    let target=vec![w(i),w(j)];
                    let got=solve(&columns,&target);
                    let can=(0..4).any(|x|(0..4).any(|y|
                        (a[0]*x+b[0]*y)%4==i && (a[1]*x+b[1]*y)%4==j));
                    assert_eq!(got.is_ok(),can);
                    if let Err(ref witness)=got {
                        assert!(columns.iter().all(|c|dot(c,witness)==0));
                        assert_ne!(dot(&target,witness),0);
                    }
                    if let Ok(c)=got {
                        for k in 0..2 {
                            let score=columns[0][k].wrapping_mul(c[0]).wrapping_add(columns[1][k].wrapping_mul(c[1]));
                            assert_eq!(score,target[k]);
                        }
                    }
                }
            }
        }
    }


    #[test]
    fn factor_or_legal_collision_with_fixed_homogeneous_coordinate() {
        let known=vec![vec![2,0,7],vec![0,4,11]];
        let target=vec![6,20,72];
        let got=factor_observation(&known,&target).unwrap();
        let Factorization::Factors {coefficients,constant}=got else {panic!("{got:?}");};
        for x in [0,1,1<<63,u64::MAX] {
            for y in [0,1,1<<62,u64::MAX] {
                let s=[x,y,1];
                let values=known.iter().map(|p|dot(p,&s)).collect::<Row>();
                assert_eq!(dot(&target,&s),dot(&coefficients,&values).wrapping_add(constant));
            }
        }
        let target=vec![1,0,33];
        let got=factor_observation(&known,&target).unwrap();
        let Factorization::Collision {delta}=got else {panic!("{got:?}");};
        assert_eq!(delta,[1<<63,0]);
        let first=[0,0,1];
        let second=[delta[0],delta[1],1];
        assert!(known.iter().all(|p|dot(p,&first)==dot(p,&second)));
        assert_ne!(dot(&target,&first),dot(&target,&second));
    }

    #[test]
    fn all_small_observation_orbits_choose_the_least_monic_degree() {
        for matrix in 0..256 {
            let t:Matrix=(0..4).map(|i|(matrix>>(2*i))&3).collect();
            for seed in 0..16 {
                let first=vec![(seed&3)<<62,((seed>>2)&3)<<62];
                let law=derive(&t,2,&first).unwrap();
                let advance=|h:&Row| (0..2).map(|i|
                    h[0].wrapping_mul(t[i]).wrapping_add(h[1].wrapping_mul(t[2+i]))
                ).collect::<Row>();
                let one=advance(&first);
                let degree=if first==[0,0] {0}
                    else if (0..4).any(|c|(0..2).all(|i|first[i].wrapping_mul(c)==one[i])) {1}
                    else {2};
                assert_eq!(law.basis().len(),degree);
                let mut h=first;
                for k in 0..21 {
                    for x in 0..4 {
                        assert_eq!(law.at_rank(k,&[x]),Some(h[0].wrapping_mul(x).wrapping_add(h[1])));
                    }
                    h=advance(&h);
                }
            }
        }
    }

}
