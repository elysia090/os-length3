//! Project a bounded user SYSCALL entry and bind one genuine core Request.
use crate::model::{Algebra,Cell,Phase,Source};
use super::{DecodeError,Flags,Flow,Meaning,SystemEffect,WORDS};

pub(crate) const SAVED_FLAGS:usize=WORDS;
pub(crate) const REQUEST_WORDS:usize=SAVED_FLAGS+1;
pub(crate) const SERVICE:&str="linux.x86-64";

pub(crate) fn source(m:Meaning)->Result<Source,DecodeError> {
    if m.system!=Some(SystemEffect::SystemCall64) || m.flags!=Flags::Preserve
        || m.writes!=[None,None] || m.load.is_some() || m.store.is_some()
        || m.flow!=Flow::Continue
    {
        return Err(DecodeError::UnrepresentableEffect{pc:m.pc});
    }
    let d=REQUEST_WORDS+1;
    let mut save=vec![0;d*d];
    for i in 0..d {save[i*d+i]=1;}
    let row=|w:usize|w*d..(w+1)*d;
    // Exact architectural link and saved flags; publish neither before ack.
    save[row(1)].fill(0);
    save[d+REQUEST_WORDS]=m.next_rip;
    save[row(11)].fill(0);
    save[11*d+SAVED_FLAGS]=1;
    let mut number=vec![0;d];
    number[0]=1;
    Ok(Source{words:REQUEST_WORDS,algebra:Algebra::Affine,phases:vec![
        // Preparation is an unmetered internal projection, not a second
        // guest action; the owner explicitly enters the request phase.
        Phase{next:None,cells:vec![Cell::Transfer{matrix:save}]},
        Phase{next:None,cells:vec![Cell::Request{
            when:vec![0;d],arg:number,service:SERVICE.into(),reply:0,
        }]},
    ]})
}
