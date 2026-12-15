//! Same owner, same records: one full register chain, one exact resumable cut.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Group {
    first: usize,
    len: usize,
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
        let close = |run: &mut Option<Group>, groups: &mut Vec<Group>| {
            if let Some(mut chain) = run.take().filter(|r| r.len > 2) {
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
            if let Some(group) = &mut run
                && let Some((id, (_, width, dst, _))) = hit
                && dst == group.register && width == group.width
                && next == Some(pc)
                && id as usize == group.first + group.len + 1
                && !targets.contains(&pc)
            {
                group.len += 1;
            } else {
                close(&mut run, &mut groups);
                if let Some((id, (_, width, register, _))) = hit {
                    run = Some(Group {first: id as usize - 1, len: 1, pc, register, width, slot: 0});
                }
            }
            next = pc.checked_add(u64::from(record.rule.length));
        }
        close(&mut run, &mut groups);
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

impl Group {
    pub(super) fn emit(&self, target: &mut Bytes, graph: &BTreeMap<u64, RuleRecord>) {
        for cut in [false, true] {
            let mut body = Bytes::default();
            body.0.extend_from_slice(&[5, 17, 0x7e, 1, 0x7f, 7, 0x7e, 4, 0x7f, 1, 0x7e]);
            let reg = REGS + u32::from(self.register.index);
            frame_load(&mut body, std::mem::offset_of!(GroupFrame, value), true);
            body.set(reg);
            if cut {
                block(&mut body); // invalid ordinal: return the untouched grant
                block(&mut body); // precise cut: publish only its scratch result
                for _ in 0..self.len { block(&mut body); }
                frame_load(&mut body, std::mem::offset_of!(GroupFrame, start), false);
                body.op(0x0e);
                body.u(self.len as u64);
                for depth in 0..self.len { body.u(depth as u64); }
                body.u(self.len as u64 + 1);
            }
            let mut pc = self.pc;
            for i in 0..self.len {
                if cut { body.op(0x0b); }
                let record = graph[&pc];
                let (op, w, dst, src) = shape(record.rule.instruction).expect("group arithmetic");
                arithmetic(&mut body, op, w, Operand::Register(dst), src, 0);
                pc += u64::from(record.rule.length);
                if cut && i + 1 != self.len {
                    frame_load(&mut body, std::mem::offset_of!(GroupFrame, after), false);
                    body.i32(i as i32 + 1);
                    body.op(0x46);
                    body.op(0x0d);
                    body.u((self.len - i - 1) as u64);
                }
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
