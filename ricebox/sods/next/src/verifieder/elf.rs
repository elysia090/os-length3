//! Verify one finite declared entry scope from admitted ELF bytes.
use crate::{
    compiler::{elf::{Image, RangeError}, x86::DecodeError},
    model::Artifact,
};

use super::{VerificationError, x86::{VerifiedImage, verify_image}};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryError {
    Authority(RangeError),
    Translation(DecodeError),
    Candidate(VerificationError),
}

/// The byte count is part of a trusted scope declaration, not supplied by
/// the candidate. The actual ELF entry determines both bytes and guest PC.
pub fn verify_entry(
    image: &Image,
    length: usize,
    candidate: &Artifact,
) -> Result<VerifiedImage, EntryError> {
    let source = image.entry_code(length).map_err(EntryError::Authority)?
        .translate().map_err(EntryError::Translation)?;
    verify_image(source, candidate).map_err(EntryError::Candidate)
}
