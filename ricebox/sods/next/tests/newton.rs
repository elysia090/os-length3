use sods_verifieder::verifieder::{classify_newton, NewtonError, NewtonEvidence};
use std::fmt::Write;

fn dot(row: &[u64], x: &[u64]) -> u64 {
    let (&offset, coeffs) = row.split_last().unwrap();
    coeffs.iter().zip(x).fold(offset, |acc, (&a, &v)| acc.wrapping_add(a.wrapping_mul(v)))
}

fn observe(transfer: &[u64], row: &[u64], x: &[u64], count: usize) -> Vec<u64> {
    let mut x = x.to_vec();
    (0..count).map(|_| {
        let before = dot(row,&x);
        x = transfer.chunks_exact(row.len()).take(x.len()).map(|next| dot(next,&x)).collect();
        before
    }).collect()
}

fn delta(mut samples: Vec<u64>) -> u64 {
    while samples.len() > 1 {
        for i in 0..samples.len()-1 {
            samples[i] = samples[i+1].wrapping_sub(samples[i]);
        }
        samples.pop();
    }
    samples[0]
}

fn choose(n: usize, j: usize) -> u64 {
    if j > n { return 0; }
    (1..=j).fold(1, |v,i| v * (n+1-i) as u64 / i as u64)
}

fn formula(coefficients: &[u64], n: usize) -> u64 {
    coefficients.iter().enumerate().fold(0, |v, (j, &c)| v.wrapping_add(c.wrapping_mul(choose(n,j))))
}

fn wire(buf: &mut String, transfer: &[u64], row: &[u64], cap: usize, evidence: &NewtonEvidence) {
    let d = row.len()-1;
    write!(buf,"{d} {cap}").unwrap();
    for &v in transfer.iter().chain(row) { write!(buf," {v}").unwrap(); }
    match evidence {
        NewtonEvidence::Closed(rows) => {
            write!(buf," 0 {}",rows.len()).unwrap();
            for v in rows.iter().flatten() { write!(buf," {v}").unwrap(); }
        }
        NewtonEvidence::Outside { order, input, difference } => {
            write!(buf," 1 {order} {difference}").unwrap();
            for v in input { write!(buf," {v}").unwrap(); }
        }
    }
    writeln!(buf).unwrap();
}

#[test]
fn malformed_frames_are_not_mathematical_witnesses() {
    assert_eq!(classify_newton(&vec![],&[],0),Err(NewtonError::Shape));
    assert_eq!(classify_newton(&vec![1,0,0],&[1,0],3),Err(NewtonError::Shape));
    assert_eq!(classify_newton(&vec![1,0,1,1],&[1,0],3),Err(NewtonError::Homogeneous));
    assert_eq!(classify_newton(&vec![1],&[0],0),Ok(NewtonEvidence::Closed(vec![])));
    assert_eq!(classify_newton(&vec![1],&[6],0),Ok(NewtonEvidence::Outside {
        order:0,input:vec![],difference:6,
    }));
    assert_eq!(classify_newton(&vec![1],&[6],1),Ok(NewtonEvidence::Closed(vec![vec![6]])));
}

#[test]
fn large_caps_are_not_a_lap_or_allocation_budget() {
    let four=vec![4,0,0,1];
    for m in [128usize,129,241,1024] {
        assert_eq!(classify_newton(&four,&[1,0],m),Ok(NewtonEvidence::Outside {
            order:m,input:vec![1],difference:3u64.wrapping_pow(m as u32),
        }));
    }
    if usize::BITS==64 {
        assert_eq!(classify_newton(&four,&[1,0],usize::MAX),Ok(NewtonEvidence::Outside {
            order:usize::MAX, input:vec![1],difference:0xaaaaaaaaaaaaaaab,
        }));
    }
    let three_plus_one=vec![3,1,0,1];
    let shortest=classify_newton(&three_plus_one,&[1,0],65).unwrap();
    assert_eq!(classify_newton(&three_plus_one,&[1,0],usize::MAX).unwrap(),shortest);
}

#[test]
fn two_sided_affine_boundary_and_lean_wire() {
    let mut transcript=String::new();
    let mut counts=[0usize;2];
    // The top two bits embed the independently exhaustible Z/4 quotient.
    // All legal u64 inputs have one of those four visible residues.
    for a in 0..4 {
        for b in 0..4 {
            let t=vec![a,b,0,1];
            for p in 0..4 {
                for q in 0..4 {
                    let h=[p<<62,q<<62];
                    for cap in 0..=4 {
                        let evidence=classify_newton(&t,&h,cap).unwrap();
                        let possible=(0..4).all(|x| {
                            let ys=observe(&t,&h,&[x],cap+1);
                            (0..(1usize<<(2*cap))).any(|packed| {
                                let cs:Vec<_>=(0..cap).map(|j| ((packed>>(2*j)) as u64 & 3)<<62).collect();
                                ys.iter().enumerate().all(|(n,&value)| formula(&cs,n)==value)
                            })
                        });
                        match &evidence {
                            NewtonEvidence::Closed(rows) => {
                                assert!(possible);
                                assert!(rows.len()<=cap);
                                for x in 0..4 {
                                    let cs:Vec<_>=rows.iter().map(|row| dot(row,&[x])).collect();
                                    let ys=observe(&t,&h,&[x],11);
                                    for (n,want) in ys.into_iter().enumerate() {
                                        assert_eq!(formula(&cs,n),want);
                                    }
                                }
                                counts[0]+=1;
                            }
                            NewtonEvidence::Outside {order,input,difference} =>{
                                assert!(!possible);
                                assert_eq!(*order,cap);
                                let ys=observe(&t,&h,input,cap+1);
                                assert_eq!(delta(ys),*difference);
                                assert_ne!(*difference,0);
                                assert!(matches!(input.as_slice(),[0]|[1]));
                                counts[1]+=1;
                            }
                        }
                        wire(&mut transcript,&t,&h,cap,&evidence);
                    }
                }
            }
        }
    }
    assert_eq!(counts,[568,712]);

    for (t,h,cap) in [
        (vec![2,0,0,1],vec![1,0],3),
        (vec![3,1,0,1],vec![1,0],64),
        (vec![3,1,0,1],vec![1,0],65),
        (vec![4,0,0,1],vec![1,0],129),
        (vec![1],vec![0],0),
        (vec![1],vec![42],0),
    ] {
        let ev=classify_newton(&t,&h,cap).unwrap();
        if t.as_slice()==[3,1,0,1] && cap==64 {
            assert_eq!(ev,NewtonEvidence::Outside {
                order:64,input:vec![0],difference:1<<63,
            });
        }
        if t.as_slice()==[3,1,0,1] && cap==65 {
            assert!(matches!(&ev,NewtonEvidence::Closed(rows) if rows.len()==65));
        }
        wire(&mut transcript,&t,&h,cap,&ev);
    }

    // These affine maps exercise mixed dimensions, noncommuting lanes,
    // wrapping coefficients, constant witnesses, and nontrivial closures.
    let mut seed=0x75161ca1d50c8191u64;
    let mut word=|| {
        seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17;
        seed
    };
    for words in 2..=8 {
        let d=words+1;
        for small in [false,true] {
            for _ in 0..12 {
                let mut t=vec![0;d*d];
                t[d*d-1]=1;
                for i in 0..words {
                    for j in 0..d {
                        t[i*d+j]=if !small || i<j {word()} else {u64::from(i==j)};
                    }
                }
                let h:Vec<_>=(0..d).map(|_|word()).collect();
                for cap in 0..=d {
                    let ev=classify_newton(&t,&h,cap).unwrap();
                    match &ev {
                        NewtonEvidence::Closed(rows) => {
                            let x:Vec<_>=(0..words).map(|_|word()).collect();
                            let cs:Vec<_>=rows.iter().map(|r| dot(r,&x)).collect();
                            for (n,v) in observe(&t,&h,&x,11).into_iter().enumerate() {
                                assert_eq!(formula(&cs,n),v);
                            }
                        }
                        NewtonEvidence::Outside { input,difference,.. } => {
                            assert_eq!(delta(observe(&t,&h,input,cap+1)),*difference);
                        }
                    }
                    wire(&mut transcript,&t,&h,cap,&ev);
                }
            }
        }
    }

    if let Some(out)=std::env::var_os("SODS_NEWTON_TRANSCRIPT") {
        std::fs::write(&out,transcript).expect("write Rust evidence for Lean replay");
    }
}
