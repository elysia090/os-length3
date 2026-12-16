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
        (0x01000032, 1, 0, 0, false, owner::Stop::OutsideOpcode { byte: 0x6a }),
    ];
    let mut groups = Vec::new();
    for (eip,count,read,written,ss_shadow,stop) in expected_groups {
        let cut = whole.run(8192);
        if (cut.eip,cut.used,cut.retired,cut.read,cut.written,cut.ss_shadow,cut.stop,cut.kernel_calls)
            != (eip,count,count,read,written,ss_shadow,stop,1)
        {
            return Err(invalid("protected boot", &format!("unexpected grouped cut {cut:?}")));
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
    ].into_iter().enumerate() {
        let cut=owner.run(1);
        let (read,written) = match i {
            3|7 => (0,4), 4 => (4,0), 8 => (6,0), 10 => (8,1), 11..=14 => (8,0), _ => (0,0),
        };
        if (cut.eip,cut.used,cut.retired,cut.total_retired,cut.read,cut.written,cut.ss_shadow,cut.stop)
            != (eip,1,1,i as u64+1,read,written,i==14,owner::Stop::Budget)
        {
            return Err(invalid("protected boot", &format!("unexpected split cut {cut:?}")));
        }
    }
    let outside=owner.run(8192);
    if (outside.eip,outside.used,outside.retired,outside.total_retired,outside.stop)
        != (0x01000032,0,0,16,owner::Stop::OutsideOpcode { byte: 0x6a })
        || owner.state() != whole.state()
    {
        return Err(invalid("protected boot", "expected identical stop before PUSH"));
    }
    let state=owner.state();
    let data = entry.segments.get(Ds);
    if (state.gpr[0],state.gpr[4],state.gpr[5],state.rflags) != (0x18,0x01b9b000,0x01000000,0x6)
        || (state.gdtr,state.idtr) != ((0x01b95010,0x2f),(0,0))
        || state.segments.get(Cs) != entry.segments.get(Cs)
        || [Ds,Es,Fs,Gs,Ss].into_iter().any(|r| state.segments.get(r) != data)
    {
        return Err(invalid("protected boot","unexpected register or arithmetic flag projection"));
    }
    let mut stack = [0; 8];
    let mut gdtr = [0; 6];
    let mut descriptor = [0; 8];
    for machine in [&owner,&whole] {
        machine.read(0x91e4,&mut stack).map_err(|e| invalid("stack",&format!("{e:?}")))?;
        machine.read(state.gdtr.0,&mut gdtr).map_err(|e| invalid("gdt",&format!("{e:?}")))?;
        machine.read(state.gdtr.0 + 0x18,&mut descriptor).map_err(|e| invalid("GDT slot",&format!("{e:?}")))?;
        if stack != [0x0d,0,0,1,3,0,0,0] || gdtr != [0x2f,0,0x10,0x50,0xb9,1]
            || descriptor != [0xff,0xff,0,0,0,0x93,0xcf,0]
        {
            return Err(invalid("protected boot","split/grouped stack or GDT bytes differ"));
        }
    }
    println!(
        "pin and handoff checked: entry={entry:?} ram={} phys-bits={} uart={:?} claims={claims:?}",
        boot::RAM_TOP, boot::PHYSICAL_BITS, boot::UART,
    );
    println!("groups={groups:?} outside={outside:?}; final={state:?} stack={stack:02x?} gdtr_source={gdtr:02x?} gdt_data={descriptor:02x?}");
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
