//! Private rows of one shared catalog section, never CPU dispatch. The section
//! fixes the upper 24 PC bits; its low byte is the stable key used in recency
//! links and wire replies. A packed vector position is never an identity.

struct Packed<T> {
    bits: [u64; 4],
    values: Vec<T>,
}

impl<T> Packed<T> {
    fn position(slot: u8) -> (usize, u64) {
        let group = (slot >> 6) as usize;
        (group, 1u64 << (slot & 63))
    }

    // Position in a 256-slot section: count earlier groups plus earlier bits
    // in this group. A missing lookup never touches the values or counts bits.
    fn rank(&self, group: usize, bit: u64) -> usize {
        (self.bits[..group]
            .iter()
            .map(|word| word.count_ones())
            .sum::<u32>()
            + (self.bits[group] & (bit - 1)).count_ones()) as usize
    }

    fn index(&self, slot: u8) -> Option<usize> {
        let (group, bit) = Self::position(slot);
        (self.bits[group] & bit != 0).then(|| self.rank(group, bit))
    }

    fn insert(&mut self, slot: u8, value: T) {
        let (group, bit) = Self::position(slot);
        let i = self.rank(group, bit);
        if self.bits[group] & bit != 0 {
            self.values[i] = value; // MRU updates keep existing rows in place.
        } else {
            self.values.insert(i, value);
            self.bits[group] |= bit;
        }
    }
}

enum Repr<T> {
    Inline(Option<(u8, T)>),
    Packed(Packed<T>),
}
pub(super) struct SlotRows<T>(Repr<T>);
impl<T> Default for SlotRows<T> {
    fn default() -> Self {
        Self(Repr::Inline(None))
    }
}

impl<T> SlotRows<T> {
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        match &self.0 {
            Repr::Inline(row) => usize::from(row.is_some()),
            Repr::Packed(p) => p.values.len(),
        }
    }

    pub(super) fn get(&self, slot: u8) -> Option<&T> {
        match &self.0 {
            Repr::Inline(row) => row.as_ref().filter(|(s, _)| *s == slot).map(|(_, v)| v),
            Repr::Packed(p) => Some(&p.values[p.index(slot)?]),
        }
    }
    pub(super) fn get_mut(&mut self, slot: u8) -> Option<&mut T> {
        match &mut self.0 {
            Repr::Inline(row) => row.as_mut().filter(|(s, _)| *s == slot).map(|(_, v)| v),
            Repr::Packed(p) => {
                let i = p.index(slot)?;
                Some(&mut p.values[i])
            }
        }
    }
    pub(super) fn insert(&mut self, slot: u8, value: T) {
        match &mut self.0 {
            Repr::Inline(row) if row.as_ref().is_none_or(|(s, _)| *s == slot) => {
                *row = Some((slot, value));
            }
            Repr::Inline(row) => {
                let (old, v) = row.take().unwrap();
                let mut p = Packed {
                    bits: [0; 4],
                    values: Vec::with_capacity(2),
                };
                p.insert(old, v);
                p.insert(slot, value);
                self.0 = Repr::Packed(p);
            }
            Repr::Packed(p) => p.insert(slot, value),
        }
    }
    pub(super) fn remove(&mut self, slot: u8) -> Option<T> {
        match &mut self.0 {
            Repr::Inline(row) => {
                if row.as_ref().is_none_or(|(s, _)| *s != slot) {
                    return None;
                }
                row.take().map(|(_, v)| v)
            }
            Repr::Packed(p) => {
                let i = p.index(slot)?;
                let (group, bit) = Packed::<T>::position(slot);
                p.bits[group] &= !bit;
                let v = p.values.remove(i);
                // Zero/one live row needs no separate allocation. A new/evicted
                // key moves at most 255 cold rows, never translated code or IDs.
                if p.values.len() == 1 {
                    let (g, word) = p.bits.iter().enumerate().find(|(_, w)| **w != 0).unwrap();
                    let only = (g * 64 + word.trailing_zeros() as usize) as u8;
                    self.0 = Repr::Inline(Some((only, p.values.pop().unwrap())));
                }
                Some(v)
            }
        }
    }
}
