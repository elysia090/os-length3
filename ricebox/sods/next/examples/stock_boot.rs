//! Qualification driver for the immutable Debian installer 13.8 pin.
//! Verify Debian archive provenance separately as described in PROTECTED_BOOT.md.
use sods_verifieder::{compiler::x86::SegmentRegister::{Cs, Ds, Es, Fs, Gs, Ss},
    execution::protected as owner, verifieder::boot};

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
    let root = args.next().filter(|_| args.next().is_none())
        .ok_or_else(|| invalid("arguments", "boot-check INPUT-DIRECTORY"))?;
    let kernel = load(Path::new(&root), KERNEL)?;
    let initrd = load(Path::new(&root), INITRD)?;
    let plan = boot::admit(&kernel, &initrd, COMMAND)
        .map_err(|e| invalid("direct boot", &format!("{e:?}")))?;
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
    let mut whole = owner::ProtectedOwner::attach(boot::admit(&kernel, &initrd, COMMAND)
        .map_err(|e| invalid("direct boot", &format!("{e:?}")))?);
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
        (0x01b7ee75, 2, 0, 0, false, owner::Stop::OutsideOpcode { byte: 0x81 }),
    ];
    let mut groups = Vec::new();
    for (eip,count,read,written,ss_shadow,stop) in expected_groups {
        let cut = whole.run(8192);
        if (cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.ss_shadow,cut.stop,cut.kernel_calls)
            != (eip,count,count,read,written,ss_shadow,stop,1)
        {
            return Err(invalid("protected boot", &format!("unexpected grouped cut {cut:?}")));
        }
        if eip == 0x0100003c { check_return(&whole)?; }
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
    ].into_iter().enumerate() {
        let cut=owner.run(1);
        let (read,written) = match i {
            3|7|16|18|20..=23|29 => (0,4), 4|24 => (4,0), 8 => (6,0),
            10 => (8,1), 11..=14 => (8,0), 19 => (16,1), _ => (0,0),
        };
        if (cut.eip,cut.used,cut.retired,cut.total_retired,cut.read,cut.written,cut.ss_shadow,cut.stop)
            != (eip,1,1,i as u64+1,read,written,i==14,owner::Stop::Budget)
        {
            return Err(invalid("protected boot", &format!("unexpected split cut {cut:?}")));
        }
        if eip == 0x0100003c { check_return(&owner)?; }
    }
    let outside=owner.run(8192);
    if (outside.eip,outside.used,outside.retired,outside.total_retired,outside.stop)
        != (0x01b7ee75,0,0,32,owner::Stop::OutsideOpcode { byte: 0x81 })
        || owner.state() != whole.state()
    {
        return Err(invalid("protected boot", "expected identical stop before AND"));
    }
    let state=owner.state();
    let data = entry.segments.get(Ds);
    if state.gpr != [0x01b7edc0,0x01b95368,0x01b7edc0,0x01b95280,0x01b9aff0,0x01b7eea7,0x9000,0]
        || state.rflags != 0x6 || (state.gdtr,state.idtr) != ((0x01b95010,0x2f),(0,0))
        || state.segments.get(Cs) != entry.segments.get(Cs).map(|s| boot::Segment {selector:8,..s})
        || [Ds,Es,Fs,Gs,Ss].into_iter().any(|r| state.segments.get(r) != data)
    {
        return Err(invalid("protected boot","unexpected register or arithmetic flag projection"));
    }
    let mut stack = [0; 8];
    let mut gdtr = [0; 6];
    let mut descriptor = [0; 8];
    let mut high_stack = [0; 16];
    for machine in [&owner,&whole] {
        machine.read(0x91e4,&mut stack).map_err(|e| invalid("stack",&format!("{e:?}")))?;
        machine.read(state.gdtr.0,&mut gdtr).map_err(|e| invalid("gdt",&format!("{e:?}")))?;
        machine.read(state.gdtr.0 + 0x18,&mut descriptor).map_err(|e| invalid("GDT slot",&format!("{e:?}")))?;
        machine.read(state.gpr[4],&mut high_stack).map_err(|e| invalid("stack",&format!("{e:?}")))?;
        if high_stack != [0xc0,0xee,0xb7,0x01,0,0,0,0,0,0,0,1,0x41,0,0,1] || stack != [0x0d,0,0,1,3,0,0,0] || gdtr != [0x2f,0,0x10,0x50,0xb9,1]
            || descriptor != [0xff,0xff,0,0,0,0x93,0xcf,0]
        {
            return Err(invalid("protected boot","split/grouped stack or GDT bytes differ"));
        }
    }
    println!(
        "pin and handoff checked: entry={entry:?} ram={} phys-bits={} uart={:?} claims={claims:?}",
        boot::RAM_TOP, boot::PHYSICAL_BITS, boot::UART,
    );
    println!("groups={groups:?} outside={outside:?}; final={state:?} stack={stack:02x?} gdtr_source={gdtr:02x?} gdt_data={descriptor:02x?} high_stack={high_stack:02x?}");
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
