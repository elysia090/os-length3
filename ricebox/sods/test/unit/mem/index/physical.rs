use super::*;

fn place(index: &mut SpanIndex, pc: u64, map: u32, frame: u32, first: u16, len: u16) -> SpanHandle {
    let bytes: Vec<_> = (first..first + len)
        .map(|offset| ByteSource {
            frame,
            offset,
            mapping: map,
        })
        .collect();
    index.insert(pc, 123, &bytes).unwrap()
}

#[test]
fn many_aliases_on_one_line_do_not_multiply_physical_search_work() {
    for m in [1, 16, 1024] {
        for (start, len) in [(32, 1), (49, 1), (2, 1), (0, 8)] {
            let mut index = SpanIndex::new(m + 1);
            let owners: Vec<_> = (0..m)
                .map(|i| place(&mut index, (i * PAGE) as u64, i as u32, 5, 0, 8))
                .collect();
            let tail = place(&mut index, (m * PAGE + 48) as u64, m as u32, 5, 48, 4);
            assert_eq!(index.physical.shape(), (1, 1, 2, 12));
            assert_eq!(index.physical.overlaps(), 0);
            assert_eq!(index.subscriptions(), 9 * m + 5);
            index.write(5, start, len);
            let many = start < 8;
            for h in &owners {
                assert_eq!(index.get(*h), (!many).then_some(123));
            }
            assert_eq!(index.get(tail), (start != 49).then_some(123));
            let w = index.work();
            let hits = if many { m } else { usize::from(start == 49) };
            let bytes = if start == 32 { 0 } else { len as u64 };
            assert_eq!(
                (
                    w.lines,
                    w.watched_bytes,
                    w.coverage_edges,
                    w.classes,
                    w.visits,
                    w.invalidated
                ),
                (
                    1,
                    bytes,
                    bytes,
                    u64::from(hits > 0),
                    hits as u64,
                    hits as u64
                )
            );
            eprintln!(
                "alias-rescan m={m} write=[{start},{}): lines={} byte_heads={} coverage_links={} distinct_classes={} subscriber_links={} invalidated={}",
                usize::from(start) + len,
                w.lines,
                w.watched_bytes,
                w.coverage_edges,
                w.classes,
                w.visits,
                w.invalidated
            );
        }
    }
}

#[test]
fn shared_geometry_never_replaces_a_mapping_or_an_instruction_byte() {
    let mut s = SpanIndex::new(5);
    // A hole, a repeated byte, two distinct mapping identities and a line seam.
    let ordered = [
        ByteSource {
            frame: 3,
            offset: 63,
            mapping: 9,
        },
        ByteSource {
            frame: 3,
            offset: 64,
            mapping: 9,
        },
        ByteSource {
            frame: 4,
            offset: 5,
            mapping: 13,
        },
        ByteSource {
            frame: 4,
            offset: 5,
            mapping: 13,
        },
        ByteSource {
            frame: 4,
            offset: 7,
            mapping: 13,
        },
    ];
    let h = s.insert(400, 4, &ordered).unwrap();
    let other = place(&mut s, 1000, 17, 3, 63, 2);
    let mut seen = Vec::new();
    assert!(s.authorize(h, |pc, source| {
        seen.push((pc, source));
        true
    }));
    assert_eq!(
        seen,
        (400..)
            .zip(ordered)
            .collect::<Vec<_>>()
    );
    s.write(4, 6, 1);
    assert_eq!(s.get(h), Some(4));
    s.remap(9);
    assert_eq!(s.get(h), None);
    assert_eq!(s.get(other), Some(123));
    assert_eq!(s.physical.shape(), (1, 2, 1, 2));
    s.write(3, 64, 1);
    assert_eq!(s.get(other), None);
    assert_eq!(s.physical.shape(), (0, 0, 0, 0));
    assert_eq!(s.subscriptions(), 0);
}

#[test]
fn word_edges_full_frame_empty_write_and_stamp_overflow() {
    let mut s = SpanIndex::new(16);
    let low = place(&mut s, 0, 3, 17, 0, 1);
    let mid = place(&mut s, 63, 3, 17, 63, 2);
    let high = place(&mut s, 4095, 3, 17, 4095, 1);
    s.write_generation = u64::MAX;
    for at in [0, 63, 64, 4095, 4096] {
        s.write(17, at, 0);
    }
    assert_eq!(s.write_generation, u64::MAX);
    s.write(17, 1, 62);
    assert_eq!(s.get(low), Some(123));
    assert_eq!(s.get(mid), Some(123));
    assert_eq!(s.get(high), Some(123));
    s.write(17, 0, PAGE);
    let w = s.work();
    assert_eq!(
        (
            s.live(),
            w.invalidated,
            w.visits,
            w.classes,
            w.coverage_edges
        ),
        (0, 3, 3, 3, 4)
    );
    assert_eq!(s.physical.shape(), (0, 0, 0, 0));
}

#[test]
fn whole_trace_matches_an_independent_byte_and_mapping_oracle() {
    // Small instruction records and ordinary aliases. A direct predicate over
    // the input sources is the oracle, not either reverse-index traversal.
    let mut seed = 3u64;
    fn next(x: &mut u64) -> u32 {
        *x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
        (*x >> 32) as u32
    }
    let mut s = SpanIndex::new(512);
    let mut oracle: Vec<(SpanHandle, Vec<ByteSource>, bool)> = Vec::new();
    for step in 0..4000 {
        match next(&mut seed) % 7 {
            0..=3 if s.live() < 500 => {
                let f = next(&mut seed) % 5;
                let m = next(&mut seed) % 19;
                let n = next(&mut seed) % 15 + 1;
                let start = (next(&mut seed) % (4097 - n)) as u16;
                let bytes: Vec<_> = (0..n)
                    .map(|j| ByteSource {
                        frame: f,
                        mapping: m,
                        offset: start + j as u16,
                    })
                    .collect();
                let h = s.insert(step, 17, &bytes).unwrap();
                oracle.push((h, bytes, true));
            }
            4 => {
                let map = next(&mut seed) % 19;
                s.remap(map);
                for (_, bytes, live) in &mut oracle {
                    if *live && bytes.iter().any(|b| b.mapping == map) {
                        *live = false;
                    }
                }
            }
            _ => {
                let f = next(&mut seed) % 5;
                let lo = (next(&mut seed) % 4097) as u16;
                let len = (next(&mut seed) % ((4096 - u32::from(lo)).min(200) + 1)) as usize;
                s.write(f, lo, len);
                for (_, bytes, live) in &mut oracle {
                    if *live
                        && bytes.iter().any(|b| {
                            b.frame == f && b.offset >= lo && usize::from(b.offset - lo) < len
                        })
                    {
                        *live = false;
                    }
                }
            }
        }
        for (h, _, live) in &oracle {
            assert_eq!(s.get(*h).is_some(), *live, "step {step}");
        }
    }
}

#[test]
fn model_private_copy_remap_does_not_revoke_the_other_view() {
    // Model the index notifications only, not fork, CoW allocation or OS code.
    for private in [false, true] {
        let mut s = SpanIndex::new(5);
        let mut a = place(&mut s, 0x1000, 1, 3, 0, 5);
        let b = place(&mut s, 0x2000, 2, 3, 0, 5);
        if private {
            s.remap(1);
            assert!(s.get(a).is_none());
            a = place(&mut s, 0x1000, 1, 4, 0, 5);
        }
        s.write(if private { 4 } else { 3 }, 2, 1);
        assert!(s.get(a).is_none());
        assert_eq!(s.get(b).is_some(), private);
    }
}

#[test]
fn one_byte_can_be_covered_by_120_distinct_instruction_intervals() {
    // All exact geometries sharing byte 127, not all subscribers of that byte.
    let mut s = SpanIndex::new(122);
    let mut n = 0;
    for length in 1u16..=15 {
        for delta in 0..length {
            place(&mut s, u64::from(n) * 4096, n, 8, 127 - delta, length);
            n += 1;
        }
    }
    assert_eq!(n, 120);
    place(&mut s, 0x100000, 121, 8, 126, 4);
    assert_eq!(s.physical.shape().2, 120);
    s.write(8, 127, 1);
    let w = s.work();
    assert_eq!(
        (
            w.watched_bytes,
            w.coverage_edges,
            w.classes,
            w.visits,
            w.invalidated
        ),
        (1, 120, 120, 121, 121)
    );
    assert_eq!(s.physical.shape(), (0, 0, 0, 0));
}

#[test]
fn a_split_placement_unlinks_the_untouched_mapping_and_interval() {
    let mut s = SpanIndex::new(4);
    let bytes = [
        ByteSource {
            frame: 3,
            offset: 4095,
            mapping: 9,
        },
        ByteSource {
            frame: 4,
            offset: 0,
            mapping: 13,
        },
        ByteSource {
            frame: 4,
            offset: 1,
            mapping: 13,
        },
        ByteSource {
            frame: 4,
            offset: 2,
            mapping: 13,
        },
        ByteSource {
            frame: 4,
            offset: 3,
            mapping: 13,
        },
    ];
    let split = s.insert(0x1fff, 1, &bytes).unwrap();
    let first = place(&mut s, 0x8fff, 17, 3, 4095, 1);
    let second = place(&mut s, 0x9000, 19, 4, 0, 4);
    assert_eq!(s.subscriptions(), 14);

    s.write(3, 4095, 1);
    assert!(s.get(split).is_none() && s.get(first).is_none());
    assert_eq!(s.get(second), Some(123));
    assert_eq!(s.subscriptions(), 5);
    assert_eq!(s.physical.shape(), (1, 1, 1, 4));
    let before = s.work();
    s.remap(13); // The removed placement left no membership on its other page.
    assert_eq!(s.work(), before);
    assert_eq!(s.get(second), Some(123));

    s.write(4, 1, 1);
    assert!(s.get(second).is_none());
    assert_eq!(s.subscriptions(), 0);
    assert_eq!(s.physical.shape(), (0, 0, 0, 0));
}

#[test]
fn distinct_class_hits_retire_one_placement_once() {
    // Abstract sources may revisit a physical byte; preserve byte order while
    // deduplicating the resulting retirement, not the dependency itself.
    let mut s = SpanIndex::new(1);
    let bytes = [
        ByteSource {
            frame: 5,
            offset: 0,
            mapping: 3,
        },
        ByteSource {
            frame: 5,
            offset: 1,
            mapping: 7,
        },
        ByteSource {
            frame: 5,
            offset: 0,
            mapping: 3,
        },
    ];
    let h = s.insert(0x1000, 1, &bytes).unwrap();
    assert_eq!(s.subscriptions(), 5);
    assert_eq!(s.physical.shape(), (1, 1, 2, 2));
    s.write(5, 0, 2);
    let w = s.work();
    assert_eq!((w.classes, w.visits, w.invalidated), (2, 3, 1));
    assert!(s.get(h).is_none());
    assert_eq!(s.subscriptions(), 0);
    assert_eq!(s.physical.shape(), (0, 0, 0, 0));
}

#[test]
fn only_overlapping_intervals_need_links_and_each_byte_unlinks_independently() {
    let mut s = SpanIndex::new(6);
    let left = place(&mut s, 0x1000, 1, 7, 57, 7);
    let right = place(&mut s, 0x2000, 2, 7, 64, 7);
    assert_eq!(s.physical.overlaps(), 0);
    let cross = place(&mut s, 0x3000, 3, 7, 60, 8);
    let middle = place(&mut s, 0x4000, 4, 7, 63, 2);
    assert_eq!(s.physical.overlaps(), 4);
    // A middle link at 63 and 64 is the head on the other six bytes.
    s.remap(3);
    assert_eq!(s.get(cross), None);
    assert_eq!(s.physical.overlaps(), 3);
    s.write(7, 64, 1);
    assert_eq!(s.get(middle), None);
    assert_eq!(s.get(right), None);
    assert_eq!(s.get(left), Some(123));
    let replacement = place(&mut s, 0x5000, 5, 7, 60, 8);
    s.write(7, 62, 1);
    assert_eq!(s.get(left), None);
    assert_eq!(s.get(replacement), None);
    assert_eq!(s.physical.shape(), (0, 0, 0, 0));
}
