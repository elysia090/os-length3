#![cfg(all(target_os="linux",target_arch="x86_64"))]
// Running relocated checked bytes on Linux is an independent oracle; the
// surrounding records are harness code, never part of the guest artifact.
mod counted_read_fixture;
use counted_read_fixture::{CODE,PC,fixture};
use std::{collections::BTreeMap,fmt::Write as _,fs,num::NonZeroU64,path::{Path,PathBuf},process::Command,time::{SystemTime,UNIX_EPOCH}};
use sods_verifieder::{
    compiler::{elf::Image,x86::counted_read},
    execution::{counted_read::{self as host,Stop},initial_stack::{AuxInputs,Request},memory::Memory,x86::State},
    verifieder::counted_read as check,
};
const RAW_RVA:u64=0x16ab4;
const DATA:u64=0x7000_0000;
const REGS:[&str;16]=["rax","rcx","rdx","rbx","rsp","rbp","rsi","rdi",
                      "r8","r9","r10","r11","r12","r13","r14","r15"];

struct Scratch(PathBuf);
impl Scratch {
    fn make()->Self {
        let now=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let d=std::env::temp_dir().join(format!("sods-counted-native-{}-{now}",std::process::id()));
        fs::create_dir(&d).unwrap();
        Self(d)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {let _=fs::remove_dir_all(&self.0);}
}
fn command(dir:&Path,cmd:&str,args:&[&str])->Vec<u8> {
    let o=Command::new(cmd).args(args).current_dir(dir).output().unwrap();
    assert!(o.status.success(),"{cmd} {:?}",String::from_utf8_lossy(&o.stderr));
    o.stdout
}

fn record_state(assembly:&mut String,label:&str) {
    for (i,gpr) in REGS.iter().enumerate() {writeln!(assembly,"movq %{gpr},receipt+{}(%rip)",8*i).unwrap();}
    writeln!(assembly,
        "movq safe(%rip),%rsp\npushfq\npopq receipt+128(%rip)\nleaq {label}(%rip),%rax\nmovq %rax,receipt+136(%rip)
        mov $1,%eax\nmov $1,%edi\nlea receipt(%rip),%rsi\nmov $144,%edx\nsyscall").unwrap();
}
struct Case { input:[u64;16], flags:u64, data:BTreeMap<u64,u32>, match_rank:Option<u64> }

#[test]
#[ignore="requires the pinned Bash ELF at SODS_BASH_ELF and native Linux x86-64"]
fn exact_pinned_phdr_loop_reaches_the_same_native_branch_and_state() {
    let bytes=fs::read(std::env::var_os("SODS_BASH_ELF").unwrap()).unwrap();
    let origin=Image::parse_at(bytes.clone(),Some(0x400000)).unwrap();
    assert_eq!(origin.executable(0x400000+RAW_RVA,CODE.len()).unwrap().bytes(),CODE);
    // The reusable fixture contains identical bytes. Use it once to
    // sanity-check that the proof does not depend on the product ELF layout.
    let a=counted_read::compile(&CODE,PC).unwrap();
    check::verify(&fixture(&CODE),PC,CODE.len(),&a).unwrap();
    let w=Scratch::make();
    fs::write(w.0.join("source.raw"),CODE).unwrap();
    let mut assembly=String::from(".global _start\n.text\n_start:\n");
    let mut samples=Vec::new();
    let mut seed=0x27e40afbc6029d61u64;
    let mut random=||{seed^=seed<<13;seed^=seed>>7;seed^=seed<<17;seed};
    for i in 0..60 {
        let count=(i%7) as u64;
        let stride=[0,4,8,56,u64::MAX-3][i as usize%5];
        let mut x:[u64;16]=std::array::from_fn(|_|random());
        x[0]=DATA+1024;
        x[1]=stride;
        x[2]=count;
        x[4]=DATA+3072+8*i as u64;
        let flags=0x202|(random()&0x8d5);
        let mut table=BTreeMap::new();
        for rank in 0u64..7 {
            let address=x[0].wrapping_add(rank.wrapping_mul(stride));
            let word=if i%3==1 && rank==0 || i%3==2 && rank+1==count {2} else {random() as u32|4};
            table.insert(address,word);
        }
        let match_rank=(0..count).find(|rank|table[&x[0].wrapping_add(rank.wrapping_mul(stride))]==2);
        writeln!(assembly,".p2align 12\ncase_{i}:\nmovq %rsp,safe(%rip)").unwrap();
        for (&address,&value) in &table {
            writeln!(assembly,"movabsq ${address:#x},%rax\nmovl ${value:#x},(%rax)").unwrap();
        }
        writeln!(assembly,"pushq ${flags:#x}\npopfq").unwrap();
        for (r,v) in REGS.into_iter().zip(x) {writeln!(assembly,"movabsq ${v:#x},%{r}").unwrap();}
        writeln!(assembly,
            ".org case_{i}+0xab4,0x90\nhead_{i}:\n.incbin \"source.raw\"\nfound_{i}:\njmp got_found_{i}
             .org head_{i}+28,0x90\nexhausted_{i}:\njmp got_empty_{i}\ngot_found_{i}:").unwrap();
        record_state(&mut assembly,&format!("found_{i}"));
        writeln!(assembly,"jmp done_{i}\ngot_empty_{i}:").unwrap();
        record_state(&mut assembly,&format!("exhausted_{i}"));
        writeln!(assembly,"done_{i}:").unwrap();
        samples.push(Case{input:x,flags,data:table,match_rank});
    }
    assembly.push_str("mov $60,%eax\nxor %edi,%edi\nsyscall\n.bss\n.balign 4096\nowner: .skip 8192\nsafe: .skip 8\nreceipt: .skip 144\n");
    fs::write(w.0.join("native.s"),assembly).unwrap();
    command(&w.0,"as",&["--64","-o","native.o","native.s"]);
    command(&w.0,"ld",&["-Tbss=0x70000000","-o","native","native.o"]);
    let table=String::from_utf8(command(&w.0,"nm",&["native"])).unwrap();
    let labels=BTreeMap::from_iter(table.lines().filter_map(|line|{
        let mut word=line.split_ascii_whitespace();
        Some((word.clone().nth(2)?,u64::from_str_radix(word.next()?,16).ok()?))
    }));
    let expected=command(&w.0,"./native",&[]);
    assert_eq!(expected.len(),144*samples.len());
    for (i,test) in samples.into_iter().enumerate() {
        let head=labels[format!("head_{i}").as_str()];
        let image=Image::parse_at(bytes.clone(),Some(head-RAW_RVA)).unwrap();
        let wire=image.executable(head,CODE.len()).unwrap();
        assert_eq!(wire.bytes(),CODE);
        let artifact=counted_read::compile(wire.bytes(),head).unwrap();
        let permitted=check::verify(&image,head,CODE.len(),&artifact).unwrap();
        let mut memory=Memory::prepare(&image,Request{
            stack:DATA..DATA+8192,argv:&[b"test"],environment:&[],executable_name:b"test",
            aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,secure:false,
                clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]},
        },2).unwrap();
        for (&address,&value) in &test.data {memory.write_exact(address,&value.to_le_bytes()).unwrap();}
        let mut actual=State{rip:head,gpr:test.input,rflags:test.flags};
        let reported=host::grant(&permitted,&memory,&mut actual,100).unwrap();
        let q=|k|u64::from_le_bytes(expected[144*i+8*k..144*i+8*(k+1)].try_into().unwrap());
        let (stop,retired,read,undefined)=match test.match_rank {
            Some(n)=>(Stop::Found,7*n+4,n+1,0),
            None=>(Stop::Exhausted,7*test.input[2]+2,test.input[2],16),
        };
        assert_eq!((reported.stop,reported.used,reported.retired,reported.read_attempts,reported.undefined_rflags),
            (stop,retired,retired,read,undefined));
        assert_eq!(actual.rip,q(17),"native sample {i}");
        assert_eq!(actual.gpr,std::array::from_fn(q),"native sample {i}");
        assert_eq!(actual.rflags&!undefined,q(16)&!undefined,"native sample {i}");
    }
}
