//! Diagnostic protocol of the feature-only Wasm build, not a product API.
use super::{CONTEXT, program};
use crate::fusion::{MAX_CANDIDATES, MAX_EDGES};

fn paths(bytes: &[u8]) -> Option<Vec<Vec<u64>>> {
    let mut words = bytes.chunks_exact(8);
    if !words.remainder().is_empty() {
        return None;
    }
    let mut next = || Some(u64::from_le_bytes(words.next()?.try_into().ok()?));
    let count = next()?;
    if count > MAX_CANDIDATES as u64 {
        return None;
    }
    let mut paths = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let len = next()?;
        if !(2..=MAX_EDGES as u64 + 1).contains(&len) {
            return None;
        }
        paths.push((0..len).map(|_| next()).collect::<Option<Vec<_>>>()?);
    }
    next().is_none().then_some(paths)
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_fusion_install() -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        let Some(paths) = paths(&std::mem::take(&mut c.input)) else {
            return 0;
        };
        u32::from(
            c.engine
                .as_mut()
                .is_some_and(|e| e.install_observation(paths)),
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_fusion_snapshot() -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        let Some(words) = c.engine.as_ref().and_then(|e| e.observation_snapshot()) else {
            return 0;
        };
        c.input = words.into_iter().flat_map(u64::to_le_bytes).collect();
        c.input.len() as u32
    })
}

// Explicit opt-in to one candidate already completed by the selection policy.
// It only arms the next reached root; this API does not issue compilation.
#[cfg(feature = "fragment-fusion")]
#[unsafe(no_mangle)]
pub extern "C" fn sods_fusion_arm(candidate: u32) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        u32::from(
            c.engine
                .as_mut()
                .is_some_and(|e| e.arm_fusion(candidate as usize)),
        )
    })
}

#[cfg(feature = "fragment-fusion")]
#[unsafe(no_mangle)]
pub extern "C" fn sods_fusion_decline(request: u64) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        u32::from(c.engine.as_mut().is_some_and(|e| e.decline_fusion(request)))
    })
}
