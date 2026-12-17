use std::{process::Command, sync::atomic::{AtomicUsize,Ordering}};
use sods_verifieder::{compiler::x86::word_cut::{self,Limits}, verifieder::word_cut::{verify,Error}};
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const BASE:u64=0x401000;
const RAW:[u8;16]=[0x48,0xf7,0xde,0x48,0x21,0xce,0x48,0x01,0xd6,0x48,0x8d,0x90,0xdf,0,0,0];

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
    let path=std::env::temp_dir().join(format!("sods-word-v8-{}-{}.wasm",
        std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
    std::fs::write(&path,bytes).unwrap();
    let result=Command::new("node").arg("--disable-warning=ExperimentalWarning")
        .arg("--entry-url").arg(format!("file://{}",path.display()))
        .output().expect("Node 24 V8 Wasm runner");
    std::fs::remove_file(path).unwrap();
    result
}

// Independent word/flag-operand expressions for the four raw instructions.
fn reference(start:usize,end:usize,words:[u64;16])->[u64;19] {
    let mut out=[0;19];
    out[..16].copy_from_slice(&words);
    if start==0 && end>=1 {
        out[17]=out[6];
        out[18]=64;
        out[6]=out[6].wrapping_neg();
    }
    if start<=1 && end>=2 {
        out[6]&=out[1];
        out[16]=out[6];
        out[17]=0;
        out[18]=0x140;
    }
    if start<=2 && end>=3 {
        out[16]=out[6];
        out[17]=out[2];
        out[18]=0x240;
        out[6]=out[6].wrapping_add(out[2]);
    }
    if end==4 {
        out[2]=out[0].wrapping_add(223);
    }
    out
}

fn case(script:&mut Vec<u8>,index:usize,input:[u64;16],want:[u64;19]) {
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
fn exact_checked_quiet_word_intervals_execute_in_v8() {
    let limits=Limits{spans:128,terms:4096};
    let image=fixture(&RAW);
    let candidate=word_cut::compile(&RAW,BASE,limits).unwrap();
    let checked=verify(&image,BASE,RAW.len(),&candidate,limits).unwrap();
    let mut script=vec![0]; // Start has no declared locals.
    let mut index=0;
    let interesting=[0,1,7,u64::MAX,1<<63,(1<<63)-1,0x5555aaaa5555aaaa,0xaaaa5555aaaa5555];
    let mut prng=0x5484_cdb2_a2bc_2351u64;
    for start in 0..4 {
        for end in (start+1)..=4 {
            for i in 0..64 {
                let mut input=std::array::from_fn(|_|{
                    prng^=prng<<13;prng^=prng>>7;prng^=prng<<17;prng
                });
                input[0]=interesting[i%8].wrapping_sub(if i%2==0 {223}else{224});
                input[1]=interesting[i/8];
                input[2]=interesting[(i/8+i)%8];
                input[6]=interesting[i%8];
                case(&mut script,index,input,reference(start,end,input));
            }
            index+=1;
        }
    }
    assert_eq!(index,10);
    script.push(0x0b);
    let ok=v8(&start_module(checked.wasm_bytes(),index,&script));
    assert!(ok.status.success(),"{}",String::from_utf8_lossy(&ok.stderr));

    // Replacing the actual NEG span's i64.sub with i64.add keeps
    // Wasm stack types and framing valid, but changes its loaded graph.
    let mut mutant=candidate;
    let sub=mutant.windows(3).position(|p|p[0]==0x7d && p[1]==0x21).unwrap();
    mutant[sub]=0x7c;
    assert_eq!(verify(&image,BASE,RAW.len(),&mutant,limits).unwrap_err(),Error::Difference{interval:0});
    let bad=v8(&start_module(&mutant,index,&script));
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("unreachable"),"{}",
        String::from_utf8_lossy(&bad.stderr));
}
