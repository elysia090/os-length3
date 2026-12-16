use super::*;
use crate::verifieder::boot::tests::{kernel, CMD, INIT};

#[test]
fn one_authoritative_entry_preserves_every_planned_byte() {
    let image = kernel();
    let plan = boot::admit(&image, &INIT, CMD).unwrap();
    let promised = plan
        .copies()
        .map(|(address, data)| (address, data.to_vec()));
    let claims = plan.claims().clone();
    let mut owner = ProtectedOwner::attach(plan);
    for (at, bytes) in promised {
        let mut observed = vec![0xaa; bytes.len()];
        owner.read(at, &mut observed).unwrap();
        assert_eq!(observed, bytes);
    }

    let mut zeros = [0xaa; 32];
    owner.read(claims[3].start, &mut zeros).unwrap(); // fresh stack
    assert_eq!(zeros, [0; 32]);
    owner.read(claims[4].end - 32, &mut zeros).unwrap(); // workspace tail, not image
    assert_eq!(zeros, [0; 32]);
    assert_eq!(owner.private_pages(), 0);
    let empty = owner.run(0);
    assert_eq!((empty.eip, empty.retired, empty.stop), (claims[4].start, 0, Stop::Budget));
    for budget in [1, 8192, u32::MAX] {
        let stopped = owner.run(budget);
        assert_eq!((stopped.eip, stopped.retired, stopped.stop),
            (claims[4].start, 0, Stop::OutsideOpcode { byte: 0x91 }));
    }
    assert_eq!(owner.private_pages(), 0);
}

#[test]
fn edited_pages_preserve_adjacent_bytes_and_another_owner() {
    let file = kernel();
    let mut edited = ProtectedOwner::attach(boot::admit(&file, &INIT, CMD).unwrap());
    let independent = ProtectedOwner::attach(boot::admit(&file, &INIT, CMD).unwrap());
    let eip = edited.entry().eip;
    edited.write(eip - 2, &[1, 2, 3]).unwrap();
    assert_eq!(edited.private_pages(), 2);
    let mut out = [0xff; 5];
    edited.read(eip - 3, &mut out).unwrap();
    assert_eq!(out, [0, 1, 2, 3, 0x91]);
    independent.read(eip - 3, &mut out).unwrap();
    assert_eq!(out, [0, 0, 0, 0x91, 0x91]);
    assert_eq!(independent.private_pages(), 0);
    assert_eq!(file[5 * 512], 0x91);
}

#[test]
fn a_fault_does_not_change_the_output_or_the_ram_prefix() {
    let file = kernel();
    let mut owner = ProtectedOwner::attach(boot::admit(&file, &INIT, CMD).unwrap());
    for address in [0xa0000 - 2, boot::RAM_TOP - 2, u32::MAX - 1] {
        let mut output = [0xaa; 4];
        assert_eq!(owner.read(address, &mut output), Err(Fault::OutsideRam));
        assert_eq!(output, [0xaa; 4]);
        assert_eq!(owner.write(address, &[1, 2, 3, 4]), Err(Fault::OutsideRam));
        assert_eq!(owner.private_pages(), 0);
    }
    let prefix = 0xa0000 - 2;
    owner.write(prefix, &[42, 43]).unwrap();
    assert_eq!(owner.write(prefix, &[1, 2, 3]), Err(Fault::OutsideRam));
    let mut untouched = [0xff; 2];
    owner.read(prefix, &mut untouched).unwrap();
    assert_eq!(untouched, [42, 43]);
    assert_eq!(owner.private_pages(), 1);
}

#[test]
fn sparse_owner_matches_independent_dense_window_for_4096_operations() {
    let file = kernel();
    let plan = boot::admit(&file, &INIT, CMD).unwrap();
    let eip = plan.entry().eip;
    // Dense model is independently initialized from the fixture file extent.
    let outside = 3 * PAGE as usize;
    let mut dense = vec![0; outside];
    let image_at = PAGE as usize;
    dense[image_at..image_at + 512].copy_from_slice(&file[5 * 512..6 * 512]);
    let base = eip - PAGE;
    let mut owner = ProtectedOwner::attach(plan);
    let mut rng = 0x81e8_5c60u32;
    for i in 0..4096 {
        rng = rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let offset = (rng >> 5) as usize % (outside - 256);
        let size = 1 + (rng >> 21) as usize % 255;
        let at = base + offset as u32;
        if i % 3 == 0 {
            let bytes: Vec<_> = (0..size).map(|j| (rng as usize + j) as u8).collect();
            dense[offset..offset + size].copy_from_slice(&bytes);
            owner.write(at, &bytes).unwrap();
        } else {
            let mut actual = vec![0xff; size];
            owner.read(at, &mut actual).unwrap();
            assert_eq!(actual, dense[offset..offset + size], "operation {i}");
        }
    }
    assert_eq!(owner.private_pages(), 3);
    let mut final_window = vec![0xaa; dense.len()];
    owner.read(base, &mut final_window).unwrap();
    assert_eq!(final_window, dense);
}

#[test]
fn rmw_demands_the_full_writable_span_before_even_reading_for_comparison() {
    let bytes=kernel();
    let mut owner=ProtectedOwner::attach(boot::admit(&bytes,&INIT,CMD).unwrap());
    let calls=std::cell::Cell::new(0);
    let refuse=owner.modify_ram(0x9fffc,|old:[u8;8]| {
        calls.set(calls.get()+1);
        (old,())
    });
    assert_eq!((refuse,calls.get(),owner.private_pages()),(Err(Fault::OutsideRam),0,0));
    let granted=owner.modify_ram(0x3fffc,|old:[u8;8]| {
        calls.set(calls.get()+1);
        (old,old)
    });
    assert_eq!((granted,calls.get(),owner.private_pages()),(Ok([0;8]),1,2));
}

#[test]
fn sparse_planned_writes_share_the_physical_owner_publication() {
    let file = kernel();
    let fresh = || ProtectedOwner::attach(boot::admit(&file, &INIT, CMD).unwrap());
    let mut owner = fresh();
    let sibling = fresh();
    let unchanged = owner.state();
    let base = 0x3fffeu64;
    let bytes = [Some(0xac), None, Some(0x52)];
    let writes: Vec<_> = bytes.iter().enumerate().filter_map(|(i, b)| {
        b.as_ref().map(|b| Write { address: base+i as u64, bytes: std::slice::from_ref(b) })
    }).collect();
    owner.write((base+1) as u32, &[0x39]).unwrap();
    owner.write_all(&writes).unwrap();
    let mut observed = [0xff; 5];
    owner.read((base-1) as u32, &mut observed).unwrap();
    assert_eq!(observed, [0,0xac,0x39,0x52,0]);
    assert_eq!(owner.private_pages(), 2);
    sibling.read((base-1) as u32, &mut observed).unwrap();
    assert_eq!(observed, [0; 5]);
    assert_eq!(sibling.private_pages(), 0);
    assert_eq!(owner.state(), unchanged);
}

#[test]
fn physical_keep_does_not_need_write_authority_and_denial_never_publishes_a_prefix() {
    let file = kernel();
    let fresh = || ProtectedOwner::attach(boot::admit(&file, &INIT, CMD).unwrap());
    let mut owner = fresh();
    let skip_hole = [
        Write { address: 0x9ffff, bytes: &[0xac] },
        Write { address: 0x100000, bytes: &[0x52] },
    ];
    let mut left = [0u8; 2];
    let mut right = [0u8; 2];
    owner.write_all(&skip_hole).unwrap();
    owner.read(0x9fffe, &mut left).unwrap();
    owner.read(0x100000, &mut right).unwrap();
    assert_eq!((left,right,owner.private_pages()), ([0,0xac],[0x52,0],2));
    assert_eq!(owner.read(0xa0000, &mut left), Err(Fault::OutsideRam));
    assert_eq!(left, [0,0xac]);

    for addr in [0xa0000, 0x9ffff, u64::from(u32::MAX)+1] {
        let mut fresh = fresh();
        // At the last good byte, the whole two-byte span still fails.
        let denied = [
            Write { address: 0x100000, bytes: &[0x52] },
            Write { address: addr, bytes: &[0x71,0x72] },
        ];
        assert_eq!(fresh.write_all(&denied), Err(Fault::OutsideRam));
        fresh.read(0x100000, &mut right).unwrap();
        assert_eq!((right,fresh.private_pages()), ([0;2],0));
        assert_eq!(fresh.write(u32::MAX, &[]), Ok(()));
    }
}
