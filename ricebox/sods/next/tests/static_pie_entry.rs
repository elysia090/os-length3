#![cfg(all(target_arch="x86_64",target_os="linux"))]
use std::{fs,num::NonZeroU64,process::Command};
use sods_verifieder::{
    compiler::{elf::Image,x86::word_cut::Limits},
    execution::{
        initial_stack::{AuxInputs,Request},
        linux_thread::{Completion,Preparation,Stream,TaskStop,Tid,UserTask},
    },
};

const LIMITS:Limits=Limits{spans:10,terms:256};
const ZERO:Limits=Limits{spans:0,terms:0};
const OBSERVED_TAGS:[u64;6]=[3,4,5,6,7,9];

const SOURCE:&str=r#".text
.globl _start
_start:
    lea slot(%rip),%rsi
    mov $1,%eax
    mov $1,%edi
    mov $8,%edx
    syscall
    # One supplied argv item and no environment: auxv starts at RSP+32.
    lea 32(%rsp),%rsi
    mov $1,%eax
    mov $1,%edi
    mov $192,%edx
    syscall
    mov $37,%edi
    mov $60,%eax
    syscall
    ud2
.data
.p2align 3
slot: .quad target
target: .quad 37
.section .note.GNU-stack,"",@progbits
"#;

fn quad(bytes:&[u8])->u64 {u64::from_le_bytes(bytes.try_into().unwrap())}
fn aux(bytes:&[u8])->[u64;6] {
    OBSERVED_TAGS.map(|tag|bytes.chunks_exact(16)
        .find(|row|quad(&row[..8])==tag).map(|row|quad(&row[8..])).unwrap())
}

#[test]
fn no_interpreter_pie_starts_with_the_original_relative_word() {
    // Both executions get the exact same immutable Linux-linker output.
    let path=std::env::temp_dir().join(format!("sods-start-pie-{}",std::process::id()));
    fs::create_dir(&path).unwrap();
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {fn drop(&mut self) {let _=fs::remove_dir_all(&self.0);}}
    let scratch=Scratch(path);
    let path=&scratch.0;
    fs::write(path.join("entry.s"),SOURCE).unwrap();
    let tool=|name,args:&[&str]| {
        let out=Command::new(name).current_dir(path).env("LC_ALL","C").args(args).output().unwrap();
        assert!(out.status.success(),"{name}: {}",String::from_utf8_lossy(&out.stderr));
        out.stdout
    };
    tool("as",&["--64","entry.s","-o","entry.o"]);
    tool("ld",&["-m","elf_x86_64","-pie","--no-dynamic-linker","--build-id=none",
        "--strip-all","-o","entry","entry.o"]);
    let rel=String::from_utf8(tool("readelf",&["-Wr","entry"])).unwrap();
    let [row]:[&str;1]=rel.lines().filter(|row|row.contains("R_X86_64_RELATIVE"))
        .collect::<Vec<_>>().try_into().unwrap();
    let row=row.split_whitespace().collect::<Vec<_>>();
    assert_eq!(row.len(),4);
    let relative=|field|u64::from_str_radix(field,16).unwrap();
    assert_eq!((relative(row[1]),row[2]),(8,"R_X86_64_RELATIVE"));
    let (slot,addend)=(relative(row[0]),relative(row[3]));

    let raw=fs::read(path.join("entry")).unwrap();
    let e_entry=quad(&raw[24..32]);
    let phoff=quad(&raw[32..40]);
    let phnum=u16::from_le_bytes(raw[56..58].try_into().unwrap());
    assert_eq!(u16::from_le_bytes(raw[16..18].try_into().unwrap()),3);
    for row in raw[phoff as usize..][..usize::from(phnum)*56].chunks_exact(56) {
        assert_ne!(u32::from_le_bytes(row[..4].try_into().unwrap()),3); // no PT_INTERP
    }
    let native=Command::new(path.join("entry")).env_clear().output().unwrap();
    assert_eq!((native.status.code(),native.stdout.len(),native.stderr.as_slice()),(Some(37),200,&[][..]));
    let native_slot=quad(&native.stdout[..8]);
    let [phdr,phent,phnum_native,pagesz,at_base,entry]=aux(&native.stdout[8..]);
    let native_bias=entry.checked_sub(e_entry).unwrap();
    assert_ne!(native_bias,0);
    assert_eq!(native_bias%4096,0);
    assert_eq!([phdr-native_bias,phent,phnum_native,pagesz,at_base,entry-native_bias],
        [phoff,56,u64::from(phnum),4096,0,e_entry]);
    assert_eq!(native_slot,addend);
    assert_ne!(native_slot,native_bias.wrapping_add(addend));

    for bias in [0x0040_0000,0x1040_0000] {
        let image=Image::parse_at(raw.clone(),Some(bias)).unwrap();
        assert_eq!(image.relative_relocations(),1);
        assert_eq!(image.entry()-bias,e_entry);
        let address=bias+slot;
        let load=image.loads().iter().find(|l|l.addresses.start<=address &&
            address+8<=l.addresses.start+l.file.len()as u64).unwrap();
        assert!(load.permissions.write() && !load.permissions.execute());
        let off=load.file.start+(address-load.addresses.start)as usize;
        assert_eq!(quad(&raw[off..off+8]),native_slot);
        for fuel in [1,2,3,4,5,u64::MAX] {
            let request=Request{stack:0x7000_0000..0x7000_2000,argv:&[b"entry"],
                environment:&[],executable_name:b"/entry",aux:AuxInputs{uid:0,euid:0,gid:0,egid:0,
                    secure:false,clock_ticks:NonZeroU64::new(100).unwrap(),hwcap:0,hwcap2:0,random:[0;16]}};
            let mut owner=UserTask::prepare(&image,request,Tid::new(1).unwrap(),0,200).unwrap();
            let initial=owner.state().clone();
            assert_eq!(initial.rip,image.entry());
            assert_eq!(owner.memory().read::<8>(address),Ok(native_slot.to_le_bytes()));
            assert_eq!(owner.memory().dirty_pages(),0);
            let zero=owner.grant_current(0,ZERO);
            assert_eq!((zero.used,zero.retired,zero.stop,zero.preparation),
                (0,0,TaskStop::Budget,Preparation::default()));
            assert_eq!(owner.state(),&initial);
            let mut total=(0,0);
            let mut writes=0;
            let mut exited=false;
            for _ in 0..13 {
                let cut=owner.grant_current(fuel,LIMITS);
                total.0+=cut.used;
                total.1+=cut.retired;
                let offer=match cut.stop {
                    TaskStop::Budget=>continue,
                    TaskStop::Offer(offer)=>offer,
                    other=>panic!("unexpected cut {other:?}"),
                };
                let before=owner.state().clone();
                assert_eq!(owner.grant_current(0,ZERO).stop,TaskStop::Awaiting);
                assert_eq!(owner.state(),&before);
                let ack=owner.ack_syscall(&offer).unwrap();
                assert_eq!((ack.used,ack.retired),(0,1));
                total.1+=ack.retired;
                match ack.completion {
                    Completion::Output{stream,bytes}=>{
                        assert_eq!(stream,Stream::Stdout);
                        if writes==0 {
                            assert_eq!((offer.number(),offer.arguments()[..3].to_vec(),total),
                                (1,vec![1,address,8],(5,5)));
                            assert_eq!(bytes,native.stdout[..8]);
                            assert_ne!(quad(&bytes),bias.wrapping_add(addend));
                        } else {
                            assert_eq!((writes,bytes.len(),total),(1,192,(10,10)));
                            let [p,e,n,s,b,i]=aux(&bytes);
                            assert_eq!([p-bias,e,n,s,b,i-bias],
                                [phdr-native_bias,phent,phnum_native,pagesz,at_base,entry-native_bias]);
                        }
                        writes+=1;
                    }
                    Completion::Exit{status}=>{
                        assert_eq!(status,native.status.code().unwrap()as u8);
                        assert_eq!(owner.state(),&before);
                        assert_eq!(owner.grant_current(u64::MAX,ZERO).stop,TaskStop::Exited{status});
                        exited=true;
                        break;
                    }
                    other=>panic!("unexpected completion {other:?}"),
                }
            }
            assert!(exited);
            assert_eq!((writes,total,owner.memory().dirty_pages()),(2,(13,13),0));
            assert_eq!(owner.memory().read::<8>(address),Ok(native_slot.to_le_bytes()));
        }
    }
    assert_eq!(fs::read(path.join("entry")).unwrap(),raw);
    println!("native and 2 biases × 6 funded patterns: original={native_slot:#x}, RELA target={slot:#x}, exit=37, 13 retires");
}
