//! Random bytes of a run: ChaCha20 keyed with the host's entropy.
//!
//! The key is replaced before any output leaves, so no output tells earlier
//! or later ones. The entropy itself does: the first image sees it as its
//! `AT_RANDOM`.

#[derive(Default)]
pub(crate) struct Random { key: [u32; 8] }

impl Random {
    pub(crate) fn new(entropy: [u8; 16]) -> Self {
        let mut key = [0; 8];
        for (i, word) in key.iter_mut().enumerate() {
            let at = i % 4 * 4;
            *word = u32::from_le_bytes(entropy[at..at + 4].try_into().unwrap());
        }
        Self { key }
    }

    fn block(&self, counter: u32) -> [u8; 64] {
        let mut start = [0; 16];
        start[..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
        start[4..12].copy_from_slice(&self.key);
        start[12] = counter;
        let mut x: [u32; 16] = start;
        for _ in 0..10 {
            for [a, b, c, d] in [
                [0, 4, 8, 12], [1, 5, 9, 13], [2, 6, 10, 14], [3, 7, 11, 15],
                [0, 5, 10, 15], [1, 6, 11, 12], [2, 7, 8, 13], [3, 4, 9, 14],
            ] {
                for (first, second) in [(16, 12), (8, 7)] {
                    x[a] = x[a].wrapping_add(x[b]);
                    x[d] = (x[d] ^ x[a]).rotate_left(first);
                    x[c] = x[c].wrapping_add(x[d]);
                    x[b] = (x[b] ^ x[c]).rotate_left(second);
                }
            }
        }
        let mut bytes = [0; 64];
        for (i, out) in bytes.chunks_exact_mut(4).enumerate() {
            out.copy_from_slice(&x[i].wrapping_add(start[i]).to_le_bytes());
        }
        bytes
    }

    pub(crate) fn fill(&mut self, out: &mut [u8]) {
        let first = self.block(0);
        let (head, rest) = out.split_at_mut(out.len().min(32));
        head.copy_from_slice(&first[32..32 + head.len()]);
        for (i, part) in rest.chunks_mut(64).enumerate() {
            part.copy_from_slice(&self.block(i as u32 + 1)[..part.len()]);
        }
        for (word, bytes) in self.key.iter_mut().zip(first[..32].chunks_exact(4)) {
            *word = u32::from_le_bytes(bytes.try_into().unwrap());
        }
    }

    /// `AT_RANDOM` of a program that `exec` starts.
    pub(crate) fn image(&mut self) -> [u8; 16] {
        let mut bytes = [0; 16];
        self.fill(&mut bytes);
        bytes
    }
}

#[cfg(test)]
#[path = "../../../test/unit/system/linux/random.rs"]
mod tests;
