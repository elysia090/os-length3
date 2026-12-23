//! Positive native x86-64 observations. Restore MXCSR before returning to Rust.
use super::*;

mod conversion {
    #[test]
    fn scalar_integer_rounding_matches_native_positive_oracle() {
        use std::arch::asm;
        let mut seed = 0x346fe334a53898d2u64;
        let mut cases = vec![
            0,
            1,
            -1,
            i64::MIN,
            i64::MAX,
            i32::MIN as i64,
            i32::MAX as i64,
        ];
        for bit in 0..63 {
            for d in -3i64..=3 {
                let x = (1i64 << bit).wrapping_add(d);
                cases.push(x);
                cases.push(x.wrapping_neg());
            }
        }
        for _ in 0..2048 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            cases.push(seed as i64);
        }
        let mut count = 0;
        for x in cases {
            for mode in 0..4 {
                for narrow in [true, false] {
                    let input = if narrow { i64::from(x as i32) } else { x };
                    let control = 0x1f80u32 | (mode << 13) | 4;
                    let (mut before, mut after) = (0u32, 0u32);
                    let actual: u64;
                    macro_rules! run {
                ($op:literal) => ({
                  // Masked conversion of one owned scalar; restore test
                  // thread MXCSR before returning to Rust.
                  unsafe { asm!(
                    "stmxcsr dword ptr [{before}]", "ldmxcsr dword ptr [{control}]",
                    $op, "movq {out}, xmm1", "stmxcsr dword ptr [{after}]",
                    "ldmxcsr dword ptr [{before}]",
                    before=in(reg) &mut before, control=in(reg) &control,
                    after=in(reg) &mut after, val=in(reg) input, out=out(reg) actual,
                    out("xmm1") _, options(nostack)); }
                })
              }
                    if narrow {
                        run!("cvtsi2sd xmm1, {val:e}");
                    } else {
                        run!("cvtsi2sd xmm1, {val}");
                    }
                    let (bits, inexact) = super::signed_to_f64_bits(input, mode);
                    assert_eq!(bits, actual, "x={input} rc={mode} s32={narrow}");
                    assert_eq!(
                        control | (if inexact { 32 } else { 0 }),
                        after,
                        "precision/sticky state x={input} rc={mode}"
                    );
                    count += 1;
                }
            }
        }
        println!("native CVTSI2SD s32/s64 x 4 rounding modes: {count} result+MXCSR pairs");
    }
}

mod normal_math_native_oracle {
    use std::arch::asm;
    // MXCSR is restored before this asm block returns. Both exception masks
    // are enabled during host observation: positive numerical tests only.
    fn run(a: u64, b: u64, op: u8, control: u32) -> (u64, u32) {
        let (mut saved, mut status) = (0u32, 0u32);
        let bits: u64;
        macro_rules! calc {($ins:literal)=>({unsafe{asm!(
            "stmxcsr dword ptr [{saved}]","ldmxcsr dword ptr [{control}]","movq xmm1,{a}","movq xmm2,{b}",
            $ins,"movq {val},xmm1","stmxcsr dword ptr [{after}]","ldmxcsr dword ptr [{saved}]",
            saved=in(reg)&mut saved,control=in(reg)&control,after=in(reg)&mut status,
            a=in(reg)a,b=in(reg)b,val=out(reg)bits,out("xmm1") _,out("xmm2") _,options(nostack));}})}
        match op {
            0 => calc!("addsd xmm1,xmm2"),
            1 => calc!("mulsd xmm1,xmm2"),
            2 => calc!("subsd xmm1,xmm2"),
            _ => calc!("divsd xmm1,xmm2"),
        };
        (bits, status)
    }
    #[test]
    fn dividing_normals_rounds_from_the_exact_remainder() {
        let mut seed = 0x88cd03d6632ed1abu64;
        let mut draw = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut samples = vec![
            (0, 1f64.to_bits()),
            (1 << 63, (-1f64).to_bits()),
            (1f64.to_bits(), 3f64.to_bits()),
            (37f64.to_bits(), 10f64.to_bits()),
        ];
        for e in [1u64, 3, 300, 900, 1022, 1023, 1024, 1500, 2045, 2046] {
            for f in [1u64, 1022, 1023, 1024, 2046] {
                for (x, y) in [
                    (0, 1),
                    (1, 0),
                    (1, 1),
                    (1u64 << 51, (1u64 << 52) - 1),
                    ((1u64 << 52) - 1, 0),
                    ((1u64 << 52) - 1, (1u64 << 52) - 1),
                ] {
                    let (a, b) = ((e << 52) | x, (f << 52) | y);
                    samples.extend([(a, b), (a | (1 << 63), b), (a, b | (1 << 63))]);
                }
            }
        }
        let m = (1u64 << 63) | ((1u64 << 52) - 1);
        for _ in 0..1000 {
            let a = draw();
            let b = draw();
            samples.push((
                (a & m) | ((1 + ((a >> 52) % 2046)) << 52),
                (b & m) | ((1 + ((b >> 52) % 2046)) << 52),
            ));
        }
        let mut count = 0;
        let mut deferred = 0;
        for (a, b) in samples {
            for rc in 0..4 {
                let Some((x, pe)) = super::normal_scalar_math(a, b, 3, rc) else {
                    deferred += 1;
                    continue;
                };
                for dm in [0, 1 << 6, 1 << 15, (1 << 6) | (1 << 15)] {
                    let csr = 0x1f80 | rc << 13 | dm | 4;
                    assert_eq!(
                        run(a, b, 3, csr),
                        (x, csr | if pe { 32 } else { 0 }),
                        "a={a:016x} b={b:016x} rc={rc} dm={dm}"
                    );
                    count += 1;
                }
            }
        }
        assert!(super::normal_scalar_math(1f64.to_bits(), 0, 3, 0).is_none());
        assert!(count > 18000);
        println!(
            "normal DIVSD native quotient bits+MXCSR: {count}; {deferred} refused exponent-domain combinations before DAZ/FTZ expansion"
        );
    }
    #[test]
    fn normals_round_once_with_native_status() {
        const S: u64 = 1u64 << 63;
        let mut cand = vec![(0, 0), (0, S), (S, S)];
        // Exact tie and either side of tie, both parities and both signs;
        // cancellation around 1, 2^k exponent changes and wide exponent gaps.
        for e in [3u64, 100, 446, 900, 1022, 1023, 1024, 1400, 1950, 2044] {
            for frac in [0, 1, (1u64 << 52) - 1] {
                for gap in [0u64, 1, 52, 53, 54, 69, 70, 71, 72, 120] {
                    if e <= gap {
                        continue;
                    }
                    for delta in [0, 1, (1u64 << 52) - 1] {
                        let a = (e << 52) | frac;
                        let b = ((e - gap) << 52) | delta;
                        for (x, y) in [
                            (a, b),
                            (a, b | S),
                            (a | S, b),
                            (a | S, b | S),
                            (b, a),
                            (b, a | S),
                        ] {
                            cand.push((x, y));
                        }
                    }
                }
            }
        }
        let mut rng = 0xd1b54a32d192ed03u64;
        let mut draw = || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        for _ in 0..1000 {
            let a = draw();
            let b = draw();
            let mask = ((1u64 << 52) - 1) | S;
            cand.push((
                (a & mask) | ((1 + ((a >> 52) % 2046)) << 52),
                (b & mask) | ((1 + ((b >> 52) % 2046)) << 52),
            ));
        }
        let mut tested = 0u64;
        let mut deferred = 0u64;
        for (a, b) in cand {
            for rc in 0..4 {
                for op in 0..3 {
                    let Some((want, pe)) = super::normal_scalar_math(a, b, op, rc) else {
                        deferred += 1;
                        continue;
                    };
                    for support in [0, 1 << 6, 1 << 15, (1 << 6) | (1 << 15)] {
                        let mxcsr = 0x1f80 | (rc << 13) | support | 4;
                        let (res, st) = run(a, b, op, mxcsr);
                        assert_eq!(
                            (res, st),
                            (want, mxcsr | if pe { 32 } else { 0 }),
                            "a={a:016x} b={b:016x} rc={rc} op={op} denormMode={support}"
                        );
                        tested += 1;
                    }
                }
            }
        }
        // Input subnormal, true subnormal result, true overflow and NaN are
        // intentionally outside this candidate. No f64 result is fabricated.
        for (a, b, op) in [
            (1u64, 0, 0),
            (1u64 << 52, 1u64 << 52, 1),
            (0x7fef_ffff_ffff_ffff, 0x4000_0000_0000_0000, 1),
            (0x7ff8_0000_0000_0001, 0, 0),
        ] {
            assert!(super::normal_scalar_math(a, b, op, 0).is_none());
        }
        assert!(tested > 150_000);
        println!(
            "normal binary64 add/mul/sub: {tested} native result+MXCSR pairs, {deferred} pre-refused exponent-domain combinations before DAZ/FTZ expansion"
        );
    }
}

mod trunc_native_oracle {
    #[test]
    fn truncate_defined_signed_result_and_status() {
        use std::arch::asm;
        let mut inputs = vec![
            0,
            1u64 << 63,
            0x7ff0000000000000,
            0x7ff8000012345678,
            0x7ff0000012345678,
        ];
        for k in [
            -1022i32, -1000, -55, -1, 0, 1, 15, 30, 31, 32, 52, 53, 62, 63, 64, 100, 1023,
        ] {
            let head = ((k + 1023) as u64) << 52;
            for v in [head, head + 1, head + ((1u64 << 52) - 1), head - 1] {
                inputs.push(v);
                inputs.push(v | (1u64 << 63));
            }
        }
        let mut seed = 0x199b674fe3da7834u64;
        for _ in 0..700 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            inputs.push(seed);
        }
        let mut count = 0;
        for a in inputs {
            for w in [32, 64] {
                for rc in 0..4 {
                    for modes in [0, 1 << 6, 1 << 15, (1 << 6) | (1 << 15)] {
                        let Some((value, flags)) = super::truncate_double(a, w) else {
                            continue;
                        };
                        let ctl = 0x1f80 | rc << 13 | modes | 4;
                        let (mut old, mut after) = (0u32, 0u32);
                        let val: u64;
                        macro_rules! op {($op:literal)=>({unsafe{asm!(
                "stmxcsr dword ptr [{old}]","ldmxcsr dword ptr [{ctl}]","movq xmm2,{a}",$op,
                "stmxcsr dword ptr [{after}]","ldmxcsr dword ptr [{old}]",
                a=in(reg)a,ctl=in(reg)&ctl,old=in(reg)&mut old,after=in(reg)&mut after,
                val=out(reg)val,out("xmm2") _,options(nostack));}})}
                        if w == 32 {
                            op!("cvttsd2si {val:e},xmm2");
                        } else {
                            op!("cvttsd2si {val},xmm2");
                        }
                        assert_eq!(
                            (val, after),
                            (value, ctl | flags),
                            "x={a:016x},w={w},rc={rc},daz/ftz={modes}"
                        );
                        count += 1;
                    }
                }
            }
        }
        assert!(count > 24000);
        println!("CVTTSD2SI s32/s64 result+MXCSR native pairs: {count}");
    }
}

#[test]
fn ordered_comparison_and_max_match_native() {
    use std::arch::asm;
    const SIGN: u64 = 1 << 63;
    let vals = [
        0,
        SIGN,
        (-3.5f64).to_bits(),
        3.5f64.to_bits(),
        f64::INFINITY.to_bits(),
        f64::NEG_INFINITY.to_bits(),
        0x7ff8_0000_0000_0123,
        0x7ff0_0000_0000_0456,
    ];
    // Both control modes use masked exceptions, with a preexisting sticky bit.
    // Compare only the arithmetic RFLAGS (not host IF) and preserve raw MAX input bits.
    for csr in [0x1f84u32, 0x9fc4] {
        for a in vals {
            for b in vals {
                for signaling in [false, true] {
                    let (mut saved, mut after) = (0u32, 0u32);
                    let flags: u64;
                    macro_rules! cmp {
                        ($instruction:literal) => {
                            unsafe { asm!(
                                "stmxcsr [{saved}]", "ldmxcsr [{csr}]", "movq xmm0, {a}", "movq xmm1, {b}",
                                $instruction, "pushfq", "pop {flags}", "stmxcsr [{after}]", "ldmxcsr [{saved}]",
                                csr=in(reg)&csr, saved=in(reg)&mut saved, after=in(reg)&mut after,
                                a=in(reg)a, b=in(reg)b, flags=out(reg)flags, out("xmm0") _, out("xmm1") _); }
                        }
                    }
                    if signaling {
                        cmp!("comisd xmm0, xmm1");
                    } else {
                        cmp!("ucomisd xmm0, xmm1");
                    }
                    assert_eq!(
                        compare_scalar_doubles(a, b, signaling, csr),
                        Some((flags & crate::arch::x86::ARITHMETIC, after))
                    );
                }
                let (mut saved, mut after) = (0u32, 0u32);
                let result: u64;
                unsafe {
                    asm!(
                    "stmxcsr [{saved}]", "ldmxcsr [{csr}]", "movq xmm0, {a}", "movq xmm1, {b}",
                    "maxsd xmm0, xmm1", "movq {result}, xmm0", "stmxcsr [{after}]", "ldmxcsr [{saved}]",
                    csr=in(reg)&csr, saved=in(reg)&mut saved, after=in(reg)&mut after, a=in(reg)a, b=in(reg)b,
                    result=out(reg)result, out("xmm0") _, out("xmm1") _, options(nostack));
                }
                let (f, c) = compare_scalar_doubles(a, b, true, csr).unwrap();
                assert_eq!((if f == 0 { a } else { b }, c), (result, after));
            }
        }
    }
}

#[test]
fn single_precision_reports_only_actual_rounding_loss() {
    for (a,b,flags) in [(2f32, -1f32, 0), (1., -1., 0), (1., 1e-30, 32), (1e-30, 1., 32)] {
        let (value, _, csr) = single(0x58, a.to_bits(), b.to_bits().into(), 4, 0x1f80).unwrap();
        assert_eq!(value, (a + b).to_bits());
        assert_eq!(csr, 0x1f80 | flags);
    }
}
