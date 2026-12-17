//! Same process owner, normal ELF bytes and initial stack; never a real pin.
use std::{num::NonZeroU64,ops::Range};
use sods_verifieder::{compiler::{self,elf::Image,x86::{self,word_cut::Limits}},
    verifieder,execution::{initial_stack::{AuxInputs,Request},
        linux_thread::{OutsideCurrent,Preparation,ReadSeriesWork,TaskStop,Tid,UserTask}, memory::{Access,Fault,FaultCause}}};
#[cfg(all(target_arch="x86_64",target_os="linux"))]
use sods_verifieder::execution::linux_thread::Completion;
mod scan_fixture;
use scan_fixture::{ENTRY,SCAN_BYTES,fixture};

const STACK:Range<u64>=0x7000_0000..0x7001_0000;
const LIMITS:Limits=Limits{spans:64,terms:4096};
const AF:u64=1<<4;

fn owner<'a>(image:&'a Image,env:&[&[u8]],stack:Range<u64>)->UserTask<'a> {
    UserTask::prepare(image,Request{stack,argv:&[b"scan"],environment:env,executable_name:b"/scan",
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),
            hwcap:0,hwcap2:0,random:[7;16]}},Tid::new(1).unwrap(),2,0).unwrap()
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
fn assemble_and_exit(env:&[(String,String)])->(Image,std::process::Output) {
    use std::{fs,path::PathBuf,process::Command,time::{SystemTime,UNIX_EPOCH}};
    struct Temp(PathBuf);
    impl Drop for Temp {fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    let d=Temp(std::env::temp_dir().join(format!("sods-owned-series-{}-{}",std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos())));
    fs::create_dir(&d.0).unwrap();
    fs::write(d.0.join("scan.s"),r#"
.text
.global _start
_start:
    mov %rsp,%rdi
    mov (%rdi),%rax
    add $1,%rax
    jmp head
head:
    mov 8(%rdi,%rax,8),%r8
    mov %rax,%rdx
    add $1,%rax
    test %r8,%r8
    jne head
    mov %rdx,%rdi
    sub $2,%rdi
    mov $60,%eax
    syscall
    ud2
.section .note.GNU-stack,"",@progbits
"#).unwrap();
    let tool=|name,args:&[&str]| {
        let out=Command::new(name).current_dir(&d.0).args(args).output().unwrap();
        assert!(out.status.success(),"{name}: {}",String::from_utf8_lossy(&out.stderr));
    };
    tool("as",&["--64","-o","scan.o","scan.s"]);
    tool("ld",&["-m","elf_x86_64","-static","--build-id=none","--strip-all","-o","scan","scan.o"]);
    let path=d.0.join("scan");
    let out=Command::new(&path).env_clear().envs(env.iter().map(|(name,value)|(name,value))).output().unwrap();
    (Image::parse(fs::read(path).unwrap()).unwrap(),out)
}

fn check_nonempty_endpoint(task:&UserTask<'_>, entry:u64, envs:u64) {
    let end=entry+12+SCAN_BYTES.len() as u64;
    let state=task.state();
    assert_eq!((state.rip,state.gpr[0],state.gpr[2],state.gpr[8],state.rflags.known(),state.rflags.read(!AF)),
        (end,envs+3,envs+2,0,!AF,Some(0x246)));
}

#[cfg(all(target_arch="x86_64",target_os="linux"))]
#[test]
fn ordinary_nonempty_envp_passes_native_exit_and_every_funded_split() {
    let n=7;
    let env:Vec<_>=(0..n).map(|i|(format!("X{i}"),format!("value{i}"))).collect();
    let (img,native)=assemble_and_exit(&env);
    assert_eq!((native.status.code(),native.stdout,native.stderr),(Some(n),vec![],vec![]));
    let values:Vec<_>=env.iter().map(|(name,value)|format!("{name}={value}").into_bytes()).collect();
    let pairs:Vec<_>=values.iter().map(Vec::as_slice).collect();
    let len=5;
    let fuel=4+len*(n+1) as u64;
    let mut whole=owner(&img,&pairs,STACK);
    let entry=whole.state().rip;
    let a=whole.grant_current(fuel,LIMITS);
    assert_eq!((a.used,a.retired,a.stop,a.series),
        (fuel,fuel,TaskStop::Budget,ReadSeriesWork{logical_attempts:8,owner_reads:0,index_queries:1,indexed_words:8}));
    assert_eq!(a.preparation.series.unwrap().source_bytes,17);
    assert_eq!((a.reads.attempts,a.reads.bytes),(1,8)); // prior argc, not the eight logical envp reads
    check_nonempty_endpoint(&whole,entry,n as u64);
    let expected=whole.state();
    let origins:Vec<_>=(0..=fuel).map(|q|{
        let mut t=owner(&img,&pairs,STACK);
        let cut=t.grant_current(q,LIMITS);
        assert_eq!((cut.used,cut.retired,cut.stop),(q,q,TaskStop::Budget));
        t.state()
    }).collect();
    for q in 0..=fuel {
        let mut t=owner(&img,&pairs,STACK);
        let zero=t.grant_current(0,Limits{spans:0,terms:0});
        assert_eq!((zero.preparation,zero.series),(Preparation::default(),ReadSeriesWork::default()));
        let h=t.grant_current(q,LIMITS);
        assert_eq!((h.retired,t.state()),(q,origins[q as usize].clone()));
        let j=t.grant_current(fuel-q,LIMITS);
        assert_eq!((j.retired,h.series.logical_attempts+j.series.logical_attempts,t.state()),(fuel-q,8,expected.clone()));
        assert!(!matches!(j.stop,TaskStop::Memory{..}|TaskStop::Offer(_)|TaskStop::Outside{..}));
        if q>=5 {assert!(j.preparation.series.is_none());}
    }
    let x=whole.grant_current(4,LIMITS);
    let TaskStop::Offer(offer)=x.stop else {panic!("normal Linux exit: {x:?}")};
    assert_eq!((x.used,x.retired,offer.number(),offer.arguments()[0]),(4,3,60,7));
    assert_eq!(whole.ack_syscall(&offer).unwrap().completion,Completion::Exit{status:7});
}

fn fixed_source(address:u64,stride_two:bool)->Image {
    let mut code=vec![0x48,0xbf];                   // ordinary MOVABS RDI, data - 8
    code.extend_from_slice(&(address-8).to_le_bytes());
    code.extend_from_slice(&[0xeb,0]);              // direct to same actual verified loop head
    code.extend_from_slice(&SCAN_BYTES);           // not pinned guest input
    if stride_two {code[12+11]=2;}
    fixture(&code)
}

#[test]
fn aligned_large_series_is_one_index_query_and_one_powered_application() {
    // argc is fixed at one. The program computes envp from the normal stack.
    let mut code=vec![0x48,0x89,0xe7,0x48,0xc7,0xc0,2,0,0,0,0xeb,0];
    code.extend_from_slice(&SCAN_BYTES);
    let image=fixture(&code);
    let n=257usize;
    let strings:Vec<_>=(0..n).map(|i|format!("X{i}=v").into_bytes()).collect();
    let env:Vec<_>=strings.iter().map(Vec::as_slice).collect();
    let mut t=owner(&image,&env,STACK);
    let indexed_total=(STACK.end-t.state().gpr[4])/8;
    let pre=t.grant_current(3,LIMITS);
    assert_eq!((pre.used,pre.retired,pre.stop,t.state().rip),(3,3,TaskStop::Budget,ENTRY+12));
    let b=t.grant_current(5*(n+1) as u64,LIMITS);
    let prep=b.preparation.series.unwrap();
    assert_eq!((b.used,b.retired,b.stop,b.work.wasm_calls,prep.source_bytes,b.series),
        (1290,1290,TaskStop::Budget,258u64.count_ones() as u128+1,17,ReadSeriesWork{logical_attempts:258,owner_reads:0,index_queries:1,indexed_words:258}));
    check_nonempty_endpoint(&t,ENTRY,n as u64);
    println!("series bytes={} WasmBytes={} funded={} WasmTransfers={} logical={} indexQueries={} ownerReads={} eagerIndexedQwords={indexed_total}",
        prep.source_bytes,prep.wasm_bytes,b.retired,b.work.wasm_calls,b.series.logical_attempts,b.series.index_queries,b.series.owner_reads);
}

#[test]
fn first_denied_load_after_indexed_prefix_and_every_partition() {
    let image=fixed_source(STACK.end-16,false);
    let fault=TaskStop::Memory{rip:ENTRY+12,fault:Fault{address:STACK.end,access:Access::Read,cause:FaultCause::Unmapped}};
    let mut full=owner(&image,&[],STACK);
    let out=full.grant_current(13,LIMITS);
    assert_eq!((out.used,out.retired,out.stop,out.series),
        (13,12,fault.clone(),ReadSeriesWork{logical_attempts:3,owner_reads:2,index_queries:1,indexed_words:2}));
    assert_eq!((full.state().gpr[0],full.state().gpr[2],full.state().gpr[8],full.state().rflags.known()),(2,1,0x0707_0707_0707_0707,!AF));
    let expected=full.state();
    for split in 0..=12 {
        let mut t=owner(&image,&[],STACK);
        let a=t.grant_current(split,LIMITS);
        assert_eq!((a.used,a.retired,a.stop),(split,split,TaskStop::Budget));
        let b=t.grant_current(13-split,LIMITS);
        assert_eq!((a.used+b.used,a.retired+b.retired,a.series.logical_attempts+b.series.logical_attempts,b.stop,t.state()),
            (13,12,3,fault.clone(),expected.clone()));
    }
}

#[test]
fn clipped_index_uses_exact_readable_suffix_and_stride_without_index() {
    // The normal launch stack abuts the read-only ELF header for the first
    // case. A clipped index is not permission to extrapolate past it.
    let image=fixed_source(0x3f_fff8,false);
    let mut t=owner(&image,&[],0x3f_f000..0x40_0000);
    assert_eq!(t.memory().read::<8>(0x400008).unwrap(),[0;8]);
    let b=t.grant_current(17,LIMITS);
    assert_eq!((b.used,b.retired,b.stop,b.series,t.state().rip),
        (17,17,TaskStop::Budget,ReadSeriesWork{logical_attempts:3,owner_reads:3,index_queries:1,indexed_words:1},ENTRY+29));

    // Nothing from the stack index answers this readonly range. Compare
    // the first zero and final state with the real immutable owner bytes.
    let image=fixed_source(0x40_0000,false);
    let mut t=owner(&image,&[],STACK);
    assert_ne!(t.memory().read::<8>(0x400000).unwrap(),[0;8]);
    assert_eq!(t.memory().read::<8>(0x400008).unwrap(),[0;8]);
    let b=t.grant_current(12,LIMITS);
    assert_eq!((b.used,b.retired,b.stop,b.series,t.state().rip,[t.state().gpr[0],t.state().gpr[2],t.state().gpr[8]]),
        (12,12,TaskStop::Budget,ReadSeriesWork{logical_attempts:2,owner_reads:2,index_queries:1,indexed_words:0},ENTRY+29,[2,1,0]));

    let image=fixed_source(STACK.end-16,true);
    let mut t=owner(&image,&[],STACK);
    let b=t.grant_current(8,LIMITS);
    assert_eq!((b.used,b.retired,b.stop,b.series,t.state().gpr[0]),
        (8,7,TaskStop::Memory{rip:ENTRY+12,fault:Fault{address:STACK.end,access:Access::Read,cause:FaultCause::Unmapped}},
        ReadSeriesWork{logical_attempts:2,owner_reads:2,index_queries:0,indexed_words:0},2));
}

#[test]
fn an_owned_published_store_refreshes_the_zero_summary() {
    // Normal guest code writes envp[1]. This case uses the already verified
    // public store boundary (no live_mut, writes, or injected GPRs in tests).
    let store=[0x48,0xc7,0x44,0x24,0x20,0,0,0,0];
    let mut code=store.to_vec();
    code.extend_from_slice(&[0x48,0x89,0xe7,0x48,0xc7,0xc0,2,0,0,0,0xeb,0]);
    code.extend_from_slice(&SCAN_BYTES);
    let img=fixture(&code);
    let mut t=owner(&img,&[b"A=a",b"B=b",b"C=c"],STACK);
    let q=t.state().gpr[4]+32;
    assert_ne!(t.memory().read::<8>(q).unwrap(),[0;8]);
    let m=x86::meaning(&store,ENTRY).unwrap();
    let candidate=compiler::compile(&x86::frontier_source(m).unwrap()).unwrap();
    let checked=verifieder::frontier::verify(&img,ENTRY,store.len(),m,&candidate).unwrap();
    let c=t.grant_frontier(&checked,1).unwrap();
    assert_eq!((c.used,c.retired,c.written_bytes,t.memory().read::<8>(q).unwrap()),(1,1,8,[0;8]));
    let b=t.grant_current(13,LIMITS);
    assert_eq!((b.used,b.retired,b.stop,b.series,t.state().gpr[8]),
        (13,13,TaskStop::Budget,ReadSeriesWork{logical_attempts:2,owner_reads:0,index_queries:1,indexed_words:2},0));
}

#[test]
fn a_nonresponse_predicate_keeps_only_the_existing_finite_cover() {
    let mut code=vec![0x48,0x89,0xe7,0x48,0xc7,0xc0,2,0,0,0,0xeb,0];
    let mut loop_bytes=SCAN_BYTES;
    loop_bytes[12..15].copy_from_slice(&[0x48,0x85,0xc0]); // ZF observes RAX, not the load
    code.extend_from_slice(&loop_bytes);
    let img=fixture(&code);
    let mut t=owner(&img,&[b"A=a",b"B=b"],STACK);
    let a=t.grant_current(20,LIMITS);
    assert_eq!(a.series,ReadSeriesWork::default());
    assert!(matches!(a.stop,TaskStop::Outside{reason:OutsideCurrent::RecurringConditional,..}));
    assert_eq!((a.retired,a.reads.attempts),(12,2));
}
