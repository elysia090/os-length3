// This module is also compiled into the private metadata Wasm, not the CPU.
#[path = "../../src/cache/wire.rs"]
mod wire;
#[path = "../../src/cache/slot_rows.rs"]
mod slot_rows;

#[test]
fn all_slot_ranks_survive_insert_replace_remove_and_regrowth() {
    use slot_rows::SlotRows;
    let mut rows = SlotRows::default();
    assert_eq!(wire::section(u32::MAX), 0x00ff_ffff);
    assert_eq!(wire::SLOTS, 256);
    let mut truth = [None; wire::SLOTS];
    for round in 0..4_u32 {
        for n in 0..256 {
            let slot = ((255 - n) * 73 + round * 11) as u8;
            let val = n + 1000 * round;
            rows.insert(slot, val);
            assert_eq!(rows.len(), n as usize + 1);
            truth[slot as usize] = Some(val);
            for k in 0..=255u8 {
                assert_eq!(rows.get(k).copied(), truth[k as usize]);
            }
        }
        for n in 0..256 {
            let slot = (n * 177 + 3) as u8;
            let value = truth[slot as usize].as_mut().unwrap();
            *value ^= 0x8000;
            *rows.get_mut(slot).unwrap() ^= 0x8000;
            assert_eq!(rows.remove(slot), truth[slot as usize].take());
            assert_eq!(rows.remove(slot), None);
            assert_eq!(rows.len(), 255 - n as usize);
            for k in 0..=255u8 {
                assert_eq!(rows.get(k).copied(), truth[k as usize]);
            }
        }
    }
}
