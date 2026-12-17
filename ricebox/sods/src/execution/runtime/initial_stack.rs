//! The owned process initial register/argument image. The resident path fills
//! the new stack's actual backing, not an intermediate stack byte vector.
use super::{Engine, Stop};
use crate::memory::PAGE;

pub(super) struct InitialStack<'a> {
    argc: usize,
    args: &'a [&'a [u8]],
    random: [u8; 16],
    random_at: u64,
    aux: [(u64, u64); 17],
    pub(super) pointer: u64,
}
impl<'a> InitialStack<'a> {
    pub(super) const BASE: u64 = 0x7fff_ff00_0000;
    pub(super) const PAGES: u32 = 64;
    const TOP: u64 = Self::BASE + (Self::PAGES as usize * PAGE) as u64;

    pub(super) fn check_count(argc: usize, envc: usize) -> Result<(), Stop> {
        if argc == 0 || argc.checked_add(envc).is_none_or(|n| n > 4096) {
            return Err(Stop::Capacity);
        }
        Ok(())
    }

    pub(super) fn new(
        engine: &Engine,
        argc: usize,
        args: &'a [&'a [u8]],
        random: [u8; 16],
    ) -> Result<Self, Stop> {
        Self::check_count(argc, args.len().checked_sub(argc).ok_or(Stop::Capacity)?)?;
        let length = args.iter().try_fold(0usize, |total, arg| {
            total.checked_add(arg.len().checked_add(1)?)
        }).ok_or(Stop::Capacity)?;
        if length > 128 * 1024 || args.iter().any(|s| s.contains(&0)) {
            return Err(Stop::Capacity);
        }
        let random_at = Self::TOP - (length + random.len()) as u64;
        let aux = [
            (3, engine.phdr),
            (4, 56),
            (5, engine.phnum as u64),
            (6, PAGE as u64),
            (7, 0),
            (8, 0),
            (9, engine.entry),
            (11, 65534),
            (12, 65534),
            (13, 65534),
            (14, 65534),
            (16, 0),
            (17, 100),
            (23, 0),
            (25, random_at),
            (31, Self::TOP - args[0].len() as u64 - 1),
            (0, 0),
        ];
        let pointer = (random_at - ((args.len() + 3 + 2 * aux.len()) * 8) as u64) & !15;
        debug_assert!(pointer >= Self::BASE);
        Ok(Self { argc, args, random, random_at, aux, pointer })
    }

    pub(super) fn writes(&self) -> u64 {
        // Byte stores for strings, terminators and random, then eight bytes for each aligned u64.
        Self::TOP - self.random_at + ((self.args.len() + 3 + 2 * self.aux.len()) * 8) as u64
    }

    pub(super) fn initialize(&self, final_bytes: &mut [u8]) {
        // The page owner allocated the full stack. Exactly the same bytes and
        // words are written in the same order as the observable external path.
        self.emit::<core::convert::Infallible>(|address, data, _| {
            let offset = (address - Self::BASE) as usize;
            final_bytes[offset..offset + data.len()].copy_from_slice(data);
            Ok(())
        }).unwrap();
    }

    pub(super) fn emit<E>(
        &self,
        mut put: impl FnMut(u64, &[u8], bool) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut next = Self::TOP;
        for &arg in self.args {
            next -= arg.len() as u64 + 1;
            put(next, arg, false)?;
            put(next + arg.len() as u64, &[0], false)?;
        }
        put(self.random_at, &self.random, false)?;
        let mut at = self.pointer;
        let mut word = |value: u64| {
            put(at, &value.to_le_bytes(), true)?;
            at += 8;
            Ok(())
        };
        word(self.argc as u64)?;
        let mut next = Self::TOP;
        for group in [&self.args[..self.argc], &self.args[self.argc..]] {
            for &arg in group {
                next -= arg.len() as u64 + 1;
                word(next)?;
            }
            word(0)?;
        }
        for (kind, value) in self.aux {
            word(kind)?;
            word(value)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../test/unit/execution/runtime/initial_stack.rs"]
mod tests;
