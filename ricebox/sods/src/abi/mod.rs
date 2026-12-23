//! Synchronous Wasm boundary. The embedding transports bytes; it does not decode,
//! execute instructions, implement syscalls or decide instruction retirement.
use crate::execution::runtime::{Engine, Stop};
use std::cell::RefCell;
mod mapped;
mod machine;
mod program;
mod userspace;
mod transport;
#[cfg(feature = "acknowledged-output")]
pub(crate) mod output_receipt;
use transport::Transport;
#[derive(Default)]
struct Context {
    input: Vec<u8>,
    owner: u64,
    engine: Option<Engine>,
    stop: Option<Stop>,
}
thread_local! {static CONTEXT:RefCell<Context>=RefCell::new(Context::default());}
#[unsafe(no_mangle)]
pub extern "C" fn sods_input(length: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        if length > 128 * 1024 * 1024 {
            return 0;
        }
        c.input = vec![0; length as usize];
        c.input.as_mut_ptr() as u32
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_load() -> u32 {
    load_at(None)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_load_at(bias: u64, explicit: u32) -> u32 {
    if explicit > 1 {
        return 0;
    }
    load_at((explicit == 1).then_some(bias))
}
fn load_at(bias: Option<u64>) -> u32 {
    if program::active() || acknowledged_locked() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        let Some(owner) = c.owner.checked_add(1) else {
            return 0;
        };
        c.owner = owner;
        c.engine = None;
        c.stop = None;
        match Engine::load_at(std::mem::take(&mut c.input), bias) {
            Ok(e) => {
                c.engine = Some(e);
                1
            }
            Err(_) => 0,
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_run(budget: u32) -> u32 {
    run(budget, false, None)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_run_cooperative(budget: u32) -> u32 {
    run(budget, true, None)
}
/// SDK-only synchronous snapshot receiver, scoped to this run and its live
/// Memory. Legacy raw entry points never opt in, including raw run/resume.
#[unsafe(no_mangle)]
pub extern "C" fn sods_run_snapshot(budget: u32, cooperative: u32, slot: u32) -> u32 {
    if cooperative > 1 || slot == 0 {
        return 7;
    }
    // The SDK installs this exact type in the current root's own table.
    let sink: extern "C" fn(u32, u32, u32) -> i32 = unsafe { std::mem::transmute(slot as usize) };
    run(budget, cooperative != 0, Some(sink))
}
fn run(
    budget: u32, cooperative: bool, snapshot: Option<extern "C" fn(u32, u32, u32) -> i32>,
) -> u32 {
    if program::active() {
        return 7;
    }
    CONTEXT.with_borrow_mut(|c| {
        let Some(e) = &mut c.engine else { return 7 };
        if cooperative && budget != 0 && e.work.units == 0 {
            e.select_root();
        }
        let stop = e.enter_guest(budget, &mut Transport::new(cooperative, snapshot)).err().unwrap_or(Stop::Budget);
        let code = match stop {
            Stop::Budget => 0,
            Stop::Halt => 13,
            Stop::Syscall => 10,
            Stop::Exit(_) => 1,
            Stop::Fault(_) => 2,
            Stop::Unsupported | Stop::InvalidOpcode => 3,
            Stop::CutRefused(_) => 12,
            Stop::TooLong => 4,
            Stop::Capacity => 5,
            Stop::Catalog => 11,
            Stop::GeneralProtection => 8,
            Stop::DivideError => 9,
            Stop::PreparationRequested { .. } => 6,
        };
        c.stop = Some(stop);
        code
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_exit() -> u32 {
    CONTEXT.with_borrow(|c| {
        if let Some(Stop::Exit(code)) = c.stop {
            code as u32
        } else {
            u32::MAX
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_pc() -> u64 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().map(|e| e.cpu.pc).unwrap_or(0))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_register(index: u32) -> u64 {
    CONTEXT.with_borrow(|c| {
        c.engine
            .as_ref()
            .and_then(|e| e.cpu.registers.get(index as usize))
            .copied()
            .unwrap_or(0)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_flags() -> u64 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().map(|e| e.cpu.flags).unwrap_or(0))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_work(index: u32) -> u64 {
    CONTEXT.with_borrow(|c| {
        c.engine
            .as_ref()
            .map(|e| match index {
                0 => e.work.retired,
                1 => e.work.fetched,
                2 => e.work.decoded,
                3 => e.work.rule_hits,
                4 => e.work.placement_hits,
                5 => e.work.promoted,
                6 => e.index.work().invalidated,
                7 => e.index.work().evictions,
                8 => e.work.tier1_entries,
                9 => e.work.tier1_retired,
                10 => e.work.units,
                11 => e.region_work().admitted,
                12 => e.region_work().splits,
                13 => e.region_work().split_nodes,
                14 => e.region_work().edge_updates,
                15 => e.region_work().build_nodes,
                16 => e.region_work().build_edges,
                17 => e.region_work().plans,
                18 => e.region_work().emitted_nodes,
                19 => e.region_work().handoffs,
                20 => e.code_work().builds,
                21 => e.code_work().bytes,
                22 => e.code_work().bindings,
                23 => e.code_work().dependency_checks,
                24 => e.code_work().emitted,
                25 => e.code_work().requests,
                26 => e.learning_rejected(),
                27 => e.work.unique_starts,
                28..=33 => e.entry_code.as_ref().map_or(0,|s| u64::from(s.metrics[index as usize - 28])),
                34 => e.entry_code.as_ref().map_or(0,|s| s.calls),
                35 => e.entry_code.as_ref().map_or(0,|s| s.retired),
                40..=44 => e.linked_work((index - 40) as usize),

                46 => e.prepared_decodes(),
                47 => e.entry_code.as_ref().map_or(0, |s| s.checked_calls),
                48 => e.entry_code.as_ref().map_or(0, |s| s.checked_retired),
                49 => e.entry_code.as_ref().map_or(0, |s| s.checked_exits),
                50 => e.entry_code.as_ref().map_or(0, |s| s.other_span_retired),
                _ => 0,
            })
            .unwrap_or(0)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_next_grant() -> u32 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().map_or(0, Engine::next_grant))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_cut_refusal() -> u32 {
    CONTEXT.with_borrow(|c| match c.stop {
        Some(Stop::CutRefused(reason)) => reason as u32,
        _ => 0,
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_fault_address() -> u64 {
    CONTEXT.with_borrow(|c| {
        if let Some(Stop::Fault(f)) = c.stop {
            f.address
        } else {
            0
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_loop_pointer() -> u32 {
    CONTEXT.with_borrow(|c| {
        c.engine
            .as_ref()
            .map(|e| e.pending_bytes().as_ptr() as u32)
            .unwrap_or(0)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_loop_length() -> u32 {
    CONTEXT.with_borrow(|c| {
        c.engine
            .as_ref()
            .map(|e| e.pending_bytes().len() as u32)
            .unwrap_or(0)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_bind(request: u64, slot: u32) -> u32 {
    bind(request, slot, false)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_bind_cursor(request: u64, slot: u32) -> u32 {
    bind(request, slot, true)
}
fn bind(request: u64, slot: u32, cursor: bool) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        u32::from(c.engine.as_mut().is_some_and(|e| e.bind(request, slot, cursor)))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_start() -> u32 {
    if program::active() || acknowledged_locked() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        fn read32(bytes: &[u8], at: &mut usize) -> Option<u32> {
            let end = at.checked_add(4)?;
            let b = bytes.get(*at..end)?;
            *at = end;
            Some(u32::from_le_bytes(b.try_into().ok()?))
        }
        let input = std::mem::take(&mut c.input);
        let mut at = 0;
        let Some(argc) = read32(&input, &mut at) else {
            return 0;
        };
        let Some(envc) = read32(&input, &mut at) else {
            return 0;
        };
        if argc == 0 || argc as u64 + envc as u64 > 4096 {
            return 0;
        }
        let mut strings = Vec::with_capacity((argc + envc) as usize);
        for _ in 0..argc + envc {
            let Some(n) = read32(&input, &mut at) else {
                return 0;
            };
            let Some(end) = at.checked_add(n as usize) else {
                return 0;
            };
            let Some(bytes) = input.get(at..end) else {
                return 0;
            };
            strings.push(bytes);
            at = end;
        }
        let Some(random) = input
            .get(at..at + 16)
            .and_then(|b| <[u8; 16]>::try_from(b).ok())
        else {
            return 0;
        };
        if at + 16 != input.len() {
            return 0;
        }
        let Some(e) = &mut c.engine else { return 0 };
        u32::from(
            e.start_slices(argc as usize, &strings, random)
                .is_ok(),
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_loop_request() -> u64 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().map(|e| e.pending_request()).unwrap_or(0))
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_grant() -> i64 {
    CONTEXT.with_borrow_mut(|c| {
        let b = std::mem::take(&mut c.input);
        if b.len() < 12 {
            return -22;
        }
        let mode = u32::from_le_bytes(b[0..4].try_into().unwrap());
        let n = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        let size = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
        if n > 4095 || 12usize.checked_add(n).and_then(|v| v.checked_add(size)) != Some(b.len()) {
            return -22;
        }
        let Some(e) = &mut c.engine else {
            return -22;
        };
        e.grant(&b[12..12 + n], mode, b[12 + n..].to_vec())
            .map_or_else(|e| e, |()| 0)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_released_slot() -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        c.engine
            .as_mut()
            .and_then(|e| e.released_slot())
            .unwrap_or(u32::MAX)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_entry_generation(pc: u64) -> u64 {
    CONTEXT.with_borrow(|c| {
        c.engine
            .as_ref()
            .and_then(|e| e.entry_version(pc))
            .map(|v| v.0)
            .unwrap_or(0)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_entry_artifact(pc: u64) -> u64 {
    CONTEXT.with_borrow(|c| {
        c.engine
            .as_ref()
            .and_then(|e| e.entry_version(pc))
            .map(|v| v.1)
            .unwrap_or(0)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_discard() {
    if acknowledged_locked() || !program::discarding() {
        return;
    }
    CONTEXT.with_borrow_mut(|c| {
        c.input.clear();
        c.engine = None;
        c.stop = None;
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_linked_meter() -> u32 {
    CONTEXT.with_borrow_mut(|c| u32::from(c.engine.as_mut().is_some_and(Engine::track_linked_work)))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_linked_entries() -> u32 {
    CONTEXT.with_borrow_mut(|c| u32::from(c.engine.as_mut().is_some_and(Engine::linked_entries)))
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_compile_entries() -> u32 {
    CONTEXT.with_borrow_mut(|c| u32::from(c.engine.as_mut().is_some_and(Engine::compile_entries)))
}

/// Private transport for same-Image, same-engine generated preparation only.
#[unsafe(no_mangle)]
pub extern "C" fn sods_learning_export(plan: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let Some(e) = &mut c.engine else {
            return 0;
        };
        c.input = if plan == 0 {
            // Content observations use the address catalog, never a second per-owner journal.
            Vec::new()
        } else if plan == 1 {
            e.export_plan()
        } else {
            return 0;
        };
        c.input.len() as u32
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_learning_import(artifact: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let bytes = std::mem::take(&mut c.input);
        u32::from(
            c.engine
                .as_mut()
                .is_some_and(|e| e.import_learning(artifact, &bytes)),
        )
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_loop_artifact() -> u32 {
    CONTEXT.with_borrow(|c| c.engine.as_ref().map(|e| e.pending_artifact()).unwrap_or(0))
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_learning_restore() -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let bytes = std::mem::take(&mut c.input);
        u32::from(c.engine.as_mut().is_some_and(|e| e.import_bundle(&bytes)))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_learning_enable(consume: u32) -> u32 {
    if consume > 1 {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        u32::from(
            c.engine
                .as_mut()
                .is_some_and(|e| e.observe_learning(consume == 1)),
        )
    })
}

/// A private Direct owner has no catalog readers. Keep native recipe
/// retention without publishing per-address rules to an unread directory.
#[unsafe(no_mangle)]
pub extern "C" fn sods_private_recipe_retention() -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        u32::from(c.engine.as_mut().is_some_and(Engine::retain_private_recipes))
    })
}

/// Optional preparation extension, independent of ordinary rules and plans.
/// No template can enter a root before the adapter opts this owner in.
#[unsafe(no_mangle)]
pub extern "C" fn sods_template_contract() -> u32 {
    crate::compiler::wasm::template::CONTRACT
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_enable_templates(contract: u32) -> u32 {
    if contract != crate::compiler::wasm::template::CONTRACT {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| u32::from(c.engine.as_mut().is_some_and(Engine::enable_templates)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_retain_preparation(request: u64, artifact: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        u32::from(
            c.engine
                .as_mut()
                .is_some_and(|e| e.retain_preparation(request, artifact)),
        )
    })
}

/// Pause an empty first cut without granting new reader or owner authority.
#[unsafe(no_mangle)]
pub extern "C" fn sods_catalog_pause_empty(image: u64, reader: u64) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        let scope = [image, reader, c.owner];
        u32::from(c.engine.as_mut().is_some_and(|e| e.catalog_pause_empty(scope)))
    })
}

/// The receiver obtains scope from its own Image connection, not from a reply.
#[unsafe(no_mangle)]
pub extern "C" fn sods_catalog_resume_consuming(image: u64, reader: u64) -> u32 {
    if program::active() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        let owner = c.owner;
        u32::from(c.engine.as_mut().is_some_and(|e| e.catalog_resume_consuming(image, reader, owner)))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_catalog_scope(image: u64, reader: u64) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        let incarnation = c.owner;
        u32::from(
            c.engine
                .as_mut()
                .is_some_and(|e| e.set_catalog_scope(image, reader, incarnation)),
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_catalog_request(field: u32) -> u64 {
    CONTEXT.with_borrow(|c| {
        c.engine
            .as_ref()
            .and_then(Engine::catalog_request)
            .map_or(0, |r| match field {
                0 => r.token,
                1 => r.kind as u64,
                2 => r.id as u64,
                3 => r.offset as u64,
                _ => 0,
            })
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_catalog_commit(owner: u64, token: u64, total: u32) -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        if owner != c.owner
            || c.input.len() > crate::catalog::TRANSFER
            || !program::commit_allowed(c, owner, token)
            || c.engine
                .as_ref()
                .and_then(Engine::catalog_request)
                .is_none_or(|r| r.token != token)
        {
            return 0;
        }
        let bytes = std::mem::take(&mut c.input);
        u32::from(
            c.engine
                .as_mut()
                .is_some_and(|e| e.catalog_import(token, total as usize, bytes)),
        )
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_catalog_invalidate(bucket: u32, slot: u32) {
    if slot > 255 {
        return;
    }
    CONTEXT.with_borrow_mut(|c| {
        if let Some(e) = c.engine.as_mut() {
            e.catalog_invalidate(bucket, slot as u8)
        }
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_catalog_entry() -> u64 {
    CONTEXT.with_borrow(|c| {
        c.engine
            .as_ref()
            .and_then(Engine::catalog_plan_entry)
            .map_or(u64::MAX, u64::from)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_catalog_export() -> u32 {
    CONTEXT.with_borrow_mut(|c| {
        c.input = c
            .engine
            .as_mut()
            .map_or_else(Vec::new, Engine::catalog_export);
        c.input.len() as u32
    })
}

#[cfg(feature = "acknowledged-output")]
mod acknowledged;
#[cfg(feature = "acknowledged-output")]
use acknowledged::engine_has_output as acknowledged_locked;
#[cfg(not(feature = "acknowledged-output"))]
#[inline(always)]
fn acknowledged_locked() -> bool {
    false
}
