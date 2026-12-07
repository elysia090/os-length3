//! A worker's independent Zstandard ranges, after their stored bytes passed
//! the digest table. No execution choice is made on decompression failure.
use crate::read::bad;
use std::io;

#[cfg(not(ricebox_indexed_zstd))]
mod portable {
    use super::*;
    use crate::read::Frames;
    use std::io::Read;

    pub(super) struct Decoder { output: Vec<u8> }

    impl Decoder {
        pub(super) fn new() -> io::Result<Self> { Ok(Self { output: Vec::new() }) }

        pub(super) fn range(&mut self, stored: &[u8], size: u64) -> io::Result<&[u8]> {
            // The reference streaming decoder preserves the admitted archive
            // semantics in builds not linked to the native package codec.
            self.output = Vec::new();
            self.output.try_reserve_exact(size as usize + 1).map_err(io::Error::other)?;
            Frames::buffered(stored)?.take(size + 1).read_to_end(&mut self.output)?;
            if self.output.len() as u64 != size { return Err(bad("wrong decompressed range size")); }
            Ok(&self.output)
        }
    }
}

#[cfg(ricebox_indexed_zstd)]
#[allow(unsafe_code)]
mod linked {
    use super::*;
    use std::{ffi::{c_uint, c_void}, ptr::NonNull};

    // Stable C ABI of the exact musl Zstandard archive pinned at packaging.
    #[link(name = "zstd", kind = "static")]
    extern "C" {
        fn ZSTD_createDCtx() -> *mut c_void;
        fn ZSTD_freeDCtx(context: *mut c_void) -> usize;
        fn ZSTD_decompressDCtx(context: *mut c_void, out: *mut u8, cap: usize, src: *const u8, len: usize) -> usize;
        fn ZSTD_isError(code: usize) -> c_uint;
        fn ZSTD_versionNumber() -> c_uint;
    }

    pub(super) struct Decoder { context: NonNull<c_void>, output: Vec<u8> }

    impl Decoder {
        pub(super) fn new() -> io::Result<Self> {
            // SAFETY: these functions take no arguments.
            let (version, context) = unsafe { (ZSTD_versionNumber(), ZSTD_createDCtx()) };
            let context = NonNull::new(context).ok_or_else(|| io::Error::other("cannot allocate Zstandard context"))?;
            let decoder = Self { context, output: Vec::new() };
            if version != 10507 { return Err(bad("unexpected packaged Zstandard version")); }
            Ok(decoder)
        }

        pub(super) fn range(&mut self, stored: &[u8], size: u64) -> io::Result<&[u8]> {
            let cap = usize::try_from(size).map_err(bad)?;
            self.output.clear();
            self.output.try_reserve_exact(cap.max(1)).map_err(io::Error::other)?;
            // SAFETY: both slices/storage are live and nonoverlapping. The
            // context is owned by this worker. The stable one-shot C API
            // consumes complete frames and writes no more than cap bytes.
            let (written, failed) = unsafe {
                let n = ZSTD_decompressDCtx(self.context.as_ptr(), self.output.as_mut_ptr(), cap, stored.as_ptr(), stored.len());
                (n, ZSTD_isError(n) != 0)
            };
            if failed || written != cap { return Err(bad("invalid Zstandard frame or decompressed size")); }
            // SAFETY: success initialized exactly cap bytes of reserved storage.
            unsafe { self.output.set_len(written); }
            Ok(&self.output)
        }
    }

    impl Drop for Decoder {
        fn drop(&mut self) {
            // SAFETY: this decoder owns the context and releases it once.
            unsafe { ZSTD_freeDCtx(self.context.as_ptr()); }
        }
    }
}

#[cfg(ricebox_indexed_zstd)]
use linked as backend;
#[cfg(not(ricebox_indexed_zstd))]
use portable as backend;

pub(super) struct Decoder(backend::Decoder);
impl Decoder {
    pub(super) fn new() -> io::Result<Self> { Ok(Self(backend::Decoder::new()?)) }
    pub(super) fn range(&mut self, stored: &[u8], size: u64) -> io::Result<&[u8]> { self.0.range(stored, size) }
}

#[cfg(test)]
mod tests {
    use super::Decoder;

    // A valid single-segment Zstandard frame with one last raw block.
    fn raw(data: &[u8]) -> Vec<u8> {
        assert!(data.len() < 32);
        let mut v = vec![0x28, 0xb5, 0x2f, 0xfd, 0x20, data.len() as u8, (data.len() as u8) * 8 + 1, 0, 0];
        v.extend_from_slice(data);
        v
    }

    #[test]
    fn independent_and_concatenated_ranges() {
        let mut d = Decoder::new().unwrap();
        assert_eq!(d.range(&raw(b"large enough"), 12).unwrap(), b"large enough");
        assert_eq!(d.range(&raw(b"q"), 1).unwrap(), b"q");
        let pair = [raw(b"mica"), raw(b"-ion")].concat();
        assert_eq!(d.range(&pair, 8).unwrap(), b"mica-ion");
        assert_eq!(d.range(&raw(b""), 0).unwrap(), b"");
    }

    #[test]
    fn exact_size_and_whole_input_or_nothing() {
        let mut d = Decoder::new().unwrap();
        let v = raw(b"mica");
        assert!(d.range(&v, 3).is_err());
        assert!(d.range(&v, 5).is_err());
        assert!(d.range(&v[..v.len()-1], 4).is_err());
        assert!(d.range(&[v.clone(), vec![13]].concat(), 4).is_err());
        assert!(d.range(&[v, raw(b"x")].concat(), 4).is_err());
        assert_eq!(d.range(&raw(b"ok"), 2).unwrap(), b"ok");
    }

    #[cfg(ricebox_indexed_zstd)]
    #[test]
    fn native_zstd_format_and_checksum() {
        let mut d = Decoder::new().unwrap();
        let v = raw(b"mica");
        // Legal skippable frame preceding a full data frame. The linked
        // standard decoder does not require a single frame or encoded size.
        let skipped = vec![0x50, 0x2a, 0x4d, 0x18, 2, 0, 0, 0, 0xff, 0x00];
        assert_eq!(d.range(&[skipped, v.clone()].concat(), 4).unwrap(), b"mica");
        let mut no_size = v.clone();
        no_size[4] = 0; // multi-segment, no Frame_Content_Size field
        no_size[5] = 0; // Window_Descriptor in place of encoded size
        assert_eq!(d.range(&no_size, 4).unwrap(), b"mica");
        let mut bad_checksum = v;
        bad_checksum[4] |= 0x04;
        bad_checksum.extend_from_slice(&[0, 0, 0, 0]);
        assert!(d.range(&bad_checksum, 4).is_err());
    }
}
