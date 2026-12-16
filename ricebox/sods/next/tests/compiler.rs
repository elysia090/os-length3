use std::collections::HashMap;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use sods_verifieder::compiler::{CompileError, compile};
use sods_verifieder::model::{Algebra, Artifact, Cell, Matrix, Phase, Source, Tree};
use sods_verifieder::verifieder::{VerificationError, verify};

// The test runner is written in Rust. It preserves the verified kernel body
// byte for byte and appends a test-only Wasm start function that calls it and
// traps if any result differs. Node only loads the test module; there is no JS.
struct NativeWasm<'a> {
    kernel: &'a [u8],
    dim: usize,
    unit: u64,
    calls: usize,
    code: Vec<u8>,
    data: Vec<u8>,
    inputs: HashMap<Vec<u64>, usize>,
}

fn put_u(mut n: usize, out: &mut Vec<u8>) {
    while n >= 128 {
        out.push((n as u8 & 127) | 128);
        n >>= 7;
    }
    out.push(n as u8);
}
fn get_u(bytes: &[u8], at: &mut usize) -> usize {
    let mut n = 0;
    for shift in (0..35).step_by(7) {
        let b = bytes[*at];
        *at += 1;
        n |= usize::from(b & 127) << shift;
        if b < 128 {
            return n;
        }
    }
    panic!("bad test module framing");
}
fn put_const(op: u8, mut n: i64, out: &mut Vec<u8>) {
    out.push(op);
    loop {
        let b = n as u8 & 127;
        n >>= 7;
        let last = n == if b & 64 == 0 { 0 } else { -1 };
        out.push(if last { b } else { b | 128 });
        if last {
            return;
        }
    }
}
fn frame(bytes: &[u8], out: &mut Vec<u8>) {
    put_u(bytes.len(), out);
    out.extend_from_slice(bytes);
}
fn section(id: u8, bytes: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    frame(bytes, out);
}

impl<'a> NativeWasm<'a> {
    fn new(kernel: &'a [u8], dim: usize, algebra: Algebra) -> Self {
        Self { kernel, dim, unit:algebra.identity(), calls:0,
            code:vec![0], data:Vec::new(), inputs:HashMap::new() }
    }

    fn data_pointer(&mut self, words: &[u64]) -> usize {
        if let Some(&known) = self.inputs.get(words) {
            return known;
        }
        let address = 16 * self.dim + self.data.len();
        for &word in words {
            self.data.extend_from_slice(&word.to_le_bytes());
        }
        self.inputs.insert(words.to_vec(), address);
        address
    }

    fn check(&mut self, input: &[u64], matrices: &[&Matrix], expected: &[u64]) {
        let mut original = input.to_vec();
        original.push(self.unit);
        let mut src = self.data_pointer(&original);
        let mut dst = 0;
        for m in matrices {
            let ptr = self.data_pointer(m);
            for ptr in [dst, src, ptr] {
                put_const(0x41, ptr as i64, &mut self.code);
            }
            self.code.extend_from_slice(&[0x10, 0]); // call the exact kernel
            self.calls += 1;
            src = dst;
            dst = 8 * self.dim - dst;
        }
        for (i, v) in expected.iter().copied().chain([self.unit]).enumerate() {
            put_const(0x41, src as i64, &mut self.code);
            self.code.extend_from_slice(&[0x29, 3]); // i64.load
            put_u(8 * i, &mut self.code);
            put_const(0x42, v as i64, &mut self.code);
            // i64.ne; if void; unreachable; end
            self.code.extend_from_slice(&[0x52, 0x04, 0x40, 0x00, 0x0b]);
        }
    }

    fn run(mut self) -> Output {
        self.code.push(0x0b);
        let mut data = vec![1, 0]; // one active segment, default memory
        put_const(0x41, (16 * self.dim) as i64, &mut data);
        data.push(0x0b);
        frame(&self.data, &mut data);
        let pages = (16 * self.dim + self.data.len()).div_ceil(65_536);
        let mut memory = vec![1, 1];
        put_u(pages, &mut memory);
        put_u(pages, &mut memory);
        let mut module = self.kernel[..8].to_vec();
        let mut at = 8;
        while at < self.kernel.len() {
            let id = self.kernel[at];
            at += 1;
            let n = get_u(self.kernel, &mut at);
            let payload = &self.kernel[at..at + n];
            at += n;
            match id {
                1 => {
                    assert_eq!(payload[0], 1);
                    let mut types = vec![2];
                    types.extend_from_slice(&payload[1..]);
                    types.extend_from_slice(&[0x60, 0, 0]); // test start: () -> ()
                    section(id, &types, &mut module);
                }
                3 => {
                    assert_eq!(payload, &[1, 0]);
                    section(id, &[2, 0, 1], &mut module);
                }
                5 => section(id, &memory, &mut module),
                7 => section(id, payload, &mut module),
                10 => {
                    assert_eq!(payload[0], 1);
                    section(8, &[1], &mut module);
                    let mut code = vec![2];
                    code.extend_from_slice(&payload[1..]); // framings and function body unchanged
                    frame(&self.code, &mut code);
                    section(id, &code, &mut module);
                }
                _ => panic!("unexpected production section in test runner: {id}"),
            }
        }
        section(11, &data, &mut module);
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let file = std::env::temp_dir().join(format!(
            "sods-kernel-{}-{}.wasm",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&file, module).unwrap();
        let output = Command::new("node").arg("--disable-warning=ExperimentalWarning")
            .arg(&file).output().expect("V8 Node 24 Wasm command line");
        std::fs::remove_file(file).unwrap();
        output
    }
}

fn native_ok(engine: NativeWasm<'_>) {
    let output = engine.run();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

type Cursor = (Option<usize>, usize);
fn subrange<'a>(tree: &'a Tree, from: usize, to: usize, out: &mut Vec<&'a Matrix>) {
    let mut a = tree.size + from;
    let mut b = tree.size + to;
    let mut tail = Vec::new();
    while a < b {
        if a % 2 != 0 {
            out.push(&tree.nodes[a]);
            a += 1;
        }
        if b % 2 != 0 {
            b -= 1;
            tail.push(&tree.nodes[b]);
        }
        a /= 2;
        b /= 2;
    }
    out.extend(tail.into_iter().rev());
}

// Metadata consumer for the tests only; the real owner is tested separately.
fn cut<'a>(s: &Source, a: &'a Artifact, (mut phase, mut at): Cursor, fuel: u128)
    -> (Vec<&'a Matrix>, Cursor, u128)
{
    let mut out = Vec::new();
    let mut left = fuel;
    if let Some(p) = phase.filter(|_| at != 0) {
        let len = s.phases[p].cells.len();
        let n = left.min((len - at) as u128) as usize;
        subrange(&a.trees[p], at, at + n, &mut out);
        at += n;
        left -= n as u128;
        if at != len {
            return (out, (phase, at), fuel - left);
        }
        phase = s.phases[p].next;
        at = 0;
    }
    for level in (0..64).rev() {
        let Some(p) = phase else { break };
        if let Some(jump) = &a.jumps[p][level] {
            if jump.cost <= left {
                out.push(&jump.matrix);
                phase = jump.to;
                left -= jump.cost;
            }
        }
    }
    if let Some(p) = phase.filter(|_| left > 0) {
        assert!(left < s.phases[p].cells.len() as u128);
        at = left as usize;
        subrange(&a.trees[p], 0, at, &mut out);
        left = 0;
    }
    (out, (phase, at), fuel - left)
}

fn literal(s: &Source, input: &[u64], (mut phase, mut at): Cursor, cap: usize)
    -> (Vec<u64>, Cursor, u128)
{
    let mut used = 0;
    let mut words = input.to_vec();
    while used < cap {
        let Some(p) = phase else { break };
        let Cell::Write { dst, row } = &s.phases[p].cells[at] else {
            panic!("only writes belong to this independent affine reference");
        };
        let mut v = u128::from(row[words.len()]);
        for (&x, &coefficient) in words.iter().zip(row) {
            v = v.wrapping_add(u128::from(x) * u128::from(coefficient));
        }
        words[*dst] = v as u64;
        at += 1;
        used += 1;
        if at == s.phases[p].cells.len() {
            phase = s.phases[p].next;
            at = 0;
        }
    }
    (words, (phase, at), used as u128)
}

fn write(dst: usize, row: &[u64]) -> Cell {
    Cell::Write { dst, row: row.to_vec() }
}

#[test]
fn affine_cuts_are_exact_in_v8_for_general_phase_graphs() {
    let mut rng = 0x8aecd26471333cbdu64;
    let mut random = || {
        rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; rng
    };
    let graphs: &[&[Option<usize>]] = &[
        &[Some(1), Some(2), None], &[Some(1), Some(2), Some(1), Some(2)],
        &[Some(0), None], &[Some(2), Some(2), Some(3), Some(1)],
    ];
    let mut samples = 0;
    for words in [1, 2, 3, 5] {
        let mut cases = Vec::new();
        for graph in graphs {
            let phases = graph.iter().map(|&next| Phase {
                next, cells: (0..=random()%4).map(|_| {
                    let dst = (random() % words as u64) as usize;
                    Cell::Write { dst, row: (0..=words).map(|_| {
                        let value = random();
                        [0, 1, 2, u64::MAX, value][(random()%5) as usize]
                    }).collect() }
                }).collect(),
            }).collect();
            let source = Source {words, algebra:Algebra::Affine, phases};
            let artifact = compile(&source).unwrap();
            let plan = verify(&source,&artifact).unwrap();
            assert_eq!(plan.wasm_bytes(), artifact.kernel);
            cases.push((source, artifact));
        }
        let mut native = NativeWasm::new(&cases[0].1.kernel, words+1,Algebra::Affine);
        for (source, artifact) in &cases {
            assert_eq!(artifact.kernel, native.kernel);
            for (p, phase) in source.phases.iter().enumerate() {
                for at in 0..phase.cells.len() {
                    let input: Vec<_> = (0..words).map(|_|random()).collect();
                    for n in 0..40 {
                        let (states, cursor, used) = cut(source, artifact, (Some(p), at), n as u128);
                        let (expected, exact_cursor, exact_used) = literal(source, &input, (Some(p), at), n);
                        assert_eq!((cursor,used), (exact_cursor,exact_used));
                        native.check(&input, &states, &expected);
                        samples += 1;
                    }
                }
            }
        }
        native_ok(native);
    }
    println!("{samples} Rust source-vs-actual-Wasm affine cuts");
}

#[test]
fn no_dynamic_replay_near_u64_max_and_v8_runs_the_assertions() {
    let source = Source { words:2, algebra:Algebra::Affine, phases:vec![
        Phase {next:Some(1), cells:vec![write(0,&[1,0,3]),write(1,&[1,1,0])]},
        Phase {next:Some(0), cells:vec![write(0,&[1,0,u64::MAX-2])]},
    ] };
    let candidate = compile(&source).unwrap();
    let checked = verify(&source,&candidate).unwrap();
    let mut native = NativeWasm::new(checked.wasm_bytes(),3,Algebra::Affine);
    for raw in u64::MAX-2..=u64::MAX {
        let n = u128::from(raw);
        let (states,cursor,used) = cut(&source,&candidate,(Some(0),0),n);
        let (q,r) = (raw / 3, raw % 3);
        assert_eq!(used,n);
        assert_eq!(cursor, if r==2 {(Some(1),0)} else {(Some(0),r as usize)});
        assert_eq!(states.len(),32);
        native.check(&[u64::MAX-1,19],&states,&[
            (u64::MAX-1).wrapping_add(if r==0 {0} else {3}),
            19 + q + u64::from(r==2),
        ]);
    }
    assert_eq!(native.calls,96);
    native_ok(native);
    let mut false_witness = NativeWasm::new(checked.wasm_bytes(),3,Algebra::Affine);
    false_witness.check(&[0,0], &[&candidate.trees[0].nodes[1]], &[3,4]);
    let output = false_witness.run();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("RuntimeError: unreachable"));
}

fn relation(words: usize, edges: &[(usize,usize)]) -> Source {
    let d = words + 1;
    let mut matrix = vec![0;d*d];
    for &(from,to) in edges { matrix[to*d+from] = u64::MAX; }
    matrix[d*d-1] = u64::MAX;
    Source { words, algebra:Algebra::Or, phases:vec![
        Phase { next:Some(0), cells:vec![Cell::Transfer{matrix}] },
    ] }
}

#[test]
fn bit_images_and_lifetimes_match_all_three_vertex_graphs() {
    let baseline = compile(&relation(3,&[])).unwrap();
    let mut native = NativeWasm::new(&baseline.kernel,4,Algebra::Or);
    let mut samples = 0;
    for graph in 0u16..512 {
        let mut edges=Vec::new();
        for src in 0..3 { for dst in 0..3 {
            if graph >> (3*src+dst) & 1 != 0 { edges.push((src,dst)); }
        } }
        let source = relation(3,&edges);
        let artifact = compile(&source).unwrap();
        let verified = verify(&source,&artifact).unwrap();
        assert_eq!(verified.wasm_bytes(),native.kernel);
        let life=artifact.lifetimes.as_ref().unwrap();
        for support in 0..8 {
            let start: Vec<u64> = (0..3)
                .map(|v| if support>>v&1!=0 { (1<<63)|(1<<v) } else {0}).collect();
            let mut exact= start.clone();
            let mut first=None;
            for n in 0..5 {
                let (states,cursor,used)=cut(&source,&artifact,(Some(0),0),n);
                assert_eq!((cursor,used),((Some(0),0),n));
                if exact.iter().all(|&v|v==0) && first.is_none() { first=Some(n as usize); }
                native.check(&start,&states,&exact);
                let mut next=vec![0;3];
                for &(src,dst) in &edges { next[dst] |= exact[src]; }
                exact=next;
                samples+=1;
            }
            let joint = (0..3).filter(|&v| support >> v & 1 != 0)
                .try_fold(0,|longest,v|life[v].map(|l|l.max(longest)));
            assert_eq!(joint,first);
        }
    }
    assert_eq!(samples,20_480);
    native_ok(native);
}

#[test]
fn reject_wrong_code_wrong_lifetime_and_wrong_shapes() {
    let s = relation(5, &[(0,1), (0,2), (1,3), (2,3), (4,4)]);
    let a = compile(&s).unwrap();
    assert_eq!(a.lifetimes,Some(vec![Some(3), Some(2), Some(2), Some(1), None]));
    let mut dishonesty = a.clone();
    let pc = dishonesty.kernel.windows(2).position(|b| b == [0x83,0x84]).unwrap()+1;
    dishonesty.kernel[pc] = 0x85; // valid Wasm, but produces XOR instead of OR
    assert_eq!(verify(&s,&dishonesty).unwrap_err(), VerificationError::KernelByte(pc));
    let mut dishonesty = a;
    dishonesty.lifetimes.as_mut().unwrap()[2] = Some(1);
    assert!(matches!(verify(&s,&dishonesty),Err(VerificationError::LifetimeEdge(_))));
    let mut s = s;
    if let Cell::Transfer{matrix} = &mut s.phases[0].cells[0] {
        matrix[5] = u64::MAX; // forbidden injection into an OR payload row
    }
    assert_eq!(compile(&s).unwrap_err(),CompileError::Relation);
    s.words = usize::MAX;
    assert_eq!(compile(&s).unwrap_err(),CompileError::Workspace);
}

#[test]
fn last_supported_dimension_and_simultaneous_affine_transfer() {
    const N:usize=88;
    let mut source=Source{words:N,algebra:Algebra::Affine,phases:vec![
        Phase{next:None,cells:vec![write(N-1,&vec![u64::MAX;N+1])]},
    ]};
    let a=compile(&source).unwrap();
    let plan=verify(&source,&a).unwrap();
    let mut native=NativeWasm::new(plan.wasm_bytes(),N+1,Algebra::Affine);
    let mut expected=vec![u64::MAX;N];
    expected[N-1]=(N-1) as u64;
    native.check(&vec![u64::MAX;N], &[&a.trees[0].nodes[1]],&expected);
    native_ok(native);
    source.words=N+1;
    assert_eq!(compile(&source).unwrap_err(),CompileError::Workspace);

    let source=Source{words:2,algebra:Algebra::Affine,phases:vec![Phase{next:None,cells:vec![
        Cell::Transfer{matrix:vec![0,1,7,1,0,5,0,0,1]},write(0,&[1,1,0]),
    ]}]};
    let a=compile(&source).unwrap();
    let plan=verify(&source,&a).unwrap();
    let mut native=NativeWasm::new(plan.wasm_bytes(),3,Algebra::Affine);
    native.check(&[9,16],&[&a.trees[0].nodes[2]],&[23,14]);
    native.check(&[9,16],&[&a.trees[0].nodes[1]],&[37,14]);
    native_ok(native);
}

#[test]
fn actual_wasm_keeps_the_last_cmp_operands_after_transfer_composition() {
    use sods_verifieder::compiler::x86;
    // Compare A vs C, overwrite A, compare the same registers at a
    // different width, then compare against a different register.
    let code = [
        0x48,0x39,0xc8,  // CMP rax,rcx
        0x48,0x89,0xc8,  // MOV rax,rcx
        0x3b,0xc1,      // CMP eax,ecx
        0x66,0x3b,0xc2, // CMP ax,dx
        0x90,
    ];
    let image = x86::decode(&code,0x45217d).unwrap();
    let source = image.source();
    let candidate = compile(source).unwrap();
    let verified = verify(source,&candidate).unwrap();
    let mut wasm = NativeWasm::new(verified.wasm_bytes(),source.words+1,Algebra::Affine);
    let mut checks = 0;
    for start in 0..5 {
        let mut initial = [0u64;19];
        initial[0] = 0x80000000ffff8000;
        initial[1] = 1;
        initial[2] = 0xffff800f;
        let mut expected = initial;
        for end in start..=5 {
            let (matrices,_,used) = cut(source,&candidate,(Some(0),start),(end-start) as u128);
            assert_eq!(used,(end-start) as u128);
            wasm.check(&initial,&matrices,&expected);
            checks += 1;
            match end {
                0 => { let row = [expected[0],expected[1],64]; expected[16..].copy_from_slice(&row); }
                1 => expected[0] = expected[1],
                2 => { let row = [expected[0],expected[1],32]; expected[16..].copy_from_slice(&row); }
                3 => { let row = [expected[0],expected[2],16]; expected[16..].copy_from_slice(&row); }
                _ => {}
            }
        }
    }
    assert_eq!(checks,20);
    native_ok(wasm);
}


#[test]
fn checked_bit_linear_wasm_body_preserves_actual_word_projections() {
    use sods_verifieder::execution::Execution;
    use sods_verifieder::model::Cursor;
    let m=u64::MAX;
    let masks=[0x0000_ffff_f0f0_00ff,0xff00_0000_0000_0000];
    let source=Source {words:2,algebra:Algebra::BitLinear,phases:vec![Phase{next:None,cells:vec![
        Cell::Write{dst:0,row:vec![masks[0],masks[1],0xabcd]},
        Cell::Write{dst:1,row:vec![m,m,0x1234]},
    ]}]};
    let artifact=compile(&source).unwrap();
    let verified=verify(&source,&artifact).unwrap();
    let mut v8=NativeWasm::new(verified.wasm_bytes(),3,Algebra::BitLinear);
    let tree=&artifact.trees[0];
    for i in 0u64..128 {
        let a=0xaaaaccaa01234567u64.wrapping_mul(i);
        let b=0x1155baadfeed34f7u64.wrapping_mul(!i);
        let x=(a&masks[0])^(b&masks[1])^0xabcd;
        let expected=[x,x^b^0x1234];
        v8.check(&[a,b],&[&tree.nodes[1]],&expected);
        let cut=Execution::new(verified.clone(),&[a,b],Cursor {phase:0,at:0}).unwrap().grant(2);
        assert_eq!(cut.words,expected);
        assert_eq!(cut.work.wasm_calls,1);
    }
    native_ok(v8);
}

mod scan_fixture;
mod write_fixture;

#[test]
fn derived_data_series_power_correction_and_suffix_execute_the_real_wasm_body() {
    use sods_verifieder::{compiler::x86,verifieder::read_series};
    use scan_fixture::{ENTRY,SCAN_BYTES,fixture};
    let mut variants=[SCAN_BYTES;2];
    variants[1][8..12].copy_from_slice(&[0x48,0x8d,0x40,1]); // LEA in place of ADD
    let mut baseline=None;
    for bytes in variants {
        let image=fixture(&bytes);
        let artifact=x86::read_series::compile(&bytes,ENTRY).unwrap();
        let checked=read_series::verify(&image,ENTRY,bytes.len(),&artifact).unwrap();
        assert_eq!(checked.stride(),8);
        if let Some(full)=&baseline {assert_eq!(&artifact.trees[0].nodes[1],full);}
        else {baseline=Some(artifact.trees[0].nodes[1].clone());}
        let mut native=NativeWasm::new(checked.wasm_bytes(),21,Algebra::Affine);
        for rank in [1u64,2,19,4096] {
            let mut init=[0u64;20];
            init[0]=u64::MAX-8;
            init[7]=0x70000000;
            init[8]=0x13569;
            init[12]=91;
            let powers=(0..64).filter(|i|rank>>i&1!=0)
                .map(|i|&artifact.jumps[1][i].as_ref().unwrap().matrix).collect::<Vec<_>>();
            let mut z=init;
            z[0]=init[0].wrapping_add(rank);
            z[2]=z[0].wrapping_sub(1);
            z[8]=0;
            z[18]=320; // logical 64-bit producer, raw receipt
            native.check(&init,&powers,&z);
            let last=0x8000000000001111u64.wrapping_add(rank);
            z[19]=last;
            let mut y=z;
            y[8]=last;
            y[16]=last;
            native.check(&z,&[&artifact.trees[2].nodes[1]],&y);
            y[19]=0x323452187u64;
            let mut p=y;
            p[8]=y[19];
            p[2]=y[0];
            p[0]=y[0].wrapping_add(1);
            if bytes==SCAN_BYTES {
                p[16]=y[0];
                p[17]=1;
                p[18]=576; // ADD cannot have the same interior flag receipt as LEA
            }
            let mut nodes=Vec::new();
            subrange(&artifact.trees[0],0,3,&mut nodes);
            native.check(&y,&nodes,&p);
        }
        native_ok(native);
    }
}

#[test]
fn contiguous_write_series_uses_actual_wasm_for_complete_and_half_lap_state() {
    use scan_fixture::{ENTRY,fixture};
    use write_fixture::WRITE_BYTES;
    use sods_verifieder::{compiler::x86,verifieder::write_series};
    let image=fixture(&WRITE_BYTES);
    let a=x86::write_series::compile(&WRITE_BYTES,ENTRY).unwrap();
    let plan=write_series::verify(&image,ENTRY,WRITE_BYTES.len(),&a).unwrap();
    let mut native=NativeWasm::new(plan.wasm_bytes(),20,Algebra::Affine);
    let mut input=[0u64;19];
    input[2]=0x70007118;
    input[0]=input[2]+256;
    let mut last_lap=input;
    last_lap[2]=input[0];
    last_lap[16]=input[0];
    last_lap[17]=input[0];
    last_lap[18]=64;
    native.check(&input,&[&a.jumps[0][4].as_ref().unwrap().matrix],&last_lap);
    let mut cut=input;
    cut[2]=input[2]+16;
    cut[16]=input[2];
    cut[17]=16;
    cut[18]=576;
    let mut nodes=Vec::new();
    subrange(&a.trees[0],0,2,&mut nodes);
    native.check(&input,&nodes,&cut);
    native_ok(native);
}

mod scatter_fixture;

#[test]
fn derived_scatter_arms_and_power_run_actual_checked_v8_body() {
    use scatter_fixture::{BYTES,fixture};
    use sods_verifieder::{compiler::x86::scatter,verifieder::scatter as check};
    const LO:u64=0x401000;
    const HEAD:u64=LO+4;
    let image=fixture(&BYTES);
    let a=scatter::compile(&BYTES,LO,HEAD).unwrap();
    let verify=check::verify(&image,LO,BYTES.len(),HEAD,&a).unwrap();
    let mut v8=NativeWasm::new(verify.wasm_bytes(),22,Algebra::Affine);
    let p=0x70001000;
    let mut start=[0u64;21];
    start[2]=p;
    start[4]=0x70000000;
    start[9]=0xdead;
    start[12]=0xff00ff0f;
    for (arm,key,value) in [(0,0u64,0),(1,31,0xabcd0000ffff9999),(2,u64::MAX,0x1234)] {
        start[19]=key;
        start[20]=value;
        let mut full=start;
        full[1]=key;
        if arm==0 {full[16]=0;full[17]=0;full[18]=320;}
        else {
            full[2]=p+16;
            full[16]=p;
            full[17]=16;
            full[18]=576;
            if arm==1 {full[9]=value;}
        }
        v8.check(&start,&[&a.trees[arm].nodes[1]],&full);
        if arm==1 {
            let mut cut=start;
            cut[1]=key;
            cut[9]=value;
            cut[16]=key;
            cut[17]=31;
            cut[18]=64;
            let mut nodes=Vec::new();
            subrange(&a.trees[arm],0,6,&mut nodes);
            v8.check(&start,&nodes,&cut);
        }
    }
    let mut jump=start;
    jump[2]=p+16*32;
    jump[16]=jump[2]-16;
    jump[17]=16;
    jump[18]=576;
    v8.check(&start,&[&a.jumps[3][5].as_ref().unwrap().matrix],&jump);
    native_ok(v8);
}

mod read_window_fixture;

#[test]
fn read_window_materializes_only_the_funded_reply_registers_in_actual_wasm() {
    use read_window_fixture::{CODE,fixture};
    use sods_verifieder::{compiler::x86::read_window,verifieder::read_window as verifier};
    let img=fixture(&CODE);
    let base=0x401000;
    let a=read_window::compile(&CODE,base).unwrap();
    let p=verifier::verify(&img,base,CODE.len(),&a).unwrap();
    let mut entries=NativeWasm::new(p.wasm_bytes(),23,Algebra::Affine);
    let mut initial=[0x10203;22];
    initial[19..].copy_from_slice(&[11,56,0x400040]);
    for n in 0..=4 {
        let mut out=initial;
        for (i,dst) in [2,1,0].into_iter().take(n).enumerate() {out[dst]=initial[19+i];}
        if n>=4 {out[16]=11;out[17]=0;out[18]=320;}
        let mut nodes=Vec::new();
        subrange(&a.trees[0],0,n,&mut nodes);
        entries.check(&initial,&nodes,&out);
    }
    native_ok(entries);
}

mod counted_read_fixture;

#[test]
fn counted_read_powers_and_any_interior_capture_in_actual_wasm() {
    use counted_read_fixture::{CODE,PC,fixture};
    use sods_verifieder::{compiler::x86::counted_read,verifieder::counted_read as verifier};
    let img=fixture(&CODE);
    let a=counted_read::compile(&CODE,PC).unwrap();
    let p=verifier::verify(&img,PC,CODE.len(),&a).unwrap();
    let mut v8=NativeWasm::new(p.wasm_bytes(),21,Algebra::Affine);
    for (index,rhs) in [0,2,u32::MAX as u64].into_iter().enumerate() {
        let mut initial=[u64::MAX-index as u64;20];
        initial[0]=0x70001000;
        initial[1]=56;
        initial[2]=u64::MAX-3;
        initial[18]=0;
        initial[19]=rhs;
        for start in 0..7 {
            for end in start..=7 {
                let mut out=initial;
                for i in start..end {
                    match i {
                        0=>{out[16]=out[2];out[17]=0;out[18]=320;},
                        2=>{out[16]=rhs;out[17]=2;out[18]=32;},
                        4=>{out[16]=out[2];out[17]=1;out[18]=64;out[2]=out[2].wrapping_sub(1);},
                        5=>{out[16]=out[0];out[17]=out[1];out[18]=576;out[0]=out[0].wrapping_add(out[1]);},
                        _=>(),
                    }
                }
                let mut nodes=Vec::new();
                subrange(&a.trees[0],start,end,&mut nodes);
                v8.check(&initial,&nodes,&out);
            }
        }
        for k in [1u64,9,1<<41,0x1234u64<<40,u64::MAX] {
            let matrices=(0..64).filter(|i|k>>i&1!=0)
                .map(|i|&a.jumps[1][i].as_ref().unwrap().matrix).collect::<Vec<_>>();
            let mut out=initial;
            out[0]=initial[0].wrapping_add(k.wrapping_mul(initial[1]));
            out[2]=initial[2].wrapping_sub(k);
            out[16]=out[0].wrapping_sub(initial[1]);out[17]=initial[1];out[18]=576;
            v8.check(&initial,&matrices,&out);
        }
    }
    native_ok(v8);
}

mod ordered_records_fixture;

#[test]
fn weighted_record_tail_and_quiet_rank_use_byte_identical_v8_kernel() {
    use ordered_records_fixture::{CODE,HEAD,LO,image};
    use sods_verifieder::{compiler::x86::ordered_records,verifieder::ordered_records as check};
    let img=image(&CODE,&[]);
    let a=ordered_records::compile(&CODE,LO,HEAD).unwrap();
    let proof=check::verify(&img,LO,CODE.len(),HEAD,&a).unwrap();
    let mut wasm=NativeWasm::new(proof.wasm_bytes(),24,Algebra::Affine);
    for (kind,addend,offset) in [(9u64,u64::MAX,0),(8,19,0x1fe8),(0x1_0000_0008,u64::MAX-42,7)] {
        let mut x=[0x1234;23];
        x[0]=0x1000; x[2]=0x400000; x[10]=0x5810;
        x[19]=kind;x[20]=addend;x[21]=offset;x[22]=kind&0x7fff_ffff;
        let arm=usize::from(x[22]==8);
        let length=[9,14][arm];
        let mut out=x;
        for end in 0..=length {
            let mut nodes=Vec::new();
            subrange(&a.trees[arm],0,end,&mut nodes);
            wasm.check(&x,&nodes,&out);
            match (end,arm) {
                (0,_)=>{out[16]=out[0];out[17]=0;out[18]=320;}
                (2,_)=>out[6]=out[10],
                (3,_)=>{out[16]=out[6];out[17]=out[0];out[18]=64;out[6]=out[6].wrapping_sub(out[0]);}
                (4,_)=>out[1]=x[19],
                (5,_)=>{out[1]=x[22];out[16]=x[22];out[17]=0;out[18]=288;}
                (6,_)=>{out[16]=out[1];out[17]=8;out[18]=64;}
                (8,1)=>out[11]=x[20],
                (9,1)=>out[1]=x[21],
                (10,1)=>{out[16]=out[11];out[17]=out[2];out[18]=576;out[11]=out[11].wrapping_add(out[2]);}
                (8,0)|(13,1)=>{out[16]=out[0];out[17]=24;out[18]=64;out[0]=out[0].wrapping_sub(24);}
                _=>(),
            }
        }
        for k in [1u64,3518,u64::MAX] {
            let nodes=(0..64).filter(|i|k>>i&1!=0)
                .map(|i|&a.jumps[3][i].as_ref().unwrap().matrix).collect::<Vec<_>>();
            let mut out=x;
            let before=x[0].wrapping_sub((k-1).wrapping_mul(24));
            out[0]=before.wrapping_sub(24);out[6]=x[10].wrapping_sub(before);
            out[16]=before;out[17]=24;out[18]=64;
            wasm.check(&x,&nodes,&out);
        }
    }
    native_ok(wasm);
}

#[test]
fn actual_checked_wasm_projects_repeat_progress_and_branch_targets() {
    use read_window_fixture::fixture;
    use sods_verifieder::{
        compiler::x86,verifieder::{frontier,repeated},
    };
    let base=0x401000;
    for raw in [&[0xf3,0xaa][..],&[0x66,0xf3,0xab],&[0xf3,0x48,0xab]] {
        let img=fixture(raw);
        let a=x86::repeated::compile(raw,base).unwrap();
        let p=repeated::verify(&img,base,raw.len(),&a).unwrap();
        let mut checked=NativeWasm::new(p.wasm_bytes(),19,Algebra::Affine);
        for (dest,rcx,completed,delta) in [
            (0u64,0u64,0u64,0u64),
            (0x70000000,1,1,u64::MAX-7),
            (u64::MAX-8,u64::MAX,38,304),
        ] {
            let mut input=[0x1234;18];
            input[7]=dest;input[1]=rcx;input[16]=completed;input[17]=delta;
            let mut out=input;
            out[7]=dest.wrapping_add(delta);out[1]=rcx-completed;
            checked.check(&input,&[&a.trees[0].nodes[1]],&out);
        }
        native_ok(checked);
    }
    for raw in [&[0xff,0xe0][..],&[0xff,0x27],&[0x54],&[0x5c]] {
        let img=fixture(raw);
        let m=x86::meaning(raw,base).unwrap();
        let a=compile(&x86::frontier_source(m).unwrap()).unwrap();
        let p=frontier::verify(&img,base,raw.len(),m,&a).unwrap();
        let mut checked=NativeWasm::new(p.wasm_bytes(),20,Algebra::Affine);
        let mut x=[0x1234;19];
        x[0]=0x400011; x[4]=0x70000330; x[7]=0x70004177; x[18]=0x401233;
        let mut y=x;
        if m.load.is_some() {
            y[16]=if raw==[0x5c] {x[4]} else {x[7]};
            checked.check(&x,&[&a.trees[0].nodes[1]],&y);
        }
        let mut z=y;
        match raw {
            [0xff,0xe0]=>z[17]=x[0],
            [0xff,0x27]=>z[17]=x[18],
            [0x54]=>{z[4]=x[4]-8;z[16]=x[4]-8;z[17]=x[4];}
            [0x5c]=>z[4]=x[18],
            _=>unreachable!(),
        }
        checked.check(&y,&[&a.trees[usize::from(m.load.is_some())].nodes[1]],&z);
        native_ok(checked);
    }
}

mod byte_scan_fixture;

#[test]
fn scalar_key_arms_project_byte_flags_and_state_in_the_actual_wasm() {
    use byte_scan_fixture::{CODE,HEAD,LO,fixture};
    use sods_verifieder::{compiler::x86::scatter,verifieder::scatter as check};
    let image=fixture(&CODE);
    let a=scatter::compile(&CODE,LO,HEAD).unwrap();
    let permit=check::verify(&image,LO,CODE.len(),HEAD,&a).unwrap();
    let mut kernel=NativeWasm::new(permit.wasm_bytes(),22,Algebra::Affine);
    let domains=permit.domains().collect::<Vec<_>>();
    for key in [0,1,47,128,255] {
        let i=domains.iter().position(|(a,b,..)|(*a..=*b).contains(&key)).unwrap();
        let (_,_,cost,terminal)=domains[i];
        let mut input=[0x9876u64;21];input[0]=0x70005000;input[19]=key;
        let mut out=input;
        for end in 0..=cost {
            let mut nodes=Vec::new();
            subrange(&a.trees[i],0,end,&mut nodes);
            kernel.check(&input,&nodes,&out);
            match end {
                0=>out[2]=key,
                1=>{out[16]=key;out[17]=0;out[18]=264;}
                3 if !terminal=>{out[16]=key;out[17]=47;out[18]=8;}
                after if after+1==cost && !terminal=>{
                    out[16]=input[0];out[17]=1;out[18]=576;out[0]=input[0]+1;
                }
                _=>(),
            }
        }
    }
    native_ok(kernel);
}

mod multiway_fixture;

#[test]
fn rotated_path_powers_and_latest_live_reply_execute_in_actual_v8() {
    use multiway_fixture::{CODE,HEAD,LO,fixture};
    use sods_verifieder::{compiler::x86::counted_read,verifieder::counted_read as check};
    let img=fixture(&CODE);
    let a=counted_read::compile_at(&CODE,LO,HEAD).unwrap();
    let permit=check::verify_at(&img,LO,CODE.len(),HEAD,&a).unwrap();
    let mut v8=NativeWasm::new(permit.wasm_bytes(),21,Algebra::Affine);
    for reply in [0u64,2,7,0x6474e551,0xffff_ffff] {
        let mut x=[0x765f_u64;20];x[0]=0x400040;x[2]=11;x[7]=56;x[19]=reply;
        let mut out=x;
        for i in 0..=11 {
            let mut nodes=Vec::new();
            subrange(&a.trees[0],0,i,&mut nodes);
            v8.check(&x,&nodes,&out);
            match i {
                0=>{out[16]=x[2];out[17]=0;out[18]=320;}
                2=>out[1]=reply,
                3|5|7=>{out[16]=reply;out[17]=match i {3=>2,5=>7,_=>0x6474e551};out[18]=32;}
                9=>{out[16]=x[2];out[17]=1;out[18]=64;out[2]-=1;}
                10=>{out[16]=x[0];out[17]=x[7];out[18]=576;out[0]+=x[7];}
                _=>(),
            }
        }
        for k in [1u64,4,11,1<<40] {
            let mut nodes=(0..64).filter(|i|k>>i&1==1)
                .map(|i|&a.jumps[1][i].as_ref().unwrap().matrix).collect::<Vec<_>>();
            nodes.push(&a.trees[2].nodes[1]);
            let mut out=x;out[1]=reply;out[2]=x[2].wrapping_sub(k);
            out[0]=x[0].wrapping_add(k.wrapping_mul(x[7]));
            out[16]=out[0].wrapping_sub(x[7]);out[17]=x[7];out[18]=576;
            v8.check(&x,&nodes,&out);
        }
    }
    native_ok(v8);
}

#[test]
fn actual_wasm_projects_near_return_stack_and_loaded_target() {
    use read_window_fixture::fixture;
    use sods_verifieder::{compiler::x86,verifieder::frontier};
    let base=0x401000;
    let words=[0,1,7,8,65535,u64::MAX,u64::MAX-7,1<<63];
    for (raw,extra) in [(&[0xc3][..],0u64),(&[0xc2,0,0],0),(&[0xc2,0xff,0xff],65535)] {
        let image=fixture(raw);
        let meaning=x86::meaning(raw,base).unwrap();
        assert_eq!(meaning.flags,x86::Flags::Preserve);
        let source=x86::frontier_source(meaning).unwrap();
        assert_eq!((source.words,source.phases.len()),(19,2));
        let artifact=compile(&source).unwrap();
        let permit=frontier::verify(&image,base,raw.len(),meaning,&artifact).unwrap();
        let mut wasm=NativeWasm::new(permit.wasm_bytes(),20,Algebra::Affine);
        for &rsp in &words {
            for &response in &words {
                let mut before:[u64;19]=std::array::from_fn(|i|0x532a_9876_0000_0000u64 + i as u64);
                before[4]=rsp;
                before[18]=!response;
                let mut projected=before;
                projected[16]=rsp;
                wasm.check(&before,&[&artifact.trees[0].nodes[1]],&projected);
                // Model the exact supplied owner reply between the two kernels.
                // Word operations here aren't permission or canonicality checks.
                projected[18]=response;
                let mut published=projected;
                published[4]=rsp.wrapping_add(8).wrapping_add(extra);
                published[17]=response;
                wasm.check(&projected,&[&artifact.trees[1].nodes[1]],&published);
            }
        }
        native_ok(wasm);
    }
}

#[test]
fn actual_wasm_projects_syscall_return_pc_and_flags_snapshot() {
    use read_window_fixture::fixture;
    use sods_verifieder::{compiler::x86,verifieder::frontier};
    let raw=[0x0f,0x05];
    let words=[0,1,0x202,0x8d5,0x3f7fd7,u64::MAX,1<<63,0x5555_aaaa_5555_aaaa];
    for offset in [0usize,15,0x100] {
        let mut code=vec![0x90;offset];
        code.extend_from_slice(&raw);
        let image=fixture(&code);
        let pc=0x401000+offset as u64;
        let meaning=x86::meaning(&raw,pc).unwrap();
        let source=x86::frontier_source(meaning).unwrap();
        assert_eq!((source.words,source.phases.len()),(17,2));
        let artifact=compile(&source).unwrap();
        let permit=frontier::verify(&image,pc,raw.len(),meaning,&artifact).unwrap();
        let mut wasm=NativeWasm::new(permit.wasm_bytes(),18,Algebra::Affine);
        for (i,&incoming_flags) in words.iter().enumerate() {
            for (j,&selector) in words.iter().enumerate() {
                let mut input:[u64;17]=std::array::from_fn(|lane| {
                    words[(j+lane)%words.len()].wrapping_add((i*17+lane) as u64)
                });
                input[0]=selector;
                input[1]=!pc;
                input[11]=!incoming_flags;
                input[16]=incoming_flags;
                let mut projected=input;
                projected[1]=pc+2;
                projected[11]=incoming_flags;
                // Only the first phase is a Wasm transfer. No request
                // completion, host syscall or architectural acceptance is assumed.
                wasm.check(&input,&[&artifact.trees[0].nodes[1]],&projected);
            }
        }
        native_ok(wasm);
    }
}

#[test]
fn actual_wasm_projects_vector_and_byte_store_operands() {
    use read_window_fixture::fixture;
    use sods_verifieder::{compiler::x86,verifieder::frontier};
    let cases=[
        (&[0x0f,0x11,0x43,0x10][..],0usize), // [RBX + 16] <- XMM0
        (&[0xc6,0x45,0xf0,0x81][..],15usize), // byte [RBP - 16] <- 0x81
        (&[0xc6,0x05,0xfc,0xff,0xff,0xff,0xab][..],256usize), // byte [next RIP - 4] <- 0xab
    ];
    let words=[0,1,15,16,u64::MAX,u64::MAX-7,1<<63,0xa55a_5aa5_a55a_5aa5];
    for (case,(raw,offset)) in cases.into_iter().enumerate() {
        let mut code=vec![0x90;offset];
        code.extend_from_slice(raw);
        let image=fixture(&code);
        let pc=0x401000+offset as u64;
        let meaning=x86::meaning(raw,pc).unwrap();
        assert_eq!(meaning.flags,x86::Flags::Preserve);
        if case!=0 {
            assert_eq!(meaning.store.unwrap().width,x86::Width::Byte);
        }
        let source=x86::frontier_source(meaning).unwrap();
        assert_eq!((source.words,source.phases.len()),(19,1));
        let artifact=compile(&source).unwrap();
        let permit=frontier::verify(&image,pc,raw.len(),meaning,&artifact).unwrap();
        let mut wasm=NativeWasm::new(permit.wasm_bytes(),20,Algebra::Affine);
        for (i,&a) in words.iter().enumerate() {
            for (j,&b) in words.iter().enumerate() {
                let mut input:[u64;19]=std::array::from_fn(|lane| {
                    words[(i+j+lane)%words.len()].wrapping_add((i*19+lane) as u64)
                });
                input[3]=a;
                input[5]=a;
                input[16]=!a;
                input[17]=b;
                input[18]=words[(i+j)%words.len()];
                let mut projected=input;
                match case {
                    // The owner supplies the bank's exact operands. The
                    // shared Wasm computes the address and retains both.
                    0=>projected[16]=a.wrapping_add(16),
                    1=>{projected[16]=a.wrapping_sub(16);projected[17]=0x81;}
                    2=>{projected[16]=pc+3;projected[17]=0xab;}
                    _=>unreachable!(),
                }
                wasm.check(&input,&[&artifact.trees[0].nodes[1]],&projected);
            }
        }
        native_ok(wasm);
    }
}

#[test]
fn actual_wasm_projects_copy_window_all_intervals() {
    use read_window_fixture::fixture;
    use sods_verifieder::{compiler::x86::read_window,verifieder::read_window as verifier};
    let raw=[0x48,0x8b,0x30,0x48,0x83,0xc2,0x08,0x48,0x83,0xc0,0x08,0x48,0x89,0x72,0xf8];
    let base=0x401000;
    let image=fixture(&raw);
    let artifact=read_window::compile(&raw,base).unwrap();
    let permit=verifier::verify(&image,base,raw.len(),&artifact).unwrap();
    assert_eq!(permit.entries(),[base,base+3,base+7,base+11]);
    assert_eq!(permit.read_sites().collect::<Vec<_>>(),[base]);
    let mut wasm=NativeWasm::new(permit.wasm_bytes(),23,Algebra::Affine);
    let words=[0,1,7,8,u64::MAX-7,u64::MAX,1<<63,0x5555_aaaa_5555_aaaa];
    for i in 0..32 {
        let mut input:[u64;22]=std::array::from_fn(|lane| {
            words[(i+lane)%words.len()].wrapping_add((17*i+lane) as u64)
        });
        input[0]=words[i%8];
        input[2]=words[(i+i/8)%8];
        input[6]=!words[i%8];
        input[19]=words[i/4];
        for start in 0..4 {
            let mut out=input;
            for at in start..4 {
                match at {
                    0=>out[6]=input[19],
                    1|2=>{
                        let register=if at==1 {2}else{0};
                        out[16]=out[register];
                        out[17]=8;
                        out[18]=576;
                        out[register]=out[register].wrapping_add(8);
                    }
                    3=>{
                        out[20]=out[2].wrapping_sub(8);
                        out[21]=out[6];
                    }
                    _=>unreachable!(),
                }
                let mut nodes=Vec::new();
                subrange(&artifact.trees[0],start,at+1,&mut nodes);
                wasm.check(&input,&nodes,&out);
            }
        }
    }
    native_ok(wasm);
}

#[test]
fn actual_wasm_projects_fs_relative_qword_load() {
    use read_window_fixture::fixture;
    use sods_verifieder::{compiler::x86,verifieder::frontier};
    let base=0x401000;
    let words=[0,1,7,8,u64::MAX-7,u64::MAX,1<<63,0x5555_aaaa_5555_aaaa];
    for displacement in [0i32, -17, i32::MIN] {
        let mut raw=[0x64,0x48,0x8b,0x04,0x25,0,0,0,0];
        raw[5..].copy_from_slice(&displacement.to_le_bytes());
        let image=fixture(&raw);
        let meaning=x86::meaning(&raw,base).unwrap();
        assert_eq!(meaning.load.unwrap().width,x86::Width::Qword);
        let source=x86::frontier_source(meaning).unwrap();
        assert_eq!((source.words,source.phases.len()),(19,2));
        let artifact=compile(&source).unwrap();
        let permit=frontier::verify(&image,base,raw.len(),meaning,&artifact).unwrap();
        let mut wasm=NativeWasm::new(permit.wasm_bytes(),20,Algebra::Affine);
        for (i,&fs) in words.iter().enumerate() {
            for (j,&sample) in words.iter().enumerate() {
                let mut before:[u64;19]=std::array::from_fn(|lane| {
                    words[(i+j+lane)%words.len()].wrapping_add((i*19+lane) as u64)
                });
                before[17]=fs;
                before[18]=!sample;
                let mut projected=before;
                projected[16]=fs.wrapping_add_signed(i64::from(displacement));
                wasm.check(&before,&[&artifact.trees[0].nodes[1]],&projected);
                projected[18]=sample;
                let mut loaded=projected;
                loaded[0]=sample;
                wasm.check(&projected,&[&artifact.trees[1].nodes[1]],&loaded);
            }
        }
        native_ok(wasm);
    }
}
