//! One physical store and one set of committed translations. The owner
//! supplies the walk on a miss. A hit needs neither an indirect call nor
//! a pointer into a page that might outlive its borrow.
use super::{EXECUTE, ExecutionClock, Fault, PAGE, READ, WRITE, load_word, store_word};
use std::{cell::RefCell, rc::Rc};

#[repr(C)]
#[derive(Default)]
pub(crate) struct Page {
    pub(crate) data: Option<Box<[u8; PAGE]>>,
    // A byte of observed access classes per 8-byte page-table entry.
    // Allocated only on pages used for translation.
    pub(crate) table: Option<Box<[u8; PAGE / 8]>>,
    pub(crate) code: bool,
    pub(crate) version: u32,
}

// Cache only committed translations, including the full access class.
// Translations depend on data and instruction walks. Execution rights
// depend only on instruction walks and observed code bytes.
pub(crate) const SLOTS: usize = 64;
pub(crate) const SALT: usize = 13;
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Translation {
    epoch: u64,
    tag: u64,
    base: usize,
}

impl Translation {
    // A stride of SLOTS pages aliases in the primary table. Keep the
    // displaced entry under the next group of page-number bits.
    #[inline]
    fn alternate(tag: u64) -> usize {
        ((tag >> 12) as usize ^ (tag >> (12 + SLOTS.trailing_zeros())) as usize
            ^ (tag >> 32) as usize ^ tag as usize) & (SLOTS - 1)
    }
}

pub(crate) trait PageWalk {
    fn resolve(
        &self,
        pages: &mut [Page],
        clock: &ExecutionClock,
        va: u64,
        access: u8,
        commit: bool,
    ) -> Result<usize, Fault>;
}

#[repr(C)]
pub(crate) struct Paged<W: ?Sized> {
    epoch: u64,
    translations: [Translation; SLOTS],
    displaced: [Translation; SLOTS],
    pub(crate) pages: Vec<Page>,
    pub(crate) code_epoch: ExecutionClock,
    pub(crate) control: W,
}

/// An owner may expose its existing page store to word accesses. Only
/// the page walk is type-erased. Both handles borrow the same allocation.
#[derive(Clone)]
pub struct WordPages(pub(crate) Rc<RefCell<Paged<dyn PageWalk>>>);

// The generated lookup sees only committed translations and the current
// backing/watch state. The Rc, page directory and individual pages cannot
// move during a synchronous call. No pointer to page data crosses a helper.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
#[repr(C)]
pub(crate) struct WordView {
    cache: u32,
    pages: u32,
    clock: u32,
    expected: u64,
}

#[cfg(target_arch = "wasm32")]
impl WordPages {
    pub(super) fn view(&self, expected: u64) -> WordView {
        let space = self.0.borrow();
        WordView {
            cache: self.0.as_ptr() as *const () as u32,
            pages: space.pages.as_ptr() as u32,
            clock: space.code_epoch.0.as_ptr() as u32,
            expected,
        }
    }
}

#[cfg(target_arch = "wasm32")]
const _: () = {
    use core::mem::{offset_of, size_of};
    assert!(offset_of!(WordView, cache) == 0 && offset_of!(WordView, pages) == 4);
    assert!(offset_of!(WordView, clock) == 8 && offset_of!(WordView, expected) == 16);
    assert!(PAGE == 4096 && SLOTS.is_power_of_two());
    assert!(offset_of!(Paged<()>, epoch) == 0 && offset_of!(Paged<()>, translations) == 8);
    assert!(size_of::<Translation>() == 24 && offset_of!(Translation, epoch) == 0);
    assert!(offset_of!(Translation, tag) == 8 && offset_of!(Translation, base) == 16);
    assert!(size_of::<Page>() == 16 && offset_of!(Page, data) == 0);
    assert!(offset_of!(Page, table) == 4 && offset_of!(Page, code) == 8);
};

impl<W: PageWalk> Paged<W> {
    pub(crate) fn new(bytes: usize, control: W) -> Self {
        Self {
            pages: (0..bytes / PAGE).map(|_| Page::default()).collect(),
            translations: [Translation::default(); SLOTS],
            displaced: [Translation::default(); SLOTS],
            epoch: 1,
            code_epoch: ExecutionClock::new(),
            control,
        }
    }
}

impl<W: PageWalk + ?Sized> Paged<W> {
    pub fn invalidate(&mut self) {
        self.epoch += 1;
        self.code_epoch.advance();
    }

    pub fn byte(&self, at: u64) -> Option<u8> {
        let page = self.pages.get(usize::try_from(at / PAGE as u64).ok()?)?;
        Some(page.data.as_ref().map_or(0, |p| p[at as usize % PAGE]))
    }

    pub fn put(&mut self, mut at: usize, mut data: &[u8]) {
        while !data.is_empty() {
            let n = data.len().min(PAGE - at % PAGE);
            self.put_page(at, &data[..n]);
            at += n;
            data = &data[n..];
        }
    }

    /// One nonempty physical fragment. All stores consume the same watches,
    /// including scalar operands and the two halves of a split store.
    #[inline]
    fn put_page(&mut self, at: usize, data: &[u8]) {
        self.store(at, data.len(), |dst| dst.copy_from_slice(data));
    }

    #[inline]
    fn store(&mut self, at: usize, n: usize, put: impl FnOnce(&mut [u8])) {
        let page = &mut self.pages[at / PAGE];
        let offset = at % PAGE;
        let bytes = page.data.get_or_insert_with(|| Box::new([0; PAGE]));
        put(&mut bytes[offset..offset + n]);
        if !page.code && page.table.is_none() {
            return;
        }
        self.changed(at, n);
    }

    #[inline(never)]
    pub(crate) fn changed(&mut self, at: usize, n: usize) {
        let page = &mut self.pages[at / PAGE];
        let offset = at % PAGE;
        // A write consumes only the watches it overlaps. Reusing a
        // former table as a data buffer cannot invalidate every store.
        let mut touched = 0;
        if let Some(table) = &mut page.table {
            for entry in &mut table[offset / 8..=(offset + n - 1) / 8] {
                touched |= std::mem::take(entry);
            }
        }
        if touched != 0 {
            self.epoch += 1;
        }
        if page.code || touched & EXECUTE != 0 {
            self.code_epoch.advance();
        }
        if page.code {
            page.code = false;
            page.version = page.version.wrapping_add(1);
        }
    }

    #[inline]
    pub(crate) fn translate(&mut self, va: u64, access: u8, commit: bool) -> Result<usize, Fault> {
        let slot = ((va >> 12) as usize ^ (access as usize * SALT)) & (SLOTS - 1);
        // The low bits of a page base are free for the exact access class.
        let tag = (va & !(PAGE as u64 - 1)) | u64::from(access);
        let t = self.translations[slot];
        if t.epoch == self.epoch && t.tag == tag {
            return Ok(t.base | (va as usize & (PAGE - 1)));
        }
        self.refill(va, access, commit, tag, slot, t)
    }

    #[inline(never)]
    fn refill(
        &mut self, va: u64, access: u8, commit: bool, tag: u64, slot: usize, old: Translation,
    ) -> Result<usize, Fault> {
        let other = self.displaced[Translation::alternate(tag)];
        let at = if other.epoch == self.epoch && other.tag == tag {
            other.base | (va as usize & (PAGE - 1))
        } else {
            // Probing a permission never satisfies the first real access.
            // Publish only after the walk has installed accessed/dirty bits.
            let at = self.control.resolve(&mut self.pages, &self.code_epoch, va, access, commit)?;
            if !commit { return Ok(at); }
            at
        };
        if old.epoch == self.epoch {
            self.displaced[Translation::alternate(old.tag)] = old;
        }
        self.translations[slot] = Translation { epoch: self.epoch, tag, base: at & !(PAGE - 1) };
        Ok(at)
    }

    pub(crate) fn check(&mut self, mut va: u64, mut n: usize, access: u8) -> Result<(), Fault> {
        while n != 0 {
            self.translate(va, access, false)?;
            let next = n.min(PAGE - va as usize % PAGE);
            n -= next;
            if n != 0 {
                va = va.checked_add(next as u64).ok_or(Fault {
                    address: va,
                    access,
                    present: false,
                })?;
            }
        }
        Ok(())
    }

    #[inline]
    pub(super) fn read_word(&mut self, address: u64, length: usize) -> Result<u64, Fault> {
        let offset = address as usize % PAGE;
        if length > PAGE - offset {
            let mut bytes = [0; 8];
            self.read(address, &mut bytes[..length])?;
            return Ok(u64::from_le_bytes(bytes));
        }
        if length == 0 {
            return Ok(0);
        }
        let at = self.translate(address, READ, true)?;
        Ok(self.pages[at / PAGE]
            .data
            .as_ref()
            .map_or(0, |data| load_word(&data[offset..offset + length])))
    }
    #[inline(never)]
    pub(crate) fn read(&mut self, address: u64, bytes: &mut [u8]) -> Result<(), Fault> {
        let mut start = 0;
        while start < bytes.len() {
            let va = address.checked_add(start as u64).ok_or(Fault {
                address,
                access: READ,
                present: false,
            })?;
            let at = self.translate(va, READ, true)?;
            let pos = at % PAGE;
            let len = (PAGE - pos).min(bytes.len() - start);
            let out = &mut bytes[start..start + len];
            match &self.pages[at / PAGE].data {
                Some(data) => out.copy_from_slice(&data[pos..pos + len]),
                None => out.fill(0),
            }
            start += len;
        }
        Ok(())
    }
    #[inline]
    pub(super) fn write_word(&mut self, address: u64, length: usize, value: u64) -> Result<(), Fault> {
        if length > PAGE - address as usize % PAGE {
            return self.write(address, &value.to_le_bytes()[..length]);
        }
        if length != 0 {
            let at = self.translate(address, WRITE, true)?;
            self.store(at, length, |dst| store_word(dst, value));
        }
        Ok(())
    }
    #[inline(never)]
    pub(crate) fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), Fault> {
        // Resolve both ends before changing any guest byte, including
        // when the first store would itself change the next translation.
        if bytes.len() <= PAGE - address as usize % PAGE {
            if !bytes.is_empty() {
                let at = self.translate(address, WRITE, true)?;
                self.put_page(at, bytes);
            }
            return Ok(());
        }
        self.check(address, bytes.len(), WRITE)?;
        let mut ranges = Vec::new();
        let mut start = 0;
        while start < bytes.len() {
            let at = self.translate(address + start as u64, WRITE, true)?;
            let n = (PAGE - at % PAGE).min(bytes.len() - start);
            ranges.push((at, &bytes[start..start + n]));
            start += n;
        }
        for (at, data) in ranges {
            self.put_page(at, data);
        }
        Ok(())
    }
}
