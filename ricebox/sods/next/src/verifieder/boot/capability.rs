//! Read-only requirement audit for the installed guest semantics.
//! This module neither implements CPUID nor returns guest register values.

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Feature {
    Identification,
    X87,
    Msr,
    Pae,
    CompareExchange8,
    ConditionalMove,
    FxSaveRestore,
    Sse,
    Sse2,
    LongMode,
}

/// Each name is a complete obligation within the declared machine profile,
/// not a successful opcode example, a host capability or a feature bit.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
#[repr(u8)]
pub enum Rule {
    Flat32Owner,
    OwnedPhysicalRam,
    CheckedStackFlags32,
    CheckedDescriptorCaches32,
    ConditionalMoveFlat16And32,
    CompareExchange8FlatOwned,
    CpuIdEffect,
    CpuIdentityManifest,
    SynchronousExceptions,
    IndexedMsrFile,
    ControlRegisterTransitions,
    PaePageWalk,
    PageAccessAndDirty,
    CompareExchange8Transaction,
    ConditionalMoveModeMatrix,
    X87RegisterAndMemory,
    X87ArithmeticAndStatus,
    X87ConditionalMoveAndCompare,
    FpModeGates,
    FxStateImage,
    XmmSingle,
    XmmDoubleAndInteger,
    EferLongModeTransition,
    LongPageWalk,
    LongAndCompatibilityExecution,
    ControlBeforePaging,
    FirstCompatibilityFetch,
    CompatibilityFarReturn,
    InitialLongQuietWindow,
    BoundIdentityOnlyV1,
    ProtectedLeafZero,
}

const fn bit(rule:Rule)->u32 { 1 << rule as u8 }

/// Only an attached owner exposes this inventory. No list supplied by a
/// caller, fixture or host CPUID can award evidence.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Evidence(u32);

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Gap {
    pub feature: Feature,
    pub missing: Vec<Rule>,
}

impl Evidence {
    pub(crate) fn from_bound_protected32(plan: &super::Plan<'_>) -> Self {
        // These are the small semantics actually installed by this owner.
        // An incomplete family below must not be marked with its full rule.
        let bound=[
            Rule::Flat32Owner,Rule::OwnedPhysicalRam,Rule::CheckedStackFlags32,
            Rule::CheckedDescriptorCaches32,Rule::ConditionalMoveFlat16And32,
            Rule::CompareExchange8FlatOwned,Rule::ControlBeforePaging,Rule::FirstCompatibilityFetch,Rule::CompatibilityFarReturn,Rule::InitialLongQuietWindow,
        ];
        let mut set=bound.into_iter().fold(0,|set,rule|set|bit(rule));
        if plan.cpu_profile()==Some(super::CpuProfile::IdentityOnlyV1) {
            // This is evidence of the one serviced leaf, not full CPUID
            // semantics or an instruction-family feature advertisement.
            set|=bit(Rule::BoundIdentityOnlyV1)|bit(Rule::ProtectedLeafZero);
        }
        Self(set)
    }

    pub fn includes(self,rule:Rule)->bool { self.0 & bit(rule)!=0 }

    /// Diagnose a requested platform profile. Missing is not a guest
    /// CPUID result or an instruction fault.
    pub fn audit(self,required:&[Feature])->Vec<Gap> {
        let with_x87=required.contains(&Feature::X87);
        required.iter().copied().filter_map(|feature| {
            let missing=self.missing(feature,with_x87);
            (!missing.is_empty()).then_some(Gap{feature,missing})
        }).collect()
    }

    fn missing(self,feature:Feature,with_x87:bool)->Vec<Rule> {
        obligations(feature,with_x87).iter().copied().filter(|&rule|!self.includes(rule)).collect()
    }
}

fn obligations(feature:Feature,with_x87:bool)->&'static [Rule] {
    use Rule::*;
    match feature {
        Feature::Identification=>&[CpuIdEffect,CpuIdentityManifest],
        Feature::X87=>&[SynchronousExceptions,FpModeGates,X87RegisterAndMemory,X87ArithmeticAndStatus],
        Feature::Msr=>&[SynchronousExceptions,IndexedMsrFile],
        Feature::Pae=>&[OwnedPhysicalRam,SynchronousExceptions,ControlRegisterTransitions,
            PaePageWalk,PageAccessAndDirty],
        Feature::CompareExchange8=>&[OwnedPhysicalRam,SynchronousExceptions,CompareExchange8Transaction],
        Feature::ConditionalMove if with_x87=>&[SynchronousExceptions,ConditionalMoveModeMatrix,
            X87ConditionalMoveAndCompare],
        Feature::ConditionalMove=>&[SynchronousExceptions,ConditionalMoveModeMatrix],
        Feature::FxSaveRestore=>&[SynchronousExceptions,FpModeGates,FxStateImage],
        Feature::Sse=>&[SynchronousExceptions,FpModeGates,XmmSingle],
        Feature::Sse2=>&[SynchronousExceptions,FpModeGates,XmmSingle,XmmDoubleAndInteger],
        Feature::LongMode=>&[OwnedPhysicalRam,SynchronousExceptions,IndexedMsrFile,
            ControlRegisterTransitions,EferLongModeTransition,LongPageWalk,PageAccessAndDirty,
            LongAndCompatibilityExecution],
    }
}

/// The exact mandatory capability checks of the pinned Debian 13.8
/// installer CPU verifier: basic EDX 0x07008161 and extended EDX
/// 0x20000000, with a real CPUID transport and a defined identity profile.
/// It is a demand, not a capability manifest.
pub const DEBIAN_13_8_BOOT: [Feature;10]=[
    Feature::Identification,Feature::X87,Feature::Msr,Feature::Pae,
    Feature::CompareExchange8,Feature::ConditionalMove,Feature::FxSaveRestore,Feature::Sse,
    Feature::Sse2,Feature::LongMode,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_missing_witness_excludes_the_requested_bundle() {
        for feature in DEBIAN_13_8_BOOT {
            let needed=obligations(feature,true);
            let complete=needed.iter().fold(0,|set,&r|set|bit(r));
            assert!(Evidence(complete).missing(feature,true).is_empty());
            for &rule in needed {
                assert_eq!(Evidence(complete&!bit(rule)).missing(feature,true),[rule]);
            }
        }
    }

    #[test]
    fn partial_integer_selection_never_awards_cmov_and_x87_raises_its_requirements() {
        let partial=Evidence(bit(Rule::ConditionalMoveFlat16And32));
        assert!(partial.missing(Feature::ConditionalMove,false).contains(&Rule::ConditionalMoveModeMatrix));
        let integer=Evidence(bit(Rule::ConditionalMoveModeMatrix)|bit(Rule::SynchronousExceptions));
        assert!(integer.missing(Feature::ConditionalMove,false).is_empty());
        assert_eq!(integer.missing(Feature::ConditionalMove,true),[Rule::X87ConditionalMoveAndCompare]);
    }

    #[test]
    fn current_protected_owner_has_no_synthetic_platform_claims() {
        use crate::execution::protected::ProtectedOwner;
        use crate::verifieder::boot::{admit,tests::{CMD,INIT,kernel}};
        let bytes=kernel();
        let machine=ProtectedOwner::attach(admit(&bytes,&INIT,CMD).unwrap());
        let present=machine.capability_evidence();
        assert!(present.includes(Rule::CheckedStackFlags32));
        assert!(present.includes(Rule::CheckedDescriptorCaches32));
        assert!(present.includes(Rule::OwnedPhysicalRam));
        assert!(present.includes(Rule::ConditionalMoveFlat16And32));
        assert!(!present.includes(Rule::ConditionalMoveModeMatrix));
        assert!(present.includes(Rule::CompareExchange8FlatOwned));
        assert!(!present.includes(Rule::CompareExchange8Transaction));
        assert!(present.includes(Rule::ControlBeforePaging));
        assert!(present.includes(Rule::FirstCompatibilityFetch));
        assert!(present.includes(Rule::CompatibilityFarReturn));
        assert!(present.includes(Rule::InitialLongQuietWindow));
        assert!(!present.includes(Rule::LongAndCompatibilityExecution));
        assert!(!present.includes(Rule::LongPageWalk));
        assert!(!present.includes(Rule::ControlRegisterTransitions));
        assert!(!present.includes(Rule::IndexedMsrFile));
        assert!(!present.includes(Rule::EferLongModeTransition));
        let gaps=present.audit(&DEBIAN_13_8_BOOT);
        assert_eq!(gaps.iter().map(|g|g.feature).collect::<Vec<_>>(),DEBIAN_13_8_BOOT);
        assert!(gaps.iter().all(|g|g.missing.iter().all(|r|!present.includes(*r))));
    }
}
