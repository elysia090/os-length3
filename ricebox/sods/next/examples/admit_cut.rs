//! Offline proof/admission wiring for one admitted quiet phase. The existing
//! checked driver is called only after Lean accepts this exact capsule.
use sods_verifieder::compiler::{compile, elf::Image as Elf, x86};
use sods_verifieder::execution::{Execution, initial_stack, x86 as x86_run};
use sods_verifieder::model::{Algebra, Cell, Cursor, Matrix, Phase, Source, Tree};
use sods_verifieder::verifieder::{elf::verify_entry, verify};
use std::env;
use std::error::Error;
use std::fs;
use std::io::Write;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const USAGE: &str = "admit_cut {normalized|x86|matrix-file|elf} NEW_DIR PC FUEL [none|claim|source|cut|wasm] [INPUT_FILE]";
const X86_FIXTURE: &[u8] = &[
    0xb8, 0x80, 0, 0, 0, // MOV EAX, 128
    0x48, 0x8d, 0x44, 0x08, 0x01, // LEA RAX,[RAX+RCX+1]
    0x4c, 0x8b, 0xc8, // MOV R9,RAX
    0x4c, 0x39, 0xc8, // CMP RAX,R9 (checked capture rows)
    0x90,
];

#[derive(Clone, Copy)]
struct Rules {
    wire_kind: u8,
    unit: u64,
    term: fn(u64, u64, u64) -> u64,
}

fn rules(algebra: Algebra) -> Result<Rules> {
    let (wire_kind, term): (u8, fn(u64, u64, u64) -> u64) = match algebra {
        Algebra::Affine => (0, |acc, a, b| acc.wrapping_add(a.wrapping_mul(b))),
        Algebra::BitLinear => (1, |acc, a, b| acc ^ (a & b)),
        Algebra::Or => return Err("algebra not admitted by this proof capsule".into()),
    };
    Ok(Rules { wire_kind, unit: algebra.identity(), term })
}

fn identity(d: usize, unit: u64) -> Matrix {
    (0..d * d).map(|i| if i / d == i % d { unit } else { 0 }).collect()
}

fn fixture() -> Source {
    let first = Cell::Write { dst: 0, row: vec![1, 2, 0, 3] };
    let joint = Cell::Transfer {
        matrix: vec![0, 1, 0, 5, 1, 0, 0, 0, 3, 0, 1, 7, 0, 0, 0, 1],
    };
    let last = Cell::Write { dst: 1, row: vec![0, 1, 1, u64::MAX] };
    Source {
        words: 3,
        algebra: Algebra::Affine,
        phases: vec![Phase {
            next: None,
            cells: vec![first, joint, last, Cell::Transfer { matrix: identity(4, 1) }],
        }],
    }
}

fn matrix_source(path: &Path) -> Result<Source> {
    let text = fs::read_to_string(path)?;
    let mut tokens = text.split_ascii_whitespace();
    let words: usize = tokens.next().ok_or("missing word count")?.parse()?;
    let count: usize = tokens.next().ok_or("missing cell count")?.parse()?;
    // The existing kernel has a one-page input/output/coefficient layout.
    if words > 88 || count == 0 {
        return Err("outside the one-phase affine fixture format".into());
    }
    let d = words + 1;
    let mut cells = Vec::new();
    for _ in 0..count {
        let matrix = (0..d * d)
            .map(|_| -> Result<u64> { Ok(tokens.next().ok_or("short matrix input")?.parse()?) })
            .collect::<Result<_>>()?;
        cells.push(Cell::Transfer { matrix });
    }
    if tokens.next().is_some() {
        return Err("trailing matrix input".into());
    }
    Ok(Source { words, algebra: Algebra::Affine, phases: vec![Phase { next: None, cells }] })
}

fn input_matrices(source: &Source, unit: u64) -> Result<Vec<Matrix>> {
    let [phase] = source.phases.as_slice() else { return Err("not one quiet phase".into()) };
    if phase.next.is_some() {
        return Err("not one quiet phase".into());
    }
    let d = source.words + 1;
    phase.cells.iter().map(|cell| match cell {
        Cell::Transfer { matrix } => Ok(matrix.clone()),
        Cell::Write { dst, row } => {
            let mut dense = identity(d, unit);
            dense[d * dst..d * (dst + 1)].copy_from_slice(row);
            Ok(dense)
        }
        Cell::Request { .. } => Err("request not admitted by this proof capsule".into()),
        Cell::Redirect { .. } | Cell::CloseWhen { .. } => Err("conditional transfer not admitted by this proof capsule".into()),
    }).collect()
}

fn append_matrix(first: &[u64], later: &[u64], d: usize, rules: Rules) -> Matrix {
    (0..d*d).map(|out| {
        let (r,c) = (out / d,out % d);
        (0..d).fold(0u64,|sum,k| {
            (rules.term)(sum, later[r*d+k], first[k*d+c])
        })
    }).collect()
}

fn selected_claim(tree: &Tree, d: usize, pc: usize, end: usize, rules: Rules) -> (Matrix, usize) {
    // Use the actual compiler artifact's ranked nodes, not the raw source
    // leaves. Lean independently checks the resulting interval transfer.
    let (mut left, mut right) = (pc + tree.size, end + tree.size);
    let mut front = Vec::new();
    let mut back = Vec::new();
    while left < right {
        if left % 2 == 1 {
            front.push(left);
            left += 1;
        }
        if right % 2 == 1 {
            right -= 1;
            back.push(right);
        }
        left /= 2;
        right /= 2;
    }
    let count = front.len() + back.len();
    let claim = front.into_iter().chain(back.into_iter().rev()).fold(identity(d, rules.unit), |prior, node| {
        append_matrix(&prior, &tree.nodes[node], d, rules)
    });
    (claim, count)
}

fn wire(header: std::fmt::Arguments<'_>, rows: &[Matrix]) -> Vec<u8> {
    let mut buf = Vec::new();
    writeln!(&mut buf, "{header}").unwrap();
    for row in rows {
        for n in row {
            write!(&mut buf, "{n} ").unwrap();
        }
        writeln!(&mut buf).unwrap();
    }
    buf
}

fn private_directory(out: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(out)?;
    }
    #[cfg(not(unix))]
    fs::create_dir(out)?;
    Ok(())
}

struct ElfScope {
    image: Elf,
    length: usize,
    file: PathBuf,
    next: String,
}

impl ElfScope {
    fn read(path: PathBuf) -> Result<(Source, Self)> {
        // Explicit bias for this static PIE entry witness.
        let image = Elf::parse_at(fs::read(&path)?, Some(0x400000))
            .map_err(|e| format!("entry ELF: {e:?}"))?;
        let start = image.entry();
        let sample = image.entry_code(64).map_err(|e| format!("entry authority: {e:?}"))?;
        let bytes = sample.bytes();
        let mut length = 0;
        let next = loop {
            if length == bytes.len() {
                return Err("no effect boundary in the authorized entry window".into());
            }
            match x86::meaning(&bytes[length..], start + length as u64) {
                Ok(m) if m.is_quiet() => {
                    let next = usize::try_from(m.next_rip.checked_sub(start).ok_or("invalid entry successor")?)?;
                    if next <= length || next > bytes.len() {
                        return Err("invalid quiet prefix extent".into());
                    }
                    length = next;
                }
                Ok(m) => break format!("flow={:?}, store={:?}", m.flow, m.store),
                Err(e) => break format!("{e:?}"),
            }
        };
        let source = image.entry_code(length).map_err(|e| format!("quiet entry authority: {e:?}"))?
            .translate().map_err(|e| format!("quiet entry translation: {e:?}"))?.source().clone();
        Ok((source, Self { image, length, file: path, next }))
    }

    fn state(&self) -> Result<x86_run::State> {
        let argv: &[&[u8]] = &[b"bash", b"--noprofile", b"--norc", b"-c", b"exit 37"];
        let stack = initial_stack::prepare(&self.image, initial_stack::Request {
            stack: 0x7000_0000..0x7001_0000,
            argv,
            environment: &[],
            executable_name: self.file.as_os_str().as_encoded_bytes(),
            aux: initial_stack::AuxInputs {
                uid: 0, euid: 0, gid: 0, egid: 0, secure: false,
                clock_ticks: NonZeroU64::new(100).unwrap(), hwcap: 0, hwcap2: 0, random: [0; 16],
            },
        }).map_err(|e| format!("entry stack: {e:?}"))?;
        Ok(stack.state())
    }
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let [kind, out, pc, fuel, ..] = args.as_slice() else { return Err(USAGE.into()) };
    let mutation = args.get(4).map_or("none", String::as_str);
    if !matches!(mutation, "none" | "claim" | "source" | "cut" | "wasm")
        || args.len() > if matches!(kind.as_str(), "matrix-file" | "elf") { 6 } else { 5 }
    {
        return Err(USAGE.into());
    }
    let (source, elf) = match kind.as_str() {
        "normalized" => (fixture(), None),
        "x86" => (x86::decode(X86_FIXTURE, 0x400000)
            .map_err(|why| format!("x86 fixture outside current scope: {why:?}"))?.source().clone(), None),
        "matrix-file" => (matrix_source(Path::new(args.get(5).ok_or(USAGE)?))?, None),
        "elf" => {
            let (source, scope) = ElfScope::read(PathBuf::from(args.get(5).ok_or(USAGE)?))?;
            (source, Some(scope))
        }
        _ => return Err(USAGE.into()),
    };
    let (pc, fuel): (usize, u64) = (pc.parse()?, fuel.parse()?);
    if elf.is_some() && pc != 0 { return Err("ELF witness starts at its authorized entry".into()); }
    let rule = rules(source.algebra)?;
    let out = PathBuf::from(out);
    let artifact = compile(&source)?;
    let plan = verify(&source, &artifact)?;
    let entry = elf.as_ref().map(|scope| verify_entry(&scope.image, scope.length, &artifact)
        .map_err(|e| format!("verify actual entry: {e:?}"))).transpose()?;
    let d = source.words + 1;
    let mut matrices = input_matrices(&source, rule.unit)?;
    let count = matrices.len();
    let remaining = count.checked_sub(pc).ok_or("entry past the source phase")?;
    let used = remaining.min(usize::try_from(fuel).unwrap_or(usize::MAX));
    let (mut claim, blocks) = selected_claim(&artifact.trees[0], d, pc, pc + used, rule);
    let mut wasm = plan.wasm_bytes().to_vec();
    assert_eq!(wasm, artifact.kernel);
    let mut claim_pc = pc;
    match mutation {
        "none" => {}
        "claim" => claim[0] ^= 1,
        "source" if used > 0 && source.words > 0 => {
            // Change the final selected cell's first output offset, without
            // violating its homogeneous row. Every input's output changes.
            let coeff = &mut matrices[pc + used - 1][d - 1];
            *coeff = coeff.wrapping_add(1);
        }
        "source" => return Err("source mutation needs a nonempty payload cut".into()),
        "cut" => claim_pc = count + 1,
        "wasm" => wasm.extend_from_slice(&[0, 2, 1, b'x']), // valid custom section
        _ => unreachable!(),
    }
    let source_wire = wire(format_args!("{} {} {count}", rule.wire_kind, source.words), &matrices);
    let claim_wire = wire(format_args!("{claim_pc} {fuel}"), std::slice::from_ref(&claim));
    let files = [
        ("source.txt", source_wire.as_slice()),
        ("claim.txt", claim_wire.as_slice()),
        ("kernel.wasm", wasm.as_slice()),
    ];
    private_directory(&out)?;
    for (name, bytes) in files {
        fs::write(out.join(name), bytes)?;
    }
    let lean = env::var_os("SODS_LEAN").unwrap_or_else(|| "lean".into());
    let checker = Path::new(env!("CARGO_MANIFEST_DIR")).join("proof/AdmitCut.lean");
    let reply = Command::new(lean).arg("-DwarningAsError=true").arg("--run").arg(checker).arg(&out).output()?;
    if !reply.status.success() {
        std::io::stderr().write_all(&reply.stderr)?;
        return Err(format!("Lean admission rejected; owner not bound ({})",reply.status).into());
    }
    if mutation != "none" {
        return Err("mutated capsule was unexpectedly admitted; owner not bound".into());
    }
    // The proof runner owns the capsule directory; execute only the same
    // immutable inputs that were sent to the trusted Lean entry point.
    for (name, bytes) in files {
        if fs::read(out.join(name))? != bytes {
            return Err("capsule changed after Lean admission; owner not bound".into());
        }
    }

    let expected_label=format!("admitted pc={pc} next={} used={used} retired={used} bytes={}\n",
        pc+used,wasm.len());
    if reply.stdout!=expected_label.as_bytes() {
        return Err("unexpected Lean admission readout; owner not bound".into());
    }
    std::io::stdout().write_all(&reply.stdout)?;

    // Apply the exact admitted matrix itself, not a separate reconstruction
    // of the range inside Execution. This is one certified fused transfer.
    // The original matrix selected above and the original Wasm bytes survive
    // admission unchanged. The ordinary Kernel loader/runner is reused.
    let fused=Source {words:source.words,algebra:source.algebra,phases:vec![Phase{
        next:None,cells:vec![Cell::Transfer {matrix:claim.clone()}],
    }]};
    let mut one=compile(&fused)?;
    one.kernel=wasm;
    let verified=verify(&fused,&one)?;
    let actual_state = elf.as_ref().map(ElfScope::state).transpose()?;
    let mut values: Vec<u64> = if let Some(state) = &actual_state {
        let mut words = vec![0; source.words];
        words[..x86::WORDS].copy_from_slice(&state.gpr);
        words
    } else {
        (0..source.words)
            .map(|i| u64::MAX.wrapping_sub((i as u64).wrapping_mul(0x9e3779b97f4a7c15))).collect()
    };
    let mut owner = Execution::new(verified,&values,Cursor {phase:0,at:0})
        .map_err(|why| format!("checked entry binding failed: {why:?}"))?;
    values.push(rule.unit);
    let want: Vec<u64> = claim.chunks_exact(d).take(source.words).map(|row| {
        row.iter().zip(&values).fold(0u64, |acc, (&coefficient, &word)| {
            (rule.term)(acc, coefficient, word)
        })
    }).collect();
    let physical_grant=u64::from(used>0);
    let cut=owner.grant(physical_grant);
    assert_eq!(cut.words,want);
    assert_eq!((cut.used,cut.retired),(physical_grant,physical_grant));
    assert_eq!(cut.work.wasm_calls,u128::from(physical_grant));
    let boundary = if pc + used == count { "ScopeEnd" } else { "Budget" };
    println!(
        "EXECUTION after Lean: source={kind} cursor={pc} fuel={fuel} retired={used} selectedBlocks={blocks} kernelCalls={} words={} boundary={boundary}",
        cut.work.wasm_calls,want.len(),
    );
    if let (Some(scope), Some(verified)) = (elf, entry) {
        // Map the one certified cut to the actual admitted ELF's PC. Do not
        // run another interpreter or re-dispatch the x86 prefix here.
        let rip = verified.image().rip(Cursor { phase: 0, at: pc + used }).ok_or("invalid entry cut")?;
        println!("AUTHORIZED ELF after Lean: algebra={:?} rip={:#x}->{rip:#x} extent={} used={used} next outside scope: {}",
            source.algebra, scope.image.entry(), scope.length, scope.next);
    }
    Ok(())
}
