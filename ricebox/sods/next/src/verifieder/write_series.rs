//! Closed write geometry and branch rank from the checked normalized rows.
use crate::{
    compiler::{
        elf::{Image,RangeError,USER_END},
        x86::{Condition,FLAGS_LEFT,FLAGS_RIGHT,FLAGS_WIDTH,write_series::{
            CompileSeriesError,DIMENSION,Normalized,StoreRow,normalize,
        }},
    },
    model::{Algebra,Artifact,Row},
};

use super::{CheckedPlan,VerificationError};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum SeriesError {
    Authority(RangeError), Translation(CompileSeriesError), Transfer(VerificationError),
    VaryingWriteData{at:usize,lane:usize,residual:u64},
    NonContiguous{at:usize,lane:usize,residual:u64},
    NonLinearGuard{lane:usize,coefficient:u64},
    NotSubtractionObservation,
    WrongStride{lane:usize,residual:u64},
    Width,
}

pub(crate) struct Store {
    pub at:usize,
    pub offset:usize,
    pub end:usize,
    pub from:Vec<(Row,Row)>,
}

/// One static template with the store ordinals that need owner-local
/// payload binding. Nonbinding bytes are already the exact low views.
pub(crate) struct Stripe {
    pub bytes:Vec<u8>,
    pub bind:Vec<usize>,
}

/// An authorizable contiguous stripe, but no data authority or owner values.
pub struct Checked<'a> {
    pub(crate) image:&'a Image,
    pub(crate) plan:CheckedPlan,
    pub(crate) pcs:Vec<u64>,
    pub(crate) condition:Condition,
    pub(crate) zero_stops:bool,
    pub(crate) head_address:Row,
    pub(crate) guard:Row,
    pub(crate) drift:u64,
    pub(crate) stripe:Stripe,
    pub(crate) stores:Vec<Store>,
}

impl Checked<'_> {
    pub fn wasm_bytes(&self)->&[u8] {self.plan.wasm_bytes()}
    pub fn entries(&self)->&[u64] {&self.pcs[..self.pcs.len()-1]}
    pub fn stripe_width(&self)->usize {self.stripe.bytes.len()}
    /// Only a fixed stripe has actual bytes before binding.
    pub fn stripe(&self)->Option<&[u8]> {
        self.stripe.bind.is_empty().then_some(&self.stripe.bytes)
    }
}

pub fn verify<'a>(image:&'a Image,pc:u64,n:usize,candidate:&Artifact)->Result<Checked<'a>,SeriesError> {
    let bytes=image.executable(pc,n).map_err(SeriesError::Authority)?.bytes();
    let Normalized{source,pcs,stores:raw,condition,zero_stops}=normalize(bytes,pc)
        .map_err(SeriesError::Translation)?;
    let plan=super::verify(&source,candidate).map_err(SeriesError::Transfer)?;
    let t=&plan.inspect().trees[0];
    let d=DIMENSION;
    let last=d-1;
    let full=&t.nodes[1];
    let row=|i|&full[i*d..(i+1)*d];
    if row(FLAGS_WIDTH).iter().enumerate().any(|(i,&a)|a!=if i==last {64} else {0}) {
        return Err(SeriesError::NotSubtractionObservation);
    }
    let guard=row(FLAGS_LEFT).iter().zip(row(FLAGS_RIGHT)).map(|(&l,&r)|l.wrapping_sub(r)).collect::<Row>();
    let guard_after=super::after_row(&guard,full,d,Algebra::Affine);
    let drift=guard_after[last].wrapping_sub(guard[last]);
    if let Some((lane,coefficient))=difference(&guard,&guard_after,drift,u64::MAX) {
        return Err(SeriesError::NonLinearGuard{lane,coefficient});
    }
    let mut prefix=(0..d*d).map(|i|u64::from(i%d==i/d)).collect();
    let mut raw=raw.into_iter().peekable();
    let mut stripe=Stripe{bytes:Vec::new(),bind:Vec::new()};
    let mut stores=Vec::new();
    let mut head_address=None;
    for at in 0..pcs.len()-1 {
        if raw.peek().is_some_and(|s|s.at==at) {
            let StoreRow{width,address,value,..}=raw.next().expect("streamed store");
            let head=super::after_row(&address,&prefix,d,Algebra::Affine);
            let payload=super::after_row(&value,&prefix,d,Algebra::Affine);
            let mask=u64::MAX>>(64-8*width);
            if payload[..last].iter().any(|&x|x&mask!=0) {
                let next=super::after_row(&payload,full,d,Algebra::Affine);
                // h(Tx) = h(x) on precisely the bits published by this
                // store. All affine coefficients include the bias lane.
                if let Some((lane,residual))=difference(&payload,&next,0,mask) {
                    return Err(SeriesError::VaryingWriteData{at,lane,residual});
                }
                stripe.bind.push(stores.len());
            }
            let head_address=head_address.get_or_insert_with(||head.clone());
            let offset=stripe.bytes.len();
            if let Some((lane,residual))=difference(head_address,&head,offset as u64,u64::MAX) {
                return Err(SeriesError::NonContiguous{at,lane,residual});
            }
            stripe.bytes.extend_from_slice(&payload[last].to_le_bytes()[..width]);
            // Arbitrary interior bindings use their own live inputs.
            // Pull both exact operands to every possible preceding entry.
            let mut from=vec![(address,value)];
            for k in (0..at).rev() {
                let (a,v)=from.last().unwrap();
                let leaf=&t.nodes[t.size+k];
                from.push((super::after_row(a,leaf,d,Algebra::Affine),super::after_row(v,leaf,d,Algebra::Affine)));
            }
            from.reverse();
            stores.push(Store{at,offset,end:stripe.bytes.len(),from});
        }
        prefix=super::compose(&t.nodes[t.size+at],&prefix,d,Algebra::Affine);
    }
    let head_address=head_address.ok_or(SeriesError::Width)?;
    if stripe.bytes.is_empty()||stripe.bytes.len() as u64>=USER_END {return Err(SeriesError::Width);}
    let after=super::after_row(&head_address,full,d,Algebra::Affine);
    if let Some((lane,residual))=difference(&head_address,&after,stripe.bytes.len() as u64,u64::MAX) {
        return Err(SeriesError::WrongStride{lane,residual});
    }
    Ok(Checked{image,plan,pcs,condition,zero_stops,head_address,guard,drift,stripe,stores})
}

fn difference(before:&Row,after:&Row,drift:u64,mask:u64)->Option<(usize,u64)> {
    let last=before.len()-1;
    before.iter().zip(after).enumerate().find_map(|(lane,(&a,&b))|{
        let residual=b.wrapping_sub(a).wrapping_sub(if lane==last {drift} else {0})&mask;
        (residual!=0).then_some((lane,residual))
    })
}
