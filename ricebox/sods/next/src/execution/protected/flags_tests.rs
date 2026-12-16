use super::*;
use crate::{compiler::x86::protected::DF, verifieder::boot};
use boot::tests::{kernel, CMD, INIT};

#[test]
fn exact_owner_cut_and_refund_at_first_outside_byte() {
    let mut image = kernel();
    image[5*512..5*512+3].copy_from_slice(&[0xfc, 0xfa, 0x8d]);
    let mut owner = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
    owner.state.rflags |= DF; // Synthetic flags positive; stock starts DF=0.
    let before = owner.state();
    let zero = owner.run(0);
    assert_eq!((zero.stop, zero.retired, zero.kernel_calls), (Stop::Budget, 0, 0));
    assert_eq!(owner.state(), before);
    let one = owner.run(1);
    assert_eq!((one.eip, one.retired, one.total_retired, one.stop, one.kernel_calls),
        (before.eip + 1, 1, 1, Stop::Budget, 1));
    assert_eq!(owner.state(), ProtectedEntry { eip: before.eip+1, rflags: before.rflags & !DF, ..before });
    let two = owner.run(8192);
    assert_eq!((two.eip, two.retired, two.total_retired, two.stop, two.kernel_calls),
        (before.eip + 2, 1, 2, Stop::OutsideOpcode { byte: 0x8d }, 1));
    assert_eq!(owner.state(), ProtectedEntry { eip: before.eip+2, rflags: before.rflags & !DF, ..before });
    let stuck = owner.run(7);
    assert_eq!((stuck.eip, stuck.retired, stuck.total_retired, stuck.stop, stuck.kernel_calls),
        (before.eip + 2, 0, 2, Stop::OutsideOpcode { byte: 0x8d }, 0));
    assert_eq!(owner.private_pages(), 0);

    let mut whole = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
    whole.state.rflags |= DF;
    let gathered = whole.run(8192);
    assert_eq!(gathered, Cut { retired: 2, ..two });
    assert_eq!(whole.state(), owner.state());
}

#[test]
fn mode_privilege_and_post_write_source_authority_stay_separate() {
    assert_eq!(flag_mask(0xfa,0x10,IF), Ok(!IF));
    assert_eq!(flag_mask(0xfa,0x13,0), Err(Outside::Privilege));
    assert_eq!(flag_mask(0xfa,0x13,3<<12), Ok(!IF));
    assert_eq!(flag_mask(0xfc,0x13,DF), Ok(!DF));
    let image = kernel();
    let mut owner = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
    let base = owner.state().eip;
    owner.write(base, &[0xfa,0x90]).unwrap();
    owner.state.rflags |= IF; // Out-of-model interrupt-enabled state.
    let refused = owner.run(5);
    assert_eq!((refused.stop, refused.eip, refused.retired, refused.kernel_calls),
        (Stop::OutsideMode, base, 0, 0));
    owner.state.rflags &= !IF;
    let granted = owner.run(5);
    assert_eq!((granted.stop, granted.eip, granted.retired, granted.kernel_calls),
        (Stop::OutsideOpcode { byte: 0x90 }, base + 1, 1, 1));
}

#[test]
fn page_frontier_is_funded_and_never_reads_the_next_page() {
    let image = kernel();
    let mut owner = ProtectedOwner::attach(boot::admit(&image, &INIT, CMD).unwrap());
    let near = owner.state().eip + PAGE - 1;
    owner.state.eip = near;
    owner.write(near,&[0xfc,0xfa,0x8d]).unwrap();
    let prefix = owner.run(3);
    assert_eq!((prefix.stop, prefix.eip, prefix.retired, prefix.kernel_calls),
        (Stop::PageBoundary, near + 1, 1, 1));
    let resumed = owner.run(2);
    assert_eq!((resumed.stop, resumed.eip, resumed.retired, resumed.total_retired, resumed.kernel_calls),
        (Stop::OutsideOpcode { byte: 0x8d }, near + 2, 1, 2, 1));
}
