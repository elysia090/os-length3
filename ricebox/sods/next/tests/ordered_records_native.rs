#![cfg(all(target_os="linux",target_arch="x86_64"))]
// Same 47 code bytes and 84,432 data bytes on native x86 and in the
// checked owner. The harness only installs inputs and records outputs.
use std::{fmt::Write as _,fs,num::NonZeroU64,path::{Path,PathBuf},process::Command,time::{SystemTime,UNIX_EPOCH}};
use sods_verifieder::{
    compiler::{elf::Image,x86::ordered_records as compiler},
    execution::{initial_stack::{AuxInputs,Request},memory::Memory,ordered_records::{self as run,Stop},x86::State},
    verifieder::ordered_records as verifieder,
};
const BIAS:u64=0x1000_0000;
const LO:u64=BIAS+0x16b40;
const HEAD:u64=LO+4;
const TABLE:u64=BIAS+0x340;
const N:u64=3518;
const BYTES:u64=24*N;
const REGS:[&str;16]=["rax","rcx","rdx","rbx","rsp","rbp","rsi","rdi",
    "r8","r9","r10","r11","r12","r13","r14","r15"];

struct Temp(PathBuf);
impl Temp {
    fn make() -> Self {
        let stamp=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let p=std::env::temp_dir().join(format!("sods-rela-native-{}-{stamp}",std::process::id()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {let _=fs::remove_dir_all(&self.0);}
}
fn command(dir:&Path,exe:&str,args:&[&str])->Vec<u8> {
    let out=Command::new(exe).current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(),"{exe}: {:?}: {}",out.status,String::from_utf8_lossy(&out.stderr));
    out.stdout
}
fn word(bytes:&[u8],i:usize)->u64 {u64::from_le_bytes(bytes[8*i..8*i+8].try_into().unwrap())}

#[test]
#[ignore="requires pinned actual static Bash in SODS_BASH_ELF and native Linux x86-64"]
fn all_actual_relative_records_have_the_same_native_state_and_every_destination_word() {
    let elf=fs::read(std::env::var_os("SODS_BASH_ELF").unwrap()).unwrap();
    let image=Image::parse_at(elf.clone(),Some(BIAS)).unwrap();
    let code=image.executable(LO,47).unwrap();
    let inputs=&elf[0x340..0x340+BYTES as usize];
    let destination=inputs.chunks_exact(24).map(|r|{
        assert_eq!(word(r,1),8);
        BIAS+word(r,0)
    }).collect::<Vec<_>>();
    let first=destination.iter().min().unwrap()&!4095;
    let last=(destination.iter().max().unwrap()+4096)&!4095;
    let w=Temp::make();
    fs::write(w.0.join("guest.raw"),code.bytes()).unwrap();
    fs::write(w.0.join("source.raw"),inputs).unwrap();
    let artifact=compiler::compile(code.bytes(),LO,HEAD).unwrap();
    let proof=verifieder::verify(&image,LO,47,HEAD,&artifact).unwrap();
    let memory=||Memory::prepare(&image,Request{stack:0x70000000..0x70010000,argv:&[b"bash"],
        environment:&[],executable_name:b"<test>",
        aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
            clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}},1024).unwrap();
    let mut initial=std::array::from_fn(|i|0x1111_1010_9090_9090u64.wrapping_mul(i as u64+1));
    initial[0]=BYTES;
    initial[2]=BIAS;
    initial[4]=0x70003000;
    initial[10]=TABLE+BYTES;
    let initial_flags=0xad7;
    let mut s=String::from(".global _start\n.text\n_start:\nmovq %rsp,saved_rsp(%rip)\n");
    writeln!(s,"pushq ${initial_flags:#x}\npopfq").unwrap();
    for (r,v) in REGS.iter().zip(initial) {writeln!(s,"movabsq ${v:#x},%{r}").unwrap();}
    s.push_str("jmp head\nbody:\n.incbin \"guest.raw\"\n.set head,body+4\nexit_pc:\n");
    for (i,r) in REGS.iter().enumerate() {writeln!(s,"movq %{r},report+{}(%rip)",i*8).unwrap();}
    s.push_str("movq saved_rsp(%rip),%rsp\npushfq\npopq report+128(%rip)\nlea exit_pc(%rip),%rax\nlea body(%rip),%rcx\nsub %rcx,%rax\nmovq %rax,report+136(%rip)\n");
    s.push_str("lea address(%rip),%rsi\nlea report+144(%rip),%rdi\n");
    writeln!(s,"mov ${N},%ecx\nread_out:\nlodsq\nmovq (%rax),%rax\nstosq\ndec %ecx\njnz read_out").unwrap();
    writeln!(s,"mov $1,%eax\nmov $1,%edi\nlea report(%rip),%rsi\nmov ${},%edx\nsyscall\nmov $60,%eax\nxor %edi,%edi\nsyscall",144+8*N).unwrap();
    s.push_str(".section .rodata,\"a\"\naddress:\n");
    for addr in &destination {writeln!(s,".quad {addr:#x}").unwrap();}
    writeln!(s,".bss\nsaved_rsp: .skip 8\nreport: .skip {}\n.section .input_record,\"a\"\n.incbin \"source.raw\"",144+8*N).unwrap();
    writeln!(s,".section .output_words,\"aw\",@nobits\n.skip {}",last-first).unwrap();
    fs::write(w.0.join("oracle.s"),s).unwrap();
    command(&w.0,"as",&["--64","-o","native.o","oracle.s"]);
    command(&w.0,"ld",&["-o","native","native.o",
        &format!("--section-start=.input_record={TABLE:#x}"),
        &format!("--section-start=.output_words={first:#x}")]);
    let native=command(&w.0,"./native",&[]);
    assert_eq!(native.len(),(144+8*N) as usize);
    for budget in [u64::MAX,4096,127] {
        let mut owner=memory();
        let start=State{rip:HEAD,gpr:initial,rflags:initial_flags};
        let mut execution=run::bind(&proof,&mut owner,start).unwrap();
        let (mut used,mut retired,mut records,mut reads,mut writes,mut unique)=(0,0,0,0,0,0);
        let stop=loop {
            let cut=execution.grant(budget).unwrap();
            used+=cut.used;retired+=cut.retired;records+=cut.records;
            reads+=cut.reads;writes+=cut.writes;unique+=cut.unique_writes;
            match cut.stop {
                Stop::Budget|Stop::Head=>assert_ne!(cut.used,0),
                _=>break (cut.stop,cut.undefined_rflags),
            }
        };
        let state=execution.into_state();
        assert_eq!((used,retired,records,reads,writes,unique,stop.0),
            (14*N+2,14*N+2,N,3*N,N,N as usize,Stop::ScopeEnd));
        assert_eq!((state.rip,state.gpr,state.rflags&!(stop.1|16)),
            (LO+word(&native,17),std::array::from_fn(|i|word(&native,i)),word(&native,16)&!(stop.1|16)));
        for (i,&address) in destination.iter().enumerate() {
            assert_eq!(u64::from_le_bytes(owner.read::<8>(address).unwrap()),
                word(&native,18+i),"native destination {address:#x}, budget {budget}");
        }
    }
}
