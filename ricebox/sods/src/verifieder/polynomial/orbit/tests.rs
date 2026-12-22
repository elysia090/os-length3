use super::super::{Alu, Cpu, FlagTest, ONE, Width};
use super::*;

fn query(orbit: &Orbit, state: &[u64; 16], length: u32, start: u32, budget: u32) -> Option<Event> {
    let mut buffer = [0; forms::CAPACITY];
    orbit.first(orbit.pack(state, &mut buffer), Grant { length, start, budget: budget.into() }).unwrap()
}

fn advance(orbit: &Orbit, state: &[u64; 16], n: u64) -> [u64; 16] {
    let mut buffer = [0; forms::CAPACITY];
    orbit.advance(state, orbit.pack(state, &mut buffer), n)
}

fn zero(r: usize, target: u64) -> ObservedForm {
    let mut g = Form::variable(r);
    g.add(ONE, target.wrapping_neg());
    ObservedForm::Zero(Divergence::Zero, g)
}

// Independent oracle: x_k = (5^k - 1) / 4 needs two extra low bits.
fn target(k: u32) -> u64 {
    (5u128.wrapping_pow(k).wrapping_sub(1) >> 2) as u64
}

fn example(goal: u64, multiplier: u64) -> Orbit {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = Form::variable(0).scale(multiplier);
    forms[0].add(ONE, 1);
    forms[1] = Form::variable(1).scale(2);
    let mut guard = Form::variable(0);
    guard.add(ONE, goal.wrapping_neg());
    Orbit::verify(&forms, 0, &[(0, ObservedForm::Zero(Divergence::Zero, guard))]).unwrap()
}

#[test]
fn only_the_observation_must_pass_and_the_entire_state_is_restored() {
    let mut state = [0; 16];
    state[1] = 1;
    state[15] = 123;
    for rank in [0, 1, 2, 63, 64, 255, 256, 257, 997, 1_048_889, u32::MAX - 1] {
        let orbit = example(target(rank), 5);
        let first = |budget| query(&orbit, &state, 1, 0, budget);
        assert_eq!(first(rank), None);
        assert_eq!(first(rank + 1), Some(Event { lap: rank.into(), position: 0 }));
        assert_eq!(orbit.guards[0].wider.get().is_some(), rank >= 256);
        let mut expected = state;
        expected[0] = target(rank);
        expected[1] = 1u64.checked_shl(rank).unwrap_or(0);
        assert_eq!(advance(&orbit, &state, rank.into()), expected);
    }
}

#[test]
fn a_transient_observation_preserves_every_preperiod_hit() {
    let budget = u32::MAX;
    // 2*x+1 stabilizes at -1, so no point on the orbit equals 2.
    assert_eq!(query(&example(2, 2), &[0; 16], 1, 0, budget), None);
    assert_eq!(query(&example(u64::MAX, 2), &[0; 16], 1, 0, budget), Some(Event { lap: 64, position: 0 }));
}

#[test]
fn multiple_guards_and_rebased_windows_match_a_direct_walk() {
    for n in [5u64, 9, 13, 33] {
        let mut forms = std::array::from_fn(Form::variable);
        forms[0] = Form::variable(0).scale(n);
        forms[0].add(ONE, 1);
        forms[1] = Form::variable(1).scale(2);
        let mut state = [0; 16];
        state[1] = 9;
        let mut x = 0u64;
        let samples: Vec<_> = (0..800)
            .map(|_| {
                let y = x;
                x = n.wrapping_mul(x).wrapping_add(1);
                y
            })
            .collect();
        for (a, b) in [(0, 401), (307, 307), (592, 310), (455, 745)] {
            let orbit = Orbit::verify(&forms, 0, &[(2, zero(0, samples[a])), (1, zero(0, samples[b]))]).unwrap();
            for start in 0..3 {
                let grant = Grant { length: 3, start, budget: 2100 };
                let expected = (start..start + grant.budget as u32).find_map(|i| {
                    let lap = i / 3;
                    let position = i % 3;
                    let value = samples[lap as usize];
                    (position == 2 && value == samples[a] || position == 1 && value == samples[b])
                        .then_some(Event { lap: u64::from(lap), position })
                });
                assert_eq!(query(&orbit, &state, 3, start, 2100), expected);
            }
        }
    }
}

#[test]
fn nonzero_only_needs_the_recurrence_prefix() {
    let mut orbit = example(0, 5);
    orbit.guards[0].unit.test = Test::Zero(Divergence::Nonzero);
    let budget = u32::MAX;
    assert_eq!(query(&orbit, &[0; 16], 1, 0, budget), Some(Event { lap: 1, position: 0 }));
    assert!(orbit.guards[0].wider.get().is_none());
}
#[test]
fn ordered_flags_are_the_same_after_compare_and_subtract() {
    let edges = [0, 1, 2, (1u64 << 63) - 1, 1u64 << 63, (1u64 << 63) + 1, u64::MAX - 1, u64::MAX];
    for op in [Alu::Compare, Alu::Sub] {
        for lhs in edges {
            for rhs in edges {
                let (_, flags) = Cpu::arithmetic_result(0x8d7, op, Width::Qword, lhs, rhs);
                let cpu = Cpu { flags, ..Cpu::default() };
                for cc in [2, 3, 6, 7, 12, 13, 14, 15] {
                    for quiet_taken in [false, true] {
                        let test = OrderTest::from_flags(FlagTest::for_condition(cc), (cc & 1 != 0) ^ quiet_taken)
                            .unwrap();
                        assert_eq!(test.order(lhs, rhs), cpu.condition(cc) != quiet_taken);
                    }
                }
            }
        }
    }
}

#[test]
fn scattered_coefficients_spill_without_changing_ring_cancellation() {
    let mut f = Form::default();
    for r in (0..16).rev() {
        f.add(forms::variable(r), u64::MAX);
    }
    for r in (0..16).filter(|r| *r != 7) {
        f.add(forms::variable(r), 1);
    }
    f.add(forms::variable(7), 2);
    assert!(f.is_variable(7));
    assert!(f.clone().is_variable(7));
    assert_eq!(f.multiply(&f).unwrap().value(&[u64::MAX; 16]), 1);
}

#[test]
fn ordered_clock_keeps_live_rank_zero_and_only_funded_coefficients() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0].add(ONE, 1);
    forms[1] = Form::variable(0);
    forms[1].add(ONE, 2);
    let test = OrderTest::from_flags(FlagTest::Borrow, false).unwrap();
    let claim = ObservedForm::Order(test, Box::new([Form::variable(0), Form::variable(1)]));
    let orbit = Orbit::verify(&forms, 0, &[(1, claim.clone())]).unwrap();
    let mut state = [0; 16];
    state[0] = 2;
    state[1] = 1;
    READS.set(0);
    assert_eq!(query(&orbit, &state, 2, 0, 2), None);
    assert_eq!(READS.get(), 2);
    assert_eq!(query(&orbit, &state, 2, 0, 4), Some(Event { lap: 1, position: 1 }));
    state[1] = 7;
    assert_eq!(query(&orbit, &state, 2, 0, 4), Some(Event { lap: 0, position: 1 }));

    forms[0] = Form::variable(0);
    forms[0].update(&Form::variable(2), false);
    forms[2].add(ONE, 1);
    let orbit = Orbit::verify(&forms, 0, &[(1, claim)]).unwrap();
    assert!(!orbit.guards[0].counted(&orbit));
    // Non-affine order is still executable. No unsupported floor sum is used.
    state[1] = 0;
    for i in 0..17 {
        state[2] = i;
        let mut current = state;
        let expected = (0..100).find(|_| {
            let less = current[0] < current[1];
            current[1] = current[0] + 2;
            current[0] += current[2];
            current[2] += 1;
            less
        });
        assert_eq!(query(&orbit, &state, 2, 0, 200).map(|e| e.lap), expected);
    }
}

#[test]
fn no_unfunded_coefficients_and_an_interrupted_clock_is_rebased() {
    let mut forms = std::array::from_fn(Form::variable);
    for r in [0, 1] {
        forms[r].add(ONE, 1);
    }
    let orbit = Orbit::verify(&forms, 0, &[(1, zero(0, 1)), (3, zero(1, 0))]).unwrap();
    for (start, budget, expected, samples) in [
        (0, 1, None, 0),
        (0, 2, None, 1),
        (0, 4, Some(Event { lap: 0, position: 3 }), 2),
        (3, 3, Some(Event { lap: 0, position: 3 }), 2),
    ] {
        READS.set(0);
        assert_eq!(query(&orbit, &[0; 16], 4, start, budget), expected);
        assert_eq!(READS.get(), samples);
    }
}

#[test]
fn first_nonzero_clips_zero_search_without_hiding_an_earlier_position() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0].add(ONE, 1);
    let nonzero = ObservedForm::Zero(Divergence::Nonzero, Form::variable(0));
    let orbit = Orbit::verify(&forms, 0, &[(1, zero(0, 1)), (3, nonzero)]).unwrap();
    assert_eq!(query(&orbit, &[0; 16], 4, 0, 5), None);
    assert_eq!(query(&orbit, &[0; 16], 4, 0, 8), Some(Event { lap: 1, position: 1 }));
    READS.set(0);
    assert_eq!(query(&orbit, &[4; 16], 4, 2, 1_000_000), Some(Event { lap: 0, position: 3 }));
    assert_eq!(READS.get(), 1);
}

#[test]
fn a_rank_zero_sample_cannot_be_substituted_with_an_overwritten_value() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[1] = Form::variable(0);
    forms[0].add(ONE, 1);
    let orbit = Orbit::verify(&forms, 0, &[(1, zero(1, 0))]).unwrap();
    let mut state = [0; 16];
    state[1] = 27;
    assert_eq!(query(&orbit, &state, 4, 0, 2), None);
    assert_eq!(query(&orbit, &state, 4, 0, 6), Some(Event { lap: 1, position: 1 }));
    assert_eq!(query(&orbit, &[0; 16], 4, 0, 6), Some(Event { lap: 0, position: 1 }));
}

#[test]
fn a_period_three_rotation_with_drift_skips_the_whole_budget() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = Form::variable(1);
    forms[1] = Form::variable(2);
    forms[2] = Form::variable(0);
    forms[2].add(ONE, 1);
    let n = 800_000_009u32;
    let orbit = Orbit::verify(&forms, 0, &[(0, zero(0, n.into()))]).unwrap();
    READS.set(0);
    assert_eq!(query(&orbit, &[0; 16], 1, 0, 3 * n), None);
    assert_eq!(query(&orbit, &[0; 16], 1, 0, 3 * n + 1), Some(Event { lap: u64::from(3 * n), position: 0 }));
    assert!(READS.get() < 3000);
    assert_eq!(&advance(&orbit, &[0; 16], u64::from(3 * n))[..3], &[u64::from(n); 3]);
}

#[test]
fn a_decaying_signal_stops_obstructing_an_unbounded_drift() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = Form::variable(0).scale(2);
    forms[1].add(ONE, 1);
    let n = 700_000_003u32;
    let mut g = Form::variable(0);
    g.update(&Form::variable(1), false);
    g.add(ONE, u64::from(n).wrapping_neg());
    let orbit = Orbit::verify(&forms, 0, &[(0, ObservedForm::Zero(Divergence::Zero, g))]).unwrap();
    let mut state = [0; 16];
    state[0] = 1;
    READS.set(0);
    assert_eq!(query(&orbit, &state, 1, 0, n + 1), Some(Event { lap: n.into(), position: 0 }));
    assert!(READS.get() < 2000);
    assert_eq!(advance(&orbit, &state, n.into())[0], 0);
}

#[test]
fn products_close_at_the_degree_the_lap_requires() {
    let mut forms = std::array::from_fn(Form::variable);
    let mut power = Form::single(ONE, 1);
    for degree in 1..=6 {
        power = power.multiply(&Form::variable(0)).unwrap();
        forms[1] = Form::variable(1);
        forms[1].update(&power, false);
        forms[0] = Form::variable(0);
        forms[0].add(ONE, 1);
        let expected: u64 = (0..113u64).map(|n| n.pow(degree)).sum();
        let orbit = Orbit::verify(&forms, 0, &[(0, zero(1, expected))]).unwrap();
        assert_eq!(query(&orbit, &[0; 16], 1, 0, 200).unwrap().lap, 113);
        assert_eq!(advance(&orbit, &[0; 16], 113)[1], expected);
    }
    forms[0] = Form::variable(0).multiply(&Form::variable(0)).unwrap();
    assert!(Orbit::verify(&forms, 0, &[]).is_none());
}

#[test]
fn maps_can_be_reused_across_live_inputs_and_odd_orders() {
    let mut seed = 63u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..128 {
        let mut forms = std::array::from_fn(Form::variable);
        for row in &mut forms[..3] {
            *row = Form::single(ONE, next());
            for j in 0..3 {
                row.add(forms::variable(j), next());
            }
        }
        let initial = std::array::from_fn(|_| next());
        let mut x = initial;
        let target = next() % 470;
        let values: Vec<_> = (0..500)
            .map(|_| {
                let sample = x;
                x = std::array::from_fn(|j| forms[j].value(&x));
                sample
            })
            .collect();
        let goal = values[target as usize][1];
        let orbit = Orbit::verify(&forms, 0, &[(0, zero(1, goal))]).unwrap();
        for from in [0, 3, 6, 11] {
            let wanted = values[from..].iter().position(|v| v[1] == goal);
            assert_eq!(query(&orbit, &values[from], 1, 0, 500 - from as u32).map(|e| e.lap as usize), wanted);
            for n in [0, 127, 128, 254, 127] {
                assert_eq!(advance(&orbit, &values[from], n as u64), values[from + n]);
            }
        }
    }
}

#[test]
fn the_period_of_hidden_words_does_not_limit_a_visible_rotation() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = Form::variable(1);
    forms[1] = Form::variable(2);
    forms[2] = Form::variable(0);
    forms[2].add(ONE, 1);
    // The hidden 11-word recurrence has period 2047 modulo 2.
    for i in 3..13 {
        forms[i] = Form::variable(i + 1);
    }
    forms[13] = Form::variable(3);
    forms[13].update(&Form::variable(5), false);
    let mut state = [0; 16];
    state[3] = 1;
    let n = 100_003u32;
    let orbit = Orbit::verify(&forms, 0, &[(0, zero(0, n.into()))]).unwrap();
    READS.set(0);
    assert_eq!(query(&orbit, &state, 1, 0, 3 * n + 1), Some(Event { lap: u64::from(3 * n), position: 0 }));
    assert!(READS.get() < 4000);
    let mut direct = state;
    for _ in 0..3 * n {
        let next = direct[3].wrapping_add(direct[5]);
        direct[3..14].rotate_left(1);
        direct[13] = next;
    }
    assert_eq!(&advance(&orbit, &state, u64::from(3 * n))[3..], &direct[3..]);
}

#[test]
fn unresolved_orders_walk_together_and_stop_at_the_first_position() {
    let mut forms = std::array::from_fn(Form::variable);
    // This sequence has a residual beyond the bounded difference table.
    forms[0] = forms[0].scale(3);
    forms[0].add(ONE, 1);
    let square = Form::variable(0).multiply(&Form::variable(0)).unwrap();
    let test = OrderTest { bias: 0, reverse: false, want_less: true };
    let absent = ObservedForm::Order(test, Box::new([square.clone(), Form::default()]));
    let early = ObservedForm::Order(test, Box::new([Form::default(), square]));
    let orbit = Orbit::verify(&forms, 0, &[(0, absent), (1, early)]).unwrap();
    let mut inputs = [0; forms::CAPACITY];
    let x = orbit.pack(&[0; 16], &mut inputs);
    let grant = Grant { length: 2, start: 0, budget: 2_000_000 };
    assert!(matches!(orbit.search(x, grant, false), Ok(Search::NeedsWalk)));
    READS.set(0);
    assert_eq!(query(&orbit, &[0; 16], 2, 0, 2_000_000), Some(Event { lap: 1, position: 1 }));
    assert!(READS.get() < 20);
}

fn less(a: Form, b: Form) -> ObservedForm {
    let test = OrderTest { bias: 0, reverse: false, want_less: true };
    ObservedForm::Order(test, Box::new([a, b]))
}

#[test]
fn a_quadratic_order_offers_the_first_boundary_and_respects_every_window() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0].add(ONE, 1);
    let square = Form::variable(0).multiply(&Form::variable(0)).unwrap();
    for n in [1u64, 3, 70, 2_000_003, 500_000_001] {
        let limit = Form::single(ONE, n * n - 1);
        let claims = [(0, less(square.clone(), Form::default())), (1, less(limit, square.clone()))];
        let orbit = Orbit::verify(&forms, 0, &claims).unwrap();
        let mut buf = [0; forms::CAPACITY];
        let x = orbit.pack(&[0; 16], &mut buf);
        for start in 0..2 {
            for offset in [-1, 0, 1] {
                let budget = (2 * n + 2 - u64::from(start)).wrapping_add_signed(offset);
                let grant = Grant { length: 2, start, budget };
                let expected = (offset >= 0).then_some(Event { lap: n, position: 1 });
                VISITS.set(0);
                assert!(matches!(orbit.search(x, grant, false), Ok(Search::Known(hit)) if hit == expected));
                assert_eq!(orbit.first(x, grant).unwrap(), expected);
                assert!(VISITS.get() <= 2);
            }
        }
    }
}

#[test]
fn repeated_opaque_prefixes_only_pay_for_the_extension() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = forms[0].scale(3);
    forms[1].add(ONE, 1); // A changing hidden word must not invalidate this observation.
    // A three-phase gap of 1, 2, 1 remains opaque to two-phase bounds.
    forms[2] = Form::variable(3);
    forms[3] = Form::variable(4);
    forms[4] = Form::variable(2);
    let mut moving = Form::variable(0);
    moving.update(&Form::variable(2), true);
    let mut previous = Form::variable(0);
    previous.add(ONE, u64::MAX);
    for (rhs, bounded) in [(moving, false), (previous, true), (Form::single(ONE, 2), true)] {
        let orbit = Orbit::verify(&forms, 0, &[(0, less(Form::variable(0), rhs))]).unwrap();
        let mut state = [5; 16];
        state[2..5].copy_from_slice(&[1, 2, 1]);
        VISITS.set(0);
        for budget in [113, 97, 10_000, 122, 20_000, 20_000] {
            state[1] += 1;
            assert_eq!(query(&orbit, &state, 1, 0, budget), None);
            assert_eq!(advance(&orbit, &state, budget.into())[1], state[1] + u64::from(budget));
        }
        if bounded {
            assert_eq!(VISITS.get(), 0);
        } else {
            assert_eq!(VISITS.get(), 20_000);
        }
        state[0] = 0;
        assert_eq!(query(&orbit, &state, 1, 0, 20_000), Some(Event { lap: 0, position: 0 }));
    }
}

#[test]
fn matching_word_prefixes_must_cover_the_recurrence() {
    let mut forms = std::array::from_fn(Form::variable);
    for i in 0..3 {
        forms[i] = Form::variable(i + 1);
    }
    forms[3] = forms[3].scale(3);
    let orbit = Orbit::verify(&forms, 0, &[(0, less(Form::variable(0), Form::single(ONE, 1)))]).unwrap();
    let mut state = [1; 16];
    assert_eq!(query(&orbit, &state, 1, 0, 2000), None);
    state[3] = 0;
    assert_eq!(query(&orbit, &state, 1, 0, 2000), Some(Event { lap: 3, position: 0 }));
}

#[test]
fn a_projected_cycle_terminates_despite_full_width_hidden_drift() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = forms[0].scale(3);
    forms[1].add(ONE, 1);
    // A three-phase gap of 1, 2, 1 remains opaque to two-phase bounds.
    forms[2] = Form::variable(3);
    forms[3] = Form::variable(4);
    forms[4] = Form::variable(2);
    let mut moving = Form::variable(0);
    moving.update(&Form::variable(2), true);
    let mut previous = Form::variable(0);
    previous.add(ONE, u64::MAX);
    for (rhs, bounded) in [(moving, false), (previous, true), (Form::single(ONE, 2 << 50), true)] {
        let orbit = Orbit::verify(&forms, 0, &[(0, less(Form::variable(0), rhs))]).unwrap();
        let mut state = [0; 16];
        state[2..5].copy_from_slice(&[1, 2, 1]);
        state[0] = 5 << 50; // period 4096 in the observed word, 2^64 in the state
        VISITS.set(0);
        let n = 1_000_001;
        assert_eq!(query(&orbit, &state, 1, 0, n), None);
        if bounded {
            assert_eq!(VISITS.get(), 0);
        } else {
            assert!((4096..50_000).contains(&VISITS.get()), "{}", VISITS.get());
        }
        let out = advance(&orbit, &state, u64::from(n));
        assert_eq!(out[0], 3u64.wrapping_pow(n).wrapping_mul(state[0]));
        assert_eq!(out[1], u64::from(n));
        // A larger budget must not rediscover a proved observation cycle.
        // The hidden word can keep changing. Offers must use the same proof.
        state[1] = 71;
        VISITS.set(0);
        for budget in [n + 1, n - 1, u32::MAX] {
            let mut buf = [0; forms::CAPACITY];
            let x = orbit.pack(&state, &mut buf);
            let grant = Grant { length: 1, start: 0, budget: budget.into() };
            assert!(matches!(orbit.search(x, grant, false), Ok(Search::Known(None))));
            assert_eq!(orbit.first(x, grant).unwrap(), None);
        }
        assert_eq!(VISITS.get(), 0);
        state[0] = 0;
        assert_eq!(query(&orbit, &state, 1, 0, n), Some(Event { lap: 0, position: 0 }));
    }
}

#[test]
fn a_short_nonzero_window_does_not_force_a_scan_to_a_late_order_boundary() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0].add(ONE, 1);
    forms[1] = forms[1].scale(3);
    let n = 100_003u64;
    let square = Form::variable(0).multiply(&Form::variable(0)).unwrap();
    let absent = ObservedForm::Zero(Divergence::Nonzero, Form::variable(1));
    let later = less(Form::single(ONE, n * n - 1), square);
    let orbit = Orbit::verify(&forms, 0, &[(0, absent), (1, later)]).unwrap();
    VISITS.set(0);
    assert_eq!(query(&orbit, &[0; 16], 2, 0, 400_000), Some(Event { lap: n, position: 1 }));
    assert_eq!(VISITS.get(), orbit.keys.len() + 1);
}

#[test]
fn fixed_low_bits_exclude_whole_windows_despite_high_word_wrap() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = forms[0].scale(3);
    for t in [0, 1, 7, 30, 50] {
        let mut state = [0; 16];
        state[0] = 1 << t;
        let bound = Form::single(ONE, state[0]);
        let upper = Form::single(ONE, state[0].wrapping_neg());
        let x = Form::variable(0);
        let claims = [(0, less(x.clone(), bound)), (1, less(upper, x)), (2, zero(0, 0))];
        let orbit = Orbit::verify(&forms, 0, &claims).unwrap();
        VISITS.set(0);
        assert_eq!(query(&orbit, &state, 3, 0, u32::MAX), None);
        assert_eq!(VISITS.get(), 0);
        state[0] = 0;
        assert_eq!(query(&orbit, &state, 3, 0, u32::MAX), Some(Event { lap: 0, position: 0 }));
    }
}

#[test]
fn phase_and_difference_bounds_match_wrapping_orders() {
    let mut seed = 0x42a1c6701u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut n = 0;
    for (a, b) in [(3u64, 3u64), (3, 5), (5, 9), (1, 7), (7, 1), (2, 6), (0, 3), (u64::MAX, 7)] {
        for bias in [0, 1u64 << 63] {
            for reverse in [false, true] {
                for want_less in [false, true] {
                    let test = OrderTest { bias, reverse, want_less };
                    let mut forms = std::array::from_fn(Form::variable);
                    forms[0] = forms[0].scale(a);
                    forms[1] = forms[1].scale(b);
                    let claim = ObservedForm::Order(test, Box::new([Form::variable(0), Form::variable(1)]));
                    let orbit = Orbit::verify(&forms, 0, &[(0, claim)]).unwrap();
                    for i in 0..64 {
                        let mut state = [0; 16];
                        state[0] = if i == 0 { 5 } else { next() };
                        state[1] = match i % 4 {
                            0 => state[0],
                            1 => 2,
                            2 => 0,
                            _ => next(),
                        };
                        let (mut x, mut y) = (state[0], state[1]);
                        let expected = (0..257).find(|_| {
                            let (l, r) = if reverse { (y, x) } else { (x, y) };
                            let lt = if bias == 0 { l < r } else { (l as i64) < (r as i64) };
                            x = x.wrapping_mul(a);
                            y = y.wrapping_mul(b);
                            lt == want_less
                        });
                        assert_eq!(query(&orbit, &state, 1, 0, 257).map(|h| h.lap), expected);
                        n += 1;
                    }
                }
            }
        }
    }
    assert_eq!(n, 4096);
}

#[test]
fn equal_observations_may_have_different_rows_but_must_agree_for_a_full_recurrence() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = forms[0].scale(3);
    forms[1] = forms[1].scale(3);
    forms[1].update(&Form::variable(2), false);
    forms[2] = Form::variable(3);
    forms[3] = Form::variable(4);
    let mut state = [0; 16];
    state[0] = 5;
    state[1] = 5;
    for rhs in [0, 1] {
        let orbit = Orbit::verify(&forms, 0, &[(0, less(Form::variable(0), Form::variable(rhs)))]).unwrap();
        VISITS.set(0);
        assert_eq!(query(&orbit, &state, 1, 0, u32::MAX), None);
        assert_eq!(VISITS.get(), 0);
        if rhs == 1 {
            state[4] = 1;
            assert_eq!(query(&orbit, &state, 1, 0, 100), Some(Event { lap: 3, position: 0 }));
        }
    }
}

#[test]
fn correlated_words_keep_the_carry_at_both_ends() {
    let mut forms = std::array::from_fn(Form::variable);
    forms[0] = forms[0].scale(3);
    for bias in [0, 1 << 63] {
        for want_less in [false, true] {
            for reverse in [false, true] {
                let order = OrderTest { bias, want_less, reverse };
                for delta in [1, 2, 5, 7, u64::MAX, u64::MAX - 5] {
                    let mut rhs = Form::variable(0);
                    rhs.add(ONE, delta);
                    let claim = ObservedForm::Order(order, Box::new([Form::variable(0), rhs]));
                    let orbit = Orbit::verify(&forms, 0, &[(0, claim)]).unwrap();
                    for seed in [0, 1, 5, 7, (1 << 63) - 1, 1 << 63, u64::MAX - 2, u64::MAX] {
                        let mut state = [0; 16];
                        state[0] = seed;
                        let mut x = seed;
                        let expected = (0..513).find(|_| {
                            let hit = order.order(x, x.wrapping_add(delta));
                            x = x.wrapping_mul(3);
                            hit
                        });
                        assert_eq!(query(&orbit, &state, 1, 0, 513).map(|h| h.lap), expected);
                    }
                }
            }
        }
    }
}
