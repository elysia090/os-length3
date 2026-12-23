//! Memory owned outside the engine: the callbacks a host implements, and
//! the execution clock that expires translations it shares.
use super::*;

/// An owner may share its live counter. No copied value or pointer into a
/// borrowed page survives a call. Only the owner can advance the counter.
/// The second counter is the generation of the upper (kernel) half alone.
#[derive(Clone)]
pub struct ExecutionClock(pub(super) Rc<Cell<u64>>, Rc<Cell<u64>>);

impl ExecutionClock {
    pub(crate) fn new() -> Self { Self(Rc::new(Cell::new(4)), Rc::new(Cell::new(0))) }
    #[inline]
    pub(crate) fn get(&self) -> u64 { self.0.get() }
    #[inline]
    pub(crate) fn upper(&self) -> u64 { self.1.get() }
    // The low two bits identify privilege and one of two translation
    // roots. A watched write expires all four combinations at once.
    pub(crate) fn advance(&self) {
        self.advance_lower();
        self.1.set(self.1.get() + 1);
    }
    /// A new root whose upper half is unchanged keeps kernel proofs.
    pub(crate) fn advance_lower(&self) { self.0.set(self.get() + 4); }
    pub(crate) fn switch_root(&self) { self.0.set(self.get() ^ 2); }
    pub(crate) fn set_user(&self, user: bool) {
        self.0.set((self.get() & !1) | u64::from(user));
    }
}

/// An external address space owns data and execution grants. Callbacks transport
/// only requested bytes; permission probes have no materialization side effect.
pub trait ExternalMemory {
    /// Opt in only if the shared page store implements the entire word
    /// contract, including faults and store notifications.
    fn word_pages(&self) -> Option<WordPages> { None }
    /// Opt in only for ordinary memory. Complete a whole-element prefix
    /// under one exclusive borrow, or decline without any visible effect.
    /// Device callbacks and delegated mappings keep per-operand checks.
    fn transfer(&self, _request: Transfer) -> Option<Progress> { None }
    fn fetch(&self, address: u64) -> Result<(u8, ByteSource), Fault>;
    /// Commit the first byte and expose a nonempty contiguous prefix in
    /// the same frame. Only unobservable memory may supply further bytes.
    fn fetch_prefix(&self, address: u64, dst: &mut [u8]) -> Result<(ByteSource, usize), Fault> {
        let (byte, source) = self.fetch(address)?;
        dst[0] = byte;
        Ok((source, 1))
    }
    fn read(&self, address: u64, bytes: &mut [u8]) -> Result<(), Fault>;
    /// One scalar operand (up to eight bytes), including any observable
    /// reader call. RAM can consume it directly from its translated page.
    fn read_word(&self, address: u64, length: usize) -> Result<u64, Fault> {
        let mut bytes = [0; 8];
        self.read(address, &mut bytes[..length])?;
        Ok(u64::from_le_bytes(bytes))
    }
    fn write(&self, address: u64, bytes: &[u8]) -> Result<(), Fault>;
    fn write_word(&self, address: u64, length: usize, value: u64) -> Result<(), Fault> {
        self.write(address, &value.to_le_bytes()[..length])
    }
    fn permits(&self, address: u64, length: usize, access: u8) -> bool;
    fn check(&self, address: u64, length: usize, access: u8) -> Result<(), Fault> {
        if address.checked_add(length.saturating_sub(1) as u64).is_some() && self.permits(address, length, access) {
            Ok(())
        } else {
            Err(Fault { address, access, present: false })
        }
    }
    fn epoch(&self) -> u64;
    /// If supplied, this counter always equals epoch() for the lifetime of
    /// this owner. Other implementations retain their observable callback.
    fn execution_clock(&self) -> Option<ExecutionClock> { None }
    fn authorized(&self, address: u64, source: ByteSource) -> bool;
    /// A probe on a captured run must not consume the effects of a fetch.
    fn authorized_run(&self, address: u64, start: ByteSource, len: u16) -> bool {
        check_bytes(address, start, len, |a, s| self.authorized(a, s))
    }
    /// Reacquire a previously observed byte for actual instruction fetch.
    /// A paged owner may need to set accessed bits even if the same
    /// physical byte is visible again. Planning uses only authorized().
    fn refetch(&self, address: u64, source: ByteSource) -> bool {
        self.authorized(address, source)
    }
    /// Permission probes cover an aligned page, and a committed fetch
    /// establishes fetch effects throughout that page until epoch() changes.
    /// Both preserve the page offset. A probe never commits a fetch.
    /// Device hooks and nonuniform owners must decline.
    fn uniform_fetch_page(&self) -> bool { false }

    /// Consecutive physical offsets in one frame and one mapping. An owner
    /// may combine checks only when its permission and effects cover the run.
    fn refetch_run(&self, address: u64, start: ByteSource, len: u16) -> bool {
        check_bytes(address, start, len, |a, s| self.refetch(a, s))
    }
}
