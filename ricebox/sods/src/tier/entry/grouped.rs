//! Same owner, same records: one full register chain, one exact resumable cut.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Group {
    first: usize,
    len: usize,
    run_count: usize,
    pc: u64,
    register: Register,
    width: Width,
    slot: u32,
}

pub(crate) struct Plan {
    groups: Vec<Group>,
    slots: u32,
}

fn shape(instruction: Instruction) -> Option<(Alu, Width, Register, Operand)> {
    let Instruction::Alu(
        op @ (Alu::Add | Alu::Xor | Alu::Compare),
        width @ (Width::Dword | Width::Qword),
        Operand::Register(dst),
        src,
    ) = instruction else { return None };
    if dst.high || !matches!(src, Operand::Immediate(_)) && src != Operand::Register(dst) {
        return None;
    }
    Some((op, width, dst, src))
}
impl Plan {
    pub(super) fn discover(graph: &BTreeMap<u64, RuleRecord>, ids: &BTreeMap<u64, u32>) -> Option<Self> {
        // This proof is only a cold acyclic corridor. Do not change
        // a watched backedge's timing relative to the original entry.
        if graph.iter().any(|(&pc, &record)| successors(pc, record).into_iter().flatten().any(|next| next <= pc)) {
            return None;
        }
        let targets: BTreeSet<_> = graph.iter().filter_map(|(&pc, &record)| {
            match record.rule.instruction {
                Instruction::Jump(_) => successors(pc, record)[0],
                Instruction::Branch(_, _) => successors(pc, record)[1],
                _ => None,
            }
        }).collect();
        let mut groups = Vec::new();
        let mut run: Option<Group> = None;
        let mut next = None;
        let mut previous = None;
        let mut extending_run = false;
        let mut repeated_runs = 0;
        let close = |run: &mut Option<Group>, groups: &mut Vec<Group>, repeated_runs| {
            if let Some(mut chain) = run.take().filter(|r| r.len > 2) {
                if !chain.saves_bytes(repeated_runs) { chain.run_count = chain.len; }
                // Two real bodies: full and cut. Keep a group only when
                // replacing more bodies than we install in its slot range.
                chain.slot = groups.last().map_or(chain.first as u32, |prev| {
                    prev.slot + 2 + (chain.first - (prev.first + prev.len)) as u32
                });
                groups.push(chain);
            }
        };
        for (&pc, record) in graph {
            let hit = ids.get(&pc).copied().zip(shape(record.rule.instruction));
            let operation = hit.map(|(_, (op, _, _, src))| (op, src));
            if let Some(group) = &mut run
                && let Some((id, (_, width, dst, _))) = hit
                && dst == group.register && width == group.width
                && next == Some(pc)
                && id as usize == group.first + group.len + 1
                && !targets.contains(&pc)
            {
                group.len += 1;
                let same = operation == previous;
                repeated_runs += usize::from(same && !extending_run);
                extending_run = same;
                group.run_count += usize::from(!same);
            } else {
                close(&mut run, &mut groups, repeated_runs);
                extending_run = false;
                repeated_runs = 0;
                if let Some((id, (_, width, register, _))) = hit {
                    run = Some(Group {first: id as usize - 1, len: 1, run_count: 1, pc, register, width, slot: 0});
                }
            }
            previous = operation;
            next = pc.checked_add(u64::from(record.rule.length));
        }
        close(&mut run, &mut groups, repeated_runs);
        let last = groups.last()?;
        let slots = last.slot + 2 + (ids.len() - (last.first + last.len)) as u32;
        Some(Self {groups, slots})
    }

    pub(super) fn slots(&self) -> u32 { self.slots }

    fn at_or_before(&self, at: usize) -> Option<&Group> {
        self.groups.partition_point(|g| g.first <= at).checked_sub(1).map(|i| &self.groups[i])
    }

    pub(super) fn group(&self, at: usize) -> Option<(&Group, bool)> {
        self.at_or_before(at).filter(|g| at - g.first < g.len).map(|g| (g, g.first == at))
    }

    pub(super) fn slot(&self, at: usize) -> u32 {
        match self.at_or_before(at) {
            Some(g) if at - g.first < g.len => g.slot,
            Some(g) => g.slot + 2 + (at - (g.first + g.len)) as u32,
            None => at as u32,
        }
    }

    pub(super) fn matches(&self, entries: &[(u64, RuleRecord)], count: u32) -> bool {
        let saved = self.groups.iter().map(|g| g.len - 2).sum::<usize>();
        count == self.slots
            && entries.len().checked_sub(saved) == Some(count as usize)
            && self.groups.iter().all(|g| {
                let Some(range) = entries.get(g.first..g.first + g.len) else { return false; };
                let mut at = g.pc;
                for &(pc, record) in range {
                    if pc != at || !shape(record.rule.instruction).is_some_and(|(_, w, r, _)| w == g.width && r == g.register) {
                        return false;
                    }
                    let Some(next) = at.checked_add(u64::from(record.rule.length)) else { return false; };
                    at = next;
                }
                true
            })
    }
}

// Keep the old ABI and keep architectural state out of the intermediate
// result. Only a checked call from Binding supplies this larger Frame.
#[repr(C)]
struct GroupFrame {
    prefix: Frame,
    value: u64,
    lhs: u64,
    rhs: u64,
    start: u32,
    after: u32,
}

fn frame_load(out: &mut Bytes, offset: usize, wide: bool) {
    out.local(0);
    out.op(if wide {0x29} else {0x28});
    out.u(if wide {3} else {2});
    out.u(offset as u64);
}

fn frame_store(out: &mut Bytes, offset: usize, local: u32) {
    out.local(0);
    out.local(local);
    store(out, offset as u32);
}

fn block(out: &mut Bytes) {
    out.op(0x02);
    out.byte(0x40);
}

// A group already proves one register and width. Adjacent identical
// operations can share a loop body, not a result: each instruction runs.
struct Run {
    end: usize,
    op: Alu,
    src: Operand,
}

impl Group {
    // Bound both emitted bodies, not the number of guest instructions.
    // With two signed LEB bytes for an ordinal, a loop costs at most
    // 5 (initial index) + 2 (loop) + 7 (advance) + 9 (test and end).
    fn saves_bytes(&self, repeated: usize) -> bool {
        if repeated == 0 { return false; }
        const _: () = assert!(LIMIT < 1 << 13);
        const _: () = assert!(std::mem::offset_of!(GroupFrame, after) < 1 << 7);
        let loop_bytes = 5 + 2 + 7 + 9;
        let cut_test = 2 + 2 + 1 + 3; // two locals, eq and br_if
        let setup = 5 + 2 + 2 + 2; // load after, set it, save/reload start
        let extra = repeated * (2 * loop_bytes + cut_test) + setup;
        // The shortest arithmetic is CMP, 15 bytes. A dword masks both
        // the input and result (i64.const 0xffffffff; i64.and, 7 each).
        let arithmetic = 15 + if self.width == Width::Dword { 2 * 7 } else { 0 };
        // Each duplicate removes a cut label (block/end) and at least
        // one old cut test. Remaining singleton checks use a local instead
        // of a frame load. Count the possible last singleton conservatively.
        let duplicates = self.len - self.run_count;
        let singleton_tests = (self.run_count - repeated).saturating_sub(1);
        let saved = duplicates * (2 * arithmetic + 3 + 10) + singleton_tests * (5 - 2);
        // If total body bytes shrink, at most one length prefix can grow.
        saved > extra + (5 - 1)
    }

    // Discovery closes the group at a gap, unlowered PC or side entry, so
    // its operations are consecutive in PC order. No second index is needed.
    fn runs<'a>(&'a self, graph: &'a BTreeMap<u64, RuleRecord>) -> impl Iterator<Item = Run> + 'a {
        let mut ops = graph.range(self.pc..).take(self.len).map(|(_, record)| {
            let (op, _, _, src) = shape(record.rule.instruction).expect("group arithmetic");
            (op, src)
        }).peekable();
        let mut end = 0;
        std::iter::from_fn(move || {
            let (op, src) = ops.next()?;
            end += 1;
            if self.run_count < self.len {
                while ops.next_if_eq(&(op, src)).is_some() { end += 1; }
            }
            Some(Run { end, op, src })
        })
    }

    pub(super) fn emit(&self, target: &mut Bytes, graph: &BTreeMap<u64, RuleRecord>) {
        // Without a shared label every cut ordinal remains a constant.
        let packed = self.run_count < self.len;
        for cut in [false, true] {
            let mut body = Bytes::default();
            body.0.extend_from_slice(&[5, 17, 0x7e, 1, 0x7f, 7, 0x7e, 4, 0x7f, 1, 0x7e]);
            let reg = REGS + u32::from(self.register.index);
            frame_load(&mut body, std::mem::offset_of!(GroupFrame, value), true);
            body.set(reg);
            if cut {
                block(&mut body); // invalid ordinal: return the untouched grant
                block(&mut body); // precise cut: publish only its scratch result
                for _ in 0..self.run_count { block(&mut body); }
                if packed {
                    frame_load(&mut body, std::mem::offset_of!(GroupFrame, after), false);
                    body.set(LEFT);
                }
                frame_load(&mut body, std::mem::offset_of!(GroupFrame, start), false);
                if packed {
                    body.set(INDEX);
                    body.local(INDEX);
                }
                body.op(0x0e);
                body.u(self.len as u64);
                if packed {
                    // Every ordinal selects its run. INDEX retains the exact
                    // offset even when several starts have the same label.
                    let mut first = 0;
                    for (depth, run) in self.runs(graph).enumerate() {
                        for _ in first..run.end { body.u(depth as u64); }
                        first = run.end;
                    }
                } else {
                    for depth in 0..self.len { body.u(depth as u64); }
                }
                body.u(self.run_count as u64 + 1);
            }
            let mut first = 0;
            for (i, run) in self.runs(graph).enumerate() {
                let repeated = run.end - first > 1;
                if repeated && (!cut || i != 0) {
                    // Fallthrough starts at the beginning. A direct cut jumps
                    // past this assignment and preserves its starting ordinal.
                    body.i32(first as i32);
                    body.set(INDEX);
                }
                if cut { body.op(0x0b); }
                if repeated { body.0.extend_from_slice(&[0x03, 0x40]); } // loop
                arithmetic(&mut body, run.op, self.width, Operand::Register(self.register), run.src, 0);
                if repeated {
                    body.local(INDEX);
                    body.i32(1);
                    body.op(0x6a);
                    body.set(INDEX);
                }
                if cut && (repeated || run.end != self.len) {
                    if packed {
                        body.local(LEFT);
                    } else {
                        frame_load(&mut body, std::mem::offset_of!(GroupFrame, after), false);
                    }
                    if repeated {
                        body.local(INDEX);
                    } else {
                        body.i32(run.end as i32);
                    }
                    body.op(0x46);
                    body.op(0x0d);
                    body.u((self.run_count - i - 1 + usize::from(repeated)) as u64);
                }
                if repeated {
                    body.local(INDEX);
                    body.i32(run.end as i32);
                    body.op(0x49); // i32.lt_u
                    body.0.extend_from_slice(&[0x0d, 0, 0x0b]); // br_if loop; end
                }
                first = run.end;
            }
            if cut { body.op(0x0b); }
            frame_store(&mut body, std::mem::offset_of!(GroupFrame, value), reg);
            frame_store(&mut body, std::mem::offset_of!(GroupFrame, lhs), A);
            frame_store(&mut body, std::mem::offset_of!(GroupFrame, rhs), B);
            body.i32(0);
            if cut {
                body.op(0x0f);
                body.op(0x0b);
                body.local(1);
            }
            body.op(0x0b);
            target.u(body.0.len() as u64);
            target.0.extend_from_slice(&body.0);
        }
    }

    pub(super) fn run(
        &self, first: u32, at: usize, entries: &[(u64, RuleRecord)],
        cpu: &mut Cpu, memory: &mut Memory, left: u32,
    ) -> Option<u32> {
        let start = (at - self.first) as u32;
        let used = left.min(self.len as u32 - start);
        if used == 0 { return None; }
        let (pc, record) = *entries.get(at + used as usize - 1)?;
        let (op, w, dst, _) = shape(record.rule.instruction)?;
        let next = pc.checked_add(u64::from(record.rule.length))?;
        let full = start == 0 && used as usize == self.len;
        let slot = first.checked_add(self.slot + u32::from(!full))?;
        let mut frame = GroupFrame {
            prefix: Frame {cpu, memory, scratch: 0, watch: 0, local: 0, edge: 0},
            value: cpu.registers[usize::from(dst.index)],
            lhs: 0, rhs: 0, start, after: start + used,
        };
        type Entry = unsafe extern "C" fn(*mut Frame, u32) -> u32;
        // The fresh owner bound these two generated bodies to its private
        // table. They touch only the GroupFrame scratch, never call the host.
        let f: Entry = unsafe {std::mem::transmute(slot)};
        if unsafe {f(std::ptr::from_mut(&mut frame).cast(), used)} != 0 { return None; }
        cpu.registers[usize::from(dst.index)] = frame.value;
        cpu.arithmetic(op, w, frame.lhs, frame.rhs);
        cpu.pc = next;
        Some(left - used)
    }
}
