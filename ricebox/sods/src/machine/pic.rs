//! Cascaded 8259s, edge triggered, fixed priorities. Device edges are
//! latched even when masked. Only a committed interrupt gate consumes one.
use crate::execution::runtime::Stop;

#[derive(Clone)]
pub(super) struct Pic {
    base: u8,
    mask: u8,
    pending: u8,
    active: u8,
    read_active: bool,
    init: u8,
    auto_eoi: bool,
}

impl Default for Pic {
    fn default() -> Self {
        Self { base: 0, mask: 255, pending: 0, active: 0, read_active: false, init: 0, auto_eoi: false }
    }
}

impl Pic {
    pub fn raise(&mut self, line: u8) {
        self.pending |= 1 << line;
    }
    pub fn enabled(&self, line: u8) -> bool {
        self.mask & (1 << line) == 0
    }
    pub fn next(&self) -> Option<(u8, u8)> {
        let line = (self.pending & !self.mask).trailing_zeros();
        (line < self.active.trailing_zeros()).then(|| (line as u8, self.base + line as u8))
    }
    pub fn acknowledge(&mut self, line: u8) {
        self.pending &= !(1 << line);
        if !self.auto_eoi {
            self.active |= 1 << line;
        }
    }
    pub fn access(&mut self, data: bool, out: Option<u8>) -> Result<u8, Stop> {
        let Some(byte) = out else {
            return Ok(if data {
                self.mask
            } else if self.read_active {
                self.active
            } else {
                self.pending
            });
        };
        if data {
            match self.init {
                0 => self.mask = byte,
                2 => {
                    self.base = byte & 0xf8;
                    self.init = 3;
                }
                3 => self.init = 4,
                4 if matches!(byte, 1 | 3) => {
                    self.auto_eoi = byte & 2 != 0;
                    self.init = 0;
                }
                _ => return Err(Stop::Unsupported),
            }
        } else {
            match byte {
                0x11 => *self = Self { init: 2, mask: 0, ..Self::default() },
                0x0a | 0x0b => self.read_active = byte & 1 != 0,
                0x20 => self.active &= self.active.wrapping_sub(1),
                0x60..=0x67 => self.active &= !(1 << (byte & 7)),
                _ => return Err(Stop::Unsupported),
            }
        }
        Ok(0)
    }
}
