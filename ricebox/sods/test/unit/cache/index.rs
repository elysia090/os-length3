use super::*;
fn item(n: u32) -> Value {
    Value {
        rule: n,
        chunk: n + 1,
        plan: 0,
    }
}
fn apply(wire: &[u8], state: &mut HashMap<u8, Value>) {
    assert_eq!(&wire[..8], b"SDDIR002");
    if wire[28] == 1 {
        state.clear();
    }
    assert_eq!(
        wire.len(),
        31 + 13 * u16::from_le_bytes(wire[29..31].try_into().unwrap()) as usize
    );
    for row in wire[31..].chunks_exact(13) {
        let get = |off| u32::from_le_bytes(row[off..off + 4].try_into().unwrap());
        if get(1) == 0 {
            state.remove(&row[0]);
        } else {
            state.insert(
                row[0],
                Value {
                    rule: get(1),
                    chunk: get(5),
                    plan: get(9),
                },
            );
        }
    }
}

#[test]
fn shared_cut_keeps_once_per_key_and_persistent_loss_without_readers() {
    for cap in [0, 1, 2] {
        for initial in 0u8..8 {
            for series in 0..216 {
                let mut index = Index::default();
                let mut expected = HashMap::new();
                for k in 0..3u8 {
                    if initial & (1 << k) != 0 {
                        let v = item(7);
                        assert!(index.set(k.into(), Some(v), cap));
                        expected.insert(k, v);
                    }
                }
                let mut cuts = vec![(index.tick, expected.clone())];
                let mut actions = series;
                for _ in 0..3 {
                    let a = actions % 6;
                    actions /= 6;
                    let k = (a / 2) as u8;
                    let v = (a % 2 != 0).then_some(item(a + 2));
                    assert!(index.set(k.into(), v, cap));
                    if let Some(v) = v {
                        expected.insert(k, v);
                    } else {
                        expected.remove(&k);
                    }
                    cuts.push((index.tick, expected.clone()));
                }
                for (base, mut copy) in cuts {
                    let wire = index.envelope(0, true, base).unwrap();
                    apply(&wire, &mut copy);
                    assert_eq!(copy, expected);
                    assert_eq!(
                        u64::from_le_bytes(wire[20..28].try_into().unwrap()),
                        index.tick
                    );
                }
                if let Some(s) = index.sections.get(&0) {
                    assert!(s.deleted <= cap);
                    assert_eq!(s.rows.len(), expected.len() + s.deleted);
                }
            }
        }
    }
}

#[test]
fn unrelated_set_does_not_erase_old_delete_or_trigger_other_section_repair() {
    let mut i = Index::default();
    assert!(i.set(0, Some(item(1)), 0));
    let base = i.tick;
    assert!(i.set(0, None, 0));
    assert!(i.set(3, Some(item(4)), 0));
    let cut = i.envelope(0, true, base).unwrap();
    assert_eq!(cut[28], 1);
    let mut old = HashMap::from([(0, item(1))]);
    apply(&cut, &mut old);
    assert_eq!(old, HashMap::from([(3, item(4))]));
    assert_eq!(i.sections[&0].lost_through, 2);
    let other = i.envelope(1, true, 0).unwrap();
    assert_eq!(other[28], 0);
    assert_eq!(other.len(), 31);
    assert_eq!(i.sections.len(), 1); // reading an empty section allocates no shared record
}

#[test]
fn distinct_changed_key_not_write_count_bounds_the_response() {
    let mut i = Index::default();
    for k in 0..256 {
        assert!(i.set(k, Some(item(1)), 8));
    }
    let base = i.tick;
    for k in 0..128 {
        assert!(i.set(37, Some(item(3 + k)), 8));
    }
    let delta = i.envelope(0, true, base).unwrap();
    let snapshot = i.envelope(0, false, 0).unwrap();
    assert_eq!(delta.len(), 44);
    assert_eq!(snapshot.len(), 3359);
    assert_eq!(delta[31], 37);
    assert_eq!(i.sections[&0].rows.len(), 256);
    let old = delta.clone();
    assert!(i.set(28, Some(item(9)), 8));
    assert_eq!(delta, old);
}

#[test]
fn later_observation_wins_and_image_index_abi_has_no_reader_table() {
    let pc = 515;
    assert_eq!(observe(pc, 1, 1), 1);
    let prior = stamp(pc);
    assert_eq!(observe(pc, 2, 2), 1);
    assert_eq!(associate(pc, prior, 11), 0);
    assert_eq!(associate(pc, stamp(pc), 19), 1);
    assert_eq!(section_version(2), version());
    assert_eq!(newest_section(), 2);
    assert_eq!(older_section(2), u32::MAX);
    assert_eq!(envelope(2, 0, 0), 44);
    assert!(!reply_pointer().is_null());
    assert_eq!(stat(0), 1);
    assert_eq!(forget(pc), 1);
    assert_eq!(stat(0), 0);
    assert_eq!(stat(1), 1);
}

#[test]
fn repeated_content_can_outlive_a_placement_turnover_without_unbounded_addresses() {
    let mut index = Index::default();
    for pc in 0..ENTRY_LIMIT as u32 {
        assert!(index.observe(pc, 1, 1));
    }
    let tick = index.tick;
    let next = ENTRY_LIMIT as u32;
    assert!(!index.observe(next, 1, 1));
    assert_eq!((index.tick, index.live), (tick, ENTRY_LIMIT));
    assert!(index.observe(0, 2, 2));
    assert!(index.set(1, None, DELETION_LIMIT));
    assert!(index.observe(next, 1, 1));
    assert_eq!(index.live, ENTRY_LIMIT);
    assert_eq!(index.value(0).unwrap().value.unwrap().rule, 2);
    assert!(index.value(1).is_none());
}
