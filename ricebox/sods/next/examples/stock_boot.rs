//! Qualification driver for the immutable Debian installer 13.8 pin.
//! Verify Debian archive provenance separately as described in PROTECTED_BOOT.md.
use sods_verifieder::{execution::protected as owner, verifieder::boot};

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
    let gathered = whole.run(8192);
    if (gathered.eip, gathered.retired, gathered.stop, gathered.kernel_calls)
        != (0x0100000d, 4, owner::Stop::Control, 1)
        || whole.state().gpr[4] != 0x91e4 || gathered.written != 4
    {
        return Err(invalid("protected boot", "unexpected full grant"));
    }
    let zero = owner.run(0);
    let cld = owner.run(1);
    let cli = owner.run(1);
    let lea = owner.run(1);
    let call = owner.run(1);
    let outside = owner.run(8192);
    if (zero.eip, zero.retired, zero.stop) != (0x01000000, 0, owner::Stop::Budget)
        || (cld.eip, cld.retired, cld.stop) != (0x01000001, 1, owner::Stop::Budget)
        || (cli.eip, cli.retired, cli.stop) != (0x01000002, 1, owner::Stop::Budget)
        || (lea.eip, lea.retired, lea.stop) != (0x01000008, 1, owner::Stop::Budget)
        || (call.eip, call.retired, call.stop, call.written) != (0x0100000d, 1, owner::Stop::Budget, 4)
        || (outside.eip, outside.retired, outside.stop)
            != (0x0100000d, 0, owner::Stop::OutsideOpcode { byte: 0x5d })
        || owner.state() != whole.state()
    {
        return Err(invalid("protected boot", "unexpected first machine cuts"));
    }
    let mut ret = [0; 4];
    owner.read(owner.state().gpr[4], &mut ret)
        .map_err(|e| invalid("stack", &format!("{e:?}")))?;
    if ret != 0x0100000du32.to_le_bytes() {
        return Err(invalid("stack", "wrong 32-bit return word"));
    }
    println!(
        "pin and handoff checked: entry={entry:?} ram={} phys-bits={} uart={:?} claims={claims:?}",
        boot::RAM_TOP, boot::PHYSICAL_BITS, boot::UART,
    );
    println!("zero={zero:?} cld={cld:?} cli={cli:?} lea={lea:?} call={call:?} outside={outside:?} full={gathered:?}; ESP={:#x} return={ret:02x?}", owner.state().gpr[4]);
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
