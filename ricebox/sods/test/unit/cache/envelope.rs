use super::*;
fn frame(k: u32, base: u64, to: u64, snapshot: bool, rows: &[(u8, u32, u32, u32)]) -> Vec<u8> {
    let mut b = b"SDDIR002".to_vec();
    b.extend(k.to_le_bytes());
    b.extend(base.to_le_bytes());
    b.extend(to.to_le_bytes());
    b.push(snapshot.into());
    b.extend((rows.len() as u16).to_le_bytes());
    for (at, c, r, p) in rows {
        b.push(*at);
        b.extend(c.to_le_bytes());
        b.extend(r.to_le_bytes());
        b.extend(p.to_le_bytes());
    }
    b
}
fn scoped(scope: [u64; 3], token: u64, frame: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    for word in scope.into_iter().chain([token]) {
        b.extend(word.to_le_bytes());
    }
    b.extend(frame);
    b
}
#[test]
fn a_full_section_fits_one_scoped_transfer_but_a_257th_slot_is_rejected() {
    let mut index = BTreeMap::new();
    let mut rows: Vec<_> = (0..=u8::MAX).map(|slot| (slot, u32::from(slot) + 1, 1, 0)).collect();
    let full = frame(7, 0, 1, true, &rows);
    // Independently encode all wire fields so drift on either side is visible.
    assert_eq!(full.len(), wire::HEADER + wire::SLOTS * wire::ROW);
    assert_eq!(scoped([1, 2, 3], 4, &full).len(), wire::SCOPE + full.len());
    assert!(wire::SCOPE + full.len() <= TRANSFER);
    accept_section(&mut index, 7, &full, full.len()).unwrap();
    rows.push((0, 999, 1, 0));
    let extra = frame(7, 1, 2, true, &rows);
    assert!(accept_section(&mut index, 7, &extra, extra.len()).is_none());
    assert_eq!(index[&7].version, 1);
    for slot in 0..=u8::MAX {
        assert_eq!(index[&7].entries[slot as usize].unwrap().content, u32::from(slot) + 1);
    }
}
#[test]
fn stale_incomplete_and_foreign_directory_replies_do_not_move_a_cursor() {
    let mut index = BTreeMap::new();
    let initial = frame(9, 0, 8, true, &[(3, 7, 11, 0)]);
    accept_section(&mut index, 9, &initial, initial.len()).unwrap();
    for f in [
        frame(10, 8, 9, false, &[(3, 19, 12, 1)]),
        frame(9, 7, 9, false, &[(3, 19, 12, 1)]),
        frame(9, 8, 8, false, &[(3, 19, 12, 1)]),
        frame(9, 8, 9, false, &[(3, 19, 12, 1), (3, 7, 0, 0)]),
        frame(9, 8, 9, false, &[(3, 19, 12, 1), (8, 0, 0, 1)]),
        frame(9, 8, 9, true, &[(3, 0, 0, 0)]),
    ] {
        assert!(accept_section(&mut index, 9, &f, f.len()).is_none());
        assert_eq!(index[&9].version, 8);
        assert_eq!(index[&9].entries[3].unwrap().content, 7);
    }
    let f = frame(9, 8, 10, false, &[(3, 0, 0, 0), (5, 19, 12, 1)]);
    assert!(accept_section(&mut index, 9, &f, f.len() - 1).is_none());
    assert!(accept_section(&mut index, 9, &f[..f.len() - 1], f.len() - 1).is_none());
    assert_eq!(index[&9].version, 8);
    accept_section(&mut index, 9, &f, f.len()).unwrap();
    assert_eq!(index[&9].version, 10);
    assert!(index[&9].entries[3].is_none());
    assert_eq!(index[&9].entries[5].unwrap().content, 19);
}
#[test]
fn captured_envelope_is_scoped_and_only_a_real_acceptance_consumes_the_ticket() {
    let scope = [71, 92, 5];
    let mut owner = Owner::new(65536);
    assert!(owner.enable(true));
    assert!(owner.set_scope(scope[0], scope[1], scope[2]));
    assert!(!owner.set_scope(71, 93, 5));
    assert!(owner.next(3));
    let t = owner.request().unwrap().token;
    let cut = frame(0, 0, 3, true, &[(3, 17, 18, 0)]);
    for wrong in [[70, 92, 5], [71, 91, 5], [71, 92, 6]] {
        let b = scoped(wrong, t, &cut);
        assert!(owner.import(t, b.len(), b).is_none());
        assert_eq!(owner.request().unwrap().token, t);
    }
    let old = scoped(scope, t + 1, &cut);
    assert!(owner.import(t, old.len(), old).is_none());
    assert!(owner.directories.is_empty());
    let b = scoped(scope, t, &cut);
    assert!(owner.import(t, b.len(), b.clone()).is_some());
    assert!(owner.import(t, b.len(), b).is_none());
    assert_eq!(owner.directories[&0].version, 3);
    assert!(owner.next(3));
    assert_eq!(owner.request().unwrap().kind, 2); // no code execution or binding
}
