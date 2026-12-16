//! Decode canonical quiet effects into a common homogeneous transfer.
//! Membership depends on the effect and representation, not its opcode.
use crate::model::{Algebra, Cell, Row};

use super::{ADD_FLAG, Arithmetic, Base, DecodeError, Flags, Logic, Meaning, Operand, RegisterWrite, Store, Value, FLAGS_LEFT, FLAGS_RIGHT, FLAGS_WIDTH, LOGICAL_FLAG};

fn unit(words:usize,index:usize,algebra:Algebra)->Row {
    let mut row=vec![0;words+1];
    row[index]=algebra.identity();
    row
}

fn constant(words:usize,c:u64)->Row {
    let mut row=vec![0;words+1];
    row[words]=c;
    row
}

fn value(words:usize,value:Value,next_rip:u64,algebra:Algebra,read:Option<usize>)->Option<Row> {
    Some(match value {
        Value::Register(reg)=>unit(words,reg.index(),algebra),
        Value::Loaded=>unit(words,read?,algebra),
        Value::SignExtend{..}=>return None,
        Value::Immediate(c)=>constant(words,c),
        Value::EffectiveAddress(a) if algebra==Algebra::BitLinear => {
            if a.index.is_some() {return None;}
            let disp=a.displacement as u64;
            match a.base {
                Base::None=>constant(words,disp),
                Base::NextRip=>constant(words,next_rip.wrapping_add(disp)),
                Base::Register(r) if disp==0=>unit(words,r.index(),algebra),
                _=>return None,
            }
        }
        Value::EffectiveAddress(a)=>{
            let mut row=vec![0;words+1];
            if let Some(i)=a.index {row[i.reg.index()]=i.multiplier;}
            let disp=a.displacement as u64;
            row[words]=match a.base {
                Base::None=>disp,
                Base::Register(reg)=>{row[reg.index()]+=1;disp}
                Base::NextRip=>next_rip.wrapping_add(disp),
            };
            row
        }
        Value::Arithmetic{op,left,right}=>{
            if let (Operand::Immediate(x),Operand::Immediate(y))=(left,right) {
                return Some(constant(words,op.apply(x,y)));
            }
            if op==Arithmetic::Subtract&&left==right {return Some(constant(words,0));}
            if right==Operand::Immediate(0) {return self::value(words,left.into(),next_rip,algebra,read);}
            if op==Arithmetic::Add&&left==Operand::Immediate(0) {
                return self::value(words,right.into(),next_rip,algebra,read);
            }
            if algebra!=Algebra::Affine {return None;}
            let mut a=self::value(words,left.into(),next_rip,algebra,read)?;
            let b=self::value(words,right.into(),next_rip,algebra,read)?;
            for (a,b) in a.iter_mut().zip(b) {*a=op.apply(*a,b);}
            a
        }
        Value::Logic{op,left,right}=>{
            if left==right {
                return if op==Logic::Xor {Some(constant(words,0))}
                    else {self::value(words,left.into(),next_rip,algebra,read)};
            }
            if let (Operand::Immediate(x),Operand::Immediate(y))=(left,right) {
                return Some(constant(words,op.apply(x,y)));
            }
            let const_operand=match (left,right) {
                (Operand::Immediate(c),v)|(v,Operand::Immediate(c))=>Some((c,v)),
                _=>None,
            };
            if let Some((c,v))=const_operand {
                match (op,c) {
                    (Logic::And,0)|(Logic::Or,u64::MAX)=>return Some(constant(words,c)),
                    (Logic::And,u64::MAX)|(Logic::Or|Logic::Xor,0)=>
                        return self::value(words,v.into(),next_rip,algebra,read),
                    _=>(),
                }
            }
            if algebra!=Algebra::BitLinear {return None;}
            if op==Logic::Xor {
                let mut a=self::value(words,left.into(),next_rip,algebra,read)?;
                let b=self::value(words,right.into(),next_rip,algebra,read)?;
                for (x,y) in a.iter_mut().zip(b) {*x^=y;}
                a
            } else {
                let (c,v)=const_operand?;
                let mut a=self::value(words,v.into(),next_rip,algebra,read)?;
                for x in &mut a {*x&=if op==Logic::And {c} else {!c};}
                if op==Logic::Or {a[words]^=c;}
                a
            }
        }
    })
}

fn write(words:usize,w:RegisterWrite,next:u64,algebra:Algebra,read:Option<usize>)->Option<Row> {
    let mut row=value(words,w.value,next,algebra,read)?;
    let mask=w.width.mask();
    let dst=w.register.index();
    if mask==u64::MAX {return Some(row);}
    if algebra==Algebra::BitLinear {
        for c in &mut row {*c&=mask;}
        row[dst]^=w.width.write_keep_mask();
        return Some(row);
    }
    // A nonconstant affine image contains points 2^63 apart, which a
    // zero-extended field (or a merge's delta from old dst) cannot do.
    if w.width.write_keep_mask()==0 {
        if row[..words].iter().any(|a|a&mask!=0) {return None;}
        let c=w.merge(0,row[words]);
        return Some(constant(words,c));
    }
    if row.iter().enumerate().all(|(i,&a)|a&mask==u64::from(i==dst)) {
        return Some(unit(words,dst,algebra));
    }
    None
}

const DEFAULT_FLAG_SLOTS: [usize; 3] = [FLAGS_LEFT, FLAGS_RIGHT, FLAGS_WIDTH];

fn rows(m: Meaning, words: usize, algebra: Algebra, read: Option<usize>, flags: [usize; 3])
    -> Result<Vec<(usize, Row)>, DecodeError>
{
    if m.system.is_some() {
        return Err(DecodeError::UnrepresentableEffect { pc:m.pc });
    }
    let mut rows=Vec::with_capacity(5);
    for w in m.writes.into_iter().flatten() {
        let row=write(words,w,m.next_rip,algebra,read).ok_or(DecodeError::OutsideAffine {
            pc:m.pc,register:w.register,width:w.width,
        })?;
        rows.push((w.register.index(),row));
    }
    flag_rows(m,words,algebra,read,flags,&mut rows)?;
    Ok(rows)
}

fn flag_rows(m:Meaning,words:usize,algebra:Algebra,read:Option<usize>,
    flags:[usize;3],rows:&mut Vec<(usize,Row)>)->Result<(),DecodeError> {
    let operand=|v|value(words,v,m.next_rip,algebra,read)
        .ok_or(DecodeError::UnrepresentableEffect{pc:m.pc});
    match m.flags {
        Flags::Preserve=>(),
        Flags::Arithmetic{op,width,left,right}=>{
            let left=operand(left.into())?;
            let right=operand(right.into())?;
            rows.push((flags[0],left));
            rows.push((flags[1],right));
            let tag=if op==Arithmetic::Add {ADD_FLAG} else {0};
            rows.push((flags[2],constant(words,tag|width.bits())));
        }
        Flags::Logic{width,value:v}=>{
            let result=operand(v)?;
            rows.push((flags[0],result));
            rows.push((flags[1],constant(words,0)));
            rows.push((flags[2],constant(words,LOGICAL_FLAG|width.bits())));
        }
    }
    Ok(())
}

fn transfer(words:usize,algebra:Algebra,mut rows:Vec<(usize,Row)>)->Cell {
    match rows.len() {
        0=>Cell::Write{dst:0,row:unit(words,0,algebra)},
        1=>{let (dst,row)=rows.pop().unwrap();Cell::Write{dst,row}},
        _=>{
            let d=words+1;
            let mut matrix=vec![0;d*d];
            for i in 0..d {matrix[i*d+i]=algebra.identity();}
            for (dst,row) in rows {matrix[dst*d..(dst+1)*d].copy_from_slice(&row);}
            Cell::Transfer{matrix}
        }
    }
}

pub(super) fn lower(m:Meaning,words:usize,algebra:Algebra)->Result<Cell,DecodeError> {
    Ok(transfer(words,algebra,rows(m,words,algebra,None,DEFAULT_FLAG_SLOTS)?))
}

pub(super) fn lower_with_flags(m: Meaning, words: usize, algebra: Algebra, flags: [usize; 3])
    -> Result<Cell, DecodeError>
{
    Ok(transfer(words,algebra,rows(m,words,algebra,None,flags)?))
}

pub(super) fn wide_store_address(m:Meaning,address:super::Address)->Result<Cell,DecodeError> {
    let row=value(super::WORDS_WITH_FRONTIER,Value::EffectiveAddress(address),m.next_rip,Algebra::Affine,None)
        .ok_or(DecodeError::UnrepresentableEffect{pc:m.pc})?;
    Ok(Cell::Write{dst:super::FRONTIER_ADDRESS,row})
}

pub(super) fn frontier(m:Meaning)->Result<Vec<Cell>,DecodeError> {
    use super::{FRONTIER_ADDRESS,FRONTIER_FLAG_SLOTS,FRONTIER_VALUE,frontier_words};
    let words=frontier_words(m);
    let algebra=Algebra::Affine;
    let operand=|v|value(words,v,m.next_rip,algebra,Some(super::FRONTIER_READ))
        .ok_or(DecodeError::UnrepresentableEffect{pc:m.pc});
    let mut phases=Vec::with_capacity(if m.load.is_some() {2} else {1});
    if m.load.is_some() {
        // Demand the checked address before any architectural publication.
        // The owner then supplies the exact response in FRONTIER_READ.
        if m.system==Some(super::SystemEffect::FsQualifiedLoad) {
            let load=m.load.expect("checked FS load");
            let mut row=address(words,load.address,m.next_rip);
            row[FRONTIER_VALUE]=1;
            phases.push(Cell::Write{dst:FRONTIER_ADDRESS,row});
        } else {
            phases.push(load_projection(m, words, FRONTIER_ADDRESS, None)?);
        }
    }
    let mut outputs=Vec::new();
    for w in m.writes.into_iter().flatten() {
        // This is a terminal projection, not a same-register loop or a
        // later affine input. Publication applies the architectural width.
        outputs.push((w.register.index(),operand(w.value)?));
    }
    flag_rows(m,words,algebra,Some(super::FRONTIER_READ),FRONTIER_FLAG_SLOTS,&mut outputs)?;
    if let Some(store)=m.store {
        outputs.extend(store_rows(words, store, m, [FRONTIER_ADDRESS, FRONTIER_VALUE],
            Some(super::FRONTIER_READ))?);
    } else if let super::Flow::IndirectNear(target)=m.flow {
        outputs.push((FRONTIER_VALUE,operand(target.into())?));
    }
    phases.push(transfer(words,algebra,outputs));
    Ok(phases)
}

pub(super) fn trailing_store(m:Meaning,words:usize,slots:[usize;2])->Result<Cell,DecodeError> {
    let store=m.store.ok_or(DecodeError::UnrepresentableEffect{pc:m.pc})?;
    let outputs=store_rows(words,store,m,slots,None)?;
    Ok(transfer(words,Algebra::Affine,outputs.into()))
}

fn store_rows(words: usize, store: Store, m: Meaning, slots: [usize; 2], read: Option<usize>)
    -> Result<[(usize, Row); 2], DecodeError>
{
    let operand = |v| value(words, v, m.next_rip, Algebra::Affine, read)
        .ok_or(DecodeError::UnrepresentableEffect { pc: m.pc });
    Ok([
        (slots[0], operand(Value::EffectiveAddress(store.address))?),
        (slots[1], operand(store.value)?),
    ])
}

/// Sample only prestate values. The owner may then perform a checked
/// memory observation without committing any tentative architectural write.
pub(super) fn projected(words:usize,algebra:Algebra,next_rip:u64,
                        input:impl IntoIterator<Item=(usize,Value)>)->Option<Cell> {
    let sampled=input.into_iter()
        .map(|(slot,v)|Some((slot,value(words,v,next_rip,algebra,None)?)))
        .collect::<Option<Vec<_>>>()?;
    Some(transfer(words,algebra,sampled))
}

/// The existing mapped read's address and optional publication input.
pub(super) fn load_projection(m: Meaning, words: usize, slot: usize, auxiliary: Option<(usize, Value)>)
    -> Result<Cell, DecodeError>
{
    let load=m.load.ok_or(DecodeError::UnrepresentableEffect{pc:m.pc})?;
    let values=std::iter::once((slot,Value::EffectiveAddress(load.address))).chain(auxiliary);
    projected(words,Algebra::Affine,m.next_rip,values)
        .ok_or(DecodeError::UnrepresentableEffect{pc:m.pc})
}

pub(super) fn lower_sample(m:Meaning,words:usize,slot:usize)->Result<Cell,DecodeError> {
    let algebra=Algebra::Affine;
    Ok(transfer(words,algebra,rows(m,words,algebra,Some(slot),DEFAULT_FLAG_SLOTS)?))
}

pub(super) fn address(words:usize,a:super::Address,next_rip:u64)->Row {
    value(words,Value::EffectiveAddress(a),next_rip,Algebra::Affine,None).expect("affine address")
}


pub(super) fn scalar(words:usize,v:Value,next_rip:u64)->Option<Row> {
    value(words,v,next_rip,Algebra::Affine,None)
}

/// Separate the input-independent rank transfer from the exact latest
/// reply contribution. Independence of earlier replies is a checker law.
pub(super) fn split_reply(full:&crate::model::Matrix,id:crate::model::Matrix,d:usize,sample:usize)
    ->(crate::model::Matrix,crate::model::Matrix)
{
    let mut advance=full.clone();
    let mut insert=id;
    for row in 0..sample {
        let col=row*d+sample;
        insert[col]=std::mem::take(&mut advance[col]);
    }
    (advance,insert)
}
