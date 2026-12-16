use std::num::NonZeroU64;
use sods_verifieder::{
    compiler::x86::word_cut::{self,Limits},
    execution::{initial_stack::{AuxInputs,Request},memory::Memory,x86::{bind_word,Boundary,State,WordBindError}},
    verifieder::word_cut::{verify,Error},
};
mod x86_owner_fixture;
use x86_owner_fixture::fixture;

const BASE:u64=0x401000;
const RAW:[u8;16]=[0x48,0xf7,0xde,0x48,0x21,0xce,0x48,0x01,0xd6,0x48,0x8d,0x90,0xdf,0,0,0];
const POS:[u64;5]=[0,3,6,9,16];
const LIMITS:Limits=Limits{spans:128,terms:4096};
const AF:u64=16;

fn owner(image:&sods_verifieder::compiler::elf::Image)->Memory<'_> {
    Memory::prepare(image,Request{stack:0x7000_0000..0x7000_2000,argv:&[b"word-cut"],
        environment:&[],executable_name:b"test",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
            secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},2).unwrap()
}

fn state(i:usize,inputs:[u64;5])->State {
    let mut gpr=std::array::from_fn(|n| 0x1122_3344_5566_0000+n as u64);
    for (r,v) in [0,1,2,6].into_iter().zip(inputs) {gpr[r]=v;}
    State{rip:BASE+POS[i],gpr,rflags:inputs[4]}
}

#[test]
fn exact_authority_and_preparation_limits() {
    let a=fixture(&RAW);let b=fixture(&RAW);let m=owner(&a);let foreign=owner(&b);
    let bytes=word_cut::compile(&RAW,BASE,LIMITS).unwrap();
    let checked=verify(&a,BASE,RAW.len(),&bytes,LIMITS).unwrap();
    assert_eq!(checked.entries(),[BASE,BASE+3,BASE+6,BASE+9]);
    assert_eq!(checked.end(),BASE+16);
    let initial=state(0,[1,2,3,4,0x202]);
    assert_eq!(bind_word(&checked,&foreign,&initial).err(),Some(WordBindError::WrongCodeOwner));
    for rip in [BASE+1,BASE+16] {
        let mut bad=initial.clone();bad.rip=rip;
        assert_eq!(bind_word(&checked,&m,&bad).err(),Some(WordBindError::OutsideEntries{rip}));
    }
    let mut bad=initial;bad.rflags|=1<<8;
    assert_eq!(bind_word(&checked,&m,&bad).err(),Some(WordBindError::OutsideDebugProfile{rip:BASE}));

    let mut altered=RAW; altered[12]=0xde;
    let other=fixture(&altered);
    assert!(matches!(verify(&other,BASE,RAW.len(),&bytes,LIMITS),Err(Error::Difference{..})));
    let mut malformed=bytes;malformed[0]^=1;
    assert!(matches!(verify(&a,BASE,RAW.len(),&malformed,LIMITS),Err(Error::Wasm)));
    assert!(matches!(word_cut::compile(&RAW,BASE,Limits{spans:9,..LIMITS}),Err(word_cut::Error::SpanLimit)));
    assert!(matches!(word_cut::compile(&RAW,BASE,Limits{terms:1,..LIMITS}),Err(word_cut::Error::TermLimit)));
}

#[test]
fn different_register_and_constant_spelling_uses_same_exact_word_cut() {
    let raw=[0x48,0xf7,0xd8,0x48,0x21,0xc8,0x48,0x01,0xd0,0x48,0x8d,0x58,0xf7];
    let image=fixture(&raw);let memory=owner(&image);
    let bytes=word_cut::compile(&raw,BASE,LIMITS).unwrap();
    let checked=verify(&image,BASE,raw.len(),&bytes,LIMITS).unwrap();
    let mut start=state(0,[1<<63,0xffff_ffff_0000_ffff,17,0x1234,0x202]);
    for (index,want) in [1<<63,1<<63,(1<<63)+17].into_iter().enumerate() {
        let mut bound=bind_word(&checked,&memory,&start).unwrap();
        let cut=bound.grant(1); assert_eq!((cut.state.gpr[0],cut.used,cut.work.wasm_calls),(want,1,1));
        assert_eq!(cut.undefined_rflags,if index==1 {AF} else {0});
        start=cut.state;
    }
    let mut bound=bind_word(&checked,&memory,&start).unwrap();
    let cut=bound.grant(u64::MAX);
    assert_eq!(cut.state.gpr[3],(1<<63)+8);
    assert_eq!(cut.boundary,Boundary::ScopeEnd);
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
mod native {
    use super::*;
    use std::arch::global_asm;

    // The harness preserves host flags, initializes named guest inputs, and
    // captures the exact contiguous bytes without software x86 execution.
    macro_rules! span {
        ($fun:ident,$($line:literal),*)=>{
            global_asm!(concat!(".text\n.global ",stringify!($fun),"\n",stringify!($fun),":\n",
                "pushfq\nmov r8,rdi\nmov rax,[r8]\nmov rcx,[r8+8]\nmov rdx,[r8+16]\nmov rsi,[r8+24]\n",
                "push qword ptr [r8+32]\npopfq\n",$($line,"\n",)*
                "pushfq\npop qword ptr [r8+32]\nmov [r8],rax\nmov [r8+8],rcx\nmov [r8+16],rdx\nmov [r8+24],rsi\npopfq\nret"));
            unsafe extern "C" { fn $fun(p:*mut u64); }
        }
    }
    span!(s01,".byte 0x48,0xf7,0xde");
    span!(s02,".byte 0x48,0xf7,0xde,0x48,0x21,0xce");
    span!(s03,".byte 0x48,0xf7,0xde,0x48,0x21,0xce,0x48,0x01,0xd6");
    span!(s04,".byte 0x48,0xf7,0xde,0x48,0x21,0xce,0x48,0x01,0xd6,0x48,0x8d,0x90,0xdf,0,0,0");
    span!(s12,".byte 0x48,0x21,0xce");
    span!(s13,".byte 0x48,0x21,0xce,0x48,0x01,0xd6");
    span!(s14,".byte 0x48,0x21,0xce,0x48,0x01,0xd6,0x48,0x8d,0x90,0xdf,0,0,0");
    span!(s23,".byte 0x48,0x01,0xd6");
    span!(s24,".byte 0x48,0x01,0xd6,0x48,0x8d,0x90,0xdf,0,0,0");
    span!(s34,".byte 0x48,0x8d,0x90,0xdf,0,0,0");

    const NATIVE:&[(usize,usize,unsafe extern "C" fn(*mut u64))]=&[
        (0,1,s01),(0,2,s02),(0,3,s03),(0,4,s04),(1,2,s12),(1,3,s13),(1,4,s14),(2,3,s23),(2,4,s24),(3,4,s34)
    ];

    #[test]
    fn independent_native_all_contiguous_starts_and_cuts() {
        let image=fixture(&RAW);let m=owner(&image);
        let module=word_cut::compile(&RAW,BASE,LIMITS).unwrap();
        let checked=verify(&image,BASE,RAW.len(),&module,LIMITS).unwrap();
        let values=[0,1,15,16,127,128,u64::MAX,1<<63,(1<<63)-1,(1<<63)+1,0x5555aaaa5555aaaa,0xaaaa5555aaaa5555];
        for &(i,j,f) in NATIVE {
            for &s in &values {for &rcx in &values {for &rdx in &values {for flags in [0,0x8d5,0x55,0x880] {
                let args=[u64::MAX-127,rcx,rdx,s,flags|0x202];
                let mut x=args;
                unsafe {f(x.as_mut_ptr())}
                let expected=state(j,x);
                let initial=state(i,args);
                let mut run=bind_word(&checked,&m,&initial).unwrap();
                let zero=run.grant(0);
                assert_eq!((zero.state,zero.used,zero.retired,zero.work.wasm_calls),(initial,0,0,0));
                let cut=run.grant((j-i) as u64);
                let af=if j==2 {AF} else {0};
                assert_eq!((cut.state.rip,cut.state.gpr,cut.state.rflags&!af),(expected.rip,expected.gpr,expected.rflags&!af));
                assert_eq!((cut.used,cut.retired,cut.total_used,cut.total_retired,cut.work.wasm_calls,cut.undefined_rflags),
                    ((j-i) as u64,(j-i) as u64,(j-i) as u128,(j-i) as u128,1,af));
                assert_eq!(cut.boundary,if j==4 {Boundary::ScopeEnd}else{Boundary::Budget});

                let mut split=bind_word(&checked,&m,&state(i,args)).unwrap();
                for k in i..j {
                    let got=split.grant(1);
                    assert_eq!((got.used,got.total_used,got.work.wasm_calls),(1,(k+1-i) as u128,1));
                }
                let got=split.grant(0);
                assert_eq!((got.state.rip,got.state.gpr,got.state.rflags&!af,got.work.wasm_calls),
                    (expected.rip,expected.gpr,expected.rflags&!af,0));
            }}}}
        }
    }
}
