//! Positive native x86-64 observations. Restore MXCSR before returning to Rust.
use super::*;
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
