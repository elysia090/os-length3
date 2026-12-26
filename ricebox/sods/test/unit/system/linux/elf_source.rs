use super::*;
fn put(bytes: &mut [u8], at: usize, n: usize, value: u64) {
    bytes[at..at + n].copy_from_slice(&value.to_le_bytes()[..n]);
}
fn fixture() -> Vec<u8> {
    let mut bytes = vec![91; 0x2080];
    bytes[..64].fill(0);
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    for (at, n, value) in [
        (16, 2, 2),
        (18, 2, 62),
        (20, 4, 1),
        (24, 8, 0x400080),
        (32, 8, 64),
        (52, 2, 64),
        (54, 2, 56),
        (56, 2, 3),
    ] {
        put(&mut bytes, at, n, value);
    }
    for (i, (offset, address, file, memory, flags)) in [
        (0, 0x400000, 256, 256, 5),
        (0x2000, 0x410000, 17, 32, 6),
        (0x2000, 0x420000, 17, 32, 6),
    ]
    .into_iter()
    .enumerate()
    {
        let at = 64 + i * 56;
        bytes[at..at + 56].fill(0);
        for (off, n, v) in [
            (0, 4, 1),
            (4, 4, flags),
            (8, 8, offset),
            (16, 8, address),
            (32, 8, file),
            (40, 8, memory),
            (48, 8, 1),
        ] {
            put(&mut bytes, at + off, n, v);
        }
    }
    bytes
}
fn feed(bytes: &[u8]) -> (Prepared, Vec<(u64, usize)>) {
    let mut reader = Reader::new(bytes.len() as u64, None).unwrap();
    let mut requests = Vec::new();
    while let Some((offset, out)) = reader.request() {
        requests.push((offset, out.len()));
        out.copy_from_slice(&bytes[offset as usize..offset as usize + out.len()]);
        if reader.commit().unwrap() {
            break;
        }
    }
    (reader.finish().unwrap(), requests)
}
#[test]
fn staged_source_is_exact_and_aliases_do_not_charge_transport_twice() {
    let bytes = fixture();
    let (prepared, requests) = feed(&bytes);
    assert_eq!(requests, [(0, 64), (64, 168), (232, 24), (8192, 17)]);
    assert_eq!(prepared.work.values(), [273, 3, 2, 290, 30, 232, 273]);
    for (offset, n) in [(0, 256), (8192, 17)] {
        assert_eq!(
            prepared.source.get(offset, n).unwrap(),
            &bytes[offset as usize..offset as usize + n]
        );
    }
    assert!(prepared.source.get(256, 1).is_err());
    let source = Source::decode(&prepared.source.encode()).unwrap();
    assert_eq!(source.get(8192, 17).unwrap(), &bytes[8192..8209]);
    assert_eq!(source.length(), 8209);
    let mut changed = bytes.clone();
    changed[3000] = 13;
    changed.resize(bytes.len() + 4096, 12);
    assert_eq!(feed(&changed).0.source.encode(), source.encode());
    assert!(crate::system::linux::elf::Image::from_layout(source, prepared.layout).is_ok());
}
#[test]
fn early_metadata_refusal_does_not_request_payload() {
    let mut bytes = fixture();
    put(&mut bytes, 32, 8, u64::MAX - 15);
    let mut reader = Reader::new(bytes.len() as u64, None).unwrap();
    let (at, out) = reader.request().unwrap();
    assert_eq!(at, 0);
    out.copy_from_slice(&bytes[..64]);
    assert!(reader.commit().is_err());
}
#[test]
fn range_subtraction_matches_an_independent_small_byte_set() {
    let mut seed = 11u64;
    for _ in 0..30000 {
        let mut sample = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) % 96
        };
        let mut metadata = Vec::new();
        let mut loads = Vec::new();
        for i in 0..8 {
            let a = sample();
            let b = sample();
            let r = Range {
                start: a.min(b),
                end: a.max(b),
            };
            if i < 2 {
                metadata.push(r)
            } else {
                loads.push(r)
            }
        }
        let seen = union(metadata.clone());
        let merged = union(loads.clone());
        let mut visits = [0u8; 96];
        for r in seen
            .iter()
            .copied()
            .chain(merged.iter().flat_map(|&r| missing(r, &seen)))
        {
            for n in r.start..r.end {
                visits[n as usize] += 1;
            }
        }
        for i in 0..96 {
            let wanted = metadata
                .iter()
                .chain(&loads)
                .any(|r| r.start <= i && i < r.end);
            assert_eq!(visits[i as usize], u8::from(wanted));
        }
    }
}

#[test]
fn canonical_source_keeps_the_same_storage_across_all_elf_file_layouts() {
    assert!(Reader::new(64, None).unwrap().finish().is_err());
    let page = 64 * 1024_u64; // One WebAssembly linear-memory page.
    let exact = page - 256 - 17;
    for (offset, size, middle, last_offset) in [
        (0, 256, 17, 0x2040),
        (0, 232, 17, 0x2040),
        (0, 231, 17, 0x2040),
        (8, 248, 17, 0x2040),
        (0, 256, 17, 0x2000),
        (0, 256, 17, 0x2010),
        (0, 256, exact - 1, 0x12040),
        (0, 256, exact, 0x12040),
        (0, 256, exact + 1, 0x12040),
        (0, 256, page, 0x12000), // Adjacent file ranges.
        (0, 232, page, 0x12040),
        (0, 231, page, 0x12040),
        (8, 248, page, 0x12040),
        (0, 256, page, 0x2000), // Whole alias of the last LOAD.
        (0, 256, page, 0x11fff), // A single shared file byte.
    ] {
        let mut bytes = fixture();
        if middle > 17 {
            bytes.resize(0x12080, 91);
            put(&mut bytes, 64 + 56 + 32, 8, middle);
            put(&mut bytes, 64 + 56 + 40, 8, page);
        }
        put(&mut bytes, 64 + 2 * 56 + 8, 8, last_offset);
        put(&mut bytes, 64 + 8, 8, offset);
        put(&mut bytes, 64 + 32, 8, size);
        let mut coverage = vec![0u8; bytes.len()];
        for b in coverage.iter_mut().take(232) {
            *b = 1;
        }
        for (offset, length) in [(offset,size), (0x2000,middle), (last_offset,17)] {
            coverage[offset as usize..(offset + length) as usize].fill(1);
        }
        let mut reader = Reader::new(bytes.len() as u64, None).unwrap();
        let mut requests = Vec::new();
        while let Some((at, out)) = reader.request() {
            requests.push((at, out.len()));
            out.copy_from_slice(&bytes[at as usize..at as usize + out.len()]);
            reader.commit().unwrap();
        }
        let allocation = reader.bytes.as_ptr();
        let prepared = reader.finish().unwrap();
        assert_eq!(prepared.source.bytes.as_ptr(), allocation, "no finish-time rebuild");
        let stored = coverage.iter().map(|&x| usize::from(x)).sum::<usize>();
        assert_eq!(prepared.source.bytes.len(), stored);
        assert_eq!(prepared.work.reserved, stored as u64);
        assert_eq!(prepared.work.transferred, stored as u64);
        let mut observed = vec![0; bytes.len()];
        for (start, count) in requests {
            for n in start as usize..start as usize + count {
                observed[n] += 1;
            }
        }
        assert_eq!(coverage, observed, "each required source byte is requested exactly once");
        for (at, &present) in coverage.iter().enumerate() {
            let source = prepared.source.get(at as u64, 1);
            if present != 0 {
                assert_eq!(source.unwrap(), &bytes[at..at + 1]);
            } else {
                assert!(source.is_err());
            }
        }
        assert!(crate::system::linux::elf::Image::from_layout(prepared.source, prepared.layout).is_ok());
    }
}
