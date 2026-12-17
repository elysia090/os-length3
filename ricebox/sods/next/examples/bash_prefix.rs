//! Exercise authenticated prefix cuts of the pinned Bash ELF.
//! This does not finish the Bash process or measure its startup time.
use std::{env,fs,num::NonZeroU64};

use sods_verifieder::{
    compiler::{compile,elf::Image,x86},
    execution::{initial_stack::{AuxInputs,Request},linux_thread::{TaskStop,Tid,UserTask},memory::Memory,
        counted_read as run_counted,ordered_records as run_records,repeated as run_rep,read_series as run_series,read_window as run_window,scatter as run_scatter,write_series as run_writes,x86::{FrontierStop,XmmBank,XmmValue,bind,grant_frontier}},
    verifieder::{counted_read as check_counted,ordered_records as check_records,repeated as check_rep,elf::verify_entry,frontier,read_series as check_series,read_window as check_window,scatter as check_scatter,write_series as check_writes,x86::verify_image},
};

#[derive(Default)]
struct Totals { used:u64, retired:u64 }
impl Totals {
    fn account(&mut self,used:u64,retired:u64) {
        self.used+=used;
        self.retired+=retired;
        println!("GRANT_ACCOUNT used={used} retired={retired}");
    }
}

fn main() -> Result<(),Box<dyn std::error::Error>> {
    let mut totals=Totals::default();
    let path=env::args().nth(1).ok_or("usage: bash_prefix ELF")?;
    let image=Image::parse_at(fs::read(&path)?,Some(0x400000))
        .map_err(|e|format!("ELF: {e:?}"))?;
    let entry=image.entry();
    let fetched=image.entry_code(64).map_err(|e|format!("entry authorization: {e:?}"))?;
    let bytes=fetched.bytes();
    let mut at=0;
    let (control,stop)=loop {
        if at==bytes.len() {return Err("prefix did not reach an unsupported boundary".into());}
        match x86::meaning(&bytes[at..],entry+at as u64) {
            Ok(effect) if effect.is_quiet()=>at=(effect.next_rip-entry) as usize,
            Ok(effect)=>break (Some(effect),format!("{:?}",effect.flow)),
            Err(stop)=>break (None,format!("{stop:?}")),
        }
    };
    let argv:&[&[u8]]=&[b"bash",b"--noprofile",b"--norc",b"-c",
        br#"printf '%s\n' "$1"; printf 'err:%s\n' "$1" >&2; printf 'post:%s\n' "$1"; exit 37"#,
        b"sh",b"prefix-witness"];
    let environment:&[&[u8]]=&[b"SODS_A=1",b"SODS_B=2",b"SODS_C=3"];
    let request=Request{
        stack:0x7000_0000..0x7001_0000,argv,environment,
        executable_name:path.as_bytes(),
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),
            hwcap:0,hwcap2:0,random:[0;16]},
    };
    let stack_end=request.stack.end;
    let mut memory=Memory::prepare(&image,request,1024).map_err(|e|format!("memory: {e:?}"))?;
    let initial=memory.initial_state();
    let prefix=image.entry_code(at).map_err(|e|format!("prefix authority: {e:?}"))?
        .translate().map_err(|e|format!("prefix representation: {e:?}"))?;
    let algebra=prefix.source().algebra;
    let expected_count=prefix.entries().len();
    let artifact=compile(prefix.source())?;
    let checked=verify_entry(&image,at,&artifact).map_err(|e|format!("verify entry: {e:?}"))?;
    let cut=bind(&checked,&initial).map_err(|e|format!("bind: {e:?}"))?.grant(u64::MAX);
    totals.account(cut.used,cut.retired);
    assert_eq!((cut.retired,cut.used,cut.state.rip),(expected_count as u64,expected_count as u64,entry+at as u64));
    println!("AUTHORIZED ENTRY prefix only: start={entry:#x} next={:#x} bytes={at} retired={} kernelCalls={} algebra={algebra:?} undefinedRflags={:#x}",
        cut.state.rip,cut.retired,cut.work.wasm_calls,cut.undefined_rflags);
    println!("initial RSP={:#x} final RSP={:#x} RDI={:#x} RSI={:#x} RBP={:#x} stackBytes={} relocationsReadNotApplied={}",
        initial.gpr[4],cut.state.gpr[4],cut.state.gpr[7],cut.state.gpr[6],cut.state.gpr[5],
        stack_end-initial.gpr[4],image.relative_relocations());
    let mut state=cut.state;
    if let Some(effect)=control {
        let size=(effect.next_rip-effect.pc) as usize;
        let code=compile(&x86::frontier_source(effect).map_err(|e|format!("frontier source: {e:?}"))?)?;
        let action=frontier::verify(&image,effect.pc,size,effect,&code)
            .map_err(|e|format!("frontier verification: {e:?}"))?;
        let saved=state.clone();
        let zero=grant_frontier(&action,&mut memory,&mut state,0).map_err(|e|format!("zero: {e:?}"))?;
        assert_eq!((zero.used,zero.retired,zero.stop,zero.work.wasm_calls),(0,0,FrontierStop::Budget,0));
        assert_eq!(saved,state);
        let ck=grant_frontier(&action,&mut memory,&mut state,1).map_err(|e|format!("funded: {e:?}"))?;
        totals.account(ck.used,ck.retired);
        assert_eq!((ck.used,ck.retired,ck.stop,ck.work.wasm_calls),(1,1,FrontierStop::Continue,1));
        assert_eq!(state.rflags,saved.rflags);
        println!("AUTHORIZED FRONTIER pc={:#x} next={:#x} used={} retired={} kernelCalls={} RSP {:#x} -> {:#x}",
            saved.rip,state.rip,ck.used,ck.retired,ck.work.wasm_calls,saved.gpr[4],state.gpr[4]);
        if matches!(effect.store,Some(_)) {
            let pushed=u64::from_le_bytes(memory.read::<8>(state.gpr[4]).map_err(|e|format!("stack readback: {e:?}"))?);
            assert_eq!(pushed,effect.next_rip);
            println!("return word={pushed:#x} dirtyPages={}",memory.dirty_pages());
        }
    }
    let window=image.executable(state.rip,32).map_err(|e|format!("next code inspection: {e:?}"))?;
    let mut n=0;
    while n<window.bytes().len() {
        match x86::meaning(&window.bytes()[n..],state.rip+n as u64) {
            Ok(effect) if effect.is_quiet()=>n=(effect.next_rip-state.rip) as usize,
            _=>break,
        }
    }
    if n!=0 {
        let start=state.rip;
        let translated=image.executable(start,n).map_err(|e|format!("landing bytes: {e:?}"))?
            .translate().map_err(|e|format!("landing translation: {e:?}"))?;
        let candidate=compile(translated.source())?;
        let checked=verify_image(translated,&candidate)?;
        let landed=bind(&checked,&state).map_err(|e|format!("landing bind: {e:?}"))?.grant(u64::MAX);
        totals.account(landed.used,landed.retired);
        state=landed.state;
        println!("AUTHORIZED LANDING pc={start:#x} next={:#x} bytes={n} used={} retired={} kernelCalls={} RSP={:#x} RFLAGS={:#x}",
            state.rip,landed.used,landed.retired,landed.work.wasm_calls,state.gpr[4],state.rflags);
    }
    let next=&window.bytes()[n..];
    let mut consumed=0;
    if let Ok(m)=x86::meaning(next,state.rip)
        && m.load.is_some()
    {
        consumed=(m.next_rip-m.pc) as usize;
        let c=compile(&x86::frontier_source(m).map_err(|e|format!("read source: {e:?}"))?)?;
        let plan=frontier::verify(&image,m.pc,consumed,m,&c).map_err(|e|format!("read verify: {e:?}"))?;
        let prior=state.clone();
        let x=grant_frontier(&plan,&mut memory,&mut state,1).map_err(|e|format!("read grant: {e:?}"))?;
        totals.account(x.used,x.retired);
        assert_eq!((x.used,x.retired,x.stop),(1,1,FrontierStop::Continue));
        assert_eq!(prior.rflags,state.rflags);
        // The exact pinned entry reaches MOV EAX,[RDI], reading argc.
        println!("AUTHORIZED READ pc={:#x} next={:#x} used={} retired={} readBytes={} kernelCalls={} RAX={:#x}",
            prior.rip,state.rip,x.used,x.retired,x.read_bytes,x.work.wasm_calls,state.gpr[0]);
    }
    if consumed!=0 {
        let start=state.rip;
        let view_bytes=image.executable(start,32).map_err(|e|format!("view bytes: {e:?}"))?;
        let mut len=0;
        while len<view_bytes.bytes().len() {
            match x86::meaning(&view_bytes.bytes()[len..],start+len as u64) {
                Ok(m) if m.is_quiet()=>len=(m.next_rip-start) as usize,
                _=>break,
            }
        }
        if len!=0 {
            let translated=image.executable(start,len).map_err(|e|format!("view scope: {e:?}"))?
                .translate().map_err(|e|format!("view normalization: {e:?}"))?;
            let artifact=compile(translated.source())?;
            let checked=verify_image(translated,&artifact)?;
            let cut=bind(&checked,&state).map_err(|e|format!("view bind: {e:?}"))?.grant(u64::MAX);
            totals.account(cut.used,cut.retired);
            state=cut.state;
            println!("AUTHORIZED QUIET VIEWS pc={start:#x} next={:#x} bytes={len} used={} retired={} kernelCalls={} RAX={:#x} RFLAGS={:#x}",
                state.rip,cut.used,cut.retired,cut.work.wasm_calls,state.gpr[0],state.rflags);
        }
    }
    let head=state.rip;
    let window=image.executable(head,48).map_err(|e|format!("loop window: {e:?}"))?;
    let mut count=0;
    while count<window.bytes().len() {
        match x86::meaning(&window.bytes()[count..],head+count as u64) {
            Ok(m)=>{
                count=(m.next_rip-head) as usize;
                if matches!(m.flow,x86::Flow::Conditional{target,..} if target==head) {
                    let bytes=&window.bytes()[..count];
                    let candidate=x86::read_series::compile(bytes,head).map_err(|e|format!("loop source: {e:?}"))?;
                    let checked=check_series::verify(&image,head,count,&candidate).map_err(|e|format!("series: {e:?}"))?;
                    let cut=run_series::grant(&checked,&memory,&mut state,u64::MAX).map_err(|e|format!("series cut: {e:?}"))?;
                    totals.account(cut.used,cut.retired);
                    assert_eq!(cut.stop,run_series::Stop::Fallthrough);
                    println!("AUTHORIZED SERIES pc={head:#x} next={:#x} bytes={count} used={} retired={} logicalReads={} ownerReads={} indexedWords={} stride={} kernelCalls={} RAX={:#x}",
                        state.rip,cut.used,cut.retired,cut.probes,cut.data.owner_reads,cut.data.indexed_words,checked.stride(),cut.work.wasm_calls,state.gpr[0]);
                    break;
                }
            }
            Err(_)=>break,
        }
    }
    run_quiet(&image,&mut state,&mut totals)?;
    run_write_series(&image,&mut memory,&mut state,&mut totals)?;
    if state.rip==0x4169f8 {
        run_scatter(&image,&mut memory,&mut state,0x416a00,0x416a1d,&mut totals)?;
    }
    if state.rip==0x416a1d {
        let pc=state.rip;
        let code=image.executable(pc,15).map_err(|e|format!("store authority: {e:?}"))?;
        let effect=x86::meaning(code.bytes(),pc).map_err(|e|format!("store meaning: {e:?}"))?;
        let n=(effect.next_rip-pc) as usize;
        let form=compile(&x86::frontier_source(effect).map_err(|e|format!("store operands: {e:?}"))?)?;
        let permit=frontier::verify(&image,pc,n,effect,&form).map_err(|e|format!("store verify: {e:?}"))?;
        let cut=grant_frontier(&permit,&mut memory,&mut state,1).map_err(|e|format!("store commit: {e:?}"))?;
        totals.account(cut.used,cut.retired);
        assert_eq!((cut.used,cut.retired,cut.stop,cut.written_bytes),(1,1,FrontierStop::Continue,8));
        println!("AUTHORIZED STORE pc={pc:#x} next={:#x} retirements={} bytes={}",
            state.rip,cut.retired,cut.written_bytes);
        run_quiet(&image,&mut state,&mut totals)?;
        run_write_series(&image,&mut memory,&mut state,&mut totals)?;
    }
    if state.rip==0x416a58 {
        run_scatter(&image,&mut memory,&mut state,0x416a60,0x416a80,&mut totals)?;
    }
    if state.rip==0x416a80 {
        let first=grant_current(&image,&mut memory,&mut state,&mut totals)?;
        assert_eq!((first.retired,first.read_bytes),(1,8));
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x416aa5);
        let first=state.rip;
        let cut=read_window(&image,&memory,&mut state,18,&mut totals)?;
        assert_eq!((cut.used,cut.retired,cut.read_attempts,cut.read_bytes,cut.stop),
            (4,4,3,24,run_window::Stop::ScopeEnd));
        println!("AUTHORIZED READ WINDOW pc={first:#x} next={:#x} used={} retired={} readAttempts={} readBytes={} kernelCalls={} PHNUM={} PHENT={} PHDR={:#x}",
            state.rip,cut.used,cut.retired,cut.read_attempts,cut.read_bytes,cut.work.wasm_calls,state.gpr[2],state.gpr[1],state.gpr[0]);
    }
    if state.rip==0x416ab7 {
        let head=0x416ab4;
        let size=19;
        let wire=image.executable(head,size).map_err(|e|format!("PHDR scan scope: {e:?}"))?;
        let candidate=x86::counted_read::compile(wire.bytes(),head)
            .map_err(|e|format!("PHDR scan source: {e:?}"))?;
        let approved=check_counted::verify(&image,head,size,&candidate)
            .map_err(|e|format!("PHDR scan proof: {e:?}"))?;
        let start=state.rip;
        let cut=run_counted::grant(&approved,&memory,&mut state,u64::MAX)
            .map_err(|e|format!("PHDR scan cut: {e:?}"))?;
        totals.account(cut.used,cut.retired);
        assert_eq!((cut.used,cut.retired,cut.stop,state.rip),
            (cut.retired,cut.retired,run_counted::Stop::Found,0x416ac7));
        println!("AUTHORIZED COUNTED READ pc={start:#x} next={:#x} used={} retired={} logicalReads={} ownerReads={} readBytes={} kernelCalls={} record={:#x}",
            state.rip,cut.used,cut.retired,cut.read_attempts,cut.owner_reads,cut.read_bytes,cut.work.wasm_calls,state.gpr[0]);
        let cut=grant_current(&image,&mut memory,&mut state,&mut totals)?;
        assert_eq!((cut.retired,cut.read_bytes),(1,8));
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        run_quiet(&image,&mut state,&mut totals)?;
    }
    if state.rip==0x416a8d {
        let a=read_window(&image,&memory,&mut state,22,&mut totals)?;
        assert_eq!((a.used,a.retired,a.read_attempts,a.read_bytes,a.stop),
            (4,4,2,16,run_window::Stop::ScopeEnd));
        println!("AUTHORIZED REL INPUT pc=0x416a8d next={:#x} retired={} readBytes={} spanKernels={} extent={}",
            state.rip,a.retired,a.read_bytes,a.work.wasm_calls,state.gpr[0]);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x416ae4);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        // Every operand/read and both branches were taken by the checked
        // execution above. The fixture's REL table was architecturally empty.
        assert_eq!(state.rip,0x416b0a);
        let a=read_window(&image,&memory,&mut state,22,&mut totals)?;
        assert_eq!((a.used,a.retired,a.read_attempts,a.read_bytes,a.stop),
            (4,4,2,16,run_window::Stop::ScopeEnd));
        println!("AUTHORIZED RELA INPUT pc=0x416b0a next={:#x} retired={} readBytes={} spanKernels={} extent={}",
            state.rip,a.retired,a.read_bytes,a.work.wasm_calls,state.gpr[0]);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x416b44);
    }
    if state.rip==0x416b44 {
        let pc=state.rip;
        let lo=pc-4;
        let size=47;
        let wire=image.executable(lo,size).map_err(|e|format!("record scope: {e:?}"))?;
        let candidate=x86::ordered_records::compile(wire.bytes(),lo,pc)
            .map_err(|e|format!("record source: {e:?}"))?;
        let checked=check_records::verify(&image,lo,size,pc,&candidate)
            .map_err(|e|format!("record certificate: {e:?}"))?;
        let extent=state.gpr[0];
        let table=state.gpr[10].wrapping_sub(extent);
        let bias=state.gpr[2];
        let cut=run_records::grant(&checked,&mut memory,&mut state,u64::MAX)
            .map_err(|e|format!("record window: {e:?}"))?;
        totals.account(cut.used,cut.retired);
        assert_eq!((cut.used,cut.retired,cut.stop,state.rip),
            (cut.retired,cut.retired,run_records::Stop::ScopeEnd,0x416b6f));
        assert_eq!(cut.records,extent/24);
        assert_eq!((cut.reads,cut.writes),(3*cut.records,cut.records));
        // Independent RELATIVE result check using the actual owner bytes
        // after the grant. The source itself determined the execution.
        let mut expected=std::collections::BTreeMap::new();
        for i in 0..cut.records {
            let [offset,kind,addend]:[u64;3]=std::array::from_fn(|j|{
                let addr=table+i*24+j as u64*8;
                u64::from_le_bytes(memory.read::<8>(addr).expect("observed source record"))
            });
            assert_eq!(kind,8);
            expected.insert(bias.wrapping_add(offset),bias.wrapping_add(addend));
        }
        for (&addr,&word) in &expected {
            assert_eq!(u64::from_le_bytes(memory.read::<8>(addr).expect("published slot")),word);
        }
        assert_eq!(cut.unique_writes,expected.len());
        println!("AUTHORIZED ORDERED RECORDS pc={pc:#x} next={:#x} used={} retired={} complete={} ownerReads={} paidStores={} uniqueStoreWords={} kernelCalls={} liveBefore={table:#x} debtAfter={}",
            state.rip,cut.used,cut.retired,cut.records,cut.reads,cut.writes,cut.unique_writes,cut.work.wasm_calls,state.gpr[0]);
    }
    if state.rip==0x416b6f {
        let cut=read_window(&image,&memory,&mut state,22,&mut totals)?;
        assert_eq!((cut.retired,cut.read_attempts,cut.read_bytes,state.rip),(4,2,16,0x416b85));
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x416bad);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x416bce); // actual RELR absence
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(state.rip,0x416be2);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x416be4); // actual register-target jump
        let p=read_window(&image,&memory,&mut state,30,&mut totals)?;
        assert_eq!((p.retired,p.read_attempts,p.read_bytes,state.rip),(6,1,4,0x416c02));
        println!("AUTHORIZED ABI WINDOW next={:#x} retired={} ownerReads={} argc={}",
            state.rip,p.retired,p.read_attempts,state.gpr[6]);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x4faebc);
        for (pc,after) in [(0x4faebc,0x4faec3),(0x4faec3,0x4faed0)] {
            assert_eq!(state.rip,pc);
            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
            run_quiet(&image,&mut state,&mut totals)?;
            assert_eq!(state.rip,after);
        }
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.read_bytes,8);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x4fac80);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(state.rip,0x4fac99);
        println!("AUTHORIZED LIBC FRAME next={:#x} RDI={:#x} instanceCnt={}",state.rip,state.gpr[7],state.gpr[1]);
    }
    if state.rip==0x4fac99 {
        let pc=state.rip;
        let first=state.gpr[7];
        let n=state.gpr[1];
        let rep=image.executable(pc,3).map_err(|e|format!("repeat bytes: {e:?}"))?;
        let artifact=x86::repeated::compile(rep.bytes(),pc).map_err(|e|format!("repeat source: {e:?}"))?;
        let permit=check_rep::verify(&image,pc,3,&artifact).map_err(|e|format!("repeat proof: {e:?}"))?;
        let cut=run_rep::grant(&permit,&mut memory,&mut state,u64::MAX).map_err(|e|format!("repeat cut: {e:?}"))?;
        totals.account(cut.used,cut.retired);
        assert_eq!((cut.used,cut.retired,cut.stop,cut.elements,cut.bytes,state.gpr[1],state.gpr[7]),
            (1,1,FrontierStop::Continue,n,8*n,0,first+8*n));
        assert_eq!(memory.read::<304>(first).unwrap(),[0;304]);
        println!("AUTHORIZED REPEATED pc={pc:#x} next={:#x} attempts={} retires={} complete={} writtenBytes={} kernelCalls={}",
            state.rip,cut.used,cut.retired,cut.elements,cut.bytes,cut.work.wasm_calls);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(state.rip,0x4facb0);
        let head=state.rip;
        let n=13;
        let bytes=image.executable(head,n).map_err(|e|format!("libc env bytes: {e:?}"))?;
        let artifact=x86::read_series::compile(bytes.bytes(),head).map_err(|e|format!("libc env source: {e:?}"))?;
        let checked=check_series::verify(&image,head,n,&artifact).map_err(|e|format!("libc env proof: {e:?}"))?;
        let cut=run_series::grant(&checked,&memory,&mut state,u64::MAX).map_err(|e|format!("libc env cut: {e:?}"))?;
        totals.account(cut.used,cut.retired);
        assert_eq!((cut.stop,state.rip),(run_series::Stop::Fallthrough,0x4facbd));
        println!("AUTHORIZED LIBC ENV pc={head:#x} next={:#x} retires={} logicalReads={} ownerReads={} kernelCalls={}",
            state.rip,cut.retired,cut.probes,cut.data.owner_reads,cut.work.wasm_calls);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x4face4);
        grant_scatter_from_head(&image,&mut memory,&mut state,0x4face0,0x4facfd,&mut totals)?;
        assert_eq!(state.rip,0x4facfd);
    }
    if state.rip==0x4facfd {
        // The pinned example attests this finite boundary sequence, not
        // arbitrary guest fallback. The data loop itself is summarized.
        for _ in 0..16 {
            run_quiet(&image,&mut state,&mut totals)?;
            if state.rip==0x4fad84 {break;}
            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
            if state.rip==0x4fad84 {break;}
        }
        assert_eq!(state.rip,0x4fad84);
        let char_start=state.gpr[0].wrapping_sub(1);
        grant_scatter_from_head(&image,&mut memory,&mut state,0x4fad80,0x4fad96,&mut totals)?;
        assert_eq!(state.rip,0x4fad96);
        assert_eq!(state.gpr[2],0);
        println!("AUTHORIZED BYTE BASENAME source={char_start:#x} zero={:#x} next={:#x}",
            state.gpr[0].wrapping_sub(1),state.rip);
    }
    if state.rip==0x4fad96 {
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513d02);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        let a=read_window(&image,&memory,&mut state,7,&mut totals)?;
        assert_eq!((a.retired,a.read_attempts,state.rip),(2,1,0x513d0a));
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513d22);
        let a=read_window(&image,&memory,&mut state,12,&mut totals)?;
        assert_eq!((a.retired,a.read_attempts,state.rip),(3,3,0x513d2e));
        println!("AUTHORIZED TLS INPUT next={:#x} PHDR={:#x} PHNUM={} PHENT={} reads={} kernels={}",
            state.rip,state.gpr[0],state.gpr[2],state.gpr[7],a.read_attempts,a.work.wasm_calls);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513d4f);
    }
    if state.rip==0x513d4f {
        let head=state.rip;
        let lo=0x513d48;
        let n=32;
        let source=image.executable(lo,n).map_err(|e|format!("TLS dispatch bytes: {e:?}"))?;
        let artifact=x86::counted_read::compile_at(source.bytes(),lo,head)
            .map_err(|e|format!("TLS dispatch source: {e:?}"))?;
        let approved=check_counted::verify_at(&image,lo,n,head,&artifact)
            .map_err(|e|format!("TLS dispatch checked: {e:?}"))?;
        let mut halted=false;
        for _ in 0..=11 {
            let cut=run_counted::grant(&approved,&memory,&mut state,u64::MAX)
                .map_err(|e|format!("TLS dispatch cut: {e:?}"))?;
            totals.account(cut.used,cut.retired);
            println!("AUTHORIZED MULTIWAY head={head:#x} next={:#x} retires={} key={} reads={} kernels={}",
                state.rip,cut.retired,state.gpr[1],cut.read_attempts,cut.work.wasm_calls);
            match cut.stop {
                run_counted::Stop::Exhausted=>{assert_eq!(state.rip,0x513d8d);halted=true;break;}
                run_counted::Stop::Found=>match state.rip {
                    0x513d30=>{
                        let cut=read_window(&image,&memory,&mut state,10,&mut totals)?;
                        assert_eq!((cut.retired,state.rip),(2,0x513d3a));
                        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
                        if state.rip==0x513d3c {
                            run_quiet(&image,&mut state,&mut totals)?;
                            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.read_bytes,8);
                            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
                        }
                        assert_eq!(state.rip,lo);
                    }
                    0x513d45=>(),
                    0x513d68=>{
                        let cut=read_window(&image,&memory,&mut state,14,&mut totals)?;
                        assert_eq!((cut.retired,state.rip),(3,0x513d76));
                        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
                        assert_eq!(state.rip,lo);
                    }
                    _=>return Err("unexpected TLS classifier target".into()),
                },
                _=>return Err("TLS header probe failed".into()),
            }
            let pc=state.rip;
            let prepared=image.executable(pc,(head-pc) as usize).unwrap().translate().unwrap();
            let artifact=compile(prepared.source())?;
            let checked=verify_image(prepared,&artifact)?;
            let cut=bind(&checked,&state).map_err(|e|format!("TLS rebind: {e:?}"))?.grant(u64::MAX);
            totals.account(cut.used,cut.retired);
            state=cut.state;
            assert_eq!(state.rip,head);
            println!("AUTHORIZED TLS CONTINUATION pc={pc:#x} next={head:#x} retires={}",cut.retired);
        }
        assert!(halted);
    }
    if state.rip==0x513d8d {
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513ec8); // no PT_TLS among the live records
        let a=read_window(&image,&memory,&mut state,21,&mut totals)?;
        assert_eq!((a.retired,a.read_attempts,state.rip),(3,3,0x513edd));
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513dd4);
    }
    if state.rip==0x513dd4 {
        let cut=run_words(&image,&memory,&mut state,23,&mut totals)?;
        assert_eq!((cut.retired,state.rip),(6,0x513deb));
        for _ in 0..2 {
            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        }
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(state.rip,0x513dfd);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        if state.rip==0x513dff {
            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        }
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(state.rip,0x513e17);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        let a=run_words(&image,&memory,&mut state,11,&mut totals)?;
        assert_eq!((a.retired,state.rip),(2,0x513e29));
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(state.rip,0x513e37);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513e5a);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        assert_eq!(state.rip,0x513c83);
        // The function prologue publishes stores before the following
        // register snapshots. Do not incorporate those stores into a
        // quiet interval, even on this immutably authorized image.
        for _ in 0..4 {
            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
            run_quiet(&image,&mut state,&mut totals)?;
        }
        assert_eq!(state.rip,0x513c94);
        let a=read_window(&image,&memory,&mut state,21,&mut totals)?;
        assert_eq!((a.retired,a.read_attempts,state.rip),(3,3,0x513ca9));
        let a=run_words(&image,&memory,&mut state,14,&mut totals)?;
        assert_eq!((a.retired,state.rip),(3,0x513cb7));
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513cdf);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(state.rip,0x513ce2);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.retired,1);
        if state.rip==0x513ce4 {
            let a=read_window(&image,&memory,&mut state,7,&mut totals)?;
            assert_eq!((a.retired,a.read_attempts,state.rip),(1,1,0x513ceb));
            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
            run_quiet(&image,&mut state,&mut totals)?;
            assert_eq!(state.rip,0x513cf2);
            assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
            run_quiet(&image,&mut state,&mut totals)?;
            for _ in 0..4 {
                assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.read_bytes,8);
            }
            assert_eq!(state.rip,0x513d01);
        }
    }
    if state.rip==0x513d01 {
        let old=state.clone();
        let ret=grant_current(&image,&mut memory,&mut state,&mut totals)?;
        assert_eq!((ret.used,ret.retired,ret.read_bytes,ret.written_bytes),(1,1,8,0));
        assert_eq!((state.rip,state.gpr[4],state.rflags),(0x513e5f,old.gpr[4]+8,old.rflags));
        for i in 0..state.gpr.len() {if i!=4 {assert_eq!(state.gpr[i],old.gpr[i]);}}
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!(state.rip,0x513e68);
        assert_eq!(grant_current(&image,&mut memory,&mut state,&mut totals)?.written_bytes,8);
        assert_eq!(state.rip,0x5192c8);
        run_quiet(&image,&mut state,&mut totals)?;
        assert_eq!((state.rip,state.gpr[0],state.gpr[7]),(0x5192d5,158,0x1002));
    }
    let mut guest=UserTask::from_live(memory,state,Tid::new(1).unwrap());
    if guest.state().rip==0x5192d5 {
        let base=guest.state().gpr[6];
        let (offer,ack)=grant_linux(&image,&mut guest,&mut totals)?;
        assert_eq!((offer.number(),offer.arguments()[0],ack.reply().unwrap(),ack.thread.fs_base),(158,0x1002,0,base));
        assert_eq!(guest.state().rip,0x5192d7);
        let (memory,state)=guest.live_mut().unwrap();
        assert_eq!(grant_current(&image,memory,state,&mut totals)?.read_bytes,8);
        assert_eq!(state.rip,0x513e6d);
        run_quiet(&image,state,&mut totals)?;
        assert_eq!(state.rip,0x513e6f);
        assert_eq!(grant_current(&image,memory,state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513e71);
    }
    if guest.state().rip==0x513e71 {
        let start=guest.state().clone();
        let limit=x86::word_cut::Limits{spans:8,terms:512};
        let bytes=image.executable(start.rip,9).map_err(|e|format!("vector bytes: {e:?}"))?;
        let artifact=x86::word_cut::compile(bytes.bytes(),start.rip,limit)
            .map_err(|e|format!("vector source: {e:?}"))?;
        let checked=sods_verifieder::verifieder::word_cut::verify(&image,start.rip,9,&artifact,limit)
            .map_err(|e|format!("vector permit: {e:?}"))?;
        // The example supplies availability, not values of any incoming
        // XMM words. Unobserved lanes retain their exact symbolic origins.
        assert!(guest.attach_xmm(XmmBank::unobserved()));
        let cut=guest.grant_words(&checked,u64::MAX).map_err(|e|format!("vector cut: {e:?}"))?;
        totals.account(cut.used,cut.retired);
        assert_eq!((cut.used,cut.retired,cut.state.rip,cut.work.wasm_calls),(2,2,0x513e7a,1));
        assert_eq!((cut.state.gpr,cut.state.rflags),(start.gpr,start.rflags));
        for i in 0..x86::XMM_WORDS {
            let expected=if i<2 {XmmValue::Known(start.gpr[3])}else{XmmValue::Origin(i as u8)};
            assert_eq!(guest.xmm().word(i),Some(expected));
        }
        println!("AUTHORIZED BANK pc={:#x} next={:#x} xmm0={:#x}/{:#x} retired={} kernelCalls={} liveTerms={}",
            start.rip,cut.state.rip,start.gpr[3],start.gpr[3],cut.retired,cut.work.wasm_calls,cut.work.wasm_terms);
        let (memory,state)=guest.live_mut().unwrap();
        assert_eq!(grant_current(&image,memory,state,&mut totals)?.retired,1);
        assert_eq!(state.rip,0x513e7c);
    }
    if guest.state().rip==0x513e7c {
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,1);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,4);
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(guest.state().rip,0x513e96);
        let (offer,ack)=grant_linux(&image,&mut guest,&mut totals)?;
        assert_eq!((offer.number(),ack.reply().unwrap(),ack.thread.clear_child_tid),(218,1,offer.arguments()[0]));
        assert_eq!(ack.thread.fs_base,0x5a4b18);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,4);
        for _ in 0..2 {
            run_owner_quiet(&image,&mut guest,&mut totals)?;
            assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,8);
        }
        {
            let (memory,state)=guest.live_mut().unwrap();
            let a=read_window(&image,memory,state,7,&mut totals)?;
            assert_eq!((a.retired,state.rip),(1,0x513ebe));
        }
        let address=guest.state().gpr[3]+16;
        let adjacent=[guest.memory().read::<8>(address-8).unwrap(),guest.memory().read::<8>(address+16).unwrap()];
        let a=grant_owner_current(&image,&mut guest,&mut totals)?;
        assert_eq!((a.written_bytes,a.retired,a.work.wasm_calls),(16,1,1));
        let published=guest.memory().read::<16>(address).unwrap();
        for (slot,word) in published.chunks_exact(8).enumerate() {
            assert_eq!(guest.xmm().word(slot),Some(XmmValue::Known(u64::from_le_bytes(word.try_into().unwrap()))));
        }
        assert_eq!([guest.memory().read::<8>(address-8).unwrap(),guest.memory().read::<8>(address+16).unwrap()],adjacent);
        println!("AUTHORIZED VECTOR STORE address={address:#x} footprint={} next={:#x} kernelCalls={}",
            a.written_bytes,guest.state().rip,a.work.wasm_calls);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,8);
        for _ in 0..2 {
            assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.read_bytes,8);
        }
        assert_eq!(guest.state().rip,0x4fada0);
    }
    if guest.state().rip==0x4fada0 {
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.read_bytes,8);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,8);
        assert_eq!(guest.state().rip,0x4faef6);
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
        assert_eq!(guest.state().rip,0x4faeff);
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,8);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,8);
        assert_eq!((guest.state().rip,guest.state().gpr[2]),(0x50fcc0,8));
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
        assert_eq!(guest.state().rip,0x50fce5);
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
        assert_eq!(guest.state().rip,0x50fd3c);
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
        assert_eq!(guest.state().rip,0x50fda0);
        {
            let (memory,state)=guest.live_mut().unwrap();
            run_words(&image,memory,state,11,&mut totals)?;
        }
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
        assert_eq!(guest.state().rip,0x50fdd0);
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
        assert_eq!(guest.state().rip,0x50fdd5);
        {
            let (memory,state)=guest.live_mut().unwrap();
            run_words(&image,memory,state,17,&mut totals)?;
        }
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
        assert_eq!(guest.state().rip,0x50fde8);
        let source=guest.state().gpr[0];
        let dest=guest.state().gpr[2];
        let sample=guest.memory().read::<8>(source).unwrap();
        {
            let (memory,state)=guest.live_mut().unwrap();
            let cut=run_copy_window(&image,memory,state,15,&mut totals)?;
            assert_eq!((cut.retired,cut.read_attempts,cut.read_bytes,cut.written_bytes,state.rip),
                (4,1,8,8,0x50fdf7));
            assert_eq!((state.gpr[0],state.gpr[2],state.gpr[6]),(source+8,dest+8,u64::from_le_bytes(sample)));
        }
        assert_eq!(guest.memory().read::<8>(dest).unwrap(),sample);
        for target in [0x50fe09,0x50fe1d,0x50fe27] {
            run_owner_quiet(&image,&mut guest,&mut totals)?;
            assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
            assert_eq!(guest.state().rip,target);
        }
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.read_bytes,8);
        assert_eq!(guest.state().rip,0x4faf1b);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.read_bytes,8);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,1);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.read_bytes,8);
        assert_eq!(guest.state().rip,0x4faf27);
        let fs=guest.thread_state().fs_base;
        let expected=guest.memory().read::<8>(fs).unwrap();
        let cut=grant_owner_current(&image,&mut guest,&mut totals)?;
        assert_eq!((cut.read_bytes,cut.retired,cut.work.wasm_calls),(8,1,2));
        assert_eq!(guest.state().gpr[0],u64::from_le_bytes(expected));
        println!("AUTHORIZED FS LOAD base={fs:#x} value={:#x} next={:#x} readBytes={}",
            guest.state().gpr[0],guest.state().rip,cut.read_bytes);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.written_bytes,8);
        run_owner_quiet(&image,&mut guest,&mut totals)?;
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.read_bytes,8);
        assert_eq!(guest.state().rip,0x4fadad);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.read_bytes,8);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.read_bytes,8);
        assert_eq!(grant_owner_current(&image,&mut guest,&mut totals)?.retired,1);
    }
    let state=guest.state();
    let next=image.executable(state.rip,7).map_err(|e|format!("next scope: {e:?}"))?;
    println!("NOT A PROCESS EXIT: next RIP={:#x} raw={:02x?}; entry boundary={stop}; totalUsed={} totalRetired={}",
        state.rip,next.bytes(),totals.used,totals.retired);
    Ok(())
}

fn run_copy_window(image:&Image,memory:&mut Memory<'_>,state:&mut sods_verifieder::execution::x86::State,
    size:usize,totals:&mut Totals)->Result<run_window::Cut,Box<dyn std::error::Error>> {
    let pc=state.rip;
    let source=image.executable(pc,size).map_err(|e|format!("copy scope: {e:?}"))?;
    let candidate=x86::read_window::compile(source.bytes(),pc).map_err(|e|format!("copy source: {e:?}"))?;
    let checked=check_window::verify(image,pc,size,&candidate).map_err(|e|format!("copy proof: {e:?}"))?;
    let cut=run_window::grant_with_store(&checked,memory,state,u64::MAX).map_err(|e|format!("copy cut: {e:?}"))?;
    totals.account(cut.used,cut.retired);
    println!("AUTHORIZED COPY WINDOW pc={pc:#x} next={:#x} retired={} reads={} readBytes={} writtenBytes={} kernelCalls={}",
        state.rip,cut.retired,cut.read_attempts,cut.read_bytes,cut.written_bytes,cut.work.wasm_calls);
    Ok(cut)
}

fn run_words(image:&Image,memory:&Memory<'_>,state:&mut sods_verifieder::execution::x86::State,
    size:usize,totals:&mut Totals)->Result<sods_verifieder::execution::x86::Cut,Box<dyn std::error::Error>> {
    let pc=state.rip;
    let limits=x86::word_cut::Limits{spans:32,terms:2048};
    let source=image.executable(pc,size).map_err(|e|format!("word scope: {e:?}"))?;
    let candidate=x86::word_cut::compile(source.bytes(),pc,limits).map_err(|e|format!("word source: {e:?}"))?;
    let checked=sods_verifieder::verifieder::word_cut::verify(image,pc,size,&candidate,limits)
        .map_err(|e|format!("word proof: {e:?}"))?;
    let cut=sods_verifieder::execution::x86::bind_word(&checked,memory,state)
        .map_err(|e|format!("word bind: {e:?}"))?.grant(u64::MAX);
    assert_eq!(cut.state.rip,checked.end());
    totals.account(cut.used,cut.retired);
    *state=cut.state.clone();
    println!("AUTHORIZED WORD CUT pc={pc:#x} next={:#x} retired={} kernelCalls={} liveTerms={}",
        state.rip,cut.retired,cut.work.wasm_calls,cut.work.wasm_terms);
    Ok(cut)
}

fn read_window(image:&Image,memory:&Memory<'_>,state:&mut sods_verifieder::execution::x86::State,
    size:usize,totals:&mut Totals)->Result<run_window::Cut,Box<dyn std::error::Error>> {
    let pc=state.rip;
    let source=image.executable(pc,size).map_err(|e|format!("read scope: {e:?}"))?;
    let candidate=x86::read_window::compile(source.bytes(),pc).map_err(|e|format!("read source: {e:?}"))?;
    let approved=check_window::verify(image,pc,size,&candidate).map_err(|e|format!("read proof: {e:?}"))?;
    let cut=run_window::grant(&approved,memory,state,u64::MAX).map_err(|e|format!("read cut: {e:?}"))?;
    totals.account(cut.used,cut.retired);
    Ok(cut)
}

fn until_flow(code:&[u8],pc:u64,quiet:bool)->usize {
    let mut pos=0;
    while pos<code.len() {
        let Ok(m)=x86::meaning(&code[pos..],pc+pos as u64) else {break;};
        let next=(m.next_rip-pc) as usize;
        if quiet&&!m.is_quiet() {return pos;}
        if !quiet&&matches!(m.flow,x86::Flow::Conditional{target,..} if target==pc) {return next;}
        pos=next;
    }
    if quiet {pos} else {0}
}

fn run_quiet(image:&Image,state:&mut sods_verifieder::execution::x86::State,totals:&mut Totals)
    ->Result<(),Box<dyn std::error::Error>>
{
    let head=state.rip;
    let window=image.executable(head,96).map_err(|e|format!("quiet bytes: {e:?}"))?;
    let quiet=until_flow(window.bytes(),head,true);
    if quiet!=0 {
        let raw=image.executable(head,quiet).map_err(|e|format!("quiet authority: {e:?}"))?
            .translate().map_err(|e|format!("quiet scope: {e:?}"))?;
        let output=compile(raw.source())?;
        let ct=verify_image(raw,&output)?;
        let cut=bind(&ct,state).map_err(|e|format!("quiet bind: {e:?}"))?.grant(u64::MAX);
        totals.account(cut.used,cut.retired);
        *state=cut.state;
        println!("AUTHORIZED QUIET pc={head:#x} next={:#x} retirements={} kernelCalls={}",
            state.rip,cut.retired,cut.work.wasm_calls);
    }
    Ok(())
}

fn run_write_series(image:&Image,memory:&mut Memory<'_>,state:&mut sods_verifieder::execution::x86::State,totals:&mut Totals)
    ->Result<(),Box<dyn std::error::Error>>
{
    let head=state.rip;
    let window=image.executable(head,48).map_err(|e|format!("write loop authority: {e:?}"))?;
    let n=until_flow(window.bytes(),head,false);
    if n!=0 {
        let candidate=x86::write_series::compile(&window.bytes()[..n],head).map_err(|e|format!("write loop source: {e:?}"))?;
        let checked=check_writes::verify(image,head,n,&candidate).map_err(|e|format!("write series: {e:?}"))?;
        let cut=run_writes::grant(&checked,memory,state,u64::MAX).map_err(|e|format!("write cut: {e:?}"))?;
        totals.account(cut.used,cut.retired);
        assert_eq!(cut.stop,run_writes::Stop::Fallthrough);
        println!("AUTHORIZED WRITES pc={head:#x} next={:#x} bytes={n} used={} retired={} stride={} publishedBytes={} chunks={} checkedSpans={} kernelCalls={}",
            state.rip,cut.used,cut.retired,checked.stripe().len(),cut.published_bytes,cut.published_chunks,cut.checked_spans,cut.work.wasm_calls);
    }
    Ok(())
}

fn run_scatter(image:&Image,memory:&mut Memory<'_>,state:&mut sods_verifieder::execution::x86::State,lo:u64,end:u64,totals:&mut Totals)
    ->Result<(),Box<dyn std::error::Error>>
{
        // Witness that starts the next already-declared byte scope. No
        // record predicate or data outcome is supplied by this example.
        let one=image.executable(state.rip,3).map_err(|e|format!("before auxv: {e:?}"))?
            .translate().map_err(|e|format!("before auxv transfer: {e:?}"))?;
        let code=compile(one.source())?;
        let checked=verify_image(one,&code)?;
        let cut=bind(&checked,state).map_err(|e|format!("before auxv bind: {e:?}"))?.grant(1);
        totals.account(cut.used,cut.retired);
        *state=cut.state;
        let jpc=state.rip;
        let jump=image.executable(jpc,2).map_err(|e|format!("auxv transfer authority: {e:?}"))?;
        let effect=x86::meaning(jump.bytes(),jpc).map_err(|e|format!("auxv transfer: {e:?}"))?;
        let code=compile(&x86::frontier_source(effect).map_err(|e|format!("auxv transfer source: {e:?}"))?)?;
        let attr=frontier::verify(image,jpc,2,effect,&code).map_err(|e|format!("auxv transfer check: {e:?}"))?;
        let ck=grant_frontier(&attr,memory,state,1).map_err(|e|format!("auxv transfer grant: {e:?}"))?;
        totals.account(ck.used,ck.retired);
        assert_eq!((ck.used,ck.retired,ck.stop),(1,1,FrontierStop::Continue));
        grant_scatter_from_head(image,memory,state,lo,end,totals)
}

fn grant_scatter_from_head(image:&Image,memory:&mut Memory<'_>,state:&mut sods_verifieder::execution::x86::State,
    lo:u64,end:u64,totals:&mut Totals)->Result<(),Box<dyn std::error::Error>>
{
        let entry=state.rip;
        let n=(end-lo) as usize;
        let bytes=image.executable(lo,n).map_err(|e|format!("auxv authority: {e:?}"))?;
        let artifact=x86::scatter::compile(bytes.bytes(),lo,entry).map_err(|e|format!("auxv source: {e:?}"))?;
        let checked=check_scatter::verify(image,lo,n,entry,&artifact).map_err(|e|format!("auxv representation: {e:?}"))?;
        let cut=run_scatter::grant(&checked,memory,state,u64::MAX).map_err(|e|format!("auxv execution: {e:?}"))?;
        totals.account(cut.used,cut.retired);
        assert_eq!(cut.stop,run_scatter::Stop::Terminal);
        println!("AUTHORIZED SCATTER entry={entry:#x} next={:#x} used={} retired={} records={} keys={} values={} writeWords={} kernelCalls={}",
            state.rip,cut.used,cut.retired,cut.complete_records,cut.data.key_reads,cut.data.value_reads,
            cut.write_words,cut.work.wasm_calls);
    Ok(())
}

fn prepare_frontier(image:&Image,pc:u64)->Result<frontier::Checked<'_>,Box<dyn std::error::Error>> {
    let bytes=image.executable(pc,15).map_err(|e|format!("frontier bytes: {e:?}"))?;
    let meaning=x86::meaning(bytes.bytes(),pc).map_err(|e|format!("frontier decode: {e:?}"))?;
    let n=(meaning.next_rip-pc) as usize;
    let artifact=compile(&x86::frontier_source(meaning).map_err(|e|format!("frontier source: {e:?}"))?)?;
    frontier::verify(image,pc,n,meaning,&artifact).map_err(|e|format!("frontier authority: {e:?}").into())
}

fn report_frontier(pc:u64,next:u64,cut:sods_verifieder::execution::x86::FrontierCut,totals:&mut Totals)
    ->sods_verifieder::execution::x86::FrontierCut
{
    totals.account(cut.used,cut.retired);
    assert_eq!((cut.used,cut.retired,cut.stop),(1,1,FrontierStop::Continue));
    println!("AUTHORIZED EFFECT pc={pc:#x} next={next:#x} used={} retired={} readBytes={} writeBytes={} kernelCalls={}",
        cut.used,cut.retired,cut.read_bytes,cut.written_bytes,cut.work.wasm_calls);
    cut
}

fn grant_current(image:&Image,memory:&mut Memory<'_>,state:&mut sods_verifieder::execution::x86::State,totals:&mut Totals)
    ->Result<sods_verifieder::execution::x86::FrontierCut,Box<dyn std::error::Error>>
{
    let pc=state.rip;
    let permit=prepare_frontier(image,pc)?;
    let cut=grant_frontier(&permit,memory,state,1).map_err(|e|format!("frontier execution: {e:?}"))?;
    Ok(report_frontier(pc,state.rip,cut,totals))
}

fn grant_owner_current(image:&Image,guest:&mut UserTask<'_>,totals:&mut Totals)
    ->Result<sods_verifieder::execution::x86::FrontierCut,Box<dyn std::error::Error>>
{
    let pc=guest.state().rip;
    let permit=prepare_frontier(image,pc)?;
    let cut=guest.grant_frontier(&permit,1).map_err(|e|format!("owned frontier: {e:?}"))?;
    Ok(report_frontier(pc,guest.state().rip,cut,totals))
}

fn run_owner_quiet(image:&Image,guest:&mut UserTask<'_>,totals:&mut Totals)->Result<(),Box<dyn std::error::Error>> {
    let (_,state)=guest.live_mut().ok_or("CPU state is awaiting a reply")?;
    run_quiet(image,state,totals)
}

fn grant_linux(image:&Image,guest:&mut UserTask<'_>,totals:&mut Totals)
    ->Result<(sods_verifieder::execution::linux_thread::Offer,sods_verifieder::execution::linux_thread::SyscallAck),Box<dyn std::error::Error>>
{
    let saved=guest.state().clone();
    let permit=prepare_frontier(image,saved.rip)?;
    let thread=guest.thread_state();
    let zero=guest.grant_syscall(&permit,0).map_err(|e|format!("request zero: {e:?}"))?;
    assert_eq!((zero.used,zero.retired,zero.stop),(0,0,TaskStop::Budget));
    let request=guest.grant_syscall(&permit,u64::MAX).map_err(|e|format!("request grant: {e:?}"))?;
    totals.account(request.used,request.retired);
    let TaskStop::Offer(offer)=request.stop else {return Err("missing owner offer".into());};
    assert_eq!((request.used,request.retired),(1,0));
    assert_eq!(guest.state(),saved);
    assert_eq!(guest.thread_state(),thread);
    let ack=guest.ack_syscall(&offer).map_err(|e|format!("request ack: {e:?}"))?;
    totals.account(ack.used,ack.retired);
    assert_eq!((ack.used,ack.retired),(0,1));
    let next=guest.state();
    assert_eq!((next.rip,next.gpr[0],next.gpr[1],next.gpr[11],next.rflags),
        (permit.meaning().next_rip,ack.reply().unwrap() as u64,permit.meaning().next_rip,saved.rflags.read(u64::MAX).ok_or("unknown syscall flags")?,saved.rflags));
    println!("AUTHORIZED LINUX REQUEST pc={:#x} next={:#x} number={} reply={} fsBase={:#x} clearTid={:#x} grant={}/{} ack={}/{}",
        saved.rip,next.rip,offer.number(),ack.reply().unwrap(),ack.thread.fs_base,ack.thread.clear_child_tid,
        request.used,request.retired,ack.used,ack.retired);
    Ok((offer,ack))
}
