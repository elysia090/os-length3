//! Status as a recipe. An ALU operation leaves its inputs and its result in
//! A, B and RESULT instead of building the flags word. The layout is walked
//! once, so every operation knows whether a recipe is outstanding and which.
//! Conditions are computed from the recipe. The word itself is built where
//! something reads other bits, on an edge whose successor cannot know the
//! recipe, and in the one cold exit every fault, watch and short grant takes.
//! No recipe survives a region return, including a tail transfer.
use super::*;
use crate::arch::x86::decode::Shift;

/// What stands for the arithmetic flags at a point of the layout.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// The flags word is current, and the tag is zero.
    Word,
    /// The recipe with this tag, one above its form.
    Recipe(u8),
    /// Whatever the tag says. Nothing reads status before a full overwrite.
    Tagged,
}

pub(super) struct Status {
    tag: u32,
    forms: Vec<(Form, Width)>,
    /// Before each operation, and what of the word it needs built.
    before: Vec<(State, u64)>,
    after: Vec<State>,
    leaves: Vec<bool>,
    /// What to build on the taken and on the other edge of an operation.
    edges: Vec<[u64; 2]>,
}

/// How status follows from A, B and RESULT.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Form {
    Alu(Alu),
    /// A shift of A by the nonzero constant B.
    Shift(Shift),
}

/// A register shifted by a nonzero constant: its whole status is new.
fn constant_shift(ins: Instruction) -> Option<(Shift, Width, Register, u8)> {
    match crate::ir::Op::lower(ins) {
        Some(crate::ir::Op::Shift(op @ (Shift::Left | Shift::Right | Shift::Arithmetic), w, r, n)) if n != 0 => Some((op, w, r, n)),
        _ => None,
    }
}

/// The arithmetic flags an operation that can leave a recipe replaces.
fn written(ins: Instruction) -> u64 {
    match ins {
        Instruction::Alu(op, ..) => crate::ir::arithmetic_flags_written(op),
        _ if constant_shift(ins).is_some() => ARITHMETIC,
        _ => 0,
    }
}

/// The recipe an operation leaves: its formula and its width.
fn recipe(ins: Instruction) -> Option<(Form, Width)> {
    if let Some((op, w, ..)) = constant_shift(ins) { return Some((Form::Shift(op), w)); }
    let Instruction::Alu(op, width, ..) = ins else { return None };
    if owner_effect(ins).is_some() { return None; }
    let op = match op {
        Alu::Compare | Alu::Sub | Alu::Neg => Alu::Sub,
        Alu::Test | Alu::And | Alu::Or | Alu::Xor => Alu::Test,
        Alu::Add | Alu::Inc | Alu::Dec => op,
        _ => return None,
    };
    Some((Form::Alu(op), width))
}

/// The condition an operation decides on, if it reads no other status.
fn consumed(ins: Instruction) -> Option<u8> {
    match ins {
        Instruction::Branch(cc, _) | Instruction::Set(cc, _) | Instruction::Conditional(cc, ..) => Some(cc),
        _ => None,
    }
}

/// Neither reads nor writes observable status and leaves the recipe locals
/// alone, on a page hit as well as in the owner arm.
fn passes(op: &crate::jit::region::Operation, live: u64) -> bool {
    use Instruction::*;
    let ins = op.rule.instruction;
    match ins {
        // A transfer that stays inside. A caller that may suspend stores
        // the whole state where it stands.
        Call(_) | Return(_) | Indirect(false, _) => matches!(op.taken, Target::Inside(_)),
        Push(_, Operand::Register(_) | Operand::Immediate(_)) | Pop(Width::Qword, Operand::Register(_)) | Leave(_)
        | Mov(..) | ExtendHigh(_) | Divide(..) | VectorLoad(..) | VectorStore(..)
        | VectorHalf(..) | VectorBinary(..) | VectorShift(..) | VectorMask(..) => true,
        String { op, .. } => matches!(op, crate::arch::x86::decode::StringOp::Move | crate::arch::x86::decode::StringOp::Store),
        Shift(kind, _, Operand::Register(_), _) => {
            use crate::arch::x86::decode::Shift::*;
            live == 0 && matches!(kind, Left | Right | Arithmetic)
        }
        BitScan(..) | PopCount(..) => false,
        _ if matches!(owner_effect(ins), Some(Effect::Step)) => !traffic(ins).status,
        _ => owner_effect(ins).is_none() && crate::ir::Op::lower(ins).is_some_and(|op|
            op.read_flags() == 0 && op.written_arithmetic_flags() & live == 0),
    }
}

/// Replaces every arithmetic flag that is live behind it, reading none.
fn replaces(ins: Instruction, live: u64) -> bool {
    match ins {
        _ if constant_shift(ins).is_some() => true,
        Instruction::Alu(op, ..) => !matches!(op, Alu::Adc | Alu::Sbb)
            && live & !crate::ir::arithmetic_flags_written(op) == 0,
        Instruction::ExchangeAdd(_, Operand::Memory(_), _) | Instruction::CompareExchange(_, Operand::Memory(_), _) => true,
        _ => false,
    }
}

/// Whether a recipe decides a condition without the flags word.
fn decides(form: Form, cc: u8) -> bool {
    let Form::Alu(form) = form else { return matches!(cc, 4 | 5 | 8 | 9) };
    match form {
        Alu::Sub => matches!(cc, 2..=9 | 12..),
        Alu::Test => !matches!(cc, 10 | 11),
        Alu::Add => matches!(cc, 2..=5 | 8 | 9),
        Alu::Inc | Alu::Dec => matches!(cc, 4 | 5 | 8 | 9 | 12..),
        _ => false,
    }
}

/// The condition of a recipe as zero or one.
pub(super) fn decide(b: &mut Bytes, (form, w): (Form, Width), cc: u8) {
    // Zero and sign follow from the result of either.
    let form = match form { Form::Alu(op) => op, Form::Shift(_) => Alu::Test };
    let signed = |b: &mut Bytes, slot: u32| { b.local(slot); b.sign_extend(w); };
    let not = u8::from(cc & 1 != 0);
    match (form, cc >> 1) {
        (Alu::Test, 0 | 1) => b.i32(not.into()),
        (Alu::Test, 3) | (_, 2) => {
            b.local(RESULT);
            b.op(0x50);
            if not != 0 { b.op(0x45); }
        }
        (Alu::Sub, 1 | 3) => {
            b.local(A);
            b.local(B);
            b.op(match cc { 2 => 0x54, 3 => 0x5a, 6 => 0x58, _ => 0x56 });
        }
        (Alu::Sub, 6 | 7) => {
            signed(b, A);
            signed(b, B);
            b.op(match cc { 12 => 0x53, 13 => 0x59, 14 => 0x57, _ => 0x55 });
        }
        (Alu::Add, 1) => {
            b.local(RESULT);
            b.local(A);
            b.op(if not == 0 { 0x54 } else { 0x5a });
        }
        // The exact A + 1 or A - 1 against zero.
        (Alu::Inc | Alu::Dec, 6 | 7) => {
            signed(b, A);
            b.i64(if form == Alu::Inc { u64::MAX } else { 1 });
            b.op(match cc { 12 => 0x53, 13 => 0x59, 14 => 0x57, _ => 0x55 });
        }
        // The sign of the result; a logical one never overflows.
        _ => {
            signed(b, RESULT);
            b.i64(0);
            b.op(match cc { 14 => 0x57, 15 => 0x55, _ if not == 0 => 0x53, _ => 0x59 });
        }
    }
}

fn publish(b: &mut Bytes, (form, w): (Form, Width), live: u64) {
    match form {
        Form::Alu(op) => publish_arithmetic(b, op, w, live & crate::ir::arithmetic_flags_written(op)),
        Form::Shift(op) => bits::publish_shift(b, op, w, live),
    }
}

impl Status {
    /// `inputs` holds the flags live at each block, `demand` those live
    /// behind each operation. The state behind an offered latch is open: its
    /// owner may have run laps and left the word.
    pub(super) fn analyze(
        plan: &Plan, labels: &Labels, demand: &[u64], inputs: &[u64], tag: u32, offered: impl Fn(usize) -> bool,
    ) -> Self {
        let blocks = labels.starts.len() - 1;
        let block = |j: usize| &labels.order[labels.starts[j]..labels.starts[j + 1]];
        let ins = |i: usize| plan.operations[i].rule.instruction;
        let rank = |j: u32| labels.rank[j as usize] as usize;
        let inside = |i: usize| plan.inside(i);
        // Blocks which nothing but a full overwrite can follow. A cycle of
        // only passing blocks conservatively needs the word.
        let mut ignores = vec![false; blocks];
        for j in (0..blocks).rev() {
            ignores[j] = match block(j).iter().find(|&&i| !passes(&plan.operations[i], demand[i])) {
                Some(&i) => replaces(ins(i), demand[i]),
                None => inside(*block(j).last().unwrap()).all(|k| ignores[rank(k)]),
            };
        }
        // Edges from earlier blocks, and whether anything else arrives.
        let mut arrivals = vec![(0u32, false); blocks];
        for j in 0..blocks {
            arrivals[j].1 |= j == 0 || labels.enters[block(j)[0]];
            for k in inside(*block(j).last().unwrap()).map(rank) {
                if k > j { arrivals[k].0 += 1; } else { arrivals[k].1 = true; }
            }
        }
        let mut out = Self {
            tag, forms: Vec::new(), before: vec![(State::Word, 0); demand.len()],
            after: vec![State::Word; demand.len()], leaves: vec![false; demand.len()],
            edges: vec![[0; 2]; demand.len()],
        };
        let mut entry: Vec<Option<State>> = vec![None; blocks];
        for j in 0..blocks {
            let settled = if ignores[j] { State::Tagged } else { State::Word };
            let mut state = match entry[j] {
                Some(state) if !arrivals[j].1 => state,
                _ => settled,
            };
            entry[j] = Some(state);
            let mut live = inputs[j];
            let tail = *block(j).last().unwrap();
            for &i in block(j) {
                let op = &plan.operations[i];
                let mut build = 0;
                let mut next = state;
                let written = written(ins(i));
                if let Some(form) = recipe(ins(i)).filter(|_| demand[i] & written != 0) {
                    // INC and DEC keep the carry in the word.
                    if state != State::Word { build = demand[i] & !written; }
                    let k = out.forms.iter().position(|&f| f == form).unwrap_or_else(|| {
                        out.forms.push(form);
                        out.forms.len() - 1
                    });
                    next = State::Recipe(k as u8 + 1);
                    out.leaves[i] = true;
                } else if let State::Recipe(k) = state {
                    let form = out.forms[usize::from(k) - 1].0;
                    // A dispatched transfer has no edge to build the word
                    // on. Each target must know the recipe or ignore it.
                    let known = i != tail || matches!(ins(i), Instruction::Branch(..) | Instruction::Jump(_))
                        || inside(i).map(rank).all(|t| ignores[t] || t > j && arrivals[t] == (1, false));
                    if replaces(ins(i), demand[i]) {
                        next = State::Word;
                    } else if !(known && passes(op, demand[i])) && !consumed(ins(i)).is_some_and(|cc| decides(form, cc)) {
                        build = ARITHMETIC & live;
                        next = State::Word;
                    }
                } else if state == State::Tagged && !passes(op, demand[i]) {
                    debug_assert!(replaces(ins(i), demand[i]));
                    next = State::Word;
                }
                out.before[i] = (state, build);
                out.after[i] = next;
                state = next;
                live = demand[i];
            }
            if state != State::Word && offered(tail) {
                if inside(tail).all(|t| ignores[rank(t)]) {
                    state = State::Tagged;
                } else {
                    out.edges[tail] = [ARITHMETIC; 2];
                    state = State::Word;
                }
            }
            for t in inside(tail).map(rank).filter(|&t| t > j) {
                entry[t] = Some(match entry[t] {
                    Some(other) if other != state => if ignores[t] { State::Tagged } else { State::Word },
                    _ => state,
                });
            }
        }
        // An edge builds the word if its target does not take the recipe.
        for j in 0..blocks {
            let tail = *block(j).last().unwrap();
            let op = &plan.operations[tail];
            if out.after[tail] == State::Word || out.edges[tail] != [0; 2] { continue; }
            for (side, edge) in [op.taken, op.fallthrough].into_iter().enumerate() {
                if side == 1 && !matches!(op.rule.instruction, Instruction::Branch(..)) { continue; }
                let Target::Inside(t) = edge else { continue };
                let t = rank(t);
                if entry[t] == Some(State::Word) {
                    out.edges[tail][side] = if t > j { inputs[t] | 1 << 63 } else { ARITHMETIC };
                }
            }
        }
        out
    }

    fn form(&self, state: State) -> Option<(Form, Width)> {
        if let State::Recipe(k) = state { Some(self.forms[usize::from(k) - 1]) } else { None }
    }

    /// Whether the operation leaves its recipe instead of flags.
    pub(super) fn delayed(&self, i: usize) -> bool { self.leaves[i] }

    /// Emit such an operation.
    pub(super) fn leave(b: &mut Bytes, ins: Instruction) {
        match ins {
            Instruction::Alu(op, w, dst, src) => arithmetic(b, op, w, dst, src, 0),
            _ => {
                let (op, w, r, n) = constant_shift(ins).unwrap();
                bits::shift_result(b, op, w, r, n);
            }
        }
    }

    /// Build what the operation reads. Its operands are loaded, so a fault
    /// has already left with the recipe outstanding.
    pub(super) fn prepare(&self, b: &mut Bytes, i: usize) {
        let (state, build) = self.before[i];
        if build != 0 {
            self.build(b, state, build);
            if self.after[i] == State::Word { b.i32(0); b.set(self.tag); }
        }
        b.1.status = if build == 0 { self.form(state) } else { None };
    }

    /// The operation committed, whichever arm it took.
    pub(super) fn record(&self, b: &mut Bytes, i: usize) {
        let ((state, build), after) = (self.before[i], self.after[i]);
        match after {
            State::Recipe(k) if state != after => { b.i32(k.into()); b.set(self.tag); }
            State::Word if state != State::Word && build == 0 => { b.i32(0); b.set(self.tag); }
            _ => {}
        }
    }

    fn build(&self, b: &mut Bytes, state: State, live: u64) {
        if let Some(form) = self.form(state) { publish(b, form, live); }
    }

    /// Build the word on one edge of a block, or on both before the branch
    /// divides them. The condition is on the operand stack by then.
    pub(super) fn edge(&self, b: &mut Bytes, i: usize, side: Option<usize>) {
        let both = self.edges[i].iter().all(|&e| e != 0);
        let live = match side {
            None if both => self.edges[i][0] | self.edges[i][1],
            Some(side) if !both => self.edges[i][side],
            _ => 0,
        };
        if live == 0 { return; }
        self.build(b, self.after[i], live & ARITHMETIC);
        b.i32(0);
        b.set(self.tag);
    }

    pub(super) fn finish(self, b: &mut Bytes) {
        if self.forms.is_empty() { return; }
        b.local(self.tag);
        b.0.extend([0x04, 0x40]);
        for (j, form) in self.forms.into_iter().enumerate() {
            b.local(self.tag);
            b.i32(j as i32 + 1);
            b.0.extend([0x46, 0x04, 0x40]);
            publish(b, form, ARITHMETIC);
            b.op(0x0b);
        }
        b.op(0x0b);
    }
}
