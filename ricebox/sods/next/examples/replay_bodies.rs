//! Export every currently supported dimensional Wasm body for external byte comparisons.
//! This is a regression fixture, never a production execution path.
use sods_verifieder::compiler::compile;
use sods_verifieder::model::{Algebra, Cell, Phase, Source};
use sods_verifieder::verifieder::verify;
use std::path::PathBuf;

fn leb(bytes: &mut &[u8]) -> usize {
    let mut n=0usize;
    for k in 0..5 {
        let (&b, rest)=bytes.split_first().expect("checked frame length");
        *bytes=rest;
        n|=usize::from(b&127)<<(7*k);
        if b<128 {return n;}
    }
    panic!("checked u32 LEB")
}

fn body(bytes: &[u8]) -> &[u8] {
    let mut rest=bytes.strip_prefix(b"\0asm\x01\0\0\0").expect("checked module");
    while let Some((&id, tail))=rest.split_first() {
        rest=tail;
        let n=leb(&mut rest);
        let (mut section, next)=rest.split_at(n);
        rest=next;
        if id==10 {
            assert_eq!(leb(&mut section),1);
            assert_eq!(leb(&mut section),section.len());
            return section;
        }
    }
    panic!("checked module has a Code section");
}

fn main() -> Result<(),Box<dyn std::error::Error>> {
    let dir=PathBuf::from(std::env::args_os().nth(1).expect("output directory"));
    std::fs::create_dir_all(&dir)?;
    let mut count=0;
    for (name, algebra, min) in [("affine",Algebra::Affine,1),("or",Algebra::Or,2),("bit-linear",Algebra::BitLinear,1)] {
        for d in min..=89 {
            let matrix=(0..d*d).map(|i|if i%d==i/d {algebra.identity()} else {0}).collect();
            let source=Source {
                words:d-1,algebra,phases:vec![Phase {
                    next:(algebra==Algebra::Or).then_some(0),
                    cells:vec![Cell::Transfer{matrix}],
                }]
            };
            let checked=verify(&source,&compile(&source)?)?;
            std::fs::write(dir.join(format!("{name}-{d}.body")),body(checked.wasm_bytes()))?;
            count+=1;
        }
    }
    println!("{count} checked Wasm Code bodies");
    Ok(())
}
