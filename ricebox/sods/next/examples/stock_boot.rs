//! Qualification driver for the immutable Debian installer 13.8 pin.
//! Verify Debian archive provenance separately as described in PROTECTED_BOOT.md.
use sods_verifieder::{compiler::x86::SegmentRegister::{Cs, Ds, Es, Fs, Gs, Ss},
    execution::protected as owner, model::Algebra, verifieder::boot};

use std::{env, fs::File, io::{self, Read, Write}, path::Path, process::{Command, Stdio}};

const COMMAND: &[u8] = b"console=ttyS0,115200n8 earlycon=uart8250,io,0x3f8,115200n8 BOOT_DEBUG=3 acpi=off noapic nolapic pci=off";
const KERNEL: (&str, usize, &str) = (
    "linux", 12_171_200, "14159c607ad9762133db41e479dafecde1d6a5fe715a8d65d292a3262e4b6bed",
);
const INITRD: (&str, usize, &str) = (
    "initrd.gz", 40_761_958, "8931fe75c6fefc90009f833afd6bb52d10e6f30d9723664eeee5f4258a7eabc3",
);

fn load(base: &Path, (name, size, sha): (&str, usize, &str)) -> io::Result<Vec<u8>> {
    let file = File::open(base.join(name))
        .map_err(|why| io::Error::new(why.kind(), format!("{name}: {why}")))?;
    if !file.metadata()?.is_file() { return Err(invalid(name, "not an input file")); }
    let mut bytes = Vec::with_capacity(size + 1);
    file.take((size + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() != size { return Err(invalid(name, "length mismatch")); }
    if !matches_digest(&bytes, sha)? { return Err(invalid(name, "SHA-256 mismatch")); }
    Ok(bytes)
}

fn matches_digest(bytes: &[u8], sha: &str) -> io::Result<bool> {
    // Hash the exact owned buffer later borrowed by the planner: never reopen it.
    let mut child = Command::new("/usr/bin/sha256sum").arg("-b").arg("-")
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let write = child.stdin.take().expect("piped input").write_all(bytes);
    let result = child.wait_with_output()?;
    write?;
    Ok(result.status.success()
        && result.stdout.split(|x| x.is_ascii_whitespace()).next() == Some(sha.as_bytes()))
}
fn invalid(name: &str, reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{name}: {reason}"))
}

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let usage=||invalid("arguments","boot-check INPUT-DIRECTORY [--identity-only | --identity-rejection]");
    let root=args.next().ok_or_else(usage)?;
    let (identify,rejection)=match args.next() {
        None=>(false,false),
        Some(mode) if mode=="--identity-only" && args.next().is_none()=>(true,false),
        Some(mode) if mode=="--identity-rejection" && args.next().is_none()=>(true,true),
        _=>return Err(usage()),
    };
    let kernel = load(Path::new(&root), KERNEL)?;
    let initrd = load(Path::new(&root), INITRD)?;
    let admit=||boot::admit(&kernel,&initrd,COMMAND)
        .map(|plan|if identify {plan.with_cpu_profile(boot::CpuProfile::IdentityOnlyV1)} else {plan})
        .map_err(|e|invalid("direct boot",&format!("{e:?}")));
    let plan=admit()?;
    let entry = plan.entry();
    let claims = plan.claims();
    let copies = plan.copies();
    if entry.eip != 0x01000000 || entry.gpr[6] != 0x9000 || entry.gdtr.0 != 0x7000
        || plan.image_file_offset() != 20_480 || copies[3].1.len() != 12_149_248
        || claims[4].end - claims[4].start != 58_650_624 || copies[4].0 != 496_107_520
    {
        return Err(invalid("Debian 13.8 pin", "unexpected entry or source extent"));
    }
    let claims = claims.clone();
    let mut owner = owner::ProtectedOwner::attach(plan);
    let mut whole=owner::ProtectedOwner::attach(admit()?);
    const BEFORE_CPUID:u32=0x01b5ef09;
    let boundary=if identify { owner::Stop::Budget } else { owner::Stop::CpuId(boot::CpuIdError::NoManifest) };
    let expected_groups = [
        (0x0100000d, 4, 0, 4, false, owner::Stop::Control),
        (0x0100000e, 1, 4, 0, false, owner::Stop::Memory),
        (0x0100001a, 3, 0, 4, false, owner::Stop::Memory),
        (0x0100001d, 1, 6, 0, false, owner::Stop::System),
        (0x01000024, 2, 8, 1, false, owner::Stop::System),
        (0x01000026, 1, 8, 0, false, owner::Stop::System),
        (0x01000028, 1, 8, 0, false, owner::Stop::System),
        (0x0100002a, 1, 8, 0, false, owner::Stop::System),
        (0x0100002c, 1, 8, 0, true, owner::Stop::System),
        (0x01000034, 2, 0, 4, false, owner::Stop::Memory),
        (0x0100003b, 2, 0, 4, false, owner::Stop::Memory),
        (0x0100003c, 1, 16, 1, false, owner::Stop::Control),
        (0x01b7eea0, 1, 0, 4, false, owner::Stop::Control),
        (0x01b7eea1, 1, 0, 4, false, owner::Stop::Memory),
        (0x01b7eea2, 1, 0, 4, false, owner::Stop::Memory),
        (0x01b7eea7, 1, 0, 4, false, owner::Stop::Control),
        (0x01b7eea8, 1, 4, 0, false, owner::Stop::Memory),
        (0x01b7ee70, 5, 0, 4, false, owner::Stop::Control),
        (0x01b7ee75, 2, 0, 0, false, owner::Stop::AlgebraBoundary),
        (0x01b7ee83, 3, 0, 4, false, owner::Stop::Memory),
        (0x01b7ee91, 3, 0, 0, false, owner::Stop::AlgebraBoundary),
        (0x01b7ee94, 1, 0, 4, false, owner::Stop::Memory),
        (0x01b7eec0, 1, 4, 0, false, owner::Stop::Control),
        (0x01b7eec9, 2, 0, 4, false, owner::Stop::Memory),
        (0x01b7eecc, 1, 6, 0, false, owner::Stop::System),
        (0x01b7eecd, 1, 4, 0, false, owner::Stop::Memory),
        (0x01b7eece, 1, 4, 0, false, owner::Stop::Memory),
        (0x01000041, 1, 4, 0, false, owner::Stop::Control),
        (0x01b5ef00, 1, 0, 4, false, owner::Stop::Control),
        (0x01b5ef01, 1, 0, 4, false, owner::Stop::Memory),
        (0x01b5ef03, 1, 0, 4, false, owner::Stop::Memory),
        (0x01b5ef04, 1, 4, 0, false, owner::Stop::Memory),
        (BEFORE_CPUID, 1, 0, 0, false, boundary),
    ];
    let mut groups = Vec::new();
    for (eip,count,read,written,ss_shadow,stop) in expected_groups {
        let cut=whole.run(if identify && eip==BEFORE_CPUID {1} else {8192});
        let basis=if matches!(eip,0x01b7ee83|0x01b7ee91) { Algebra::BitLinear } else { Algebra::Affine };
        if cut.basis!=Some(basis) || (cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.ss_shadow,cut.stop,cut.kernel_calls)
            != (eip,count,count,read,written,ss_shadow,stop,1)
        {
            return Err(invalid("protected boot", &format!("unexpected grouped cut {cut:?}")));
        }
        if eip == 0x0100003c { check_return(&whole)?; }
        if eip == 0x01b7eecc { check_idt(&whole)?; }
        let undefined=if (19..31).contains(&groups.len()) { 0x10 } else { 0 };
        if cut.undefined_rflags!=undefined { return Err(invalid("flags","unexpected undefined flags")); }
        if matches!(eip,0x01b5ef01|0x01b5ef03|0x01b5ef04) {
            check_flags_stack(&whole,eip)?;
        }
        groups.push(cut);
    }
    let zero = owner.run(0);
    if (zero.eip,zero.used,zero.retired,zero.stop) != (0x01000000,0,0,owner::Stop::Budget) {
        return Err(invalid("protected boot", "unfunded work"));
    }
    for (i, eip) in [
        0x01000001,0x01000002,0x01000008,0x0100000d,
        0x0100000e,0x01000011,0x01000017,0x0100001a,0x0100001d,0x01000022,
        0x01000024,0x01000026,0x01000028,0x0100002a,0x0100002c,0x01000032,
        0x01000034,0x0100003a,0x0100003b,0x0100003c,
        0x01b7eea0,0x01b7eea1,0x01b7eea2,0x01b7eea7,0x01b7eea8,
        0x01b7eeae,0x01b7eeb4,0x01b7eeb9,0x01b7eebb,0x01b7ee70,
        0x01b7ee73,0x01b7ee75,
        0x01b7ee7b,0x01b7ee81,0x01b7ee83,0x01b7ee85,0x01b7ee8b,0x01b7ee91,0x01b7ee94,
        0x01b7eec0,0x01b7eec6,0x01b7eec9,0x01b7eecc,0x01b7eecd,0x01b7eece,0x01000041,0x01b5ef00,
        0x01b5ef01,0x01b5ef03,0x01b5ef04,0x01b5ef09,
    ].into_iter().enumerate() {
        let cut=owner.run(1);
        let (read,written) = match i {
            3|7|16|18|20..=23|29|34|38|41|46..=48 => (0,4), 4|24|39|43..=45|49 => (4,0),
            8|42 => (6,0), 10 => (8,1), 11..=14 => (8,0), 19 => (16,1), _ => (0,0),
        };
        if (cut.eip,cut.used,cut.retired,cut.total_retired,cut.read,cut.written,cut.ss_shadow,cut.stop)
            != (eip,1,1,i as u64+1,read,written,i==14,owner::Stop::Budget)
        {
            return Err(invalid("protected boot", &format!("unexpected split cut {cut:?}")));
        }
        if eip == 0x0100003c { check_return(&owner)?; }
        if eip == 0x01b7eecc { check_idt(&owner)?; }
        if matches!(eip,0x01b5ef01|0x01b5ef03|0x01b5ef04) { check_flags_stack(&owner,eip)?; }
        if cut.undefined_rflags != if (32..49).contains(&i) { 0x10 } else { 0 } {
            return Err(invalid("flags","unexpected split undefined flags"));
        }
    }
    let outside=owner.run(if identify {0} else {8192});
    if (outside.eip,outside.used,outside.retired,outside.total_retired,outside.stop)
        != (BEFORE_CPUID,0,0,51,boundary)
        || owner.state() != whole.state()
    {
        return Err(invalid("protected boot", "expected identical stop before CPUID"));
    }
    let installed=owner.capability_evidence();
    let demanded=boot::capability::DEBIAN_13_8_BOOT;
    let gaps=installed.audit(&demanded);
    if gaps.iter().map(|gap|gap.feature).ne(demanded) {
        return Err(invalid("CPU evidence","unexpected platform qualification"));
    }
    println!("required platform obligations missing (read-only): {gaps:?}");
    let state=owner.state();
    let data = entry.segments.get(Ds);
    if state.gpr != [0,0x01b95380,0x01b78e00,0,0x01b9aff8,0x01000000,0x9000,0]
        || (state.rflags,state.undefined_rflags)!=(0x2,0)
        || (state.gdtr,state.idtr) != ((0x01b95010,0x2f),(0x01b95280,0xff))
        || state.segments.get(Cs) != entry.segments.get(Cs).map(|s| boot::Segment {selector:8,..s})
        || [Ds,Es,Fs,Gs,Ss].into_iter().any(|r| state.segments.get(r) != data)
    {
        return Err(invalid("protected boot","unexpected register or arithmetic flag projection"));
    }
    let mut stack = [0; 8];
    let mut gdtr = [0; 6];
    let mut descriptor = [0; 8];
    let mut high_stack = [0; 16];
    let mut next = [0;2];
    for machine in [&owner,&whole] {
        machine.read(0x91e4,&mut stack).map_err(|e| invalid("stack",&format!("{e:?}")))?;
        machine.read(state.gdtr.0,&mut gdtr).map_err(|e| invalid("gdt",&format!("{e:?}")))?;
        machine.read(state.gdtr.0 + 0x18,&mut descriptor).map_err(|e| invalid("GDT slot",&format!("{e:?}")))?;
        machine.read(0x01b9aff0,&mut high_stack).map_err(|e| invalid("stack",&format!("{e:?}")))?;
        machine.read(state.eip,&mut next).map_err(|e|invalid("unresolved opcode",&format!("{e:?}")))?;
        if next != [0x0f,0xa2] || high_stack != [0xc0,0xee,0xb7,0x01,0,0,0,0,6,0,0,0,0x46,0,0,1] || stack != [0x0d,0,0,1,3,0,0,0] || gdtr != [0x2f,0,0x10,0x50,0xb9,1]
            || descriptor != [0xff,0xff,0,0,0,0x93,0xcf,0]
        {
            return Err(invalid("protected boot","split/grouped stack or GDT bytes differ"));
        }
    }
    println!(
        "pin and handoff checked: entry={entry:?} ram={} phys-bits={} uart={:?} claims={claims:?}",
        boot::RAM_TOP, boot::PHYSICAL_BITS, boot::UART,
    );
    println!("groups={groups:?} outside={outside:?}; final={state:?} stack={stack:02x?} gdtr_source={gdtr:02x?} gdt_data={descriptor:02x?} high_stack={high_stack:02x?} unresolved={next:02x?}");
    if identify { check_identity_only(&mut owner,&mut whole)?; }
    if rejection { check_cpu_rejection(&mut owner,&mut whole)?; }
    Ok(())
}

fn check_identity_only(owner:&mut owner::ProtectedOwner<'_>,whole:&mut owner::ProtectedOwner<'_>)->io::Result<()> {
    let before=owner.state();
    let pages=owner.private_pages();
    let one=owner.run(1);
    let grouped=whole.run(8192);
    let mut expected=before;
    expected.eip=0x01b5ef0b;
    expected.gpr[..4].copy_from_slice(&[0,0x316c6175,0x74726956,0x73646f53]);
    for (cut,stop) in [(one,owner::Stop::Budget),(grouped,owner::Stop::System)] {
        if (cut.eip,cut.used,cut.retired,cut.total_retired,cut.read,cut.written,cut.stop)
            != (expected.eip,1,1,52,0,0,stop)
        {return Err(invalid("diagnostic identity","unexpected CPUID cut"));}
    }
    if owner.state()!=expected || whole.state()!=expected
        || owner.private_pages()!=pages || whole.private_pages()!=pages
    {return Err(invalid("diagnostic identity","unexpected CPUID state"));}

    let cmp=owner.run(1);
    let cmp_grouped=whole.run(1);
    let mut branch=[0;6];
    owner.read(cmp.eip,&mut branch).map_err(|e|invalid("signed verifier branch",&format!("{e:?}")))?;
    if cmp!=cmp_grouped || (cmp.eip,cmp.total_retired,cmp.flags,cmp.undefined_rflags,cmp.stop)
        != (0x01b5ef0e,53,0x97,0,owner::Stop::Budget)
        || owner.state()!=whole.state() || branch!=[0x0f,0x82,0xd2,0,0,0]
    {return Err(invalid("diagnostic identity","unexpected signed CPU requirement witness"));}
    let offset=i32::from_le_bytes(branch[2..].try_into().unwrap());
    let target=(cmp.eip+6).wrapping_add_signed(offset);
    if target!=0x01b5efe6 {return Err(invalid("diagnostic identity","unexpected CPU rejection target"));}
    println!("NOT A BOOT: IdentityOnlyV1 on signed input; CPUID leaf 0 retired at 52, max basic=0; signed CMP retired at 53, CF=1. The next branch would reject at {target:#010x}; branch not retired.");
    Ok(())
}

fn check_cpu_rejection(split:&mut owner::ProtectedOwner<'_>,whole:&mut owner::ProtectedOwner<'_>)
    -> io::Result<()>
{
    // Preserve the prior leaf/CMP cut, then fund the untouched signed JB.
    let branch=whole.run(8192);
    let step=split.run(1);
    if (branch.eip,branch.flags,branch.used,branch.retired,branch.total_retired,branch.read,branch.written,branch.stop)
        != (0x01b5efe6,0x97,1,1,54,0,0,owner::Stop::Control)
        || step!=(owner::Cut { stop:owner::Stop::Budget,..branch })
        || split.state()!=whole.state()
    {return Err(invalid("signed CPU rejection","JB did not retire to the exact rejection target"));}
    let pop=whole.run(8192);
    let step=split.run(1);
    if (pop.eip,pop.used,pop.retired,pop.total_retired,pop.read,pop.written,pop.stop)
        != (0x01b5efe7,1,1,55,4,0,owner::Stop::Memory)
        || step!=(owner::Cut { stop:owner::Stop::Budget,..pop })
        || split.state()!=whole.state()
    {return Err(invalid("signed CPU rejection","unexpected POPFD cut"));}
    let returned=whole.run(8192);
    let advance=split.run(1);
    let step=split.run(1);
    if (returned.eip,returned.used,returned.retired,returned.total_retired,returned.read,returned.written,returned.stop)
        != (0x01000046,2,2,57,4,0,owner::Stop::Control)
        || (advance.eip,advance.total_retired,step.eip,step.total_retired)!=(0x01b5efec,56,0x01000046,57)
        || split.state()!=whole.state() || whole.state().gpr[0]!=1 || whole.state().gpr[4]!=0x01b9b000
    {return Err(invalid("signed CPU rejection","verify_cpu did not return the genuine failure value"));}
    let rejected=whole.run(8192);
    let test=split.run(1);
    let step=split.run(1);
    if (rejected.eip,rejected.flags,rejected.undefined_rflags,rejected.used,rejected.retired,
            rejected.total_retired,rejected.read,rejected.written,rejected.stop)
        != (0x01b5eef7,2,0x10,2,2,59,0,0,owner::Stop::Control)
        || (test.eip,test.total_retired,step.eip,step.total_retired)!=(0x01000048,58,0x01b5eef7,59)
        || split.state()!=whole.state()
    {return Err(invalid("signed CPU rejection","caller did not take the signed failure branch"));}
    let halt=whole.run(8192);
    if (halt.eip,halt.used,halt.retired,halt.total_retired,halt.stop)
        != (0x01b5eef7,0,0,59,owner::Stop::OutsideOpcode {byte:0xf4})
        || split.run(1)!=halt || split.state()!=whole.state()
    {return Err(invalid("signed CPU rejection","unexpected boundary at HLT"));}
    println!("NOT A BOOT: IdentityOnlyV1 signed JB retired at 54 to 0x01b5efe6; verify_cpu returned EAX=1 at 57; caller JNE retired at 59 to 0x01b5eef7. HLT is not retired.");
    Ok(())
}

fn check_return(machine:&owner::ProtectedOwner<'_>) -> io::Result<()> {
    let state=machine.state();
    let mut stack=[0;8];
    machine.read(0x01b9aff8,&mut stack).map_err(|e| invalid("far frame",&format!("{e:?}")))?;
    let mut code=[0;8];
    machine.read(state.gdtr.0+8,&mut code).map_err(|e| invalid("far CS",&format!("{e:?}")))?;
    if (state.eip,state.gpr[4],state.segments.get(Cs).map(|s|s.selector)) != (0x0100003c,0x01b9b000,Some(8))
        || stack != [0x3c,0,0,1,8,0,0,0] || code != [0xff,0xff,0,0,0,0x9b,0xcf,0]
    {
        return Err(invalid("far return","unexpected frame, CS descriptor or publication"));
    }
    Ok(())
}

fn check_idt(machine:&owner::ProtectedOwner<'_>) -> io::Result<()> {
    let state=machine.state();
    let mut gate=[0;8];
    let mut pointer=[0;6];
    machine.read(0x01b95368,&mut gate).map_err(|e|invalid("IDT slot",&format!("{e:?}")))?;
    machine.read(0x01b95380,&mut pointer).map_err(|e|invalid("IDTR source",&format!("{e:?}")))?;
    if (state.idtr,gate,pointer)!=(
        (0x01b95280,0xff),
        [0xc0,0xed,8,0,0,0x8e,0xb7,1],
        [0xff,0,0x80,0x52,0xb9,1],
    ) {
        return Err(invalid("IDT","unexpected gate, pointer or live IDTR"));
    }
    Ok(())
}

fn check_flags_stack(machine:&owner::ProtectedOwner<'_>,eip:u32) -> io::Result<()> {
    let state=machine.state();
    let mut bytes=[0;8];
    machine.read(0x01b9aff4,&mut bytes).map_err(|e|invalid("flags frame",&format!("{e:?}")))?;
    let expected=match eip {
        0x01b5ef01=>(0x01b9aff8,0x6,0x10),
        0x01b5ef03=>(0x01b9aff4,0x6,0x10),
        0x01b5ef04=>(0x01b9aff8,0x2,0),
        _=>return Err(invalid("flags frame","unexpected cut")),
    };
    if bytes!=[0,0,0,0,6,0,0,0] || (state.gpr[4],state.rflags,state.undefined_rflags)!=expected {
        return Err(invalid("flags frame","unexpected bytes, ESP or EFLAGS publication"));
    }
    Ok(())
}

#[cfg(test)]
mod qualification {
    use super::*;
    #[test]
    fn stock_identity_names_and_digests_are_distinct() {
        assert_ne!(KERNEL.0, INITRD.0);
        for source in [KERNEL, INITRD] {
            assert_eq!(source.2.len(), 64);
            assert!(source.2.as_bytes().iter().all(|b| b.is_ascii_hexdigit()));
        }
        assert_ne!(KERNEL.2, INITRD.2);
    }

    #[test]
    fn digest_authenticates_bytes_not_names_or_lengths() {
        let sha = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(matches_digest(b"abc", sha).unwrap());
        assert!(!matches_digest(b"abd", sha).unwrap());
    }
}
