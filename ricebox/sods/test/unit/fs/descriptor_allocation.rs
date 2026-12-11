use super::*;
#[test]
fn bitmap_matches_lowest_free_slot_after_interleaved_holes_and_overwrites() {
    let mut fs = FileSystem::default();
    let mut occupied = [false; LIMIT];
    occupied[..3].fill(true);
    let mut seed = 7u32;
    for _ in 0..10000 {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let slot = (seed as usize >> 8) % LIMIT;
        match seed % 3 {
            0 => {
                assert_eq!(fs.close(slot as u64), if occupied[slot] { 0 } else { -9 });
                occupied[slot] = false;
            }
            1 if occupied[1] => {
                let expected = (slot..LIMIT).find(|&i| !occupied[i]);
                assert_eq!(
                    fs.duplicate(1, slot as u64, false),
                    expected.map(|n| n as i64).ok_or(-24)
                );
                if let Some(next) = expected {
                    occupied[next] = true;
                }
            }
            _ if occupied[2] => {
                assert_eq!(fs.duplicate_to(2, slot as u64, false), Ok(slot as i64));
                occupied[slot] = true;
            }
            _ => {}
        }
        for (i, &used) in occupied.iter().enumerate() {
            assert_eq!(fs.descriptors[i].is_some(), used);
            assert_eq!(fs.free_descriptors & (1u64 << i) == 0, used);
        }
    }
}
