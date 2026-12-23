//! Exercise the same batch boot and rollback API without a Wasm host.
use sods::{machine::MemoryImage, execution::runtime::{Engine, Io, Stop}};
use std::{fs, io::Read, path::Path, time::Instant};

struct NoSyscalls;
impl Io for NoSyscalls {
    fn write(&mut self, _: u32, _: &[u8]) -> i64 { panic!("guest syscall escaped Linux") }
}

fn seed() -> [u8; 32] {
    let mut id = [0; 32];
    fs::File::open("/dev/urandom").unwrap().read_exact(&mut id).unwrap();
    id
}

fn advance(cpu: &mut Engine, name: &str) {
    let before = cpu.work;
    let start = Instant::now();
    let mut requests = 0;
    loop {
        assert!(cpu.work.units - before.units < 2_000_000_000);
        match cpu.run(2_000_000, &mut NoSyscalls) {
            Stop::Halt => break,
            Stop::Budget => (),
            Stop::PreparationRequested { .. } => {
                requests += 1;
                assert!(cpu.decline_preparation(cpu.pending_request()));
            }
            stop => panic!("{stop:?} at {:#x}", cpu.cpu.pc),
        }
    }
    println!("{name} {:?} units={} decoded={} declined={requests}", start.elapsed(),
             cpu.work.units - before.units, cpu.work.decoded - before.decoded);
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let kernel = fs::read(args.next().expect("vmlinux")).unwrap();
    let dir = args.next().expect("merged directory");
    let mut root = Vec::new();
    for i in 0..=128 {
        let path = Path::new(&dir).join(format!("{i:04}"));
        if !path.exists() { break; }
        fs::File::open(path).unwrap().read_to_end(&mut root).unwrap();
    }
    let cmd = b"root=sods rootfstype=erofs_ram ro init=/init nokaslr quiet lpj=3054546 random.trust_bootloader=on panic=-1";
    let mut cpu = Engine::linux_boot(&kernel, &[], cmd, 32 << 20, Some(MemoryImage::Batch(&root)), Some(&seed())).unwrap();
    advance(&mut cpu, "boot");
    for input in ["alpha", "beta", "gamma"] {
        let args = b"bash\0-c\0cat | tr a-z A-Z; echo err >&2; exit 7\0";
        let start = Instant::now();
        let restored = cpu.submit_batch(args, input.as_bytes(), &seed()).unwrap();
        println!("restored={restored} in {:?}", start.elapsed());
        advance(&mut cpu, input);
        let (code, out, err) = cpu.batch_output().unwrap();
        assert_eq!(code, 7);
        assert_eq!(out, input.to_ascii_uppercase().as_bytes());
        assert_eq!(err, b"err\n");
    }
}
