use std::{process::Command, sync::atomic::{AtomicUsize,Ordering}};
use sods_verifieder::{compiler::x86::word_cut::{self,Limits}, verifieder::word_cut::verify};
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const BASE:u64=0x401000;
const RAW:[u8;9]=[0x66,0x48,0x0f,0x6e,0xc3,0x66,0x0f,0x6c,0xc0];

fn uleb(mut n:usize,out:&mut Vec<u8>) {
    while n>=128 {out.push((n as u8&127)|128);n>>=7;}
    out.push(n as u8);
}

fn get_u(bytes:&mut &[u8])->usize {
    let mut n=0;
    for shift in (0..35).step_by(7) {
        let (b,rest)=bytes.split_first().unwrap();*bytes=rest;
        n|=usize::from(b&127)<<shift;
        if b&128==0{return n;}
    }
    panic!("invalid test Wasm framing")
}

fn immediate(op:u8,mut n:i64,out:&mut Vec<u8>) {
    out.push(op);
    loop {
        let low=n as u8&127;
        n>>=7;
        if (n==0 && low&64==0)||(n == -1 && low&64!=0) {out.push(low);return;}
        out.push(low|128);
    }
}

fn frame(payload:&[u8],out:&mut Vec<u8>) {
    uleb(payload.len(),out);
    out.extend_from_slice(payload);
}

fn section(id:u8,payload:&[u8],out:&mut Vec<u8>) {
    out.push(id);
    frame(payload,out);
}

fn start_module(bytes:&[u8],bodies:usize,script:&[u8])->Vec<u8> {
    let mut output=bytes[..8].to_vec();
    let mut sections=&bytes[8..];
    while let Some((&id,rest))=sections.split_first() {
        sections=rest;
        let size=get_u(&mut sections);
        let (payload,rest)=sections.split_at(size);
        sections=rest;
        match id {
            1=>{
                let mut p=payload;
                assert_eq!(get_u(&mut p),1);
                let mut types=vec![2];
                types.extend_from_slice(p);
                types.extend_from_slice(&[0x60,0,0]);
                section(id,&types,&mut output);
            }
            3|10=>{
                let mut p=payload;
                assert_eq!(get_u(&mut p),bodies);
                let mut extended=Vec::new();
                uleb(bodies+1,&mut extended);
                extended.extend_from_slice(p);
                if id==3 {
                    extended.push(1);
                } else {
                    let mut start=Vec::new();
                    uleb(bodies,&mut start);
                    section(8,&start,&mut output);
                    // Every original body, including framing, remains unchanged.
                    frame(script,&mut extended);
                }
                section(id,&extended,&mut output);
            }
            _=>section(id,payload,&mut output),
        }
    }
    output
}

fn v8(bytes:&[u8])->std::process::Output {
    static NEXT:AtomicUsize=AtomicUsize::new(0);
    let path=std::env::temp_dir().join(format!("sods-xmm-v8-{}-{}.wasm",
        std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
    std::fs::write(&path,bytes).unwrap();
    let result=Command::new("node").arg("--disable-warning=ExperimentalWarning")
        .arg("--entry-url").arg(format!("file://{}",path.display()))
        .output().expect("Node 24 V8 Wasm runner");
    std::fs::remove_file(path).unwrap();
    result
}

fn case(script:&mut Vec<u8>,index:usize,input:[u64;48],want:[u64;51]) {
    let source=512i64;
    for (i,value) in input.into_iter().enumerate() {
        immediate(0x41,source,script);
        immediate(0x42,value as i64,script);
        script.extend_from_slice(&[0x37,3]);
        uleb(i*8,script);
    }
    immediate(0x41,0,script);
    immediate(0x41,source,script);
    script.push(0x10);
    uleb(index,script);
    for (i,value) in want.into_iter().enumerate() {
        immediate(0x41,0,script);
        script.extend_from_slice(&[0x29,3]);
        uleb(i*8,script);
        immediate(0x42,value as i64,script);
        script.extend_from_slice(&[0x52,0x04,0x40,0x00,0x0b]);
    }
}


#[test]
fn exact_checked_xmm_bank_intervals_execute_in_v8() {
    let limits=Limits{spans:128,terms:4096};
    let image=fixture(&RAW);
    let candidate=word_cut::compile(&RAW,BASE,limits).unwrap();
    let checked=verify(&image,BASE,RAW.len(),&candidate,limits).unwrap();
    assert_eq!(checked.entries(),[BASE,BASE+5]);
    assert_eq!(checked.end(),BASE+9);

    let mut script=vec![0]; // Start declares no locals.
    let interesting=[0,1,7,u64::MAX,1<<63,(1<<63)-1,0x5555aaaa5555aaaa,0xaaaa5555aaaa5555];
    let mut prng=0x8f84_cd92_1ebf_2a53u64;
    for (index,(start,end)) in [(0,1),(0,2),(1,2)].into_iter().enumerate() {
        for i in 0..64 {
            let mut input=std::array::from_fn(|_|{
                prng^=prng<<13;prng^=prng>>7;prng^=prng<<17;prng
            });
            input[3]=interesting[i%8];
            input[16]=interesting[i/8];
            input[17]=!input[16];
            let mut expected=[0;51];
            expected[..16].copy_from_slice(&input[..16]);
            expected[19..].copy_from_slice(&input[16..]);
            // MOVQ copies RBX into the low word and clears the high word.
            // PUNPCKLQDQ with equal operands duplicates the prestate low word.
            if start==0 {
                expected[19]=input[3];
                expected[20]=0;
            }
            if end==2 {
                expected[20]=expected[19];
            }
            case(&mut script,index,input,expected);
        }
    }
    script.push(0x0b);
    let ok=v8(&start_module(checked.wasm_bytes(),3,&script));
    assert!(ok.status.success(),"{}",String::from_utf8_lossy(&ok.stderr));
}
