//! Physical x87 slots also back MMX. Keep extended significands throughout
//! FPREM. Refuse inputs that need an unimplemented floating exception.
use crate::{execution::runtime::{Engine, Stop}, cpu::decode::System};

fn parts(bytes: [u8; 10]) -> Result<(u16, u16, u64), Stop> {
    let header = u16::from_le_bytes([bytes[8], bytes[9]]);
    let exp = header & 0x7fff;
    let fraction = u64::from_le_bytes(bytes[..8].try_into().unwrap());
    if exp == 0x7fff || (exp == 0 && fraction != 0) || (exp != 0 && fraction >> 63 == 0) {
        return Err(Stop::Unsupported);
    }
    Ok((header & 0x8000, exp, fraction))
}

fn extended(sign: u16, exponent: u16, fraction: u64) -> [u8; 10] {
    let mut out = [0; 10];
    out[..8].copy_from_slice(&fraction.to_le_bytes());
    out[8..].copy_from_slice(&(sign | exponent).to_le_bytes());
    out
}

fn widen(bits: u64) -> Result<[u8; 10], Stop> {
    let sign = (bits >> 48) as u16 & 0x8000;
    let exp = (bits >> 52) as u16 & 2047;
    let mantissa = bits << 12;
    match exp {
        0 if mantissa == 0 => Ok(extended(sign, 0, 0)),
        0 | 2047 => Err(Stop::Unsupported),
        _ => Ok(extended(sign, exp + 15360, (1 << 63) | (mantissa >> 1))),
    }
}

fn exact_double(bytes: [u8; 10]) -> Result<u64, Stop> {
    let (sign, exp, fraction) = parts(bytes)?;
    let bit = u64::from(sign) << 48;
    if exp == 0 { return Ok(bit); }
    if !(15361..=17406).contains(&exp) || fraction & 2047 != 0 {
        return Err(Stop::Unsupported);
    }
    Ok(bit | (u64::from(exp - 15360) << 52) | ((fraction << 1) >> 12))
}

fn remainder(a: [u8; 10], b: [u8; 10]) -> Result<([u8; 10], u16), Stop> {
    let (sign, ea, x) = parts(a)?;
    let (_, eb, y) = parts(b)?;
    if y == 0 { return Err(Stop::Unsupported); }
    if ea < eb { return Ok((a, 0)); }
    let gap = ea - eb;
    // Large differences do a partial reduction and set C2 for another turn.
    let shift = gap.min(63);
    let dividend = u128::from(x) << shift;
    let rem = (dividend % u128::from(y)) as u64;
    let flags = if gap >= 64 { 0x400 } else {
        let q = (dividend / u128::from(y)) as u16;
        ((q & 4) << 6) | ((q & 2) << 13) | ((q & 1) << 9)
    };
    if rem == 0 { return Ok((extended(sign, 0, 0), flags)); }
    let n = rem.leading_zeros() as u16;
    if ea <= shift + n { return Err(Stop::Unsupported); }
    Ok((extended(sign, ea - shift - n, rem << n), flags))
}

impl Engine {
    pub(super) fn step_x87(&mut self, op: System, next: u64) -> Result<(), Stop> {
        use System::*;
        self.environment.check_mmx()?;
        let mut status = self.board_mut()?.x87.1;
        let mut top = usize::from((status >> 11) & 7);
        let st = |i: usize| if self.cpu.fp_tags & (1 << i) != 0 {
            Ok(self.cpu.fp[i])
        } else { Err(Stop::Unsupported) };
        match op {
            FnStatus => {
                self.cpu.registers[0] = (self.cpu.registers[0] & !65535) | u64::from(status);
                return Ok(());
            }
            _ if status & 128 != 0 => return Err(Stop::Unsupported),
            Fld(a) => {
                let bits = self.read_memory(self.address(a, next), 8).map_err(Stop::Fault)?;
                top = (top + 7) & 7;
                if self.cpu.fp_tags & (1 << top) != 0 { return Err(Stop::Unsupported); }
                self.cpu.fp[top] = widen(bits)?;
                self.cpu.fp_tags |= 1 << top;
                status &= !0x200;
            }
            Fprem => {
                let (value, flags) = remainder(st(top)?, st((top + 1) & 7)?)?;
                self.cpu.fp[top] = value;
                status = (status & !0x4700) | flags;
            }
            Fstp(_) | FstpReg(_) => {
                let value = st(top)?;
                if let Fstp(a) = op {
                    self.memory.write(self.address(a, next), 8, exact_double(value)?, &mut self.index)
                        .map_err(Stop::Fault)?;
                } else if let FstpReg(i) = op {
                    let dst = (top + usize::from(i)) & 7;
                    self.cpu.fp[dst] = value;
                    self.cpu.fp_tags |= 1 << dst;
                }
                self.cpu.fp_tags &= !(1 << top);
                top = (top + 1) & 7;
                status &= !0x200;
            }
            _ => unreachable!(),
        }
        self.board_mut()?.x87.1 = (status & !0x3800) | ((top as u16) << 11);
        Ok(())
    }
}
