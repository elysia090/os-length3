//! Independently bind one candidate to the immutable ELF's real loop bytes.
use crate::{compiler::{elf::{Image,RangeError},x86::{ranked,word_cut::Limits}},model::Artifact};
use super::{CheckedPlan,VerificationError,verify};

#[derive(Clone,Debug,PartialEq,Eq)]
pub enum Error {
    Authority(RangeError),
    Source(ranked::Error),
    Artifact(VerificationError),
}

pub(crate) struct Checked<'a> {
    pub(crate) origin:&'a Image,
    pub(crate) pcs:Vec<u64>,
    pub(crate) plan:CheckedPlan,
}

pub(crate) fn check<'a>(image:&'a Image,start:u64,len:usize,claim:&Artifact,limits:Limits)
    ->Result<Checked<'a>,Error>
{
    let bytes=image.executable(start,len).map_err(Error::Authority)?;
    let source=ranked::derive(bytes.bytes(),start,limits).map_err(Error::Source)?;
    let plan=verify(&source.source,claim).map_err(Error::Artifact)?;
    Ok(Checked{origin:image,pcs:source.pcs,plan})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::x86::ranked::candidate;
    mod elf_bytes {
        use crate as sods_verifieder;
        include!(concat!(env!("CARGO_MANIFEST_DIR"),"/tests/x86_owner_fixture/mod.rs"));
    }

    #[test]
    fn exact_wasm_and_transfer_are_bound_to_the_authorized_loop() {
        // Qword SUB plus a pure inverse-zero backedge. Distinct legal
        // increments use the same kernel bytes, not the same checked rows.
        let a=[0x48,0x83,0xe8,1,0x75,0xfa];
        let b=[0x48,0x83,0xe8,2,0x75,0xfa];
        let pc=0x401000;
        let limits=Limits{spans:6,terms:1024};
        let original=elf_bytes::fixture(&a);
        let changed=elf_bytes::fixture(&b);
        let claim=candidate(&a,pc,limits).unwrap();
        let c=check(&original,pc,a.len(),&claim,limits).unwrap();
        assert_eq!(c.pcs,[pc,pc+4,pc+6]);
        assert_eq!(c.plan.wasm_bytes(),claim.kernel);
        assert_eq!(c.plan.wasm_bytes(),candidate(&b,pc,limits).unwrap().kernel);
        assert!(matches!(check(&changed,pc,a.len(),&claim,limits),
            Err(Error::Artifact(VerificationError::TreeTransfer{..}))));
        let mut wrong=claim.clone();
        *wrong.kernel.last_mut().unwrap()^=1;
        assert!(matches!(check(&original,pc,a.len(),&wrong,limits),
            Err(Error::Artifact(VerificationError::KernelByte(_)))));
        assert!(matches!(check(&original,pc,a.len()+1,&claim,limits),Err(Error::Authority(_))));
        assert!(matches!(check(&original,pc+1,a.len()-1,&claim,limits),Err(Error::Source(_))));
    }
}
