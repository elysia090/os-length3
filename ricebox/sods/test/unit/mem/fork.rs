use super::*;

fn page(memory: &Memory, address: u64) -> (usize, u8) {
    let maps = memory.maps.borrow();
    let frame = &memory.frames[maps.view(address >> 12).unwrap().frame.slot as usize];
    let allocation = &memory.allocations[frame.allocation];
    (allocation.base.address() + frame.offset, allocation.read(frame.offset + PAGE)[frame.offset])
}

#[test]
fn a_fork_copies_written_pages_and_reads_shared_ones_in_place() {
    let mut index = SpanIndex::new(crate::exec::Engine::SPAN_CAPACITY);
    let mut parent = Memory::default();
    const TEXT: u64 = 0x10_0000;
    const DATA: u64 = 0x20_0000;
    for (at, value) in [(TEXT, 1), (DATA, 2)] {
        parent.anonymous(at, 2 * PAGE as u64, READ | WRITE, false, &mut index).unwrap();
        parent.write(at, 1, value, &mut index).unwrap();
    }
    parent.protect_pages(TEXT >> 12, (TEXT >> 12) + 2, READ | EXECUTE, &mut index).unwrap();
    let frame = parent.maps.borrow().view(TEXT >> 12).unwrap().frame.slot as usize;
    let text = parent.frames[frame].allocation;
    parent.allocations[text].share();

    let mut child = parent.fork();
    assert_eq!(page(&child, TEXT), page(&parent, TEXT));
    assert_ne!(page(&child, DATA).0, page(&parent, DATA).0);
    child.write(DATA, 1, 3, &mut index).unwrap();
    assert_eq!((page(&parent, DATA).1, page(&child, DATA).1), (2, 3));

    // The right to write comes with storage of its own.
    child.protect_pages(TEXT >> 12, (TEXT >> 12) + 1, READ | WRITE, &mut index).unwrap();
    assert_ne!(page(&child, TEXT).0, page(&parent, TEXT).0);
    child.write(TEXT, 1, 9, &mut index).unwrap();
    assert_eq!((page(&parent, TEXT).1, page(&child, TEXT).1), (1, 9));

    // The last reader takes the bytes as they are.
    let before = page(&parent, TEXT);
    drop(child);
    parent.protect_pages(TEXT >> 12, (TEXT >> 12) + 1, READ | WRITE, &mut index).unwrap();
    assert_eq!(page(&parent, TEXT), before);
}

#[test]
fn a_shared_run_that_is_unmapped_comes_back_as_zeros() {
    let mut index = SpanIndex::new(crate::exec::Engine::SPAN_CAPACITY);
    let mut memory = Memory::default();
    let length = PAGE as u64;
    memory.anonymous(0x10_0000, length, READ | WRITE, false, &mut index).unwrap();
    memory.write(0x10_0000, 1, 7, &mut index).unwrap();
    memory.allocations[0].share();
    let sibling = memory.fork();
    memory.unmap_range(0x10_0000, 0x10_0000 + length, &mut index);
    memory.anonymous(0x30_0000, length, READ | WRITE, false, &mut index).unwrap();
    assert_eq!(page(&memory, 0x30_0000).1, 0);
    assert_eq!(page(&sibling, 0x10_0000).1, 7);
}
