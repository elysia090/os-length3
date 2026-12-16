//! Owned program-image construction and the standalone raw Wasm process entry.
use super::{CONTEXT, Transport};
use crate::{
    elf::Image,
    input::Program,
    program::Builder,
    runtime::{Engine, Stop},
    source,
    tier::entry::{Binding, Object},
};
use std::cell::{Cell, RefCell};

thread_local! {
    static BUILDER: RefCell<Option<Builder>> = const { RefCell::new(None) };
    static ORIGIN_BUFFER: RefCell<[u8; crate::program::origin::WINDOW as usize]> = const { RefCell::new([0; crate::program::origin::WINDOW as usize]) };
    static ENTRY: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static DIRECT_ENTRY: Cell<DirectEntry> = const { Cell::new(DirectEntry::Wire) };
    static ENTRY_WORK: Cell<[u32;7]> = const { Cell::new([0;7]) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static STRINGS: RefCell<Vec<u8>> = RefCell::new(vec![0]);
    static ADDRESSES: RefCell<crate::memory::AddressView> = RefCell::new(Default::default());
    static ADDRESS_HOOK: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    static PAUSED: Cell<Option<Flight>> = const { Cell::new(None) };
    static SERVICE_HOOK: Cell<Option<(u64, u32)>> = const { Cell::new(None) };
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static CALLBACK: Cell<Option<Flight>> = const { Cell::new(None) };
    static SOURCE: RefCell<Option<source::Reader>> = const { RefCell::new(None) };
    static SOURCE_WORK: RefCell<Option<[u64; 7]>> = const { RefCell::new(None) };
    static ADMISSION: RefCell<Option<[u64; 15]>> = const { RefCell::new(None) };
}
// The callback is an ordinary typed Wasm table entry. No Rust borrow, memory
// view, or instruction-local pointer crosses it. Phase 1 is metadata intake,
// 2 is a real cold bind wait, and 3 is terminal observation/release.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Flight {
    owner: u64,
    ticket: u64,
    pc: u64,
    phase: u32,
    left: u32,
    units: u64,
}
struct RawCall;
impl Drop for RawCall {
    fn drop(&mut self) {
        ACTIVE.set(false);
    }
}
pub(super) fn active() -> bool {
    ACTIVE.get()
}
fn matches(c: &super::Context, f: Flight) -> bool {
    c.owner == f.owner
        && c.engine.as_ref().is_some_and(|e| {
            e.cpu.pc == f.pc
                && e.work.units == f.units
                && match f.phase {
                    1 => e.catalog_request().is_some_and(|r| r.token == f.ticket),
                    2 => e.pending_request() == f.ticket,
                    3 => true,
                    _ => false,
                }
        })
}
fn notify(f: Flight) -> bool {
    let Some((owner, slot)) = SERVICE_HOOK.get() else {
        return f.phase != 1;
    };
    if owner != f.owner || !CONTEXT.with_borrow(|c| matches(c, f)) {
        return false;
    }
    CALLBACK.set(Some(f));
    // Only image.connect installs this private wrapper with the exact type.
    let service: extern "C" fn(u64, u64, u64, u32, u32) -> u32 =
        unsafe { std::mem::transmute(slot as usize) };
    let result = service(f.owner, f.ticket, f.pc, f.phase, f.left);
    CALLBACK.set(None);
    result == 1
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_program_check(
    owner: u64,
    ticket: u64,
    pc: u64,
    phase: u32,
    left: u32,
) -> u32 {
    let Some(f) = CALLBACK.get() else {
        return 0;
    };
    u32::from(
        (owner, ticket, pc, phase, left) == (f.owner, f.ticket, f.pc, f.phase, f.left)
            && CONTEXT.with_borrow(|c| matches(c, f)),
    )
}
pub(super) fn commit_allowed(c: &super::Context, owner: u64, token: u64) -> bool {
    if !active() {
        return true;
    }
    CALLBACK
        .get()
        .is_some_and(|f| f.phase == 1 && f.owner == owner && f.ticket == token && matches(c, f))
}
/// Outside an executing call, disposal observes the final state before dropping
/// it. A reentrant mutation is refused, not delayed until an unrelated owner.
pub(super) fn discarding() -> bool {
    if ACTIVE.replace(true) {
        return false;
    }
    let _call = RawCall;
    let f = CONTEXT.with_borrow(|c| {
        c.engine.as_ref().map(|e| Flight {
            owner: c.owner,
            ticket: 0,
            pc: e.cpu.pc,
            phase: 3,
            left: 0,
            units: e.work.units,
        })
    });
    if let Some(f) = f {
        let _ = notify(f);
    }
    SERVICE_HOOK.set(None);
    ADDRESS_HOOK.set(None);
    PAUSED.set(None);
    true
}
#[unsafe(no_mangle)]
pub static mut sods_lengths: [u32; 256] = [0; 256];

#[unsafe(no_mangle)]
pub extern "C" fn sods_compiler() -> u32 {
    let bytes = CONTEXT.with_borrow_mut(|c| std::mem::take(&mut c.input));
    BUILDER.with_borrow_mut(|builder| {
        *builder = Builder::new(&bytes).ok();
        u32::from(builder.is_some())
    })
}
/// Shared preparation crosses compatible execution/content/placement contracts,
/// not arbitrary compiler build identities. The tag alone never authorizes it.
#[unsafe(no_mangle)]
pub extern "C" fn sods_program_contract() -> u32 {
    crate::program::origin::CONTRACT
}
/// Version of the owner-local complement-carry operation. It has no shared
/// rule or receipt tag. A cooperating Image checks this before reading a root.
#[unsafe(no_mangle)]
pub extern "C" fn sods_cmc_contract() -> u32 {
    0x434d_4301
}
/// The generated reader writes only into this private window. Losing the
/// originally loaded owner, starting work, or a live callback denies the read.
#[unsafe(no_mangle)]
pub extern "C" fn sods_program_origin_buffer(original: u64) -> u32 {
    if active()
        || original == 0
        || !CONTEXT.with_borrow(|c| {
            c.owner == original && c.engine.as_ref().is_some_and(|e| e.work.units == 0)
        })
    {
        return 0;
    }
    ORIGIN_BUFFER.with_borrow_mut(|bytes| bytes.as_mut_ptr() as u32)
}
/// Start a bounded, Rust-directed source admission. The embedding supplies
/// precisely the range returned by request/commit, without inspecting ELF.
#[unsafe(no_mangle)]
pub extern "C" fn sods_source_begin(length: u64, bias: u64, explicit: u32) -> u32 {
    ADMISSION.with_borrow_mut(|s| *s = None);
    SOURCE_WORK.with_borrow_mut(|s| *s = None);
    OUTPUT.with_borrow_mut(Vec::clear);
    SOURCE.with_borrow_mut(|s| {
        *s = if explicit <= 1 {
            source::Reader::new(length, (explicit == 1).then_some(bias)).ok()
        } else {
            None
        };
        u32::from(s.is_some())
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_source_offset() -> u64 {
    SOURCE.with_borrow_mut(|s| {
        s.as_mut()
            .and_then(|s| s.request())
            .map_or(u64::MAX, |r| r.0)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_source_length() -> u32 {
    SOURCE.with_borrow_mut(|s| {
        s.as_mut()
            .and_then(|s| s.request())
            .map_or(0, |r| r.1.len() as u32)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_source_pointer() -> u32 {
    SOURCE.with_borrow_mut(|s| {
        s.as_mut()
            .and_then(|s| s.request())
            .map_or(0, |r| r.1.as_mut_ptr() as u32)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_source_commit() -> u32 {
    SOURCE.with_borrow_mut(|s| match s.as_mut().map(|s| s.commit()) {
        Some(Ok(done)) => {
            if done {
                2
            } else {
                1
            }
        }
        _ => {
            *s = None;
            0
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_source_work(index: u32) -> u64 {
    SOURCE_WORK.with_borrow(|s| {
        s.as_ref()
            .and_then(|s| s.get(index as usize))
            .copied()
            .unwrap_or(u64::MAX)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_translate(bias: u64, explicit: u32) -> u32 {
    translate_input(bias, explicit, Prepare::Raw)
}
/// Retain the compact source frame without embedding it in another Wasm module.
#[unsafe(no_mangle)]
pub extern "C" fn sods_prepare_input(bias: u64, explicit: u32) -> u32 {
    translate_input(bias, explicit, Prepare::Frame)
}
/// Negotiate the private no-packet entry representation for the next Direct
/// admission. Without this opt-in an older SDK still receives a real packet.
#[unsafe(no_mangle)]
pub extern "C" fn sods_resident_entry_enable() -> u32 {
    negotiate_direct_entry(DirectEntry::Resident)
}
/// Version 1 of the Direct SDK's one-shot admission negotiation. The peer
/// packet carries no records: the fresh owner keeps them until the table binds.
/// Older SDKs and standalone/Fixed image consumers keep their existing wire.
#[unsafe(no_mangle)]
pub extern "C" fn sods_negotiate_direct_entry_v1() -> u32 {
    negotiate_direct_entry(DirectEntry::Owned)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectEntry {
    Wire,
    Resident,
    Owned,
}
fn negotiate_direct_entry(entry: DirectEntry) -> u32 {
    if active() || super::acknowledged_locked()
        || !CONTEXT.with_borrow(|c| c.owner == 0 && c.engine.is_none())
    {
        return 0;
    }
    DIRECT_ENTRY.set(entry);
    1
}
/// Run-only entrance: admit into the fresh process directly and never
/// serialize a transferable Program frame.
#[unsafe(no_mangle)]
pub extern "C" fn sods_prepare_direct(bias: u64, explicit: u32) -> u32 {
    let entry = DIRECT_ENTRY.replace(DirectEntry::Wire);
    if active()
        || super::acknowledged_locked()
        || !CONTEXT.with_borrow(|c| c.owner == 0 && c.engine.is_none())
    {
        return 0;
    }
    translate_input(bias, explicit, Prepare::Direct(entry))
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prepare {
    Raw,
    Frame,
    Direct(DirectEntry),
}
fn revoke_owned_entry(c: &mut super::Context) {
    let Some(engine) = &mut c.engine else { return; };
    if engine.prepared_entry.as_ref().is_some_and(|p| p.owns_records()) {
        engine.prepared_entry = None;
    }
}

fn translate_input(bias: u64, explicit: u32, mode: Prepare) -> u32 {
    if !matches!(mode, Prepare::Direct(_)) {
        if DIRECT_ENTRY.get() == DirectEntry::Owned {
            DIRECT_ENTRY.set(DirectEntry::Wire);
        }
        // One owner cannot bind its prepared records against a new
        // packet produced by the independent image compiler.
        CONTEXT.with_borrow_mut(|c| revoke_owned_entry(c));
    }
    ADMISSION.with_borrow_mut(|slot| *slot = None);
    ENTRY.with_borrow_mut(|v| *v = Vec::new());
    ENTRY_WORK.set([0; 7]);
    SOURCE_WORK.with_borrow_mut(|slot| *slot = None);
    OUTPUT.with_borrow_mut(Vec::clear);
    let source = SOURCE.with_borrow_mut(Option::take);
    if explicit > 1 {
        return 0;
    }
    let bias = (explicit == 1).then_some(bias);
    let Some(source) = source.filter(|s| s.bias() == bias) else {
        return 0;
    };
    let prepared = match mode {
        Prepare::Direct(_) => source.finish_direct(),
        Prepare::Frame | Prepare::Raw => source.finish(),
    };
    let Ok(prepared) = prepared else {
        return 0;
    };
    let namespace = CONTEXT.with_borrow_mut(|c| std::mem::take(&mut c.input));
    let Ok(files) = Program::files(&namespace) else {
        return 0;
    };
    // Header and layout were already checked by the range reader. Admission
    // consumes that same layout; fresh processes use the identical parser over
    // the compact immutable source, never the discarded original container.
    let bytes = if matches!(mode, Prepare::Direct(_)) {
        Vec::new()
    } else {
        Program::frame(&prepared.source, &namespace)
    };
    let Ok(image) = Image::from_layout(prepared.source, prepared.layout) else {
        return 0;
    };
    let Ok(mut admitted) = Engine::from_image(image) else {
        return 0;
    };
    if admitted.namespace(files).is_err() {
        return 0;
    }
    if let Prepare::Direct(entry) = mode {
        let resident = entry != DirectEntry::Wire;
        if resident && let Some(binding) = Binding::resident(&admitted.memory, admitted.cpu.pc) {
            admitted.entry_code = Some(Box::new(binding));
        } else if entry == DirectEntry::Owned {
            let (packet, prepared, work) = Object::prepare_owned(&admitted.memory, admitted.cpu.pc);
            ENTRY_WORK.set(work);
            admitted.prepared_entry = Some(prepared);
            ENTRY.with_borrow_mut(|v| *v = packet);
        } else {
            let (packet, prepared) = prepare_entry(&admitted, true).into_owner_packet();
            admitted.prepared_entry = prepared;
            ENTRY.with_borrow_mut(|v| *v = packet);
        }
        admitted.static_process();
        #[cfg(target_arch = "wasm32")]
        admitted.enable_direct_loops(resident);
        ADDRESSES.with_borrow_mut(|view| *view = admitted.memory.address_view());
        CONTEXT.with_borrow_mut(|c| {
            c.owner = 1;
            c.engine = Some(admitted);
        });
        return 1;
    }
    let load = admitted.load_work;
    let generated = admitted.code_work();
    let mut snapshot = [
        bytes.len() as u64,
        prepared.file_length,
        0,
        load.file_payload_copied,
        load.declared_bss,
        load.composed_page_zeroed,
        load.frame_allocated_zeroed,
        load.frame_cleared,
        load.frame_copied,
        admitted.work.unique_starts,
        admitted.work.fetched,
        admitted.work.decoded,
        generated.emitted,
        generated.builds,
        0,
    ];
    // Do not conflate the loader snapshot with the code produced next.
    // Only the object and compact frame enter root-image construction.
    let entry = prepare_entry(&admitted, false);
    drop(admitted);
    let output = if mode == Prepare::Raw {
        let Some(result) = BUILDER.with_borrow(|builder| {
            builder
                .as_ref()
                .and_then(|b| b.linked_image(&bytes, bias, &entry).ok())
        }) else {
            return 0;
        };
        snapshot[14] = result.len() as u64;
        result
    } else {
        ENTRY.with_borrow_mut(|v| *v = entry.packet());
        bytes
    };
    ADMISSION.with_borrow_mut(|s| *s = Some(snapshot));
    SOURCE_WORK.with_borrow_mut(|s| *s = Some(prepared.work.values()));
    OUTPUT.with_borrow_mut(|out| *out = output);
    1
}
fn prepare_entry(admitted: &Engine, hosted: bool) -> Object {
    let entry = if hosted {
        Object::discover_hosted(&admitted.memory, admitted.cpu.pc)
    } else {
        Object::discover(&admitted.memory, admitted.cpu.pc)
    };
    ENTRY_WORK.set(std::array::from_fn(|i| {
        u32::from_le_bytes(entry.records[4 * i..4 * i + 4].try_into().unwrap())
    }));
    entry
}
/// Return the compact frame. Loading it validates its contents; the frame
/// alone does not grant execution authority.
#[unsafe(no_mangle)]
pub extern "C" fn sods_wrap_input(bias: u64, explicit: u32) -> u32 {
    OUTPUT.with_borrow_mut(Vec::clear);
    if explicit > 1 {
        return 0;
    }
    let bytes = CONTEXT.with_borrow_mut(|c| std::mem::take(&mut c.input));
    let bias = (explicit == 1).then_some(bias);
    let Some(out) = BUILDER.with_borrow(|b| b.as_ref().and_then(|b| b.image(&bytes, bias).ok()))
    else {
        return 0;
    };
    OUTPUT.with_borrow_mut(|b| *b = out);
    1
}
fn wrap(bytes: &[u8], bias: Option<u64>, entry: Object) -> u32 {
    let Some(out) = BUILDER.with_borrow(|b| {
        b.as_ref()
            .and_then(|b| b.linked_image(&bytes, bias, &entry).ok())
    }) else {
        return 0;
    };
    OUTPUT.with_borrow_mut(|b| *b = out);
    1
}
/// The private compact-image linker supplies the previously emitted
/// relocatable object. It is never interpreted as part of the guest ELF.
#[unsafe(no_mangle)]
pub extern "C" fn sods_stage_entry() -> u32 {
    if active() || super::acknowledged_locked() {
        return 0;
    }
    let packet = CONTEXT.with_borrow_mut(|c| {
        revoke_owned_entry(c);
        std::mem::take(&mut c.input)
    });
    ENTRY.with_borrow_mut(|v| *v = packet);
    1
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_wrap_entry(bias: u64, explicit: u32) -> u32 {
    OUTPUT.with_borrow_mut(Vec::clear);
    if explicit > 1 || active() || super::acknowledged_locked() {
        return 0;
    }
    let bias = (explicit == 1).then_some(bias);
    let frame = CONTEXT.with_borrow_mut(|c| {
        revoke_owned_entry(c);
        std::mem::take(&mut c.input)
    });
    let packet = ENTRY.with_borrow_mut(std::mem::take);
    if Program::parse(&frame).and_then(|p| p.load(bias)).is_err() {
        return 0;
    }
    let Some(entry) = Object::unpack(&packet) else {
        return 0;
    };
    wrap(&frame, bias, entry)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_entry_packet(which: u32) -> u32 {
    ENTRY.with_borrow_mut(|v| match which {
        0 => v.as_ptr() as u32,
        1 => v.len() as u32,
        _ => {
            *v = Vec::new();
            0
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_entry_work(i: u32) -> u32 {
    CONTEXT.with_borrow(
        |c| match c.engine.as_ref().and_then(|e| e.entry_code.as_ref()) {
            Some(s) if i == 6 => s.frontier.len() as u32,
            Some(s) => s.metrics.get(i as usize).copied().unwrap_or(0),
            None => ENTRY_WORK.get().get(i as usize).copied().unwrap_or(0),
        },
    )
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_entry_bind(first: u32) -> u32 {
    if active() || first == 0 || super::acknowledged_locked() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| {
        let Some(engine) = &mut c.engine else {
            return 0;
        };
        if !engine.static_process || engine.entry_code.is_some() || engine.work.units != 0 {
            return 0;
        }
        let Some(entry) = Binding::new(
            first,
            &std::mem::take(&mut c.input),
            &mut engine.prepared_entry,
            engine.cpu.pc,
            &engine.memory,
        ) else {
            return 0;
        };
        engine.entry_code = Some(Box::new(entry));
        1
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_entry_enable() -> u32 {
    if active() || super::acknowledged_locked() {
        return 0;
    }
    CONTEXT.with_borrow_mut(|c| u32::from(c.engine.as_mut().is_some_and(Engine::enable_entry)))
}
/// Last successful translation's actual loader/CPU snapshot. An unavailable
/// result is distinguished from a measured zero; rejection clears the snapshot.
#[unsafe(no_mangle)]
pub extern "C" fn sods_admission_work(index: u32) -> u64 {
    ADMISSION.with_borrow(|slot| {
        slot.as_ref()
            .and_then(|s| s.get(index as usize))
            .copied()
            .unwrap_or(u64::MAX)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_program_load(bias: u64, explicit: u32) -> u32 {
    if active() || explicit > 1 || super::acknowledged_locked() {
        return 0;
    }
    ADDRESSES.with_borrow_mut(|view| *view = Default::default());
    ADDRESS_HOOK.set(None);
    SERVICE_HOOK.set(None);
    PAUSED.set(None);
    CONTEXT.with_borrow_mut(|c| {
        let Some(owner) = c.owner.checked_add(1) else {
            return 0;
        };
        c.owner = owner;
        c.engine = None;
        c.stop = None;
        let bytes = std::mem::take(&mut c.input);
        match Program::parse(&bytes).and_then(|p| p.load((explicit == 1).then_some(bias))) {
            Ok(engine) => {
                ADDRESSES.with_borrow_mut(|view| *view = engine.memory.address_view());
                c.engine = Some(engine);
                1
            }
            Err(()) => 0,
        }
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_output_pointer() -> u32 {
    OUTPUT.with_borrow(|b| b.as_ptr() as u32)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_output_length() -> u32 {
    OUTPUT.with_borrow(|b| b.len() as u32)
}

#[unsafe(no_mangle)]
pub extern "C" fn sods_program_strings(length: u32) -> u32 {
    if length > 65536 {
        return 0;
    }
    STRINGS.with_borrow_mut(|b| {
        b.resize(length as usize, 0);
        b.as_mut_ptr() as u32
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_program_start(argc: u32, envc: u32, size: u32, lo: u64, hi: u64) -> i32 {
    if super::acknowledged_locked() || ACTIVE.replace(true) {
        return -1;
    }
    let _call = RawCall;
    let Some(count) = argc.checked_add(envc).filter(|&n| argc != 0 && n <= 256) else {
        return -1;
    };
    let inputs = STRINGS.with_borrow(|bytes| {
        if size as usize != bytes.len() {
            return None;
        }
        let mut cursor: usize = 0;
        let mut values = Vec::new();
        for i in 0..count as usize {
            // This storage is private to the current Wasm instance. The host
            // completes the length table before entering this synchronous call.
            let length = unsafe { (*std::ptr::addr_of!(sods_lengths))[i] } as usize;
            let end = cursor.checked_add(length)?;
            if bytes.get(end) != Some(&0) {
                return None;
            }
            values.push(bytes.get(cursor..end)?.to_vec());
            cursor = end.checked_add(1)?;
        }
        (cursor == bytes.len()).then_some(values)
    });
    let Some(values) = inputs else {
        return -1;
    };
    let mut random = [0; 16];
    random[..8].copy_from_slice(&lo.to_le_bytes());
    random[8..].copy_from_slice(&hi.to_le_bytes());
    let ready = CONTEXT.with_borrow_mut(|c| {
        let Some(engine) = &mut c.engine else {
            return false;
        };
        // A rejected launch can be corrected on this very instance. Do not
        // consume its one-shot entry binding before start validates the input.
        engine.compile_program_entries()
            && engine
                .start(&values[..argc as usize], &values[argc as usize..], random)
                .is_ok()
            && engine.enable_entry()
    });
    if !ready {
        return -1;
    }
    drive(8192, false)
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_program_address(address: u64, length: u64, access: u32) -> i32 {
    // Public raw witnesses use ELF PF_R=4, PF_W=2 and PF_X=1.
    if access & !7 != 0 {
        return -1;
    }
    let permissions = ((access & 4) >> 2 | access & 2 | (access & 1) << 2) as u8;
    ADDRESSES.with_borrow(|view| {
        view.resolve(address, length, permissions)
            .map_or(-1, |p| p as i32)
    })
}
/// Attach only before execution. The callback resolves one requested operand
/// through this same owner's address view; its returned pointer is checked.
#[unsafe(no_mangle)]
pub extern "C" fn sods_program_connect(address: u32, service: u32) -> u32 {
    if active()
        || address == 0
        || service == 0
        || address == service
        || super::acknowledged_locked()
    {
        return 0;
    }
    CONTEXT.with_borrow(|c| {
        if c.engine.as_ref().is_none_or(|e| e.work.units != 0)
            || ADDRESS_HOOK.get().is_some()
            || SERVICE_HOOK.get().is_some()
        {
            return 0;
        }
        ADDRESS_HOOK.set(Some(address));
        SERVICE_HOOK.set(Some((c.owner, service)));
        1
    })
}
fn drive(mut left: u32, connected_address: bool) -> i32 {
    loop {
        if left == 0 {
            left = 8192;
        }
        let Some((stop, f, cold)) = CONTEXT.with_borrow_mut(|c| {
            let e = c.engine.as_mut()?;
            let before = e.work.units;
            e.memory.address_hook(if connected_address {
                ADDRESS_HOOK.get()
            } else {
                None
            });
            let stop = e.run(left, &mut Transport::default());
            e.memory.address_hook(None);
            let used = u32::try_from(e.work.units.checked_sub(before)?).ok()?;
            left = left.checked_sub(used)?;
            let ticket = match stop {
                Stop::Catalog => e.catalog_request()?.token,
                Stop::Hot { .. } => e.pending_request(),
                _ => 0,
            };
            let phase = match stop {
                Stop::Catalog => 1,
                Stop::Hot { .. } => 2,
                _ => 3,
            };
            let f = Flight {
                owner: c.owner,
                ticket,
                pc: e.cpu.pc,
                phase,
                left,
                units: e.work.units,
            };
            c.stop = Some(stop.clone());
            Some((stop, f, e.cold_pending))
        }) else {
            return -1;
        };
        match stop {
            Stop::Budget => continue,
            Stop::Catalog => {
                if !notify(f) {
                    return -1;
                }
                let committed = CONTEXT.with_borrow(|c| {
                    c.owner == f.owner
                        && c.engine.as_ref().is_some_and(|e| {
                            e.cpu.pc == f.pc
                                && e.work.units == f.units
                                && e.catalog_request().is_none()
                        })
                });
                if !committed {
                    return -1;
                }
            }
            Stop::Hot { .. } if !cold => {
                if !CONTEXT.with_borrow_mut(|c| {
                    matches(c, f) && c.engine.as_mut().unwrap().decline_preparation(f.ticket)
                }) {
                    return -1;
                }
            }
            Stop::Hot { .. } => {
                if !notify(f) || !CONTEXT.with_borrow(|c| matches(c, f)) {
                    return -1;
                }
                PAUSED.set(Some(f));
                return -2;
            }
            _ => {
                let ok = notify(f);
                SERVICE_HOOK.set(None);
                ADDRESS_HOOK.set(None);
                PAUSED.set(None);
                if !ok {
                    return -1;
                }
                return if let Stop::Exit(status) = stop {
                    status as i32
                } else {
                    -1
                };
            }
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn sods_program_resume() -> i32 {
    if ACTIVE.replace(true) {
        return -1;
    }
    let _call = RawCall;
    let Some(f) = PAUSED.get() else {
        return -1;
    };
    let current = CONTEXT.with_borrow(|c| {
        c.owner == f.owner
            && c.engine.as_ref().is_some_and(|e| {
                e.cpu.pc == f.pc
                    && e.work.units == f.units
                    && e.entry_version(f.pc)
                        .is_some_and(|(_, artifact)| artifact == f.ticket)
            })
    });
    if !current {
        return -1;
    }
    PAUSED.set(None);
    drive(f.left, true)
}
