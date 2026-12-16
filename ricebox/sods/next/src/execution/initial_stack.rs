//! Prepare the static Linux x86-64 startup image, without creating a process.
use std::{num::NonZeroU64, ops::Range};

use crate::compiler::elf::{Image, PAGE, USER_END};

use super::x86::State;

const ALIGN: u64 = 16;
const WORD: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct AuxInputs {
    pub uid: u32,
    pub euid: u32,
    pub gid: u32,
    pub egid: u32,
    pub secure: bool,
    pub clock_ticks: NonZeroU64,
    pub hwcap: u64,
    pub hwcap2: u64,
    pub random: [u8; 16],
}

pub struct Request<'a> {
    /// The caller reserves this entire page-aligned, non-executable stack range.
    pub stack: Range<u64>,
    pub argv: &'a [&'a [u8]],
    pub environment: &'a [&'a [u8]],
    /// AT_EXECFN comes from the process input, not from argv[0].
    pub executable_name: &'a [u8],
    pub aux: AuxInputs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StackError {
    Bounds,
    Overlap,
    NoProgramHeaders,
    NoArguments,
    EmbeddedNul,
    Capacity,
}

/// Produces only the exact initialized suffix. The guest memory owner is
/// responsible for materializing the complete writable stack reservation.
#[derive(Debug)]
pub struct InitialStack {
    reserved: Range<u64>,
    rsp: u64,
    rip: u64,
    bytes: Vec<u8>,
}

pub fn prepare(elf: &Image, request: Request<'_>) -> Result<InitialStack, StackError> {
    let Request { stack, argv, environment, executable_name, aux } = request;
    if stack.start < PAGE || stack.start >= stack.end || stack.end > USER_END
        || stack.start % PAGE != 0 || stack.end % PAGE != 0
    {
        return Err(StackError::Bounds);
    }
    // Both stack ends are page-aligned. A whole load page that intersects
    // this stack therefore also contains logical bytes of the load.
    if elf.loads().iter().any(|load| {
        stack.start < load.addresses.end && load.addresses.start < stack.end
    }) {
        return Err(StackError::Overlap);
    }
    let ph = elf.program_headers().ok_or(StackError::NoProgramHeaders)?;
    if argv.is_empty() {
        return Err(StackError::NoArguments);
    }
    let strings = || argv.iter().chain(environment).copied().chain(std::iter::once(executable_name));
    let mut text_size = aux.random.len();
    for text in strings() {
        if text.contains(&0) {
            return Err(StackError::EmbeddedNul);
        }
        text_size = text_size.checked_add(text.len()).and_then(|n| n.checked_add(1))
            .ok_or(StackError::Capacity)?;
    }
    let tail = stack.end.checked_sub(text_size as u64).ok_or(StackError::Capacity)?;
    let random = stack.end - aux.random.len() as u64;
    let execfn = random - executable_name.len() as u64 - 1;
    // Chosen static-process auxiliary ABI. No interpreter, virtual DSO,
    // credentials lookup or host CPU capabilities are inferred here.
    let pairs = [
        (3, ph.address),                      // AT_PHDR
        (4, u64::from(ph.entry_size)),         // AT_PHENT
        (5, u64::from(ph.count)),              // AT_PHNUM
        (6, PAGE),                            // AT_PAGESZ
        (7, 0),                               // AT_BASE: no interpreter
        (8, 0),                               // AT_FLAGS
        (9, elf.entry()),                     // AT_ENTRY
        (11, u64::from(aux.uid)),              // AT_UID
        (12, u64::from(aux.euid)),             // AT_EUID
        (13, u64::from(aux.gid)),              // AT_GID
        (14, u64::from(aux.egid)),             // AT_EGID
        (16, aux.hwcap),                       // AT_HWCAP
        (17, aux.clock_ticks.get()),           // AT_CLKTCK
        (23, u64::from(aux.secure)),           // AT_SECURE
        (25, random),                         // AT_RANDOM
        (26, aux.hwcap2),                      // AT_HWCAP2
        (31, execfn),                          // AT_EXECFN
        (0, 0),                               // AT_NULL
    ];
    let words = argv.len().checked_add(environment.len())
        .and_then(|n| n.checked_add(3 + 2 * pairs.len()))
        .and_then(|n| n.checked_mul(WORD)).ok_or(StackError::Capacity)?;
    let rsp = tail.checked_sub(words as u64).map(|p| p & !(ALIGN - 1))
        .filter(|&p| p >= stack.start).ok_or(StackError::Capacity)?;

    let length = usize::try_from(stack.end - rsp).map_err(|_| StackError::Capacity)?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| StackError::Capacity)?;
    bytes.resize(length, 0);
    let mut next_word = 0;
    let mut next_text = (tail - rsp) as usize;
    let mut put_word = |bytes: &mut [u8], value: u64| {
        bytes[next_word..next_word + WORD].copy_from_slice(&value.to_le_bytes());
        next_word += WORD;
    };
    put_word(&mut bytes, argv.len() as u64);
    for list in [argv, environment] {
        for text in list {
            put_word(&mut bytes, rsp + next_text as u64);
            bytes[next_text..next_text + text.len()].copy_from_slice(text);
            next_text += text.len() + 1;
        }
        put_word(&mut bytes, 0);
    }
    for (tag, value) in pairs {
        put_word(&mut bytes, tag);
        put_word(&mut bytes, value);
    }
    debug_assert_eq!(rsp + next_text as u64, execfn);
    bytes[next_text..next_text + executable_name.len()].copy_from_slice(executable_name);
    bytes[length - aux.random.len()..].copy_from_slice(&aux.random);
    Ok(InitialStack { reserved: stack, rsp, rip: elf.entry(), bytes })
}

impl InitialStack {
    pub fn reservation(&self) -> Range<u64> { self.reserved.clone() }
    pub fn rsp(&self) -> u64 { self.rsp }
    pub fn initialized_bytes(&self) -> &[u8] { &self.bytes }

    /// Deterministic static process profile. The absence of an external
    /// loader means no termination callback in RDX. This is not ptrace state.
    pub fn state(&self) -> State {
        let mut state = State { rip: self.rip, gpr: [0; 16], rflags: 0x202 };
        state.gpr[4] = self.rsp;
        state
    }
}
