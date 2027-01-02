//! MC146818 time-of-day registers. The board epoch is 2000-01-01
//! 00:00:00 UTC unless the host sets one. No wall clock reads, BCD and binary formats share a clock.
use crate::exec::Stop;

#[derive(Clone)]
pub(super) struct Rtc {
    index: u8,
    ram: [u8; 128],
    pub faster: u8,
    pub epoch: u64,
}

impl Default for Rtc {
    fn default() -> Self {
        let mut ram = [0; 128];
        ram[10] = 0x26;
        ram[11] = 2;
        ram[13] = 0x80;
        Self { index: 0, ram, faster: 0, epoch: 0 }
    }
}

impl Rtc {
    pub fn access(&mut self, port: u16, out: Option<u8>, cycles: u64) -> Result<u8, Stop> {
        if port == 0x70 {
            if let Some(v) = out {
                self.index = v;
            }
            return Ok(self.index);
        }
        let reg = (self.index & 0x7f) as usize;
        if let Some(v) = out {
            match reg {
                10 if v & 0x70 == 0x20 => self.ram[10] = v & 0x7f,
                11 if v & 0xfa == 2 => self.ram[11] = v,
                12 | 13 => {}
                1 | 3 | 5 | 14..=127 => self.ram[reg] = v,
                _ => return Err(Stop::Unsupported),
            }
            return Ok(0);
        }
        let hz = super::timer::HZ << self.faster;
        let seconds = self.epoch + cycles / hz;
        let days = seconds / 86400;
        let value = match reg {
            0 => seconds % 60,
            2 => seconds / 60 % 60,
            4 => seconds / 3600 % 24,
            6 => (days + 6) % 7 + 1,
            7..=9 | 0x32 => {
                let (year, month, day) = calendar(days);
                match reg {
                    7 => day,
                    8 => month,
                    9 => year % 100,
                    _ => year / 100,
                }
            }
            10 => return Ok(self.ram[10] | if cycles % hz >= hz - hz / 4096 { 128 } else { 0 }),
            _ => return Ok(self.ram[reg]),
        } as u8;
        Ok(if self.ram[11] & 4 != 0 { value } else { (value / 10) << 4 | value % 10 })
    }
}

fn calendar(days: u64) -> (u64, u64, u64) {
    let mut year = 2000 + 400 * (days / 146097);
    let mut rest = days % 146097;
    loop {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let n = if leap { 366 } else { 365 };
        if rest < n {
            let months = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
            for (i, len) in months.into_iter().enumerate() {
                if rest < len {
                    return (year, i as u64 + 1, rest + 1);
                }
                rest -= len;
            }
            unreachable!()
        }
        rest -= n;
        year += 1;
    }
}
