use sods_verifieder::{
    compiler::{compile, x86::{self, DecodeError, Outside, WORDS}},
    execution::x86::{bind, BindError, Boundary, State},
    model::{Algebra, Cell, Cursor},
    verifieder::x86::verify_image,
};

#[derive(Clone, Copy)]
enum Base {
    None,
    Gpr(usize),
    Rip,
}

#[derive(Clone, Copy)]
enum Spec {
    Move { dst: usize, src: usize },
    Constant { dst: usize, value: u64 },
    Swap { left: usize, right: usize },
    Compare { left: usize, right: usize, bits: u32 },
    Arithmetic { dst:usize, from:Option<usize>, imm:i64, subtract:bool },
    Address { dst: usize, base: Base, index: Option<(usize, u64)>, displacement: i64 },
    Nop,
}

// These encodings and architectural examples are independent of the decoder.
const FORMS: &[(&[u8], Spec)] = &[
    (&[0x90], Spec::Nop),
    (&[0x49, 0x89, 0xd7], Spec::Move { dst: 15, src: 2 }),
    (&[0x4c, 0x8b, 0xcf], Spec::Move { dst: 9, src: 7 }),
    (&[0x4b, 0x8d, 0x14, 0x65, 0x13, 0, 0, 0x80],
      Spec::Address { dst: 2, base: Base::None, index: Some((12,2)), displacement: -2147483629 }),
    (&[0x4d, 0x8d, 0x3d, 0x10, 0, 0, 0],
      Spec::Address { dst: 15, base: Base::Rip, index: None, displacement: 16 }),
    (&[0x49, 0x8d, 0x65, 0x80],
      Spec::Address { dst: 4, base: Base::Gpr(13), index: None, displacement: -128 }),
    (&[0x48, 0x8d, 0x2c, 0xcb],
      Spec::Address { dst: 5, base: Base::Gpr(3), index: Some((1,8)), displacement: 0 }),
    (&[0x4a, 0x8d, 0x3c, 0xe2],
      Spec::Address { dst: 7, base: Base::Gpr(2), index: Some((12,8)), displacement: 0 }),
    (&[0x48, 0x8d, 0x54, 0x24, 0xff],
      Spec::Address { dst: 2, base: Base::Gpr(4), index: None, displacement: -1 }),
    (&[0x48, 0x8d, 0xa4, 0xd2, 1, 0, 0, 0x80],
      Spec::Address { dst: 4, base: Base::Gpr(2), index: Some((2,8)), displacement: -2147483647 }),
    (&[0x48, 0x8d, 0x35, 0, 0, 0, 0x80],
      Spec::Address { dst: 6, base: Base::Rip, index: None, displacement: -2147483648 }),
    (&[0x48, 0x8d, 0x0c, 0x25, 0, 0, 0, 0x80],
      Spec::Address { dst: 1, base: Base::None, index: None, displacement: -2147483648 }),
    (&[0x4d, 0x89, 0xe1], Spec::Move { dst: 9, src: 12 }),
    (&[0x4f, 0x8b, 0xd3], Spec::Move { dst: 10, src: 11 }),
    (&[0x49, 0x8d, 0x21],
      Spec::Address { dst: 4, base: Base::Gpr(9), index: None, displacement: 0 }),
    (&[0xb8, 0x81, 0, 0, 0xff], Spec::Constant { dst: 0, value: 0xff000081 }),
    (&[0x41, 0xbc, 0xff, 0, 0, 0x80], Spec::Constant { dst: 12, value: 0x800000ff }),
    (&[0x49, 0xbf, 0xfe, 0xdc, 0xba, 0x98, 0x76, 0x54, 0x32, 0x10],
      Spec::Constant { dst: 15, value: 0x1032547698badcfe }),
    (&[0x49, 0xc7, 0xc3, 0x11, 0xff, 0, 0x80],
      Spec::Constant { dst: 11, value: 0xffffffff8000ff11 }),
    (&[0xc7, 0xc2, 0x11, 0xff, 0, 0x80],
      Spec::Constant { dst: 2, value: 0x8000ff11 }),
    (&[0x4d, 0x87, 0xcf], Spec::Swap { left: 9, right: 15 }),
    (&[0x49, 0x90], Spec::Swap { left: 0, right: 8 }),
    (&[0x66, 0x90], Spec::Nop),
    (&[0x66, 0x48, 0x0f, 0x1f, 0x84, 0xc5, 1, 0, 0, 0x80], Spec::Nop),
    (&[0x66, 0x48, 0x8b, 0xc1], Spec::Move { dst: 0, src: 1 }),
    (&[0x48, 0x49, 0x89, 0xc1], Spec::Move { dst: 9, src: 0 }),
    (&[0x4d, 0x39, 0xe7], Spec::Compare { left: 15, right: 12, bits: 64 }),
    (&[0xb9, 1, 0, 0, 0], Spec::Constant { dst: 1, value: 1 }),
    (&[0x48, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0x80],
      Spec::Constant { dst: 0, value: 0x8000000000000000 }),
    (&[0x48, 0x39, 0xc8], Spec::Compare { left: 0, right: 1, bits: 64 }),
    // The last CMP still owns its old operands even after RAX is overwritten.
    (&[0x48, 0x89, 0xc8], Spec::Move { dst: 0, src: 1 }),
    (&[0x90], Spec::Nop),
    (&[0x48, 0x3b, 0xc1], Spec::Compare { left: 0, right: 1, bits: 64 }),
    (&[0x49, 0xb8, 0, 0, 0, 0x80, 0xff, 0xff, 0xff, 0x7f],
      Spec::Constant { dst: 8, value: 0x7fffffff80000000 }),
    (&[0x44, 0x3b, 0xc1], Spec::Compare { left: 8, right: 1, bits: 32 }),
    (&[0x49, 0xb9, 0, 0x80, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
      Spec::Constant { dst: 9, value: 0xffffffffffff8000 }),
    (&[0x66, 0x41, 0x39, 0xc9], Spec::Compare { left: 9, right: 1, bits: 16 }),
    (&[0x66,0x89,0xc0], Spec::Nop), // MOV AX,AX, not MOV EAX,EAX
    (&[0x66,0x8d,0x00], Spec::Nop), // LEA AX,[RAX], same semantic row
    (&[0x8d,0x04,0x25,0xff,0xff,0xff,0xff], Spec::Constant {dst:0,value:0xffffffff}),
    (&[0x48,0x81,0xec,0xc0,0x01,0,0],Spec::Arithmetic {dst:4,from:None,imm:448,subtract:true}),
    (&[0x49,0x83,0xc0,0xff],Spec::Arithmetic {dst:8,from:None,imm:-1,subtract:false}),
    (&[0x49,0x2b,0xd1],Spec::Arithmetic {dst:2,from:Some(9),imm:0,subtract:true}),
    (&[0x4c,0x01,0xca],Spec::Arithmetic {dst:2,from:Some(9),imm:0,subtract:false}),
    (&[0x48,0x83,0xeb,0x80],Spec::Arithmetic {dst:3,from:None,imm:-128,subtract:true}),
    (&[0x90], Spec::Nop),
];

fn fixture() -> (Vec<u8>, Vec<usize>) {
    let mut data = Vec::new();
    let mut offsets = vec![0];
    for (wire, _) in FORMS {
        data.extend_from_slice(wire);
        offsets.push(data.len());
    }
    (data, offsets)
}

fn registers(salt: usize) -> [u64; WORDS] {
    let mut n = (salt as u64) ^ 0x9e3779b97f4a7c15;
    std::array::from_fn(|_| {
        n ^= n << 13;
        n ^= n >> 7;
        n ^= n << 17;
        n
    })
}

fn apply_spec(state: &mut State, i: usize) {
    let (wire, op) = FORMS[i];
    state.rip = state.rip.wrapping_add(wire.len() as u64);
    match op {
        Spec::Move { dst, src } => state.gpr[dst] = state.gpr[src],
        Spec::Constant { dst, value } => state.gpr[dst] = value,
        Spec::Swap { left, right } => state.gpr.swap(left, right),
        Spec::Compare { left, right, bits } => {
            state.rflags = cmp_spec(state.rflags, state.gpr[left], state.gpr[right], bits);
        }
        Spec::Arithmetic {dst,from,imm,subtract}=>{
            let a=state.gpr[dst];
            let b=from.map_or(imm as u64,|src|state.gpr[src]);
            if subtract {
                state.rflags=cmp_spec(state.rflags,a,b,64);
                state.gpr[dst]=a.wrapping_sub(b);
            } else {
                let sum=i128::from(a)+i128::from(b);
                let res=sum as u64;
                let ssum=i128::from(a as i64)+i128::from(b as i64);
                state.gpr[dst]=res;
                let parity=(0..8).filter(|&i|res&(1<<i)!=0).count().is_multiple_of(2);
                state.rflags=(state.rflags&!0x8d5)
                    |u64::from(sum>i128::from(u64::MAX))
                    |(u64::from(parity)<<2)
                    |(u64::from((a&15)+(b&15)>=16)<<4)
                    |(u64::from(res==0)<<6)
                    |(res>>63)<<7
                    |(u64::from(i64::try_from(ssum).is_err())<<11);
            }
        }
        Spec::Nop => {}
        Spec::Address { dst, base, index, displacement } => {
            let a = match base {
                Base::None => 0,
                Base::Gpr(n) => i128::from(state.gpr[n]),
                Base::Rip => i128::from(state.rip),
            };
            let b = index.map_or(0, |(n,k)| i128::from(state.gpr[n])*i128::from(k));
            state.gpr[dst] = (a+b+i128::from(displacement)) as u64;
        }
    }
}

fn cmp_spec(old: u64, a: u64, b: u64, bits: u32) -> u64 {
    let modulus = 1i128 << bits;
    let half = modulus / 2;
    let (a, b) = (i128::from(a) % modulus, i128::from(b) % modulus);
    let r = (a-b).rem_euclid(modulus);
    let signed = |x: i128| if x >= half { x-modulus } else { x };
    let diff = signed(a)-signed(b);
    let parity = (0..8).filter(|&i| r & (1<<i) != 0).count().is_multiple_of(2);
    (old & !0x8d5)
        | u64::from(a < b)
        | (u64::from(parity) << 2)
        | (u64::from(a % 16 < b % 16) << 4)
        | (u64::from(r == 0) << 6)
        | (u64::from(r >= half) << 7)
        | (u64::from(!(-half..half).contains(&diff)) << 11)
}

#[test]
fn ordered_state_budget_and_public_pc_for_every_cut() {
    let (code, offsets) = fixture();
    for base in [0x0040600d, 0xfffffffffffff000] {
        let image = x86::decode(&code, base).unwrap();
        assert_eq!(image.source().words, WORDS+3);
        assert_eq!(image.source().algebra, Algebra::Affine);
        assert_eq!(image.source().phases.len(), 1);
        assert_eq!(image.entries(),
            offsets[..FORMS.len()].iter().map(|&at| base + at as u64).collect::<Vec<_>>());
        assert_eq!(image.end(), base + code.len() as u64);
        assert_eq!(image.rip(Cursor { phase: 1, at: 0 }), None);
        let candidate = compile(image.source()).unwrap();
        let checked = verify_image(image, &candidate).unwrap();
        for (i, &entry) in checked.image().entries().iter().enumerate() {
            for fuel in 0..=FORMS.len()+2 {
                let mut expect = State {
                    gpr: registers(i*19+fuel),
                    rip: entry,
                    rflags: 0xf000000012345678u64 ^ (i as u64) << 37,
                };
                let mut run = bind(&checked, &expect).unwrap();
                let stop = std::cmp::min(i+fuel, FORMS.len());
                for row in i..stop {
                    apply_spec(&mut expect, row);
                }
                let out = run.grant(fuel as u64);
                assert_eq!(out.state, expect, "cut {i}+{fuel}");
                assert_eq!(out.work.wasm_calls == 0, fuel == 0);
                assert_eq!((out.used, out.retired), ((stop-i) as u64, (stop-i) as u64));
                assert_eq!(out.boundary, if stop==FORMS.len() { Boundary::ScopeEnd } else { Boundary::Budget });
                let remaining = run.grant(u64::MAX);
                for row in stop..FORMS.len() {
                    apply_spec(&mut expect, row);
                }
                assert_eq!(remaining.state, expect);
                assert_eq!(remaining.total_retired, (FORMS.len()-i) as u128);
                assert_eq!(remaining.total_used, remaining.total_retired);
                assert_eq!(remaining.boundary, Boundary::ScopeEnd);
                let final_zero = run.grant(0);
                assert_eq!(final_zero.state, remaining.state);
                assert_eq!((final_zero.boundary,final_zero.used,final_zero.retired), (Boundary::ScopeEnd,0,0));
            }
        }
        for byte in [base + 2, checked.image().end(), checked.image().end()+1] {
            let outside = State {rip:byte,gpr:[0;WORDS],rflags:2};
            assert!(matches!(bind(&checked, &outside),Err(BindError::OutsideEntries { rip }) if rip==byte));
        }
    }
}

#[test]
fn all_rex_w_register_moves_select_the_correct_row() {
    let mut total = 0;
    for &op in &[0x89,0x8b] {
        for r in 0..16usize {
            for m in 0..16usize {
                for x in [0,2] {
                    let rex = 0x48 | x | if r>=8 {4} else {0} | u8::from(m>=8);
                    let modrm = 0xc0 | (((r%8) << 3) | m%8) as u8;
                    let image = x86::decode(&[rex,op,modrm],9).unwrap();
                    let (dst,src) = if op == 0x89 {(m,r)} else {(r,m)};
                    let mut row = vec![0;WORDS+1];row[src]=1;
                    assert_eq!(image.source().phases[0].cells.as_slice(), &[Cell::Write { dst,row }]);
                    assert_eq!(image.entries(),[9]);
                    assert_eq!(image.end(),12);
                    total+=1;
                }
            }
        }
    }
    assert_eq!(total,1024);
}

#[test]
fn every_register_cmp_encoding_captures_both_reads_without_a_gpr_write() {
    let mut total = 0;
    for &bits in &[16u64,32,64] {
        for &op in &[0x39,0x3b] {
            for r in 0..16usize {
                for m in 0..16usize {
                    for x in [0,2] {
                        let rex = (if bits==64 { 0x48 } else { 0x40 }) | x
                            | if r>=8 {4} else {0} | u8::from(m>=8);
                        let modrm = 0xc0 | (((r%8) << 3) | m%8) as u8;
                        let mut bytes = Vec::new();
                        if bits == 16 { bytes.push(0x66); }
                        bytes.extend([rex,op,modrm]);
                        let image = x86::decode(&bytes,9).unwrap();
                        assert_eq!(image.source().words,WORDS+3);
                        let d = image.source().words+1;
                        let (left,right) = if op==0x39 {(m,r)} else {(r,m)};
                        let mut matrix = vec![0;d*d];
                        for i in 0..WORDS { matrix[i*d+i] = 1; }
                        matrix[WORDS*d+left] = 1;
                        matrix[(WORDS+1)*d+right] = 1;
                        matrix[(WORDS+2)*d+d-1] = bits;
                        matrix[d*d-1] = 1;
                        assert_eq!(image.source().phases[0].cells.as_slice(), &[Cell::Transfer{matrix}]);
                        assert_eq!(image.end(),9+bytes.len() as u64);
                        total += 1;
                    }
                }
            }
        }
    }
    assert_eq!(total,3072);
}

#[test]
fn declared_lea_forms_and_literal_rejections() {
    // Exhaust the canonical grammar's ModRM, SIB and REX.W alternatives
    // at a signed representative displacement for each length.
    let start = 0x1020300d;
    let mut total = 0;
    let mut invalid_register_forms = 0;
    for rex in 0x48u8..=0x4f {
        let ext_r = usize::from(rex & 4 != 0) * 8;
        let ext_x = usize::from(rex & 2 != 0) * 8;
        let ext_b = usize::from(rex & 1 != 0) * 8;
        for mode in 0..4 {
            for dst in 0..8usize {
                for rm in 0..8usize {
                    let modrm = ((mode<<6)|(dst<<3)|rm) as u8;
                    if mode == 3 {
                        assert!(matches!(x86::decode(&[rex,0x8d,modrm],start),Err(DecodeError::Ud { pc }) if pc==start));
                        invalid_register_forms+=1;
                        continue;
                    }
                    let count = if rm==4 {256} else {1};
                    for sib in 0..count {
                        let mut wire = vec![rex,0x8d,modrm];
                        let mut row = vec![0;WORDS+1];
                        let rip_relative = mode == 0 && rm == 5;
                        let mut fixed = rip_relative;
                        if rm == 4 {
                            wire.push(sib as u8);
                            let i=(sib/8)%8 + ext_x;
                            if i!=4 {row[i]+=1u64 << (sib/64);}
                            let sbase=sib%8;
                            if mode==0 && sbase==5 {fixed=true;}
                            else {row[sbase+ext_b]+=1;}
                        } else if !rip_relative {row[rm+ext_b]+=1;}
                        let disp = if mode==1 {
                            wire.push(0x81); -127
                        } else if mode==2 || fixed {
                            wire.extend((-67174429i32).to_le_bytes()); -67174429
                        } else {0};
                        let displacement = if rip_relative { i128::from(start)+wire.len() as i128+i128::from(disp) }
                            else { i128::from(disp) };
                        row[WORDS] = displacement as u64;
                        let img = x86::decode(&wire,start).unwrap();
                        assert_eq!(img.source().phases[0].cells.as_slice(), &[Cell::Write { dst:dst+ext_r,row }],
                            "REX={rex:02x}, ModRM={modrm:02x}, SIB={sib:02x}");
                        assert_eq!(img.end(),start+wire.len() as u64);
                        total+=1;
                    }
                }
            }
        }
    }
    assert_eq!((total,invalid_register_forms),(50_496,512));
}

#[test]
fn bounds_and_missing_bytes_fail_closed() {
    assert!(matches!(x86::decode(&[],0),Err(DecodeError::Empty)));
    let bad = [(1<<47)-1,1<<47,(1<<48)-1,0x8000020000000000,u64::MAX];
    for base in bad {
        assert!(matches!(x86::decode(&[0x90],base),Err(DecodeError::ScopeRange)));
    }
    for (wire, _) in FORMS {
        for cut in 1..wire.len() {
            let mut all=vec![0x90];all.extend_from_slice(&wire[..cut]);
            assert!(matches!(x86::decode(&all,0x400001),Err(DecodeError::Truncated{pc,need,available})
                if pc==0x400002 && available==cut && need>cut && need<=wire.len()),
                "unexpected prefix {all:02x?}");
        }
    }
    use Outside::*;
    let outside: &[(&[u8], Outside)] = &[
        (&[0x90,0x48,0x01,0x00],MemoryArithmetic),
        (&[0x90,0x48,0x21,0x00],MemoryLogic),
        (&[0x90,0x48,0x11,0xc0],AfterRexW(0x11)), // ADC reads incoming CF, not in profile
        (&[0x90,0x48,0x83,0xd0,0xff],OpcodeExtension{opcode:0x83,field:2}),
        (&[0x90,0x48,0x0f,0x85,0,0,0,0],After0F(0x85)), // REX branch outside the prefix grammar

        (&[0x90,0x0f,0x0b],After0F(0x0b)), // UD2 not translated by this profile
        (&[0x90,0x67,0x48,0x8d,0x00],PrefixOrOpcode(0x67)),
        (&[0x90,0xf3,0x90],PrefixOrOpcode(0xf3)),
        (&[0x90,0x66,0x87,0xc1],NarrowEffect),
    ];
    for &(wire,want) in outside {
        let got=x86::decode(wire,7).unwrap_err();
        assert_eq!(got,DecodeError::OutsideProfile { pc:8,reason:want });
    }
    for wire in [&[0x90,0x48,0x8b,0x00][..],&[0x90,0x48,0x89,0x00],&[0x90,0x74,0xfe]] {
        assert!(x86::meaning(&wire[1..],8).is_ok());
        assert_eq!(x86::decode(&wire,7).unwrap_err(),DecodeError::EffectBoundary{pc:8});
    }
}

#[test]
fn cmp_capture_is_verified_and_uses_only_the_live_entry() {
    let base = 0x414040;
    // CMP RAX,RCX precedes MOV RAX,RCX, which must not rewrite captured flags.
    let code = [0x48,0x39,0xc8,0x48,0x89,0xc8,0x90];
    let img = x86::decode(&code,base).unwrap();
    let mut bad = code;
    bad[1] = 0x3b; // same grammar, swapped operands
    let swapped = x86::decode(&bad,base).unwrap();
    assert!(verify_image(img.clone(), &compile(swapped.source()).unwrap()).is_err());
    let a = compile(img.source()).unwrap();
    let verified = verify_image(img,&a).unwrap();
    let mut live = State { rip:base,gpr:registers(0),rflags:0x602|0x8d5 };
    live.gpr[0] = 1<<63;
    live.gpr[1] = 1;
    let mut run = bind(&verified,&live).unwrap();
    let zero = run.grant(0);
    assert_eq!((zero.state,zero.work.wasm_calls),(live.clone(),0));
    let comparison = run.grant(1);
    let flags = cmp_spec(live.rflags,live.gpr[0],live.gpr[1],64);
    assert_eq!((comparison.state.rip,comparison.state.rflags,comparison.state.gpr), (base+3,flags,live.gpr));
    assert_eq!((comparison.used,comparison.retired),(1,1));
    assert_eq!(comparison.state.rflags & 0x8d5,0x814); // OF, AF, PF after signed wrap
    let post = run.grant(1);
    assert_eq!(post.state.gpr[0],1);
    assert_eq!(post.state.rflags,flags);
    assert_eq!(run.grant(0).state,post.state);
    let tail = run.grant(u64::MAX);
    let full = bind(&verified,&live).unwrap().grant(u64::MAX);
    assert_eq!((tail.state,tail.total_used,tail.total_retired),(full.state,full.total_used,full.total_retired));
    let restarted = State { rip:base+3,rflags:0x641, ..live };
    let done = bind(&verified,&restarted).unwrap().grant(10);
    assert_eq!(done.state.rflags,restarted.rflags);
}

#[test]
fn expected_image_is_immutable_not_supplied_with_candidate() {
    let mut source = vec![0x48,0x8b,0xc1]; // rax <- rcx
    let first = x86::decode(&source,7).unwrap();
    source[2]=0xc2; // rax <- rdx
    assert_eq!(first.bytes(),[0x48,0x8b,0xc1]);
    let other=x86::decode(&source,7).unwrap();
    let bad=compile(other.source()).unwrap();
    assert!(verify_image(first.clone(), &bad).is_err());
    let mut good=compile(first.source()).unwrap();
    let checked=verify_image(first, &good).unwrap();
    good.trees.clear();good.kernel.fill(0);
    let mut go=bind(&checked, &State{rip:7,gpr:registers(1),rflags:0x202}).unwrap();
    let done=go.grant(1);
    assert_eq!(done.state.gpr[0],registers(1)[1]);
    assert_eq!(done.boundary,Boundary::ScopeEnd);
}


#[test]
fn equal_transfers_do_not_let_the_candidate_choose_byte_positions() {
    let base = 0x414041;
    let nop = x86::decode(&[0x90], base).unwrap();
    let same_transfer = x86::decode(&[0x48, 0x89, 0xc0], base).unwrap();
    // The two authorized source effects agree, but the next PC belongs
    // to the image passed to verify_image, not to the compiler candidate.
    assert_eq!(nop.source(), same_transfer.source());
    let candidate = compile(nop.source()).unwrap();
    for (image, size) in [(nop, 1), (same_transfer, 3)] {
        let verified = verify_image(image, &candidate).unwrap();
        let start = State { rip: base, gpr: registers(size as usize), rflags: 0x8d7 };
        let result = bind(&verified, &start).unwrap().grant(1);
        assert_eq!(result.state, State { rip: base + size, ..start });
        assert_eq!(result.boundary, Boundary::ScopeEnd);
        assert_eq!((result.used, result.retired), (1, 1));
    }
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[test]
fn linux_x86_64_all_contiguous_cuts_with_rip_and_all_registers() {
    use std::{collections::BTreeMap,fmt::Write,fs,path::PathBuf,process::Command};
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {let _=fs::remove_dir_all(&self.0);}
    }
    fn command(dir:&Temp, name:&str, args:&[&str])->Vec<u8>{
        let result=Command::new(name).current_dir(&dir.0).args(args).output().unwrap();
        assert!(result.status.success(),"{name}: {}",String::from_utf8_lossy(&result.stderr));
        result.stdout
    }
    const REGS:[&str;16]=["rax","rcx","rdx","rbx","rsp","rbp","rsi","rdi",
        "r8","r9","r10","r11","r12","r13","r14","r15"];
    let path=std::env::temp_dir().join(format!("sods-verifieder-x86-{}",std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir=Temp(path);
    let mut asm=String::from(".global _start\n.text\n_start:\n");
    let mut cases=Vec::new();
    for i in 0..FORMS.len() {
        for j in i..=FORMS.len() {
            let n=cases.len();
            let regs=registers(n);
            let flags=if n%2==0 {0x202} else {0xad7};
            writeln!(asm,"movq %rsp,safe_stack(%rip)\npushq ${flags}\npopfq").unwrap();
            for (&val, r) in regs.iter().zip(REGS) {
                writeln!(asm,"movabsq ${val:#018x},%{r}").unwrap();
            }
            writeln!(asm,"start_{n}:").unwrap();
            for &(wire,_) in &FORMS[i..j] {
                asm.push_str(".byte ");
                for (k,b) in wire.iter().enumerate() {
                    if k!=0 {asm.push(',');}
                    write!(asm,"0x{b:02x}").unwrap();
                }
                asm.push('\n');
            }
            writeln!(asm,"cut_{n}:").unwrap();
            // No stack memory access until the original RSP has been
            // restored; generated cases can put any word in live RSP.
            for (k,r) in REGS.iter().enumerate() {
                writeln!(asm,"movq %{r},record+{}(%rip)",8*k).unwrap();
            }
            writeln!(asm,"movq safe_stack(%rip),%rsp\npushfq\npopq record+128(%rip)\n\
                leaq cut_{n}(%rip),%rax\nmovq %rax,record+136(%rip)\n\
                movl $1,%eax\nmovl $1,%edi\nleaq record(%rip),%rsi\nmovl $144,%edx\nsyscall").unwrap();
            cases.push((i,j,regs,flags));
        }
    }
    asm.push_str("movl $60,%eax\nxorl %edi,%edi\nsyscall\n.bss\n.balign 8\n\
        safe_stack: .skip 8\nrecord: .skip 144\n");
    fs::write(dir.0.join("oracle.s"),asm).unwrap();
    command(&dir,"as",&["--64","-o","oracle.o","oracle.s"]);
    command(&dir,"ld",&["-o","oracle","oracle.o"]);
    let symbols=String::from_utf8(command(&dir,"nm",&["oracle"])).unwrap();
    let symbols:BTreeMap<_,_>=symbols.lines().filter_map(|line|{
        let mut w=line.split_whitespace();
        let addr=u64::from_str_radix(w.next()?,16).ok()?;
        let _class=w.next()?;
        let name=w.next()?;
        Some((name,addr))
    }).collect();
    let native=command(&dir,"./oracle",&[]);
    assert_eq!(native.len(),144*cases.len());
    let (code, offsets)=fixture();
    for (n,&(i,j,gpr,rflags)) in cases.iter().enumerate() {
        let entry=symbols[format!("start_{n}").as_str()];
        let native_out= &native[n*144..][..144];
        let word=|k:usize|u64::from_le_bytes(native_out[8*k..8*k+8].try_into().unwrap());
        let base=entry - offsets[i] as u64;
        let proto=x86::decode(&code,base).unwrap();
        let c=compile(proto.source()).unwrap();
        let checked=verify_image(proto, &c).unwrap();
        let out=bind(&checked, &State{rip:entry,gpr,rflags}).unwrap().grant((j-i) as u64);
        assert_eq!(out.state.gpr,std::array::from_fn(word),"native case {n}, {i}..{j}");
        assert_eq!(out.state.rflags,word(16));
        assert_eq!(out.state.rip,word(17));
        assert_eq!(word(17),symbols[format!("cut_{n}").as_str()]);
    }
    assert_eq!(cases.len(),FORMS.len()*(FORMS.len()+3)/2);
}

#[cfg(all(target_os="linux",target_arch="x86_64"))]
#[test]
fn linux_distinguishes_invalid_lea_from_recovered_narrow_copy() {
    use std::{fs,os::unix::process::ExitStatusExt,path::PathBuf,process::Command};
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }
    let path=std::env::temp_dir().join(format!("sods-verifieder-ud-{}",std::process::id()));
    fs::create_dir(&path).unwrap();
    let dir=Temp(path);
    let launch=|program:&str|{
        fs::write(dir.0.join("oracle.s"),program).unwrap();
        assert!(Command::new("as").current_dir(&dir.0).args(["--64","-o","oracle.o","oracle.s"])
            .status().unwrap().success());
        assert!(Command::new("ld").current_dir(&dir.0).args(["-o","oracle","oracle.o"])
            .status().unwrap().success());
        Command::new("./oracle").current_dir(&dir.0).status().unwrap()
    };
    // prctl(PR_SET_DUMPABLE, 0), then the naturally invalid register LEA.
    let header=".text\n.global _start\n_start:\nmov $157,%eax\nmov $4,%edi\nxor %esi,%esi\nsyscall\n";
    let exit="mov $60,%eax\nmov $37,%edi\nsyscall\n";
    let invalid=launch(&format!("{header}.byte 0x48,0x8d,0xc0\n{exit}"));
    assert_eq!(invalid.signal(),Some(4));
    let ordinary=launch(&format!("{header}.byte 0x89,0xc1\n{exit}"));
    assert_eq!(ordinary.code(),Some(37));
    assert_eq!(x86::decode(&[0x48,0x8d,0xc0],0).unwrap_err(),DecodeError::Ud { pc:0 });
    assert_eq!(x86::decode(&[0x89,0xc1],0).unwrap().source().algebra,Algebra::BitLinear);
}

#[test]
fn exact_meaning_precedes_affine_membership() {
    use x86::{Flags, Value, Width};

    let pc=0x401001;
    let near=(1u64<<47)-2;
    assert_eq!(x86::meaning(&[0x90;20],near).unwrap().next_rip,near+1);
    assert_eq!(x86::decode(&[0x90;20],near).unwrap_err(),DecodeError::ScopeRange);
    let mov32=x86::meaning(&[0x89,0xc0],pc).unwrap();
    assert_eq!(mov32.next_rip,pc+2);
    assert_eq!(mov32.flags,Flags::Preserve);
    let e=mov32.writes[0].unwrap();
    assert_eq!(e.width,Width::Dword);
    assert_eq!(e.register.index(),0);
    assert_eq!(e.value,Value::Register(e.register));
    assert_eq!(e.merge(u64::MAX,0xfeddcba9_89abcdef),0x89abcdef);
    let f=|x|e.merge(x,x);
    assert_eq!((f(0),f(1),f(1u64<<32)),(0,1,0));
    assert_ne!(f(1u64<<32),f(1)<<32); // zero intercept; no packed W64 affine row
    let widened=x86::decode(&[0x89,0xc0],pc).unwrap();
    assert_eq!(widened.source().algebra,Algebra::BitLinear);
    let artifact=compile(widened.source()).unwrap();
    let checked=verify_image(widened,&artifact).unwrap();
    let mut words=registers(10);
    let source=words[0];
    let applied=bind(&checked,&State{rip:pc,gpr:words,rflags:2}).unwrap().grant(1);
    words[0]=f(source);
    assert_eq!(applied.state.gpr,words);

    let ax=x86::meaning(&[0x66,0xb8,0xcc,0xbb],pc).unwrap().writes[0].unwrap();
    assert_eq!(ax.width,Width::Word);
    assert_eq!(ax.merge(0xaabb_ccdd_1111_2222,0xbbcc),0xaabb_ccdd_1111_bbcc);
    assert_eq!(x86::decode(&[0x66,0xb8,0xcc,0xbb],pc).unwrap().source().algebra,
        Algebra::BitLinear);

    let a=x86::decode(&[0x66,0x89,0xc0],pc).unwrap();
    let b=x86::decode(&[0x66,0x8d,0x00],pc).unwrap();
    assert_eq!(a.source(),b.source()); // different x86 effects, same family row
    let c=x86::decode(&[0x8d,0x04,0x25,0xff,0xff,0xff,0xff],pc).unwrap();
    let d=x86::decode(&[0xb8,0xff,0xff,0xff,0xff],pc).unwrap();
    assert_eq!(c.source(),d.source());
    assert_ne!(c.end(),d.end()); // erasing bytes' true RIP stops is not allowed
    assert_eq!(x86::meaning(&[0x48,0x8d,0xc0],pc),Err(DecodeError::Ud {pc}));
    let cmp=x86::meaning(&[0x66,0x3b,0xc1],pc).unwrap();
    assert_eq!(cmp.writes,[None,None]);
    let Flags::Arithmetic {op,width,left,right}=cmp.flags else {panic!("expected compare meaning");};
    let x86::Operand::Register(left)=left else {panic!("expected register");};
    let x86::Operand::Register(right)=right else {panic!("expected register");};
    assert_eq!((op,width,left.index(),right.index()),(x86::Arithmetic::Subtract,Width::Word,0,1));
    let mask=cmp.flags.mask();
    assert_eq!((mask.defined,mask.preserved,mask.undefined),(0x8d5,!0x8d5,0));
}

#[test]
fn debug_effects_are_not_silently_treated_as_flag_preservation() {
    let image=x86::decode(&[0x90],7).unwrap();
    let candidate=compile(image.source()).unwrap();
    let checked=verify_image(image,&candidate).unwrap();
    for rflags in [0x102,0x10002] {
        let result=bind(&checked,&State {rip:7,rflags,gpr:[0;WORDS]});
        assert!(matches!(result,Err(BindError::OutsideDebugProfile {rip:7})));
    }
}

// The repeated CFG and synthetic request are already typed in this test;
// only the transfer body is from raw x86. No claim of raw Jcc translation.
#[test]
fn actual_x86_effects_derive_the_rank_in_the_same_verified_driver() {
    use sods_verifieder::{execution::{Execution,Stop}, verifieder::verify};
    let k=1_000_003u64;
    let target=k*(k+1)/2;
    let mut compared=None;
    // Two encodings of the same first LEA row. The third body includes two
    // additional transfers which cancel. No body matcher knows these forms.
    for (mut code,extra) in [
        (vec![0x48,0x8d,0x04,0x18,0x48,0x8d,0x5b,0x01],0),
        (vec![0x48,0x8d,0x04,0x03,0x48,0x8d,0x5b,0x01],0),
        (vec![0x48,0x8d,0x04,0x03,0x48,0x8d,0x5b,0x01],2),
    ] {
        if extra>0 {code.extend([0x48,0x8d,0x40,0x07,0x48,0x8d,0x40,0xf9]);}
        let image=x86::decode(&code,0x400000).unwrap();
        if extra==0 {
            if let Some(want)=&compared {assert_eq!(image.source(),want);}
            else {compared=Some(image.source().clone());}
        }
        let mut source=image.source().clone();
        let phase=&mut source.phases[0];
        phase.next=Some(0);
        let mut when=vec![0;WORDS+1];
        when[0]=1;
        when[WORDS]=0u64.wrapping_sub(target);
        let mut arg=vec![0;WORDS+1];
        arg[0]=1;
        phase.cells.insert(0,Cell::Request {when,arg,service:"first-equal".into(),reply:0});
        let plan=verify(&source,&compile(&source).unwrap()).unwrap();
        let mut input=[0;WORDS];
        input[3]=1;
        let start=Cursor {phase:0,at:0};
        let n=k*(3+extra);
        let mut owner=Execution::new(plan.clone(),&input,start).unwrap();
        let before=owner.grant(n);
        assert_eq!((before.used,before.retired,before.stop),(n,n,Stop::Budget));
        assert_eq!((before.pc,before.words[0]),(start,target));
        let request=owner.grant(1);
        assert!(matches!(request.stop,Stop::Request {argument,..} if argument==target));
        assert_eq!((request.used,request.retired),(1,0));
        let full=Execution::new(plan,&input,start).unwrap().grant(n+1);
        assert!(matches!(full.stop,Stop::Request {argument,..} if argument==target));
        assert_eq!((full.used,full.retired),(n+1,n));
        assert!(full.work.wasm_calls<128);
    }
}

#[test]
fn different_actual_x86_observations_synthesize_different_monic_laws() {
    use sods_verifieder::{execution::Execution, verifieder::verify};
    // x+=2*x (LEA), y+=x (LEA), z+=y (LEA); no decode by pattern in
    // Verifieder. Deliberately use even observation rows/nonunit pivots.
    let bytes=[
        0x48,0x8d,0x04,0x40, // rax <- 3*rax
        0x48,0x8d,0x1c,0x03, // rbx <- rbx+rax
        0x48,0x8d,0x0c,0x19, // rcx <- rcx+rbx
    ];
    let image=x86::decode(&bytes,0x410000).unwrap();
    let mut source=image.source().clone();
    source.phases[0].next=Some(0);
    let plan=verify(&source,&compile(&source).unwrap()).unwrap();
    let mut input=registers(2);
    input[0]=19;
    let mut laws=Vec::new();
    for (i,degree) in [(0,1),(3,2),(1,3)] {
        let mut row=vec![0;WORDS+1];
        row[i]=2;
        let law=plan.derive_observation(0,&row).unwrap();
        assert_eq!(law.basis().len(),degree);
        if i==0 {assert_eq!(law.coefficients()[0]&((1u64<<63)-1),3);}
        for k in [0,1,2,3,55,1_000_003,u64::MAX/3] {
            let end=Execution::new(plan.clone(),&input,Cursor{phase:0,at:0}).unwrap().grant(k*3);
            assert_eq!(law.at_rank(k,&input),Some(end.words[i].wrapping_mul(2)));
        }
        laws.push(law);
    }
    assert_ne!(laws[0].coefficients(),laws[2].coefficients());
    assert!(plan.derive_observation(0,&[1;4]).is_none());
}

#[test]
fn logical_meaning_and_mixed_width_cuts_use_one_compiled_kernel() {
    let code=[
        0x4d,0x31,0xca, // xor r10,r9
        0x49,0x83,0xe2,0xf0, // and r10,-16
        0x66,0x41,0x89,0xd2, // mov r10w,dx
        0x45,0x89,0xd2, // mov r10d,r10d
        0x4c,0x09,0xd2, // or rdx,r10 (nonlinear with independent dynamic bits)
    ];
    let base=0xcafe;
    let first=x86::meaning(&code,base).unwrap();
    assert_eq!(first.flags.mask().undefined,0x10);
    assert!(x86::meaning(&code[14..],base+14).is_ok());
    assert!(matches!(x86::decode(&code,base),Err(DecodeError::OutsideAffine{..})));
    let img=x86::decode(&code[..14],base).unwrap();
    assert_eq!(img.source().algebra,Algebra::BitLinear);
    let art=compile(img.source()).unwrap();
    let verified=verify_image(img,&art).unwrap();
    let start=State{rip:base,gpr:registers(11),rflags:0x8d7};
    let x=start.gpr[10]^start.gpr[9];
    let y=x & !15;
    let z=(y&!0xffff)|(start.gpr[2]&0xffff);
    for (fuel,rip,v,latest) in [(1,3,x,x),(2,7,y,y),(3,11,z,y),(4,14,z&0xffffffff,y)] {
        let cut=bind(&verified,&start).unwrap().grant(fuel);
        assert_eq!((cut.state.rip,cut.state.gpr[10],cut.retired),(base+rip,v,fuel));
        assert_eq!(cut.undefined_rflags,0x10);
        let pf=u64::from((latest as u8).count_ones()%2==0)<<2;
        let zf=u64::from(latest==0)<<6;
        let sf=u64::from(latest>>63!=0)<<7;
        assert_eq!(cut.state.rflags&0x8c5,pf|zf|sf);
        assert!(cut.work.wasm_calls<=2);
    }
}

#[test]
fn extended_views_compose_without_erasing_the_architectural_cut_or_reentry() {
    // Two low32 writes, signed materialization, and unrelated wide transfer.
    let code=[0x83,0xc0,1,0x83,0xe8,2,0x48,0x98,0x48,0x89,0xe7,0x90];
    let start=0x416989;
    let image=x86::decode(&code,start).unwrap();
    assert_eq!(image.source().algebra,Algebra::Affine);
    let artifact=compile(image.source()).unwrap();
    let checked=verify_image(image,&artifact).unwrap();
    let offsets=[0,3,6,8,11,12];
    for init in [0,1,0xffff_ffff,0xaabb_ccdd_7fff_ffff,0x1111_2222_8000_0000,u64::MAX] {
        for i in 0..5 {
            for j in i..=5 {
                let mut entry=State{rip:start+offsets[i],gpr:registers(i*11+j+1),rflags:0x8d7};
                entry.gpr[0]=init;
                let mut raw=entry.gpr;
                let mut flags=entry.rflags;
                for k in i..j {
                    match k {
                        0=>{
                            let a=raw[0] as u32;
                            let r=a.wrapping_add(1);
                            raw[0]=u64::from(r);
                            flags=(flags&!0x8d5)|u64::from(a==u32::MAX)
                                |(u64::from((r as u8).count_ones()%2==0)<<2)
                                |(u64::from(a&15==15)<<4)|(u64::from(r==0)<<6)
                                |(u64::from(r>>31!=0)<<7)|(u64::from(a==0x7fff_ffff)<<11);
                        }
                        1=>{
                            flags=cmp_spec(flags,raw[0],2,32);
                            raw[0]=u64::from((raw[0] as u32).wrapping_sub(2));
                        }
                        2=>raw[0]=(raw[0] as i32) as u64,
                        3=>raw[7]=raw[4],
                        4=>(),
                        _=>unreachable!(),
                    }
                }
                let want=State{rip:start+offsets[j],gpr:raw,rflags:flags};
                let budget=(j-i) as u64;
                let mut owner=bind(&checked,&entry).unwrap();
                let out=owner.grant(budget);
                assert_eq!(out.state,want);
                assert_eq!((out.used,out.retired),(budget,budget));
                let mut split=bind(&checked,&entry).unwrap();
                let first=budget/2;
                split.grant(first);
                assert_eq!(split.grant(budget-first).state,want);
            }
        }
    }
}

#[test]
fn view_authority_is_not_inferred_from_equal_raw_matrix_or_widened_reads() {
    let base=0x560000;
    let nop=x86::decode(&[0x90],base).unwrap();
    let cast=x86::decode(&[0x48,0x98],base).unwrap();
    assert_eq!(nop.source(),cast.source());
    let artifact=compile(nop.source()).unwrap();
    let nop=verify_image(nop,&artifact).unwrap();
    let cast=verify_image(cast,&artifact).unwrap();
    let entry=State {rip:base,gpr:[0x7fffffff80000000;WORDS],rflags:2};
    assert_eq!(bind(&nop,&entry).unwrap().grant(1).state.gpr[0],entry.gpr[0]);
    assert_eq!(bind(&cast,&entry).unwrap().grant(1).state.gpr[0],0xffffffff80000000);
    // This path sees the truncated low lane as a genuine machine W64 next.
    let both=[0x83,0xc0,1,0x48,0x89,0xc2];
    let error=x86::decode(&both,base).unwrap_err();
    assert!(matches!(error,DecodeError::ViewDependency{pc,register,available:x86::Width::Dword,
        required:x86::Width::Qword} if pc==base+3 && register.index()==0));
}

#[test]
fn non_accumulator_sign_extension_has_a_typed_cut_without_widening_its_consumers() {
    const BASE:u64=0x401000;
    let code=[0x48,0x63,0xc6,0x48,0x89,0xfd]; // MOVSXD RAX,ESI; MOV RBP,RDI
    let img=x86::decode(&code,BASE).unwrap();
    let artifact=compile(img.source()).unwrap();
    let checked=verify_image(img,&artifact).unwrap();
    for source in [0,0xffff_ffff_8000_0000,0x1234_0000_ffff_fffe,0xeeee_eeee_0000_0002] {
        let mut initial=State{rip:BASE,gpr:[0xbadcafe;16],rflags:0xad7};
        initial.gpr[6]=source;
        assert_eq!(bind(&checked,&initial).unwrap().grant(0).state,initial);
        let out=bind(&checked,&initial).unwrap().grant(u64::MAX);
        assert_eq!((out.used,out.retired,out.state.rip,out.state.gpr[0],out.state.gpr[5],out.state.gpr[6],out.state.rflags),
            (2,2,BASE+6,source as u32 as i32 as i64 as u64,initial.gpr[7],source,initial.rflags));
    }
    let early_qword_read=[0x48,0x63,0xc6,0x48,0x89,0xc1];
    assert!(matches!(x86::decode(&early_qword_read,BASE),Err(DecodeError::ViewDependency{..})));
}
