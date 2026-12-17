//! Bind candidate authorization to the actual immutable x86 byte snapshot.
use std::sync::Arc;

use crate::{compiler::x86::Image, model::Artifact};

use super::{CheckedPlan, VerificationError, verify};

#[derive(Clone, Debug)]
pub struct VerifiedImage {
    image: Arc<Image>,
    plan: CheckedPlan,
}

/// The candidate cannot supply an alternate normalized source or PC map.
pub fn verify_image(image: Image, candidate: &Artifact) -> Result<VerifiedImage, VerificationError> {
    let plan = verify(image.source(), candidate)?;
    Ok(VerifiedImage { image: Arc::new(image), plan })
}

impl VerifiedImage {
    pub fn image(&self) -> &Image {
        &self.image
    }

    pub(crate) fn execution_parts(&self) -> (Arc<Image>, CheckedPlan) {
        (Arc::clone(&self.image), self.plan.clone())
    }
}
