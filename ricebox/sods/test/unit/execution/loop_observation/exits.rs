use super::super::HotLoops;
use super::*;
use std::collections::BTreeMap;

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
struct Scalar {
    header: u64,
    total: u64,
    entries: u64,
    streak: u64,
    last: u64,
    live: bool,
    requested: bool,
}

// This oracle has no active index, list, ID or pointer to the production table.
// Scan every archived record and apply the scalar rule literally.
struct Oracle {
    base: u64,
    length: u32,
    saved: BTreeMap<u64, Scalar>,
}
type Branch = (u64, u64, bool, u64);
impl Oracle {
    fn apply(&mut self, event: Option<Branch>) -> bool {
        let dest =
            event.map(|(pc, target, taken, _)| if taken { target } else { pc.saturating_add(1) });
        for (&end, s) in &mut self.saved {
            if s.live && dest.is_none_or(|x| x < s.header || x > end) {
                s.live = false;
                s.streak = 0;
            }
        }
        let Some((pc, target, taken, retired)) = event else {
            return false;
        };
        if pc < target
            || pc
                .checked_sub(self.base)
                .is_none_or(|n| n >= u64::from(self.length))
        {
            return false;
        }
        if !taken {
            if let Some(s) = self.saved.get_mut(&pc) {
                s.live = false;
                s.streak = 0;
            }
            return false;
        }
        let s = self.saved.entry(pc).or_insert(Scalar {
            header: target,
            ..Scalar::default()
        });
        if !s.live {
            s.entries = s.entries.saturating_add(1);
            s.live = true;
            s.streak = 0;
            s.last = retired;
            return false;
        }
        let delta = retired.saturating_sub(s.last);
        s.last = retired;
        s.total = s.total.saturating_add(delta);
        s.streak = s.streak.saturating_add(delta);
        let emit = !s.requested
            && s.total >= 4096
            && s.streak >= 128
            && (s.total / s.entries > 32 || s.streak >= 512);
        s.requested |= emit;
        emit
    }
}

fn check_side<const S: usize>(ix: &ActiveLoops, p: &[Profile]) {
    let side = &ix.sides[S];
    let mut found = vec![false; ix.nodes.len()];
    let mut prev = NONE;
    let mut id = side.front;
    while id != NONE {
        let i = p[id as usize].active.unwrap();
        assert!(!std::mem::replace(&mut found[i], true));
        assert_eq!(ix.nodes[i].id, id);
        let Location::List { prev: back, next } = ix.nodes[i].at[S] else {
            panic!("list/heap mismatch")
        };
        assert_eq!(back, prev);
        if prev != NONE {
            assert!(rank::<S>(p, prev) <= rank::<S>(p, id));
        }
        prev = id;
        id = next;
    }
    assert_eq!(prev, side.back);
    for (pos, &id) in side.exceptions.iter().enumerate() {
        let i = p[id as usize].active.unwrap();
        assert!(!std::mem::replace(&mut found[i], true));
        assert_eq!(ix.nodes[i].id, id);
        assert!(matches!(ix.nodes[i].at[S], Location::Heap(n) if n == pos));
        if pos != 0 {
            assert!(rank::<S>(p, side.exceptions[(pos - 1) / 4]) <= rank::<S>(p, id));
        }
    }
    assert!(found.into_iter().all(|v| v));
}

struct Pair {
    actual: HotLoops,
    oracle: Oracle,
}
impl Pair {
    fn new(base: u64, length: u32) -> Self {
        Self {
            actual: HotLoops::new(base, length),
            oracle: Oracle {
                base,
                length,
                saved: BTreeMap::new(),
            },
        }
    }
    fn step(&mut self, e: Option<Branch>) -> bool {
        let actual = match e {
            Some((pc, t, k, r)) => self.actual.branch(pc, t, k, r),
            None => {
                self.actual.leave();
                false
            }
        };
        assert_eq!(actual, self.oracle.apply(e), "promotion at {e:?}");
        let p = &self.actual.profiles;
        let ix = &self.actual.active;
        assert_eq!(p.len(), self.oracle.saved.len());
        for (id, o) in p.iter().enumerate() {
            assert_eq!(
                self.actual
                    .index
                    .get((o.backedge - self.oracle.base) as u32),
                Some(id as u32)
            );
            assert_eq!(
                self.oracle.saved[&o.backedge],
                Scalar {
                    header: o.header,
                    total: o.total,
                    entries: o.entries,
                    streak: o.streak,
                    last: o.last_retired,
                    live: o.active.is_some(),
                    requested: o.requested,
                },
                "archive at {e:?}"
            );
        }
        let live = self.oracle.saved.iter().filter(|(_, s)| s.live);
        if ix.inline_count == INDEXED {
            assert_eq!(ix.nodes.len(), live.clone().count());
            assert!(!ix.nodes.is_empty());
        } else {
            let n = usize::from(ix.inline_count);
            assert!(n <= INLINE);
            assert_eq!(n, live.clone().count());
            assert!(ix.nodes.is_empty());
            for (pos, &id) in ix.inline[..n].iter().enumerate() {
                assert_eq!(p[id as usize].active, Some(pos));
                assert!(self.oracle.saved[&p[id as usize].backedge].live);
            }
        }
        assert_eq!(
            ix.max_header,
            live.clone().map(|(_, s)| s.header).max().unwrap_or(0)
        );
        assert_eq!(
            ix.min_end,
            live.map(|(end, _)| *end).min().unwrap_or(u64::MAX)
        );
        check_side::<HEADER>(ix, p);
        check_side::<END>(ix, p);
        actual
    }
    fn go(&mut self, p: u64, t: u64, now: u64) -> bool {
        self.step(Some((p, t, true, now)))
    }
}

#[test]
fn every_prefix_of_short_scalar_traces_matches_scan() {
    let choices = [
        None,
        Some((6, 1, true, 0)),
        Some((6, 5, true, 4096)),
        Some((8, 4, true, 512)),
        Some((8, 4, false, 128)),
        Some((1, 6, true, u64::MAX)),
    ];
    for mut code in 0..choices.len().pow(5) {
        // Keep a tiny positive trace rather than allocating an image for each
        // possible PC: each word is an independent run starting at an empty CPU.
        let mut p = Pair::new(0, 12);
        for _ in 0..5 {
            p.step(choices[code % choices.len()]);
            code /= choices.len();
        }
    }
}

#[test]
fn historical_headers_and_crossing_ends_use_independent_views() {
    let mut p = Pair::new(0, 256);
    p.go(100, 10, 0);
    p.step(None);
    for i in 0..=INLINE as u64 {
        p.go(170 + i, 0, 0);
    }
    p.go(120, 50, 1);
    p.go(100, 80, 2);
    assert_eq!(p.actual.active.sides[HEADER].exceptions.len(), 1);
    p.go(0, 30, 3);
    assert!(p.oracle.saved[&100].live && !p.oracle.saved[&120].live);
    // Save an endpoint between two others, remove it by the opposite side,
    // immediately reuse the dense position, then pass the retired upper end.
    p.step(None);
    for i in 0..=INLINE as u64 {
        p.go(170 + i, 0, 3);
    }
    p.go(50, 0, 4);
    p.go(120, 50, 5);
    p.go(90, 40, 6);
    // The previous 120 interval was closed by 40. Start it again and
    // insert another end between 90 and 120 with all headers still live.
    p.go(120, 50, 7);
    p.go(110, 60, 8);
    assert!(!p.actual.active.sides[END].exceptions.is_empty());
    p.go(0, 55, 9);
    p.go(130, 50, 10);
    p.go(0, 115, 11);
    assert!(p.oracle.saved[&130].live);
}

#[test]
fn image_edges_retirement_saturation_and_promotion_once() {
    let mut p = Pair::new(u64::MAX - 50, 51);
    p.go(u64::MAX, u64::MAX - 9, 0);
    p.go(u64::MAX, u64::MAX - 9, u64::MAX - 1);
    p.go(u64::MAX, u64::MAX - 9, 0);
    p.go(u64::MAX, u64::MAX - 9, u64::MAX);
    p.step(Some((u64::MAX, u64::MAX - 9, false, 0)));
    assert!(!p.oracle.saved[&u64::MAX].live);
    assert_eq!(p.oracle.saved[&u64::MAX].total, u64::MAX);
    let base = 1u64 << 40;
    let mut p = Pair::new(base, 9);
    for pc in [base - 1, base + 9, base + (1 << 32), base + 8] {
        p.go(pc, base - 1, 0);
    }
    assert_eq!(p.oracle.saved.len(), 1);
    let mut p = Pair::new(0, 128);
    for i in 0..=40 {
        assert_eq!(p.go(100, 10, i * 128), i == 32);
    }
    p.step(None);
    p.go(100, 10, 10000);
    assert!(!p.go(100, 10, 20000));
    let mut cold = Pair::new(0, 128);
    for i in 0..1700 {
        assert!(!cold.go(100, 10, i * 18));
        assert!(!cold.go(100, 10, i * 18 + 6));
        assert!(!cold.step(Some((100, 10, false, i * 18 + 12))));
    }
    assert!(!cold.oracle.saved[&100].requested);
}

#[test]
fn repeated_crossing_activation_and_leave_match_every_field() {
    for seed in 1..=12u64 {
        let mut state = seed;
        let mut p = Pair::new(0, 400);
        let mut now = 0u64;
        for i in 0..1500 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            now = now.saturating_add((state >> 46) & 255);
            let pc = 100 + ((state >> 32) % 37);
            let x = (state >> 16) % 120;
            if i % 113 == 0 {
                p.step(None);
            } else {
                p.step(Some((pc, x, (state & 7) != 0, now)));
            }
        }
    }
}

#[test]
fn many_exceptions_removed_from_both_sides_and_reentered() {
    let mut p = Pair::new(0, 1024);
    p.go(100, 20, 0);
    p.go(800, 20, 1);
    for i in 0..128 {
        p.go(200 + (i * 53) % 131, 20, 2 + i);
    }
    assert!(p.actual.active.sides[END].exceptions.len() >= 125);
    // Give the records distinct saved headers and reactivate in reverse order;
    // a changed target, not a changed saved interval, enables this case.
    p.step(None);
    for i in 0..64 {
        p.go(400 + i, 30 + i, 200 + i);
    }
    p.step(None);
    for i in (0..64).rev() {
        p.go(400 + i, 100, 400 + i);
    }
    assert_eq!(p.actual.active.sides[HEADER].exceptions.len(), 63);
    for x in (30..100).rev() {
        p.go(1, x, 600 + x);
    }
    p.step(None);
    assert!(p.actual.active.nodes.is_empty());
    for side in &p.actual.active.sides {
        assert!(side.exceptions.is_empty());
    }
}

#[test]
fn threshold_crossings_do_not_rebuild_until_empty() {
    let mut pair = Pair::new(0, 2048);
    for round in 0..4 {
        for i in 0..INLINE as u64 {
            pair.go(1000 - i, i + 1, round * 1000 + i);
            assert_eq!(usize::from(pair.actual.active.inline_count), i as usize + 1);
        }
        // The innermost is the capacity+1 member. Each exit destination equals
        // its parent's closed upper endpoint; the indexed representation stays.
        let end = 1000 - INLINE as u64;
        for i in 0..50 {
            pair.go(end, INLINE as u64 + 1, round * 1000 + 100 + i);
            assert_eq!(pair.actual.active.inline_count, INDEXED);
            pair.go(0, end + 1, round * 1000 + 200 + i);
            assert_eq!(pair.actual.active.inline_count, INDEXED);
            assert_eq!(pair.actual.active.nodes.len(), INLINE);
        }
        if round % 2 == 0 {
            pair.go(0, 2000, round * 1000 + 600);
        } else {
            pair.step(None);
        }
        assert_eq!(pair.actual.active.inline_count, 0);
    }
}

#[test]
fn inline_saved_header_and_interior_removal_are_not_predictions() {
    let mut pair = Pair::new(0, 256);
    pair.go(100, 10, 0);
    pair.step(None);
    pair.go(120, 50, 1);
    pair.go(100, 80, 2);
    assert_eq!(pair.actual.active.inline_count, 2);
    pair.go(0, 30, 3);
    assert!(pair.oracle.saved[&100].live && !pair.oracle.saved[&120].live);
    pair.go(160, 12, 4);
    pair.go(140, 10, 5);
    assert_eq!(pair.actual.active.inline_count, 2);
    pair.go(0, 100, 6);
    assert!(pair.oracle.saved[&100].live);
    pair.go(0, 101, 7);
    assert!(!pair.oracle.saved[&100].live && pair.oracle.saved[&140].live);
}

#[test]
fn leaving_a_loop_does_not_earn_another_review_in_the_same_window() {
    let mut loops = HotLoops::new(0, 32);
    let mut reviews = Vec::new();
    for retired in 1..=4096 {
        loops.leave();
        if loops.observe_branch(10, 0, true, retired).unwrap().review {
            reviews.push(retired);
        }
    }
    let expected: Vec<_> = std::iter::once(1).chain((128..=4096).step_by(128)).collect();
    assert_eq!(reviews, expected);
}

#[test]
fn forward_branches_only_observe_exits_and_restarts_clear_all_credit() {
    let mut hot = HotLoops::new(0, 32);
    assert!(!hot.observes(1, 4));
    assert!(hot.observes(8, 4));
    assert!(hot.observes(8, 8));
    hot.branch(8, 4, true, 20);
    assert!(hot.observes(5, 12));
    hot.branch(5, 12, true, 21);
    assert!(!hot.observes(5, 12));
    hot.branch(8, 4, true, 23);
    hot.restart(1 << 32, 32);
    assert!(!hot.observes(5, 12));
    assert!(hot.profiles.is_empty());
    assert!(hot.index.get(8).is_none());
    hot.restart(0, 32);
    hot.branch(8, 4, true, 24);
    assert_eq!(hot.profiles.len(), 1);
    assert_eq!(hot.profiles[0].entries, 1);
}
