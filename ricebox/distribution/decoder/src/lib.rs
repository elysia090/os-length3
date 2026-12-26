//! One zstd stream expanded inside this module's own memory. It has no imports:
//! the host copies the stored bytes in and the expanded bytes out.
use std::{alloc, io::Read};

fn layout(bytes: u32) -> alloc::Layout {
    alloc::Layout::from_size_align(bytes.max(1) as usize, 16).unwrap()
}

/// Room for `bytes` bytes, or 0 when there is none.
#[unsafe(no_mangle)]
pub extern "C" fn allocate(bytes: u32) -> *mut u8 {
    // SAFETY: the layout has a size.
    unsafe { alloc::alloc(layout(bytes)) }
}

/// # Safety
/// `at` came from `allocate` with the same size and is used no more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn release(at: *mut u8, bytes: u32) {
    // SAFETY: the caller's promise.
    unsafe { alloc::dealloc(at, layout(bytes)) }
}

/// 1 when `stored` expands to exactly `size` bytes at `out`.
///
/// # Safety
/// Both ranges came from `allocate` and do not overlap; `out` was written before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn decode(stored: *const u8, length: u32, out: *mut u8, size: u32) -> u32 {
    // SAFETY: the caller's promise.
    let (stored, out) = unsafe {
        out.write_bytes(0, size as usize);
        (std::slice::from_raw_parts(stored, length as usize), std::slice::from_raw_parts_mut(out, size as usize))
    };
    u32::from(expand(stored, out).is_some())
}

fn expand(stored: &[u8], out: &mut [u8]) -> Option<()> {
    let mut stream = ruzstd::decoding::StreamingDecoder::new(stored).ok()?;
    stream.read_exact(out).ok()?;
    (stream.read(&mut [0]).ok()? == 0).then_some(())
}

#[cfg(test)]
mod tests {
    use super::expand;

    // "hello\n" as one raw block.
    const HELLO: &[u8] = &[
        0x28, 0xb5, 0x2f, 0xfd, 0x20, 0x06, 0x31, 0x00, 0x00, b'h', b'e', b'l', b'l', b'o', b'\n',
    ];

    #[test]
    fn only_the_whole_stream_at_its_own_size_is_taken() {
        let mut out = [0; 6];
        assert_eq!((expand(HELLO, &mut out), &out), (Some(()), b"hello\n"));
        assert_eq!(expand(HELLO, &mut [0; 5]), None);
        assert_eq!(expand(HELLO, &mut [0; 7]), None);
        assert_eq!(expand(&HELLO[..12], &mut out), None);
        assert_eq!(expand(b"no stream", &mut out), None);
    }
}
