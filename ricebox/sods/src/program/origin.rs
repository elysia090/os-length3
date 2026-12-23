//! Evidence for attaching an independently instantiated root. The final
//! passive segment already contains the exact compact ELF and file namespace.
//! Copy a bounded piece only while the instance still owns its original,
//! unstarted process. The normal execution loop never queries this evidence.
use super::{Error, call, export, i32_const, signed, uint};

pub(crate) const WINDOW: u32 = 4096;
/// Bump for incompatible decoding, normalized input, compiled-region calls,
/// observation/plan encoding, or catalog/owner binding semantics.
#[cfg(target_arch = "wasm32")]
pub(crate) const CONTRACT: u32 = crate::catalog::preparation_records::PREPARATION_CONTRACT;

pub(super) struct Evidence {
    pub owner: u32,
    pub segment: u32,
    pub length: u32,
}
impl Evidence {
    pub fn globals(&self, out: &mut Vec<u8>, bias: Option<u64>) {
        out.extend_from_slice(&[0x7e, 1, 0x42, 0, 0x0b]); // private saved owner
        out.extend_from_slice(&[0x7e, 0, 0x42]);
        signed(bias.unwrap_or(0) as i64, out);
        out.push(0x0b);
        for n in [u32::from(bias.is_some()), self.length] {
            out.extend_from_slice(&[0x7f, 0]);
            i32_const(n, out);
            out.push(0x0b);
        }
    }
    pub fn exports(&self, out: &mut Vec<u8>, read: u32, release: u32) -> Result<(), Error> {
        export("sods_root_bias", 3, self.owner + 1, out)?;
        export("sods_root_explicit", 3, self.owner + 2, out)?;
        export("sods_root_size", 3, self.owner + 3, out)?;
        export("sods_root_read", 0, read, out)?;
        export("sods_root_release", 0, release, out)
    }
    pub fn capture(&self, out: &mut Vec<u8>, current_owner: u32) {
        call(current_owner, out);
        out.push(0x24);
        uint(self.owner, out);
    }
    pub fn read(&self, scratch: u32) -> Vec<u8> {
        // (offset: i32) -> scratch pointer or 0. Locals: destination and length.
        let mut b = vec![1, 2, 0x7f];
        b.extend_from_slice(&[0x20, 0]);
        i32_const(self.length, &mut b);
        b.extend_from_slice(&[0x4f, 0x04, 0x40, 0x41, 0, 0x0f, 0x0b]); // offset >= length
        b.push(0x23);
        uint(self.owner, &mut b);
        call(scratch, &mut b);
        b.extend_from_slice(&[0x22, 1, 0x45, 0x04, 0x40, 0x41, 0, 0x0f, 0x0b]);
        i32_const(self.length, &mut b);
        b.extend_from_slice(&[0x20, 0, 0x6b, 0x21, 2]); // remaining = length - offset
        b.extend_from_slice(&[0x20, 1, 0x20, 0, 0x20, 2]);
        i32_const(WINDOW, &mut b);
        b.extend_from_slice(&[0x20, 2]);
        i32_const(WINDOW, &mut b);
        b.extend_from_slice(&[0x49, 0x1b, 0xfc, 8]); // min(remaining, WINDOW), memory.init
        uint(self.segment, &mut b);
        uint(0, &mut b);
        b.extend_from_slice(&[0x20, 1, 0x0b]);
        b
    }
    pub fn release(&self) -> Vec<u8> {
        let mut b = vec![0, 0x42, 0, 0x24];
        uint(self.owner, &mut b);
        b.extend_from_slice(&[0xfc, 9]);
        uint(self.segment, &mut b);
        b.push(0x0b);
        b
    }
}
