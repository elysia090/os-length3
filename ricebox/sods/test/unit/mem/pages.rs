use super::*;

#[test]
fn sparse_banks_share_stable_storage_without_touching_holes() {
    let mut pages = Pages::new(130 * BANK + 1);
    let mut saved = Vec::new();
    for k in 0..131 {
        let i = (k * 43 % 131) * BANK;
        assert_eq!(pages.data(i)[0], 0);
        pages.writable(i)[0] = k as u8;
        saved.push((i, pages.data(i).as_ptr()));
        assert_eq!(pages.committed, k + 1);
        assert_eq!(pages.spans.iter().map(Vec::len).sum::<usize>(), (k + 1) * BANK);
        assert!(pages.spans.iter().map(Vec::capacity).sum::<usize>()
            <= ((k + 1) + (k + 1).div_ceil(8)) * BANK);
        for (j, &(at, ptr)) in saved.iter().enumerate() {
            assert_eq!(pages.data(at).as_ptr(), ptr);
            assert_eq!(pages.data(at)[0], j as u8);
        }
    }
    assert!(pages.spans.len() < 32);
    assert!(pages.table(130 * BANK + 1).is_none());
    let t = super::super::Transfer::new(Some(0), Some(1), 1, false, 1);
    for (i, pair) in saved.windows(2).enumerate() {
        let (src, dst) = (pair[0].0, pair[1].0);
        assert_eq!(pages.transfer(t, dst, Some(src)).count, 1);
        assert_eq!(pages.data(dst)[1], i as u8);
    }
}


#[test]
fn word_permissions_follow_the_page_owner() {
    struct Walk;
    impl PageWalk for Walk {
        fn resolve(&self, _: &mut Pages, _: &ExecutionClock, _: u64, _: u8, _: bool) -> Result<(usize, bool), Fault> {
            panic!("changing a grant must not walk memory");
        }
    }
    let mut s = Paged::new(3 * PAGE, Walk);
    let active = std::array::from_fn(|i| Grant { base: (i * PAGE) as u64, bias: 7, pfn: 1 });
    let live = |s: &mut Paged<Walk>| {
        s.pages.grants.tables[0][0].read = active;
        s.pages.grants.tables[0][0].write = active;
        s.pages.grants.tables[0][0].filled = [[u64::MAX; 2], [0; 2]];
    };
    let empty = |s: &Paged<Walk>| {
        assert_eq!(s.pages.grants.tables[0][0].read, Grants::CLEAR);
        assert_eq!(s.pages.grants.tables[0][0].write, Grants::CLEAR);
    };
    let read_only = |s: &Paged<Walk>| {
        assert_eq!(s.pages.grants.tables[0][0].read, active);
        assert_eq!(s.pages.grants.tables[0][0].write, Grants::CLEAR);
    };

    s.put(0, &[0]);
    live(&mut s);
    s.put(PAGE, &[11]);
    assert_eq!(s.pages.grants.tables[0][0].read, active);
    assert_eq!(s.pages.grants.tables[0][0].write, active);
    s.pages.state[1].aliases = u64::MAX;
    s.pages.mark_code(1, 0, 1);
    read_only(&s);
    s.put(PAGE, &[42]);
    empty(&s);

    live(&mut s);
    s.pages.state[0].aliases = u64::MAX;
    for g in &mut s.pages.grants.tables[0][0].write { g.pfn = 0; }
    s.pages.table(0).unwrap().0.watch(0, READ);
    read_only(&s);
    s.put(16, &[3]);
    read_only(&s);
    s.put(0, &[4]);
    empty(&s);

    live(&mut s);
    // A matching slot index is insufficient. An unrelated virtual
    // page, even at the same residue, keeps both permissions.
    s.invalidate_page((STREAMS * PAGE) as u64);
    assert_eq!(s.pages.grants.tables[0][0].read, active);
    assert_eq!(s.pages.grants.tables[0][0].write, active);
    for i in 0..STREAMS {
        s.invalidate_page(((i + 1) * PAGE - 1) as u64);
        for bank in [&s.pages.grants.tables[0][0].read, &s.pages.grants.tables[0][0].write] {
            assert_eq!(&bank[..=i], &Grants::CLEAR[..=i]);
            assert_eq!(&bank[i+1..], &active[i+1..]);
        }
    }
    empty(&s);
    live(&mut s);
    // User mode reads its own table; the return to ring 0 finds its grants.
    s.select_privilege(true);
    assert_eq!(s.pages.grants.tables[0][1].read, Grants::CLEAR);
    s.select_privilege(false);
    assert_eq!(s.pages.grants.tables[0][0].read, active);
    // A new lower root keeps what the upper half shares.
    let upper = Grant { base: 0xffff_8880_0000_0000 + 5 * PAGE as u64, bias: 9, pfn: 1 };
    s.pages.grants.tables[0][0].write[5] = upper;
    s.pages.grants.tables[0][0].filled[1][1] = 1 << (5 / LINE);
    s.flush_lower();
    assert_eq!(s.pages.grants.tables[0][0].read, Grants::CLEAR);
    for (i, g) in s.pages.grants.tables[0][0].write.iter().enumerate() {
        assert_eq!(*g, if i == 5 { upper } else { Grants::CLEAR[i] });
    }
    live(&mut s);
    s.flush_translations();
    empty(&s);
    // Another root parks these tables. They return whole to their own
    // root and without the lower half to a third one.
    live(&mut s);
    s.pages.grants.tables[0][0].write[5] = upper;
    s.pages.grants.tables[0][0].filled[1][1] = 1 << (5 / LINE);
    s.switch_lower(false);
    assert_eq!(s.pages.grants.tables[1][0].read, Grants::CLEAR);
    s.switch_lower(true);
    assert_eq!((s.pages.grants.active, &s.pages.grants.tables[0][0].read), (0, &active));
    s.switch_lower(false);
    s.switch_lower(false);
    assert_eq!(s.pages.grants.tables[0][0].read, Grants::CLEAR);
    assert_eq!(s.pages.grants.tables[0][0].write[5], upper);
    // A changed page or table reaches the parked tables as well.
    live(&mut s);
    s.switch_lower(false);
    s.flush_lower();
    empty(&s);
}

#[test]
fn equal_upper_halves_are_compared_again_only_after_a_store_to_one() {
    let mut pages = Pages::new(12);
    for i in 0..12 { pages.writable(i)[PAGE - 8] = u8::from(i != 3); }
    assert!(pages.upper_alike(0, 1) && pages.upper_alike(1, 2));
    assert_eq!(pages.alike, [0, 1, 2]);
    assert!(!pages.upper_alike(2, 3));
    assert!(pages.upper_alike(0, 2));
    for i in 4..12 { assert!(pages.upper_alike(0, i)); }
    assert!(pages.alike.len() <= 8);
    // Every upper entry of a listed table is watched, so no store to one
    // passes unseen. Another root's lower half does not matter.
    for &i in &pages.alike {
        assert_eq!(pages.state[i].watched as usize, PAGE / 16);
    }
}

#[test]
fn empty_table_can_be_reused_and_the_next_walk_revokes_writes() {
    let mut pages = Pages::new(PAGE);
    pages.writable(0);
    let page = pages.table(0).unwrap().0;
    for access in [READ, EXECUTE, READ] { page.watch(0, access); }
    page.watch(8, WRITE);
    page.watch(PAGE - 8, EXECUTE);
    assert_eq!(page.watched, 3);
    assert_eq!(page.consume(7, 2, false).1, READ | WRITE | EXECUTE);
    assert_eq!(page.watched, 1);
    assert_eq!(page.consume(7, 2, false), (0, 0));
    assert_eq!(page.consume(PAGE - 1, 1, false).1, EXECUTE);
    assert!(page.watches().is_none());
    assert!(page.table.is_some());
    pages.grants.tables[0][0].read[0] = Grant { base: 0, bias: 42, pfn: 0 };
    pages.grants.tables[0][0].write[0] = Grant { base: 0, bias: 42, pfn: 0 };
    pages.grants.tables[0][0].filled = [[1, 1], [0, 0]];
    pages.state[0].aliases = 1;
    pages.table(0).unwrap().0.watch(8, READ);
    assert_eq!(pages.grants.tables[0][0].write, Grants::CLEAR);
    assert_eq!(pages.grants.tables[0][0].read[0], Grant { base: 0, bias: 42, pfn: 0 });
    assert_eq!(pages.state[0].watches().unwrap()[1], READ);
}

#[test]
fn page_residues_never_authorize_a_sentinel_or_a_wrapped_word() {
    let hit = |bank: &[Grant; STREAMS], va: u64, width: usize| {
        let slot = bank[(va as usize / PAGE) & (STREAMS - 1)];
        va.wrapping_sub(slot.base) <= (PAGE - width) as u64
    };
    let mut bank = Grants::CLEAR;
    for number in [0, 1, STREAMS - 1, STREAMS, u64::MAX as usize / PAGE] {
        let base = (number * PAGE) as u64;
        let i = number & (STREAMS - 1);
        for width in [1, 2, 4, 8, 17, PAGE] {
            assert!(!hit(&bank, base, width));
            bank[i] = Grant { base, bias: 0, pfn: 0 };
            assert!(hit(&bank, base, width));
            assert!(hit(&bank, base + (PAGE - width) as u64, width));
            assert!(!hit(&bank, (base + (PAGE - width) as u64).wrapping_add(1), width));
            assert!(!hit(&bank, base ^ (STREAMS * PAGE) as u64, width));
            bank[i] = Grants::CLEAR[i];
        }
    }
}

#[test]
fn sparse_grants_revoke_each_bank_and_restore_the_page_zero_sentinel() {
    let mut g = Grants::EMPTY;
    for i in [0, LINE - 1, LINE, 32 * LINE, STREAMS - 1] {
        let grant = Grant { base: (i * PAGE) as u64, bias: 3, pfn: 0 };
        g.read[i] = grant;
        g.write[i] = grant;
        for bits in &mut g.filled[0] { *bits |= 1 << (i / LINE); }
    }
    g.revoke_page(((STREAMS - 1) * PAGE) as u64 + 1);
    g.revoke_writes();
    assert_eq!(g.write, Grants::CLEAR);
    assert_eq!(g.filled[0][1], 0);
    assert_eq!(g.read[0].base, 0);
    assert_eq!(g.read[LINE].bias, 3);
    g.revoke();
    assert_eq!(g.read, Grants::CLEAR);
    assert_eq!(g.filled, [[0, 0]; 2]);
    g.revoke();
    assert_eq!(g.read[0].base, PAGE as u64);
}

#[test]
fn promotion_revokes_all_physical_aliases_only_and_tracks_line_boundaries() {
    let mut p = Pages::new(3);
    for (slot, pfn) in [(0, 1), (1, 2), (13, 1), (14, 2), (STREAMS - 1, 1)] {
        let bit = 1 << (slot / LINE);
        p.grants.tables[0][0].filled[0][1] |= bit;
        p.state[pfn].aliases |= bit;
        p.grants.tables[0][0].write[slot] = Grant { base: (slot * PAGE) as u64, bias: 7, pfn: pfn as u32 };
    }
    p.mark_code(1, 63, 2);
    for slot in [0, 13, STREAMS - 1] {
        assert_eq!(p.grants.tables[0][0].write[slot], Grants::CLEAR[slot]);
    }
    for slot in [1, 14] { assert_eq!(p.grants.tables[0][0].write[slot].pfn, 2); }
    assert!(p.state[1].overlaps(0, 1) && p.state[1].overlaps(127, 1));
    assert!(!p.state[1].overlaps(128, PAGE - 128));
    p.mark_code(1, PAGE - 1, 1);
    assert!(p.state[1].overlaps(PAGE - 64, 1));
}

#[test]
fn rollback_restores_each_frame_once_and_reuses_the_journal() {
    let mut p = Pages::new(3 * BANK);
    p.writable(2)[100] = 55;
    p.grants.tables[0][0].filled[0][1] = 1;
    p.grants.tables[0][0].write[0] = Grant { base: 0, bias: 1, pfn: 2 };
    p.checkpoint();
    assert_eq!(p.grants.tables[0][0].write, Grants::CLEAR);
    for i in [BANK, 2 * BANK, BANK] {
        p.writable(2)[100] = 12;
        p.writable(2)[100] = 15;
        p.writable(i)[0] = 1;
        p.state[2].watch(8, READ);
        let v = p.mark_code(i, 0, 2);
        // The restored code bytes differ, so no execution proof is kept.
        assert_eq!(p.rollback(), (2, false));
        assert_eq!(p.rollback(), (0, true));
        assert!(p.state[2].watches().is_none());
        assert_eq!(p.data(2)[100], 55);
        assert_eq!(p.data(i)[0], 0);
        assert_ne!(p.state[i].version, v);
        assert!(!p.state[i].code);
    }
    // One copy for every request, and none of a frame that held zeros.
    let copy = |p: &Pages| if let Saved::Bytes(b) = &p.undo[2] { b.as_ptr() } else { panic!() };
    let at = copy(&p);
    p.writable(2)[100] = 9;
    assert_eq!(copy(&p), at);
    assert!(matches!(p.undo[BANK], Saved::Zero));
    // A later checkpoint keeps what is there now.
    p.checkpoint();
    p.writable(2)[100] = 10;
    assert_eq!(p.rollback(), (1, true));
    assert_eq!(p.data(2)[100], 9);
}

#[test]
fn a_large_leaf_pays_one_walk_per_committed_access_class() {
    struct Walk(std::cell::Cell<usize>);
    impl PageWalk for Walk {
        fn resolve(
            &self, _: &mut Pages, _: &ExecutionClock, va: u64, _: u8, _: bool,
        ) -> Result<(usize, bool), Fault> {
            self.0.set(self.0.get() + 1);
            Ok((va as usize, true))
        }
    }
    let mut m = Paged::new(2 * LARGE_PAGE, Walk(std::cell::Cell::new(0)));
    // A probe has not set A/D bits and cannot fill any bank.
    assert_eq!(m.translate(0, READ, false), Ok(0));
    for (i, access) in [READ, WRITE, EXECUTE].into_iter().enumerate() {
        for off in (0..LARGE_PAGE).step_by(PAGE) {
            assert_eq!(m.translate(off as u64 + 17, access, true), Ok(off + 17));
        }
        assert_eq!(m.control.0.get(), i + 2);
    }
    m.invalidate_page(0x4000);
    for access in [READ, WRITE, EXECUTE] {
        m.translate(0x4000, access, true).unwrap();
    }
    assert_eq!(m.control.0.get(), 7);
    m.select_privilege(true);
    m.translate(0x8000, READ, true).unwrap();
    m.flush_translations();
    m.translate(0x9000, READ, true).unwrap();
    m.translate(LARGE_PAGE as u64, READ, true).unwrap();
    assert_eq!(m.control.0.get(), 10);
}

#[test]
fn every_first_watch_ends_the_grants_to_store_in_that_table() {
    let grant = Grant { base: 0xffff_8880_0000_0000 + PAGE as u64, bias: 9, pfn: 1 };
    let first: [fn(&mut Pages); 3] = [
        |p| p.table(1).unwrap().0.watch(0, READ),
        |p| p.watch_upper_half(1),
        // The kernel has just filled in a new root, then loads it.
        |p| assert!(p.upper_alike(0, 1)),
    ];
    for watch in first {
        let mut pages = Pages::new(2);
        for i in 0..2 { pages.writable(i)[0] = 1; }
        let bank = &mut pages.grants.tables[0][0];
        bank.write[1] = grant;
        bank.filled[1][1] = 1;
        pages.state[1].aliases = 1;
        watch(&mut pages);
        assert!(pages.state[1].watches().is_some());
        assert_eq!(pages.grants.tables[0][0].write, Grants::CLEAR);
    }
}
