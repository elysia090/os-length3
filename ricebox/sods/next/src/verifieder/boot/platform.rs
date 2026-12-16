//! An explicit guest identity, not host detection or externally supplied bits.

/// Named diagnostic profiles are closed definitions of the implemented
/// platform. None qualifies as a full boot CPU.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum CpuProfile {
    /// Bare Protected32 CPL0 CPUID EAX=0, with no optional feature leaves.
    /// No vendor impersonation, instruction fallback, or mutable ID claim.
    IdentityOnlyV1,
}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum CpuIdError {
    NoManifest,
    OutsideLeaf { leaf:u32, subleaf:u32 },
}

pub(crate) struct CpuIdReply { eax:u32, ebx:u32, ecx:u32, edx:u32 }

impl CpuIdReply {
    pub(crate) fn encoding_order(self)->[u32;4] {
        [self.eax,self.ecx,self.edx,self.ebx]
    }
}

impl CpuProfile {
    /// As specified for leaf zero, ECX is not a selector for this reply.
    /// No unsupported query is mapped to a fabricated Intel/AMD result.
    pub(crate) fn query(self,leaf:u32,subleaf:u32)->Result<CpuIdReply,CpuIdError> {
        match (self,leaf) {
            (Self::IdentityOnlyV1,0)=>Ok(CpuIdReply {
                eax:0, // Maximum basic leaf, not a set of feature bits.
                ebx:u32::from_le_bytes(*b"Sods"),
                edx:u32::from_le_bytes(*b"Virt"),
                ecx:u32::from_le_bytes(*b"ual1"),
            }),
            _=>Err(CpuIdError::OutsideLeaf {leaf,subleaf}),
        }
    }
}
