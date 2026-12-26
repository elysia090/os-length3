//! 8254 channels driven by the same virtual clock as RDTSC. The rate
//! ratio is a board property. Host time and grant boundaries are invisible.
use crate::exec::Stop;

const DIVISOR: u64 = 256;
pub(crate) const HZ: u64 = 1_193_182 * DIVISOR;

#[derive(Clone)]
pub(super) struct Timer {
    /// Cycles in one tick of the chip.
    pub divisor: u64,
    channels: [Channel; 3],
    pub next: Option<u64>,
    speaker: u8,
}

impl Default for Timer {
    fn default() -> Self {
        Self { divisor: DIVISOR, channels: Default::default(), next: None, speaker: 0 }
    }
}

#[derive(Default, Clone)]
struct Channel {
    mode: u8,
    access: u8,
    reload: u32,
    start: u64,
    pending: Option<u8>,
    high: bool,
    latch: Option<u16>,
}

impl Channel {
    fn program(&mut self, byte: u8, now: u64) -> Result<(), Stop> {
        let access = byte >> 4 & 3;
        if access == 0 {
            if self.latch.is_none() {
                self.latch = Some(self.sample(now).0);
            }
            return Ok(());
        }
        let mode = match (byte >> 1) & 7 {
            0 => 0,
            2 | 6 => 2,
            3 | 7 => 3,
            4 => 4,
            _ => return Err(Stop::Unsupported),
        };
        if byte & 1 != 0 {
            return Err(Stop::Unsupported);
        }
        *self = Self { mode, access, ..Self::default() };
        Ok(())
    }

    fn load(&mut self, byte: u8, now: u64) -> Result<(), Stop> {
        let word = match self.access {
            1 => u16::from(byte),
            2 => u16::from(byte) << 8,
            3 => match self.pending.take() {
                None => {
                    self.pending = Some(byte);
                    return Ok(());
                }
                Some(low) => u16::from_le_bytes([low, byte]),
            },
            _ => return Err(Stop::Unsupported),
        };
        self.reload = if word == 0 { 65536 } else { u32::from(word) };
        self.start = now;
        Ok(())
    }

    fn sample(&self, now: u64) -> (u16, bool) {
        let n = u64::from(self.reload);
        if n == 0 {
            return (0, self.mode != 0);
        }
        let elapsed = now - self.start;
        let phase = elapsed % n;
        match self.mode {
            0 => (n.wrapping_sub(elapsed) as u16, elapsed >= n),
            2 => ((n - phase) as u16, phase + 1 < n),
            4 => (n.wrapping_sub(elapsed) as u16, elapsed != n),
            _ => {
                let high = phase < n.div_ceil(2);
                let count = if high { n - 2 * phase } else { 2 * (n - phase) };
                (count as u16, high)
            }
        }
    }

    fn read(&mut self, now: u64) -> u8 {
        let word = self.latch.unwrap_or_else(|| self.sample(now).0);
        let high = self.access == 2 || self.high;
        self.high = self.access == 3 && !self.high;
        if !self.high {
            self.latch = None;
        }
        word.to_le_bytes()[high as usize]
    }
}

impl Timer {
    pub fn edge(&mut self, cycles: u64) -> bool {
        let Some(at) = self.next.filter(|&n| n <= cycles) else {
            return false;
        };
        let c = &self.channels[0];
        self.next = if matches!(c.mode, 0 | 4) {
            None
        } else {
            let period = self.divisor * u64::from(c.reload);
            Some(cycles + period - (cycles - at) % period)
        };
        true
    }

    pub fn access(&mut self, port: u16, out: Option<u8>, cycles: u64) -> Result<u8, Stop> {
        let now = cycles / self.divisor;
        match (port, out) {
            (0x43, Some(control)) => {
                let index = (control >> 6) as usize;
                let channel = self.channels.get_mut(index).ok_or(Stop::Unsupported)?;
                channel.program(control, now)?;
                if index == 0 && control & 0x30 != 0 {
                    self.next = None;
                }
            }
            (0x40..=0x42, data) => {
                let channel = &mut self.channels[(port - 0x40) as usize];
                if let Some(byte) = data {
                    channel.load(byte, now)?;
                    if port == 0x40 && channel.pending.is_none() {
                        // Mode 4 pulses low at terminal count. IRQ0
                        // observes the rising edge one PIT cycle later.
                        let delay = u64::from(channel.reload) + u64::from(channel.mode == 4);
                        self.next = Some((now + delay) * self.divisor);
                    }
                } else {
                    return Ok(channel.read(now));
                }
            }
            (0x61, Some(byte)) => {
                if byte & 1 != 0 && self.speaker & 1 == 0 {
                    self.channels[2].start = now;
                }
                self.speaker = byte & 15;
            }
            (0x61, None) => {
                let output = self.channels[2].sample(now).1;
                return Ok(self.speaker | (u8::from(output) << 5) | (((now / 18) & 1) as u8) << 4);
            }
            _ => return Err(Stop::Unsupported),
        }
        Ok(0)
    }
}
