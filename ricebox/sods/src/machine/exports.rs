//! Compatibility entrance for the existing physical-machine loader. No imports:
//! a fresh Wasm instance owns the guest's CPU and RAM. The default has no IRQ source.
use super::*;
use std::{cell::RefCell, num::NonZeroU32};
// The loader requests seed spans only before boot. This protocol refuses new
// spans afterwards; it does not revoke views held by a trusted raw-memory host.
#[derive(Default)]
enum Instance {
    #[default]
    Empty,
    Seeding(Vec<u8>),
    Booted(Machine),
}
// Binding selects the dispatch table once, independently of the RAM/CPU
// lifecycle. No instruction may run until both the table and the CPU exist.
#[derive(Default)]
struct HostState {
    physical: Instance,
    table_base: Option<NonZeroU32>,
}
thread_local! { static INSTANCE: RefCell<HostState> = const { RefCell::new(HostState { physical: Instance::Empty, table_base: None }) }; }
fn with<T: Default>(f: impl FnOnce(&Machine) -> T) -> T {
    INSTANCE.with_borrow(|state| match &state.physical {
        Instance::Booted(machine) => f(machine),
        _ => T::default(),
    })
}
fn edit<T: Default>(f: impl FnOnce(&mut Machine) -> T) -> T {
    INSTANCE.with_borrow_mut(|state| match &mut state.physical {
        Instance::Booted(machine) => f(machine),
        _ => T::default(),
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn initPhysical(frames: u32, bits: u32) -> u32 {
    if !(1..=262144).contains(&frames) || !(36..=52).contains(&bits) {
        return 0;
    }
    INSTANCE.with_borrow_mut(|state| {
        if !matches!(state.physical, Instance::Empty) {
            return 0;
        }
        let n = frames as usize * PAGE;
        let mut ram = Vec::new();
        if ram.try_reserve_exact(n).is_err() {
            return 0;
        }
        ram.resize(n, 0);
        state.physical = Instance::Seeding(ram);
        1
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn seedRange(addr: u64, size: u32) -> u32 {
    INSTANCE.with_borrow_mut(|state| {
        let Instance::Seeding(ram) = &mut state.physical else {
            return 0;
        };
        usize::try_from(addr)
            .ok()
            .and_then(|start| {
                start
                    .checked_add(size as usize)
                    .and_then(|end| ram.get_mut(start..end))
            })
            .map_or(0, |s| s.as_mut_ptr() as u32)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn boot32(entry: u64, argument: u32) -> u32 {
    let Ok(ip) = u32::try_from(entry) else {
        return 0;
    };
    INSTANCE.with_borrow_mut(|state| {
        let Instance::Seeding(ram) = &mut state.physical else {
            return 0;
        };
        let ram = std::mem::take(ram);
        state.physical = Instance::Booted(Machine::new(ram, ip, argument));
        1
    })
}
/// Direct execution does not reserve or publish host-linked functions.
#[unsafe(no_mangle)]
pub extern "C" fn unitCapacity() -> u32 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn bindUnitTable(base: u32) -> u32 {
    let Some(first) = NonZeroU32::new(base) else {
        return 0;
    };
    if base.checked_add(unitCapacity()).is_none() {
        return 0;
    }
    INSTANCE.with_borrow_mut(|state| {
        if state.table_base.is_some() {
            return 0;
        }
        state.table_base = Some(first);
        1
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn requestWindow(v: u32) {
    edit(|m| {
        #[cfg(feature = "protected-irq-boundary")]
        if m.irq_boundary.is_some() {
            return;
        }
        m.request_window(v != 0);
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn dispatchUnits(n: u32) -> u32 {
    INSTANCE.with_borrow_mut(|state| {
        if state.table_base.is_none() {
            return 0;
        }
        match &mut state.physical {
            Instance::Booted(machine) => {
                #[cfg(feature = "protected-irq-boundary")]
                if machine.irq_boundary.is_some() {
                    return 0;
                }
                machine.run(n)
            }
            _ => 0,
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn cpuStatus() -> u32 {
    with(|m| m.stop as u32)
}
#[unsafe(no_mangle)]
pub extern "C" fn cpuVector() -> u32 {
    with(|m| m.vector)
}
#[unsafe(no_mangle)]
pub extern "C" fn cpuError() -> u32 {
    0 // UD2 has no error code.
}
#[unsafe(no_mangle)]
pub extern "C" fn readRip() -> u64 {
    with(|m| m.cpu.pc)
}
#[unsafe(no_mangle)]
pub extern "C" fn readFlags() -> u64 {
    with(|m| m.cpu.flags)
}
#[unsafe(no_mangle)]
pub extern "C" fn readGpr(i: u32) -> u64 {
    with(|m| m.cpu.registers.get(i as usize).copied().unwrap_or(0))
}
#[unsafe(no_mangle)]
pub extern "C" fn getPhysical8(addr: u64) -> i32 {
    INSTANCE.with_borrow(|state| {
        let ram = match &state.physical {
            Instance::Empty => return -5,
            Instance::Seeding(ram) => ram,
            Instance::Booted(machine) => &machine.ram,
        };
        usize::try_from(addr)
            .ok()
            .and_then(|i| ram.get(i))
            .map_or(-5, |x| i32::from(*x))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn instructionsRetired() -> u64 {
    with(|m| m.retired)
}
#[unsafe(no_mangle)]
pub extern "C" fn instructionsDecoded() -> u64 {
    with(|m| m.decoded)
}
#[unsafe(no_mangle)]
pub extern "C" fn dispatchCalls() -> u64 {
    with(|m| m.dispatches)
}
#[unsafe(no_mangle)]
pub extern "C" fn modeBits() -> u32 {
    32
}
#[unsafe(no_mangle)]
pub extern "C" fn controlValue(i: u32) -> u64 {
    with(|m| {
        if i == 0 {
            u64::from(m.protected.cr0)
        } else {
            0
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn segmentValue(segment: u32, field: u32) -> u64 {
    with(|m| {
        m.protected
            .segments
            .get(segment as usize)
            .map_or(0, |s| s.field(field))
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn tableValue(table: u32, field: u32) -> u64 {
    with(|m| {
        let t = if table == 0 {
            &m.protected.gdt
        } else {
            &m.protected.idt
        };
        if field == 0 {
            t.base
        } else {
            u64::from(t.limit)
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn taskValue(field: u32) -> u64 {
    with(|m| m.protected.task.field(field))
}
// No device or paging feature is enabled by the raw, flat CPU. Declining a
// requested machine profile must not silently start its clock in userspace.
#[unsafe(no_mangle)]
pub extern "C" fn enableLegacyClock() -> u32 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn enableUart() -> u32 {
    0
}
#[unsafe(no_mangle)]
pub extern "C" fn enablePageSource(_first: u32, _count: u32) -> u32 {
    0
}

// These public work counters are exactly zero because this direct backend has
// no compiler jobs, mapping walks, prepared-code cache, or string batching.
macro_rules! unused_work_counters {
    ($($name:ident),+ $(,)?) => {$(
        #[unsafe(no_mangle)]
        pub extern "C" fn $name() -> u64 { 0 }
    )+};
}
unused_work_counters!(
    unitsEmitted,
    unitLinks,
    unitHits,
    watchedPageWrites,
    stringGrants,
    stringBatches,
    codeWriteDrops,
    codeMapDrops,
    codeWatchEvictions,
    unitSlotEvictions,
    codeWriteChecks,
    codeMapRequests,
    invalidatedTlbEntries,
    walkCount,
);

// These exports belong only to the separately built supervisor profile.
#[cfg(feature = "protected-irq-boundary")]
mod boundary_exports {
    use super::*;
    fn bound<T: Default>(f: impl FnOnce(&mut Machine) -> T) -> T {
        INSTANCE.with_borrow_mut(|state| {
            if state.table_base.is_none() {
                return T::default();
            }
            match &mut state.physical {
                Instance::Booted(machine) => f(machine),
                _ => T::default(),
            }
        })
    }

    // The proof build cannot be mistaken for the distribution artifact.
    #[cfg(not(feature = "protected-irq-boundary-meter"))]
    #[unsafe(no_mangle)]
    pub extern "C" fn protectedSupervisorAbi() -> u32 {
        1
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryEnable(now: u64) -> u32 {
        bound(|m| m.enable_irq_boundary(now).into())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryLeave() -> u32 {
        bound(|m| m.leave_irq_boundary().into())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryArm(due: u64) -> u64 {
        bound(|m| m.arm_irq_boundary(due))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryPeriodic(first: u64, period: u64) -> u32 {
        bound(|m| m.arm_periodic_boundary(first, period).into())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryPeriodicEnd() -> u32 {
        bound(|m| m.disarm_periodic_boundary().into())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryDrive(units: u32) -> u32 {
        bound(|m| m.drive_irq_boundary(units, false) as u32)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryPoll() -> u32 {
        bound(|m| m.drive_irq_boundary(0, true) as u32)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryTake() -> u64 {
        bound(Machine::take_irq_boundary)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn irqBoundaryField(field: u32) -> u64 {
        with(|m| {
            m.irq_boundary.as_ref().map_or(0, |b| {
                if field == 5 {
                    m.shadow.into()
                } else {
                    b.field(field)
                }
            })
        })
    }
}
