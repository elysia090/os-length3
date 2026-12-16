use super::*;
use boot::{CpuIdError,CpuProfile,capability::{DEBIAN_13_8_BOOT,Rule},tests::{CMD,INIT,kernel}};

fn attach(bytes:&[u8],identity:bool)->ProtectedOwner<'_> {
    let plan=boot::admit(bytes,&INIT,CMD).unwrap();
    let plan=if identity {plan.with_cpu_profile(CpuProfile::IdentityOnlyV1)} else {plan};
    ProtectedOwner::attach(plan)
}

fn code(bytes:&[u8])->Vec<u8> {
    let mut image=kernel();
    image[5*512..5*512+bytes.len()].copy_from_slice(bytes);
    image
}

#[test]
fn no_manifest_is_a_cut_not_returns_zeros_or_a_fault() {
    let image=code(&[0xb8,0,0,0,0,0x0f,0xa2]);
    let mut owner=attach(&image,false);
    let before=owner.state();
    let cut=owner.run(8);
    assert_eq!((cut.eip,cut.used,cut.retired,cut.kernel_calls,cut.stop),
        (before.eip+5,1,1,1,Stop::CpuId(CpuIdError::NoManifest)));
    assert_eq!(owner.state(),ProtectedEntry {eip:cut.eip,..before});
    let again=owner.run(1);
    assert_eq!((again.eip,again.used,again.retired,again.kernel_calls,again.stop),
        (cut.eip,0,0,0,cut.stop));
    assert!(!owner.capability_evidence().includes(Rule::ProtectedLeafZero));
}

#[test]
fn leaf_zero_uses_exact_register_order_one_funded_commit_and_no_feature_leaves() {
    for ecx in [0u32,1,0x1122_3344,u32::MAX] {
        let mut program=vec![0xb9];
        program.extend_from_slice(&ecx.to_le_bytes());
        program.extend_from_slice(&[0x0f,0xa2,0xf4]);
        let image=code(&program);
        for fuel in [0,1,2,32] {
            let mut owner=attach(&image,true);
            // ID's current value is not a claim that a guest can toggle it.
            owner.state.rflags=0x00200c97;
            let before=owner.state();
            let pages=owner.private_pages();
            let first=owner.run(fuel);
            if fuel<2 {
                assert_eq!((first.eip,first.used,first.retired,first.stop),
                    (before.eip+5*fuel,fuel,fuel,Stop::Budget));
            }
            let got=if fuel<2 {owner.run(32)} else {first};
            let stop=if fuel==2 {Stop::Budget} else {Stop::System};
            assert_eq!((got.eip,got.total_retired,got.kernel_calls,got.read,got.written,got.stop),
                (before.eip+7,2,1,0,0,stop));
            let s=owner.state();
            let mut expected=ProtectedEntry {eip:got.eip,..before};
            expected.gpr[..4].copy_from_slice(&[0,0x316c6175,0x74726956,0x73646f53]);
            assert_eq!(s,expected);
            let vendor=[s.gpr[3],s.gpr[2],s.gpr[1]].map(u32::to_le_bytes).concat();
            assert_eq!(vendor,b"SodsVirtual1");
            assert_eq!(owner.private_pages(),pages);
            let present=owner.capability_evidence();
            assert!(present.includes(Rule::BoundIdentityOnlyV1));
            assert!(present.includes(Rule::ProtectedLeafZero));
            assert!(!present.includes(Rule::CpuIdEffect) && !present.includes(Rule::CpuIdentityManifest));
            assert_eq!(present.audit(&DEBIAN_13_8_BOOT).len(),DEBIAN_13_8_BOOT.len());
        }
    }
}

#[test]
fn unknown_leaf_denial_preserves_all_but_paid_preparation_and_never_enters_host() {
    for leaf in [1u32,7,0x40000000,0x80000000,0x80000001,u32::MAX] {
        let mut program=vec![0xb8];
        program.extend_from_slice(&leaf.to_le_bytes());
        program.extend_from_slice(&[0x0f,0xa2]);
        let image=code(&program);
        let mut owner=attach(&image,true);
        owner.state.gpr[1]=0x0123_4567;
        let mut expected=owner.state();
        expected.eip+=5;
        expected.gpr[0]=leaf;
        let stop=Stop::CpuId(CpuIdError::OutsideLeaf {leaf,subleaf:0x0123_4567});
        let failed=owner.run(8192);
        assert_eq!((failed.eip,failed.used,failed.retired,failed.read,failed.written,failed.stop),
            (expected.eip,2,1,0,0,stop));
        assert_eq!(owner.state(),expected);
        let again=owner.run(1);
        assert_eq!((again.eip,again.used,again.retired,again.stop),(expected.eip,1,0,stop));
        assert_eq!(owner.state(),expected);
    }
}

#[test]
fn signed_comparison_shape_checks_real_cf_without_awarding_boot_support() {
    let image=code(&[0x0f,0xa2,0x83,0xf8,0x01,0x0f,0x82,0xd2,0,0,0]);
    let mut owner=attach(&image,true);
    let start=owner.state();
    let id=owner.run(8192);
    assert_eq!((id.eip,id.retired,id.stop),(start.eip+2,1,Stop::System));
    let cmp=owner.run(1);
    assert_eq!((cmp.eip,cmp.retired,cmp.flags,cmp.undefined_rflags,cmp.stop),
        (start.eip+5,1,0x97,0,Stop::Budget));
    assert_eq!(owner.state().gpr[0],0);
}

#[test]
fn synchronous_exceptions_are_the_shared_blocker_for_all_nine_stock_hardware_features() {
    use boot::capability::Feature::Identification;
    let image=code(&[]);
    for identity in [false,true] {
        let gaps=attach(&image,identity).capability_evidence().audit(&DEBIAN_13_8_BOOT);
        let hardware:Vec<_>=gaps.into_iter().filter(|gap|gap.feature!=Identification).collect();
        assert_eq!(hardware.len(),9);
        let common:Vec<_>=hardware[0].missing.iter().copied()
            .filter(|r|hardware.iter().all(|gap|gap.missing.contains(r))).collect();
        assert_eq!(common,[Rule::SynchronousExceptions]);
    }
}
