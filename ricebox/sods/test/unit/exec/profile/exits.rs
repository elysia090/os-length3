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

fn check_side(side: &Side) {
    assert!(side.levels.len() <= side.endpoints.len());
    for pair in side.levels.windows(2) {
        assert!(pair[0].bound < pair[1].bound && pair[0].since < pair[1].since);
    }
    assert!(side.levels.iter().all(|l| side.endpoints.contains(&l.bound)));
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
                    streak: if ix.contains(o) { o.streak } else { 0 },
                    last: o.last_retired,
                    live: ix.contains(o),
                    requested: o.requested,
                },
                "archive at {e:?}"
            );
        }
        let live = self.oracle.saved.values().filter(|s| s.live).count();
        assert!(!ix.is_empty() || live == 0);
        assert_eq!(ix.header.levels.is_empty(), ix.end.levels.is_empty());
        check_side(&ix.header);
        check_side(&ix.end);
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
    for i in 0..=8 {
        p.go(170 + i, 0, 0);
    }
    p.go(120, 50, 1);
    p.go(100, 80, 2);
    p.go(0, 30, 3);
    assert!(p.oracle.saved[&100].live && !p.oracle.saved[&120].live);
    // Save an endpoint between two others, remove it by the opposite side,
    // then pass the retired upper end.
    p.step(None);
    for i in 0..=8 {
        p.go(170 + i, 0, 3);
    }
    p.go(50, 0, 4);
    p.go(120, 50, 5);
    p.go(90, 40, 6);
    // The previous 120 interval was closed by 40. Start it again and
    // insert another end between 90 and 120 with all headers still live.
    p.go(120, 50, 7);
    p.go(110, 60, 8);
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
    for x in (30..100).rev() {
        p.go(1, x, 600 + x);
    }
    p.step(None);
    assert!(p.actual.active.is_empty());
}

#[test]
fn repeated_exits_at_the_same_boundary_reuse_the_prefix() {
    let mut pair = Pair::new(0, 2048);
    for round in 0..4 {
        for i in 0..8 {
            pair.go(1000 - i, i + 1, round * 1000 + i);
            assert_eq!(pair.actual.active.header.levels.len(), i as usize + 1);
        }
        // Each exit destination equals its parent’s inclusive upper endpoint.
        let end = 1000 - 8;
        for i in 0..50 {
            pair.go(end, 9, round * 1000 + 100 + i);
            assert_eq!(pair.actual.active.end.levels.len(), 9);
            pair.go(0, end + 1, round * 1000 + 200 + i);
            assert_eq!(pair.actual.active.end.levels.len(), 8);
        }
        if round % 2 == 0 {
            pair.go(0, 2000, round * 1000 + 600);
        } else {
            pair.step(None);
        }
        assert!(pair.actual.active.is_empty());
    }
}

#[test]
fn saved_header_and_interior_removal_are_not_predictions() {
    let mut pair = Pair::new(0, 256);
    pair.go(100, 10, 0);
    pair.step(None);
    pair.go(120, 50, 1);
    pair.go(100, 80, 2);
    assert_eq!(pair.actual.profiles.iter().filter(|p| pair.actual.active.contains(p)).count(), 2);
    pair.go(0, 30, 3);
    assert!(pair.oracle.saved[&100].live && !pair.oracle.saved[&120].live);
    pair.go(160, 12, 4);
    pair.go(140, 10, 5);
    assert_eq!(pair.actual.profiles.iter().filter(|p| pair.actual.active.contains(p)).count(), 2);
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
fn parking_a_window_keeps_its_history_but_ends_the_active_streak() {
    let mut hot = HotLoops::new(0, 32);
    assert!(!hot.observes(1, 4));
    assert!(hot.observes(8, 4));
    assert!(hot.observes(8, 8));
    hot.branch(8, 4, true, 20);
    assert!(hot.observes(5, 12));
    hot.branch(5, 12, true, 21);
    assert!(!hot.observes(5, 12));
    hot.branch(8, 4, true, 23);
    hot.branch(8, 4, true, 29);
    assert_eq!(hot.profiles[0].streak, 6);
    hot.leave();
    assert!(!hot.observes(5, 12));
    assert!(!hot.active.contains(&hot.profiles[0]));

    let base = 1 << 32;
    let mut other = HotLoops::new(base, 32);
    assert!(other.profiles.is_empty());
    assert!(other.index.get(8).is_none());
    other.branch(base + 8, base + 4, true, 34);
    assert_eq!(other.profiles[0].entries, 1);

    hot.branch(8, 4, true, 9000);
    assert_eq!(hot.profiles.len(), 1);
    assert_eq!(hot.profiles[0].entries, 3);
    assert_eq!(hot.profiles[0].total, 6);
    assert_eq!(hot.profiles[0].streak, 0);
}

#[test]
fn clipping_before_a_new_endpoint_is_known_cannot_revive_a_streak() {
    let mut p = Pair::new(0, 256);
    p.go(200, 1, 1);
    p.go(170, 90, 2);
    p.go(170, 90, 7);
    p.go(0, 50, 8);
    p.go(180, 45, 9);
    p.go(160, 70, 10);
    p.go(170, 90, 11);
    assert_eq!(p.oracle.saved[&170].entries, 2);
    assert_eq!(p.oracle.saved[&170].streak, 0);
    p.go(0, 175, 12);
    p.go(175, 92, 13);
    p.go(170, 90, 14);
    assert_eq!(p.oracle.saved[&170].entries, 3);
}

#[test]
fn one_transfer_discards_thousands_of_nested_intervals_without_touching_profiles() {
    let n = 4096;
    let mut h = HotLoops::new(0, 4 * n as u32);
    for i in 0..n {
        h.branch(3 * n - i, i + 1, true, 2 * i);
        h.branch(3 * n - i, i + 1, true, 2 * i + 1);
    }
    assert_eq!(h.active.header.levels.len(), n as usize);
    assert_eq!(h.active.end.levels.len(), n as usize);
    h.branch(0, 3 * n, true, 2 * n);
    assert_eq!(h.active.end.levels.len(), 1);
    for (i, p) in h.profiles.iter().enumerate() {
        assert_eq!(h.active.contains(p), i == 0);
        assert_eq!(p.streak, 1);
        assert_eq!(p.since, i as u64 + 1);
    }
    h.leave();
    h.branch(2 * n + 1, n, true, 3 * n);
    assert_eq!(h.profiles.last().unwrap().streak, 0);
    assert_eq!(h.profiles.last().unwrap().entries, 2);
    assert!(!h.active.contains(&h.profiles[0]));
}

#[test]
fn short_calls_earn_one_review_without_changing_the_ordinary_threshold() {
    let mut loops = HotLoops::new(0, 4096);
    let mut count = 0;
    for i in 0..512 {
        let t = i * 256;
        let first = loops.observe_branch(40, 0, true, t).unwrap();
        assert!(!first.recurring && !first.ordinary);
        let lap = loops.observe_branch(40, 0, true, t + 16).unwrap();
        assert!(!lap.ordinary);
        if lap.recurring {
            count += 1;
            assert_eq!((i + 1) * 16, super::super::COLD_WORK);
        }
        loops.observe_branch(40, 0, false, t + 30);
        loops.leave();
    }
    assert_eq!(count, 1);
}
