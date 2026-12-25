//! Finding code worth compiling: rule resolution, reached spans, observed
//! loops and regions, learned plans, and handing requests to the host.
use super::*;

impl Engine {
    pub(super) fn resolve(&mut self, pc: u64) -> Result<(crate::exec::rules::Rule, SpanHandle), Stop> {
        let offset = self.relative_pc(pc).ok_or(Stop::Unsupported)?;
        self.resolve_at(pc, offset, self.memory.fetch_epoch(pc), None)
    }
    #[inline]
    pub(super) fn relative_pc(&self, pc: u64) -> Option<u32> {
        pc.checked_sub(self.window.base).and_then(|n| u32::try_from(n).ok())
    }
    /// Admit the start at `pc` to the graph, if it decodes.
    #[cold]
    #[inline(never)]
    pub(super) fn admit_callee(&mut self, pc: u64) -> bool {
        let Some(offset) = self.relative_pc(pc) else { return false };
        let found = self.window.graph.locate(pc, offset);
        if found.is_some() { return true; }
        let stamp = Stamp::current(&self.memory, &self.index, pc);
        let Ok((rule, handle)) = self.resolve_at(pc, offset, stamp.epoch, None) else { return false };
        let now = Stamp::current(&self.memory, &self.index, pc);
        self.window.graph.admit_located(pc, offset, None, rule, handle, now).is_some()
    }
    #[inline(never)]
    pub(super) fn resolve_at(
        &mut self, pc: u64, offset: u32, epoch: u64, found: Option<NodeId>,
    ) -> Result<(crate::exec::rules::Rule, SpanHandle), Stop> {
        if let Some(handle) = found.and_then(|id| self.window.graph.dependency_at(id, pc))
            && let Some(id) = self.index.refresh(handle, epoch, &mut self.memory)
        {
            self.work.placement_hits += 1;
            return Ok((self.rules.rule(id), handle));
        }
        let placement = self.window.placements.get(offset);
        if let Some(handle) = placement
            && let Some(id) = self.index.refresh(handle, epoch, &mut self.memory)
        {
            self.work.placement_hits += 1;
            return Ok((self.rules.rule(id), handle));
        }
        let image = match &self.environment {
            Environment::Guest(board) => board.image_pc(pc),
            _ => None,
        };
        let (id, handle) = if let Some(at) = image && let Some(id) = self.rules.image.get(at) {
            let n = self.rules.rule(id).length;
            let handle = self.index.place_image(pc, at, id, n, epoch).ok_or(Stop::Capacity)?;
            self.work.rule_hits += 1;
            (id, handle)
        } else {
            let resolved = self.rules.resolve_for_placement(&self.memory, pc, &mut self.work).map_err(|e| match e {
                DecodeError::Fault(f) => Stop::Fault(f),
                DecodeError::TooLong => Stop::TooLong,
                DecodeError::Unsupported => Stop::Unsupported,
            })?;
            let handle = self.index.place(pc, &resolved, epoch, &self.memory).ok_or(Stop::Capacity)?;
            if resolved.contiguous && let Environment::Guest(board) = &self.environment
                && let Some(at) = image.or_else(|| board.image_pc(pc))
            {
                self.rules.image.set(at, resolved.id);
            }
            (resolved.id, handle)
        };
        if !self.window.placements.set(offset, handle) {
            self.discard_unplaceable(handle);
            return Err(Stop::Unsupported);
        }
        if placement.is_none() {
            self.work.unique_starts += 1;
        }
        // Observe-only owners still export discoveries; "consumes" is not
        // an observation permission. Disabled owners need no record copy.
        if self.catalog.publishes_rules() {
            self.catalog.observe(offset, id, self.rules.record_copy(id));
        }
        Ok((self.rules.rule(id), handle))
    }
    #[cold]
    #[inline(never)]
    pub(super) fn discard_unplaceable(&mut self, handle: SpanHandle) {
        self.index.invalidate(handle);
    }

    pub(super) fn bind_image(&mut self, pc: u64) -> bool {
        let Environment::Guest(board) = &self.environment else { return false };
        let Some(plan) = self.code.image_plan(pc, board, &self.rules, &mut self.index,
                                              self.memory.fetch_epoch(pc)) else { return false };
        let Ok((ticket, slot, cursor)) = self.code.reuse_observed(plan, &self.index, &self.memory)
            else { return false };
        self.bind(ticket, slot, cursor)
    }

    /// A second placement of immutable code can acquire its whole known
    /// prefix at once. At a page boundary require a committed execute
    /// translation for the next immutable frame. Never walk ahead or
    /// acquire a start for an instruction split between two pages.
    pub(super) fn extend_image(&mut self, mut node: NodeId, first: crate::exec::rules::Rule) -> bool {
        let Environment::Guest(board) = &self.environment else { return false };
        let mut pc = self.cpu.pc;
        let Some(mut at) = board.image_pc(pc) else { return false };
        let Some(mut handle) = self.window.graph.dependency_at(node, pc) else { return false };
        let stamp = self.window.graph.stamp(node);
        let mut length = first.length;
        let mut terminal = matches!(first.instruction, Instruction::Syscall);
        for _ in 1..64 {
            let next = pc.wrapping_add(u64::from(length));
            let crossing = pc >> 12 != next >> 12;
            if crossing {
                let Some(target) = board.image_pc(next) else { break };
                at = target;
            } else {
                at += u32::from(length);
            }
            if self.rules.image_entries.get(at).is_some() { break; }
            let id = if let Some(id) = self.rules.image.get(at) {
                id
            } else if terminal && !crossing && at & 4095 <= 4096 - 15 {
                // A return to an immutable instruction may become a selector
                // on first publication. Never inspect a second page here.
                let Ok(rec) = self.rules.resolve_for_placement(&self.memory, next, &mut self.work)
                    else { break };
                if !rec.contiguous { break; }
                self.rules.image.set(at, rec.id);
                rec.id
            } else {
                break;
            };
            let rule = self.rules.rule(id);
            if (!rule.can_chain() && !matches!(rule.instruction, Instruction::Syscall))
                || self.code.covers(next, 0, next)
            { break; }
            let Some(offset) = self.relative_pc(next) else { break };
            let Some(h) = (if crossing {
                self.index.place_image(next, at, id, rule.length, stamp.epoch)
            } else {
                self.index.on_page(handle, next, at, id, rule.length)
            }) else { break };
            if crossing && stamp != Stamp::current(&self.memory, &self.index, pc) { break; }
            let Some(to) = self.window.graph.extend_linear(node, next, offset, rule, h, stamp) else { break };
            if matches!(rule.instruction, Instruction::Syscall) {
                terminal = true;
            } else if rule.flags & crate::arch::x86::decode::RULE_SEQ == 0 {
                break;
            }
            length = rule.length;
            (pc, handle, node) = (next, h, to);
        }
        terminal
    }

    /// Only a hosted static launch can service a first-block compile.
    /// Bare synchronous roots and externally owned processes never opt in.
    pub(crate) fn select_root(&mut self) {
        if self.static_process && self.environment.local() && !self.memory.is_external()
            && !self.acknowledged_enabled()
            && self.cpu.pc == self.entry && self.work.unique_starts == 0
        {
            self.entry_proof = EntryProofState::Watch;
        }
    }

    /// Build a bounded, PC-ordered prefix of the newly selected entry.
    /// Preparation has no guest effects. A later unreadable/unsupported byte
    /// ends the prefix; it does not raise an exception for unexecuted code.
    #[cold]
    #[inline(never)]
    pub(super) fn prepare_entry(&mut self, entry: u64) -> bool {
        if self.code.ready(entry, &self.index, &self.memory) {
            return false;
        }
        let mut operations: Vec<Operation> = Vec::new();
        let mut dependencies = Vec::new();
        let mut pc = entry;
        let mut handoffs = 0;
        let root = matches!(self.entry_proof, EntryProofState::Offered { .. });
        let link = root || self.linked.is_some();
        let mut edges = 0u64;
        let mut gaps = 0u64;
        // One bit per possible byte in a 64-instruction x86 prefix. A
        // known destination can extend the walk past a jump, but is not
        // an instruction identity: resolve and authorize it as usual.
        let mut destinations = [0u64; 15];
        let bit = |pc: u64| {
            let delta = pc.wrapping_sub(entry);
            (delta < 15 * 64).then_some(((delta >> 6) as usize, 1u64 << (delta & 63)))
        };
        // A taken initial back edge delimits a local interval. Visit both
        // arms in PC order, then link backward edges to exact starts. The
        // two-level set picks the next forward PC in constant time.
        let mut words = 0u16;
        if root {
            words = 1;
            destinations[0] = 1;
        }
        for _ in 0..u64::BITS {
            if root {
                if words == 0 {
                    break;
                }
                let i = words.trailing_zeros() as usize;
                let word = &mut destinations[i];
                pc = entry + (i as u64 * 64 + u64::from(word.trailing_zeros()));
                *word &= *word - 1;
                if *word == 0 {
                    words &= words - 1;
                }
            }
            if let EntryProofState::Offered { end } = self.entry_proof && pc > end {
                break;
            }
            if pc != entry && self.code.ready(pc, &self.index, &self.memory) {
                if root {
                    return false;
                }
                let last = operations.last_mut().unwrap();
                let handoff = Target::Outside(Exit {
                    pc,
                    kind: ExitKind::Handoff,
                });
                if matches!(last.taken, Target::Outside(e) if e.pc == pc) {
                    last.taken = handoff;
                }
                last.fallthrough = handoff;
                handoffs = 1;
                break;
            }
            let Ok((rule, dependency)) = self.resolve(pc) else {
                if root {
                    return false;
                }
                break;
            };
            if root {
                if !crate::jit::register_only(rule.instruction) {
                    return false;
                }
            } else if !crate::jit::supported(rule.instruction)
                && !(self.linked.is_some() && matches!(rule.instruction, Instruction::Return(_)))
            {
                break;
            }
            let next = pc.wrapping_add(rule.length as u64);
            let target = match rule.instruction {
                Instruction::Branch(_, d) | Instruction::Jump(d) => next.wrapping_add(d as u64),
                _ => next,
            };
            let position = operations.len() as u32;
            // Use the same straight fallthrough as the linked Image after a
            // forward conditional, even if the receipt could not be retained.
            // A raw root still stops at every unconditional transfer or back
            // edge and never acquires the linked driver's RET or call policy.
            let follow = link || (self.shared_fallthrough
                && matches!(rule.instruction, Instruction::Branch(_, d) if d > 0));
            if follow && target != next {
                // Leave an enclosing loop to the ordinary region policy.
                if root && target < entry {
                    return false;
                }
                edges |= 1u64 << position;
                let after = if root { pc } else { next };
                if target > after && let Some((word, mask)) = bit(target) {
                    destinations[word] |= mask;
                    if root {
                        words |= 1 << word;
                    }
                }
            }
            if root && !matches!(rule.instruction, Instruction::Jump(_))
                && let Some((word, mask)) = bit(next)
            {
                destinations[word] |= mask;
                words |= 1 << word;
            }
            if let Some(last) = operations.last_mut() {
                let inside = Target::Inside(position);
                // The fallthrough is now in this module. Resolve any other
                // direct edge only after all authorized starts are known.
                if matches!(last.taken, Target::Outside(e) if e.pc == pc) {
                    last.taken = inside;
                }
                if matches!(last.fallthrough, Target::Outside(e) if e.pc == pc) {
                    last.fallthrough = inside;
                } else {
                    gaps |= 1u64 << (position - 1);
                }
            }
            operations.push(Operation {
                pc,
                rule,
                taken: Target::Outside(Exit {
                    pc: target,
                    kind: ExitKind::Cold,
                }),
                fallthrough: Target::Outside(Exit {
                    pc: next,
                    kind: ExitKind::Cold,
                }),
            });
            dependencies.push(dependency);
            if root {
                continue;
            }
            // The next byte after JMP need not be dead: in a diamond
            // it is the other arm of a preceding conditional. Continue
            // only on a prior edge. A zero-displacement jump by itself
            // remains an independent placement and scheduling boundary.
            let stop = match rule.instruction {
                Instruction::Jump(_) => {
                    self.linked.is_none()
                        || !bit(next).is_some_and(|(word, mask)| destinations[word] & mask != 0)
                }
                Instruction::Branch(..) => !follow,
                Instruction::Return(_) | Instruction::Push(_, _) | Instruction::Pop(_, _) => true,
                _ => false,
            };
            if stop {
                break;
            }
            pc = next;
        }
        if operations.is_empty() {
            return false;
        }
        if let EntryProofState::Offered { end } = self.entry_proof {
            let last = operations.last().unwrap();
            if last.pc != end || !matches!(last.taken, Target::Outside(e) if e.pc == entry) {
                return false;
            }
        }
        // Do not install an incomplete speculative prefix in front of a
        // possible closed register chain. Let the real edge prove its extent
        // instead. A zero-displacement JMP is a placement boundary.
        if !root && self.linked.is_some()
            && (operations.len() == u64::BITS as usize
                || matches!(operations.last().unwrap().rule.instruction,
                    Instruction::Jump(d) if d > 0))
            && handoffs == 0
            && !matches!(operations.last().unwrap().taken, Target::Outside(e)
                if self.code.ready(e.pc, &self.index, &self.memory))
            && crate::jit::unfinished_register_chain(&operations, |target| {
                self.resolve(target).ok().map(|(rule, _)| rule.instruction)
            })
            && let Some(link) = self.linked.as_mut()
        {
            // A positive JMP inside the observed chain must not acquire
            // a new speculative entry between the header and the DEC.
            link.at = None;
            return false;
        }
        // Interleaved starts need not be consecutive in byte order.
        while gaps != 0 {
            let i = gaps.trailing_zeros() as usize;
            gaps &= gaps - 1;
            if let Target::Outside(exit) = operations[i].fallthrough
                && let Ok(j) = operations.binary_search_by_key(&exit.pc, |op| op.pc)
            {
                let inside = Target::Inside(j as u32);
                operations[i].fallthrough = inside;
                if matches!(operations[i].taken, Target::Outside(e) if e.pc == exit.pc) {
                    operations[i].taken = inside;
                }
            }
        }
        // The linear prefix is strictly PC-ordered. An exact start has its
        // own checked dependency, not merely an address in another encoding.
        // An overlapping stream must earn its own exact dependencies.
        let mut overlaps = 0u64;
        let has_edges = edges != 0;
        while edges != 0 {
            let i = edges.trailing_zeros() as usize;
            edges &= edges - 1;
            if let Target::Outside(exit) = operations[i].taken {
                if let Ok(j) = operations.binary_search_by_key(&exit.pc, |op| op.pc) {
                    operations[i].taken = Target::Inside(j as u32);
                } else if entry < exit.pc && exit.pc < operations.last().unwrap().pc {
                    overlaps |= 1u64 << i;
                }
            }
        }
        if overlaps != 0 {
            if root {
                return false;
            }
            self.join_overlaps(&mut operations, &mut dependencies, overlaps);
        }
        let plan = Plan {
            entry,
            operations,
            dependencies,
            handoffs, fanout: Vec::new(), tree: false,
        };
        // The same immutable plan needs the same bytecode even after the
        // receipt table fills. Admission and prior hits cannot select a body.
        if !root
            && self.code.templates_enabled
            && let Some(shape) = crate::jit::template::Shape::of(&plan)
        {
            return self.code.prepare_template(plan, shape);
        }
        if root && !plan.ordered_countdown_work(&self.cpu).is_some_and(|work| self.hot.initial_demand(work)) {
            self.entry_proof = EntryProofState::Unproved {
                head: entry, end: plan.operations.last().unwrap().pc, epoch: self.memory.code_epoch(),
            };
            return false;
        }
        self.code.prepare_with_cursor(plan, has_edges)
    }
    /// Admit an alternate straight stream only if it rejoins an exact
    /// authorized start inside this prefix. A byte offset is a lookup key,
    /// never a decode or an authorization. Keep the terminal operation last.
    #[cold]
    #[inline(never)]
    pub(super) fn join_overlaps(
        &mut self,
        ops: &mut Vec<Operation>,
        dependencies: &mut Vec<SpanHandle>,
        mut edges: u64,
    ) {
        const LIMIT: usize = u64::BITS as usize;
        const UNKNOWN: u8 = u8::MAX;
        const DECLINED: u8 = LIMIT as u8;
        let entry = ops[0].pc;
        let end = ops.last().unwrap().pc;
        let original = ops.len();
        // At most 15 bytes per original instruction. Only this cold case
        // needs the temporary byte index, not an owner or dispatch table.
        let mut starts = [UNKNOWN; LIMIT * 15];
        let offset = |pc| (pc - entry) as usize;
        for (i, op) in ops.iter().enumerate() {
            starts[offset(op.pc)] = i as u8;
        }
        while edges != 0 {
            let from = edges.trailing_zeros() as usize;
            edges &= edges - 1;
            let Target::Outside(exit) = ops[from].taken else { continue };
            let first = ops.len();
            let mut pc = exit.pc;
            while starts[offset(pc)] == UNKNOWN && ops.len() < LIMIT {
                starts[offset(pc)] = DECLINED;
                if self.code.ready(pc, &self.index, &self.memory) {
                    break;
                }
                let Ok((rule, dependency)) = self.resolve(pc) else { break };
                if !crate::jit::supported(rule.instruction)
                    || matches!(rule.instruction, Instruction::Jump(_) | Instruction::Branch(..)
                        | Instruction::Push(..) | Instruction::Pop(..))
                    || u64::from(rule.length) > end - pc
                {
                    break;
                }
                let inside = Target::Inside(ops.len() as u32 + 1);
                ops.push(Operation { pc, rule, taken: inside, fallthrough: inside });
                dependencies.push(dependency);
                pc += u64::from(rule.length);
            }
            let join = starts[offset(pc)];
            if join >= DECLINED {
                ops.truncate(first);
                dependencies.truncate(first);
                continue;
            }
            let target = if first == ops.len() {
                join
            } else {
                let last = ops.last_mut().unwrap();
                last.taken = Target::Inside(join.into());
                last.fallthrough = last.taken;
                for (i, op) in ops.iter().enumerate().skip(first) {
                    starts[offset(op.pc)] = i as u8;
                }
                first as u8
            };
            ops[from].taken = Target::Inside(target.into());
        }
        if ops.len() == original {
            return;
        }
        // Preserve the ordered plan invariant used at early exits and cuts.
        // Renumber only indices, never PCs or their aligned span handles.
        let mut position = [0u8; LIMIT];
        let mut next = 0;
        for &i in &starts[..=offset(end)] {
            if i < DECLINED {
                position[i as usize] = next;
                next += 1;
            }
        }
        for op in ops.iter_mut() {
            for target in [&mut op.taken, &mut op.fallthrough] {
                if let Target::Inside(i) = target {
                    *i = position[*i as usize].into();
                }
            }
        }
        for i in 0..ops.len() {
            while i != position[i] as usize {
                let j = position[i] as usize;
                position.swap(i, j);
                ops.swap(i, j);
                dependencies.swap(i, j);
            }
        }
    }
    pub(crate) fn observe_learning(&mut self, consume: bool) -> bool {
        if self.memory.is_external() || self.work.units != 0 {
            return false;
        }
        self.catalog.enable(consume)
    }
    pub(crate) fn retain_private_recipes(&mut self) -> bool {
        self.static_process && self.environment.local() && !self.memory.is_external()
            && self.work.units == 0 && self.catalog.enable_recipe_retention()
    }
    pub(crate) fn enable_templates(&mut self) -> bool {
        if self.work.units != 0 || !self.catalog.is_enabled() || self.code.templates_enabled {
            return false;
        }
        self.code.templates_enabled = true;
        true
    }
    /// Import only the private preparation channel of this owned Image. Rule
    /// records confer content knowledge, not placement or executable authority.
    pub(crate) fn import_learning(&mut self, artifact: u32, bytes: &[u8]) -> bool {
        if self.memory.is_external() || self.work.units != 0 {
            return false;
        }
        let accepted = if artifact == 0 {
            if let Some(records) = crate::cache::preparation_records::read_rules(bytes) {
                records.into_iter().all(|record| self.rules.learn(record))
            } else {
                false
            }
        } else if let Some(record) = crate::cache::preparation_records::read_plan(bytes) {
            self.code.learn(artifact, record)
        } else {
            false
        };
        if !accepted {
            self.learning_rejected += 1;
        }
        accepted
    }
    pub(crate) fn import_bundle(&mut self, bytes: &[u8]) -> bool {
        if self.memory.is_external() || self.work.units != 0 {
            return false;
        }
        let Some((rules, plans)) = crate::cache::preparation_records::read_bundle(bytes) else {
            self.learning_rejected += 1;
            return false;
        };
        let mut accepted = true;
        for record in rules {
            accepted &= self.rules.learn(record);
        }
        for (id, record) in plans {
            accepted &= self.code.learn(id, record);
        }
        if !accepted {
            self.learning_rejected += 1;
        }
        accepted
    }
    pub(crate) fn export_plan(&self) -> Vec<u8> {
        if let Some(shape) = self.code.pending_shape() {
            return shape.receipt();
        }
        self.code
            .pending_record(&self.index, &self.rules)
            .map(|record| crate::cache::preparation_records::plan_bytes(&record))
            .unwrap_or_default()
    }
    pub(crate) fn pending_artifact(&self) -> u32 {
        self.code.pending_artifact()
    }
    pub(crate) fn learning_rejected(&self) -> u64 {
        self.learning_rejected
    }
    #[cold]
    #[inline(never)]
    pub(super) fn restore_observed(&mut self, pc: u64) -> bool {
        let before = self.work.decoded;
        let restored = self.restore_entry(pc);
        if let Some(h) = self.linked.as_mut() {
            h.prepared_decodes += self.work.decoded - before;
        }
        restored
    }
    #[cold]
    #[inline(never)]
    pub(super) fn restore_entry(&mut self, pc: u64) -> bool {
        if self.code.ready(pc, &self.index, &self.memory) {
            return false;
        }
        let Some((artifact, record)) = self.code.learned_plan(pc) else {
            return self.code.has_templates() && self.restore_template(pc);
        };
        let mut plan = record.plan();
        // A prior owner's byte observations are not present-owner permissions.
        // Rejection here is a cache miss, never an exception for an unvisited PC.
        for (op, expected) in &record.operations {
            let Ok((rule, handle)) = self.resolve(op.pc) else {
                self.learning_rejected += 1;
                self.code.forget_learned(pc);
                return false;
            };
            let id = self
                .index
                .get(handle)
                .expect("newly resolved dependency is live");
            if rule != expected.rule || self.rules.record_copy(id).bytes != expected.bytes {
                self.learning_rejected += 1;
                self.code.forget_learned(pc);
                return false;
            }
            plan.dependencies.push(handle);
        }
        self.code.reuse(plan, artifact)
    }
    pub(crate) fn set_catalog_scope(&mut self, image: u64, reader: u64, incarnation: u64) -> bool {
        self.catalog.set_scope(image, reader, incarnation)
    }
    pub(crate) fn catalog_pause_empty(&mut self, scope: [u64; 3]) -> bool {
        self.work.units == 0 && self.catalog.pause_empty(scope)
    }
    pub(crate) fn catalog_resume_consuming(&mut self, image: u64, reader: u64, incarnation: u64) -> bool {
        self.catalog.resume_consuming(image, reader, incarnation)
    }
    /// Never restore this start again in this process.
    pub(super) fn forget_plan(&mut self, pc: u64) {
        self.code.forget_learned(pc);
        if let Some(at) = self.relative_pc(pc) && let Some(id) = self.catalog.plan_at(at) {
            self.catalog.forget_plan(at, id);
        }
    }
    pub(crate) fn catalog_request(&self) -> Option<crate::cache::Request> {
        self.catalog.request()
    }
    pub(crate) fn catalog_invalidate(&mut self, bucket: u32, slot: u8) {
        self.catalog.invalidate(bucket, slot);
    }
    pub(crate) fn catalog_export(&mut self) -> Vec<u8> {
        self.catalog.export()
    }
    pub(crate) fn catalog_plan_entry(&self) -> Option<u32> {
        u32::try_from(self.code.pending_entry()?.checked_sub(self.window.base)?).ok()
    }
    pub(crate) fn catalog_import(&mut self, token: u64, total: usize, bytes: Vec<u8>) -> bool {
        let Some(imported) = self.catalog.import(token, total, bytes) else {
            return false;
        };
        let accepted = match imported {
            crate::cache::Imported::None => true,
            crate::cache::Imported::Rules(chunk, records) => {
                let mut ok = true;
                for (content, record) in records {
                    if let Some(id) = self.rules.learn_id(record) {
                        ok &= self.catalog.installed_rule(content, id);
                    } else {
                        ok = false;
                    }
                }
                self.catalog.complete_chunk(chunk, ok);
                ok
            }
            crate::cache::Imported::Plan(id, offset, bytes) => {
                let ok = if let Some(shape) = crate::jit::template::Shape::read(&bytes) {
                    self.code.learn_shape(id, shape)
                } else if let Some(record) = crate::cache::preparation_records::read_plan(&bytes) {
                    if record.entry != self.window.base + u64::from(offset) {
                        false
                    } else {
                        let mut ok = true;
                        for (_, rule) in &record.operations {
                            ok &= self.rules.learn(rule.clone());
                        }
                        ok & self.code.learn(id, record)
                    }
                } else {
                    false
                };
                self.catalog.complete_plan(id, ok);
                ok
            }
        };
        if !accepted {
            self.learning_rejected += 1;
        }
        true
    }
    pub(crate) fn enable_entry(&mut self) -> bool {
        let enabled = self.static_process && !self.call_pending && self.work.units == 0
            && self.environment.local() && !self.acknowledged_enabled()
            && self.entry_code.as_mut().is_none_or(|entry| entry.activate(&mut self.rules));
        // An owner with no resident prefix can still explicitly activate.
        // Linked-loop permission alone is not this entry contract.
        self.checked_entry_activated |= enabled;
        enabled
    }

    #[inline]
    pub(super) fn watch_prefix(&mut self, op: Instruction) {
        if matches!(self.entry_proof, EntryProofState::Watch | EntryProofState::Confirm { .. })
            && (self.work.units >= 64 || !crate::jit::register_only(op))
        {
            self.entry_proof = EntryProofState::Off;
        }
    }
    /// A scheduler hint never changes an explicit caller grant.
    pub(crate) fn next_grant(&self) -> u32 {
        let wanted = self.code.wanted.take();
        if wanted != 0 && !self.call_pending && self.terminal.is_none() { return wanted; }
        if !self.checked_cut_mode() || self.call_pending || self.terminal.is_some() { return 0; }
        self.entry_code.as_ref().map_or(0, |e| e.next_grant(&self.cpu, &self.memory, &self.index))
    }

    pub(super) fn checked_cut_mode(&self) -> bool {
        self.static_process && self.code.uses_resident_entries() && self.linked.is_some()
            && self.memory.local_read_scope() && self.environment.local()
            && !self.acknowledged_enabled() && self.entry_proof != EntryProofState::Bound
    }

    #[inline]
    pub(super) fn can_prepare_reached(&mut self, previous_starts: u64) -> bool {
        previous_starts != self.work.unique_starts && self.checked_cut_mode()
            && self.cpu.flags & (1 << 8) == 0
            && !self.code.ready(self.cpu.pc, &self.index, &self.memory)
    }

    pub(super) fn admit_reached_span(&mut self, instruction: Instruction, node: NodeId)
        -> Result<bool, CutRefusal>
    {
        let known = self.window.graph.dependency_at(node, self.cpu.pc)
            .and_then(|handle| self.index.get(handle)).map(|id| (&self.rules, id));
        crate::jit::entry::Binding::remember_reached_span(
            &mut self.entry_code, &self.memory, &mut self.index, self.cpu.pc, instruction,
            &mut self.work, known, self.checked_entry_activated, &self.cpu.registers,
        )
    }

    pub(super) fn prepare_reached_word_fold(&mut self, instruction: Instruction) -> Option<Stop> {
        use crate::arch::x86::decode::{Address, Operand, Width};
        if !matches!(instruction, Instruction::Mov(Width::Qword, Operand::Register(_), Operand::Memory(Address {
            base: Some(_), index: None, displacement: 0, rip: false, segment: crate::arch::x86::decode::Segment::Flat, narrow: false, ..
        }))) {
            return None;
        }
        let pc = self.cpu.pc;
        let plan = crate::jit::word_loop::WordLoop::fold_at(pc, |address| self.resolve(address).ok())?;
        let backedge = plan.operations.last()?.pc;
        if !self.code.prepare(plan) { return None; }
        // The exact reached entry is also the owning continuation. A
        // grant ending at a word's interior resumes this same version.
        self.linked.as_mut()?.at = Some(pc);
        Some(Stop::PreparationRequested { header: pc, backedge })
    }

    #[cold] #[inline(never)]
    pub(super) fn after_branch(&mut self, pc: u64, target: u64, cc: Option<u8>) -> Option<Stop> {
        if self.entry_code.as_ref().is_some_and(|entry| entry.has_checked_cut(self.cpu.pc)) {
            // The paid predecessor reached this owner. Do not queue a
            // competing preparation ahead of exact checked dispatch.
            return None;
        }
        if let EntryProofState::Unproved { head, end, epoch } = self.entry_proof {
            if epoch != self.memory.code_epoch() || self.cpu.pc < head || self.cpu.pc > end {
                self.entry_proof = EntryProofState::Off;
            } else if self.cpu.pc == target && target == head && pc == end {
                return None;
            }
        }
        if self.cpu.pc == target && target <= pc
            && matches!(self.entry_proof, EntryProofState::Watch | EntryProofState::Confirm { .. })
        {
            let first = self.entry_proof == EntryProofState::Watch;
            let same = self.entry_proof == EntryProofState::Confirm { head: target, end: pc };
            self.entry_proof = EntryProofState::Off;
            if (first || same) && target >= self.entry && pc - target < 15 * 64
                && let Some((estimate, complete)) = self.window.graph.countdown_work(target, pc, &self.cpu)
                && self.hot.initial_demand(estimate)
            {
                if complete {
                    self.entry_proof = EntryProofState::Offered { end: pc };
                    self.cold_entry = Some(target);
                    return None;
                }
                // One more real lap can expose the alternate arm, without
                // speculative fetch, emission, or an unbounded graph scan.
                if first {
                    self.entry_proof = EntryProofState::Confirm { head: target, end: pc };
                }
            } else if self.code.uses_resident_entries() && (first || same)
                && target >= self.entry && pc - target < 15 * u64::BITS as u64
                && self.window.graph.returned_countdown(target, pc, &self.cpu).is_some_and(|work| self.hot.initial_demand(work))
            {
                // The observed return justifies checking this actual
                // interval. The ordered plan still has to prove every edge.
                self.entry_proof = EntryProofState::Offered { end: pc };
                self.cold_entry = Some(target);
                return None;
            }
        }
        let lap = self.hot.observe_branch(pc, target, self.cpu.pc == target, self.work.retired)?;
        self.review_return(pc, target, cc, lap)
    }

    pub(super) fn review_return(
        &mut self, pc: u64, target: u64, cc: Option<u8>, returned: crate::exec::profile::LoopReturn,
    ) -> Option<Stop> {
        // An arm in a different page may be the last missing
        // execute grant. Retry once when this edge first returns.
        if returned.first && target < pc && pc >> 12 != target >> 12 && self.bind_image(target) {
            return None;
        }
        if returned.review && target < pc && matches!(cc, Some(2..=7)) {
            self.stream = Some((target, pc));
        }
        if returned.evaluate_reached && target < pc && self.code.allows_direct_loops()
            && self.prepare_observed_loop(target, pc, cc == Some(5), &returned)
        {
            self.work.promoted += 1;
            return Some(Stop::PreparationRequested { header: target, backedge: pc });
        }
        // A single immutable page can pay for its own lap across
        // short calls. Do not charge the caller or traverse its exits.
        let recurring = returned.recurring && target < pc && target >> 12 == pc >> 12
            && matches!(&self.environment, Environment::Guest(b) if self.window.graph.node_at(target)
                .and_then(|node| self.window.graph.dependency_at(node, target))
                .and_then(|h| b.image_start(target, h, &self.index)).is_some());
        // A removed version can re-enter ordinary planning once,
        // on an actual return in an earned review window.
        if (returned.ordinary || recurring || returned.review && self.code.take_revocation(target))
            && self.prepare_region(target, Some(pc), recurring)
        {
            self.work.promoted += 1;
            return Some(Stop::PreparationRequested { header: target, backedge: pc });
        }
        None
    }
    // Both attempts return true only after consuming work. A refusal at a
    // checked PC stops here, even when another execution path is available.
    pub(super) fn run_entry(&mut self, left: &mut u32, checked: bool) -> Result<bool, Stop> {
        let pc = self.cpu.pc;
        let ordinary = self.resident_once.is_none() && self.cold_entry.is_none()
            && self.entry_proof != EntryProofState::Bound
            && self.environment.local() && !self.acknowledged_enabled();
        if !checked && !ordinary {
            return Ok(false);
        }
        let Some(entry) = &mut self.entry_code else {
            // The caller tests this very binding before setting checked.
            debug_assert!(!checked);
            return Ok(false);
        };
        let result = entry.run(
            &mut self.cpu, &mut self.memory, &self.index, *left,
            self.entry_proof == EntryProofState::Watch, self.serviced, &mut self.work, &mut self.hot,
        ).map_err(Stop::CutRefused)?;
        let Some((rest, end)) = result.filter(|&(rest, _)| rest < *left) else {
            return if checked { Err(Stop::CutRefused(CutRefusal::Entry)) } else { Ok(false) };
        };

        // Discard hints for this PC only after the checked entry succeeded.
        if checked {
            if self.resident_once == Some(pc) { self.resident_once = None; }
            if self.cold_entry == Some(pc) { self.cold_entry = None; }
        }
        PaidWork::completed(*left - rest).record(left, &mut self.work);
        if self.compile_entries && entry.frontier.binary_search(&self.cpu.pc).is_ok() {
            self.cold_entry = Some(self.cpu.pc);
        }
        if end != 0 || self.work.units >= 64 {
            self.entry_proof = EntryProofState::Off;
            if end != 0 && self.work.units <= 64 && self.cpu.pc >= self.entry
                && let Some(estimate) = entry.demand(&self.cpu, end)
                && self.hot.initial_demand(estimate)
            {
                self.entry_proof = EntryProofState::Offered { end };
                self.cold_entry = Some(self.cpu.pc);
            }
        }
        Ok(true)
    }

    pub(crate) fn can_group(&self) -> bool {
        self.cpu.flags & ((1 << 8) | (1 << 16) | (1 << 18)) == 0
    }

    // Every multi-instruction or multi-element grant ends at the next
    // observable device edge, including an interrupt shadow.
    pub(super) fn execution_limit(&self, left: u32) -> u32 {
        match &self.environment {
            Environment::Guest(b) => b.grant(self.cpu.flags, self.work.units, left),
            _ => left,
        }
    }

    #[cold]
    #[inline(never)]
    pub(super) fn acquire_cold_entry(&mut self, entry: u64) -> bool {
        let root = matches!(self.entry_proof, EntryProofState::Offered { .. });
        let before = (self.code.work, self.work.decoded);
        let restored = self.restore_entry(entry);
        if self.catalog.request().is_some() {
            return false;
        }
        if !root && self.follows() && let Some(h) = self.linked.as_mut() {
            h.at = Some(entry);
        }
        let prepared = restored || self.prepare_entry(entry);
        if let Some(h) = self.linked.as_mut() {
            let after = self.code.work;
            let misses = self.work.decoded - before.1;
            h.prepared_decodes += misses;
            if let Some(m) = h.meter.as_mut() {
                m[0] += after.requests - before.0.requests;
                m[1] += after.builds - before.0.builds;
                m[2] += misses;
                m[3] += after.emitted - before.0.emitted;
            }
        }
        if root && !matches!(self.entry_proof, EntryProofState::Unproved { .. }) {
            self.entry_proof = if prepared { EntryProofState::Bound } else { EntryProofState::Off };
        }
        if prepared {
            self.cold_pending = true;
        }
        prepared
    }

    // Only an attempted optimized region enters this path. It is hot once
    // that region is installed, so keep the body separate, not marked cold.
    #[inline(never)]
    pub(super) fn account_compiled(
        &mut self, execution: &crate::exec::blocks::Executed, left: &mut u32, linked: bool,
    ) -> Result<bool, Stop> {
        let ran = execution.retired;
        if execution.paid > 0 {
            PaidWork { paid: execution.paid, retired: ran }.record(left, &mut self.work);
            self.work.compiled_retired += u64::from(ran - execution.assisted);
            self.work.compiled_entries += 1;
        }
        if execution.stack_transfer {
            self.hot.leave();
        }
        if let Some(fault) = &execution.fault {
            if self.deliver_exception(fault) {
                let _ = PaidAttempt::start(left, &mut self.work);
                return Ok(true);
            }
            return Err(TerminalFaultCharge(fault.clone()).stop(&mut self.work));
        }
        if execution.paid > 0 {
            if self.entry_proof == EntryProofState::Bound
                && self.entry_code.as_ref().is_some_and(|entry| entry.has_checked_cut(self.cpu.pc))
            {
                // A compiled grant could not execute a protected member;
                // this was a real outside successor, not its bound cursor.
                self.entry_proof = EntryProofState::Off;
            }
            if linked && let Some(h) = &mut self.linked && h.at.is_some() {
                // Only a cut by the caller's budget still owes a resumption.
                h.at = (self.work.units < crate::exec::FOLLOWED || *left == 0).then_some(self.cpu.pc);
                if execution.outside_direct && h.at.is_some() {
                    self.cold_entry = Some(self.cpu.pc);
                }
            }
            return Ok(true);
        }
        Ok(false)
    }

    #[cold]
    #[inline(never)]
    pub(super) fn prepare_observed_loop(
        &mut self, entry: u64, closing: u64, jnz: bool, returned: &crate::exec::profile::LoopReturn,
    ) -> bool {
        use crate::exec::profile::ReachedLap;
        if !self.static_process || self.linked.is_none() || !self.environment.local()
            || self.acknowledged_enabled() || !self.memory.local_read_scope()
        {
            return false;
        }
        let revisit = if jnz {
            match self.hot.reached_lap(returned, &self.cpu.registers) {
                ReachedLap::Discover => None,
                ReachedLap::Offer(plan) => Some(plan),
                ReachedLap::NoOffer => return false,
            }
        } else if returned.first {
            None
        } else {
            return false;
        };
        let code = &mut self.code;
        if code.ready(entry, &self.index, &self.memory) {
            return false;
        }
        if let Some(plan) = revisit
            && plan.entry == entry
            && self.index.permissions(&plan.dependencies, &self.memory).is_some()
        {
            return code.prepare(plan);
        }
        // Prove the same reached lap before choosing how to execute it.
        // Neither padding nor a long vector body requires an open CFG walk.
        if jnz && let Some(plan) = self.window.graph.observed_register_lap(
            entry, closing, &self.index, true, |pc| code.ready(pc, &self.index, &self.memory),
        ) {
            if let Some(demand) = plan.countdown_demand() {
                if self.hot.initial_demand(demand.work(&self.cpu.registers)) {
                    return code.prepare(plan);
                }
                self.hot.defer_lap(returned, plan, demand);
            }
            return false;
        }
        if !returned.first {
            return false;
        }
        let Some(plan) = self.window.graph.observed_word_copy(
            entry, &self.index, |pc| code.ready(pc, &self.index, &self.memory),
            |shape| {
                // Each of the next complete, taken laps contributes
                // six retirements. Exclude the final untaken branch.
                let count = self.cpu.registers[shape.counter as usize] & shape.width.mask();
                let laps = crate::exec::profile::COLD_WORK.div_ceil(6);
                count > laps && self.cpu.flags & ((1 << 8) | (1 << 18)) == 0
                    && self.memory.stable_copy_prefix(
                        self.cpu.registers[shape.source as usize],
                        self.cpu.registers[shape.destination().map_or(0, usize::from)],
                        laps * 8, &self.index)
            },
        ) else { return false };
        code.prepare(plan)
    }

    // A graph can outlive a page mapping. Discard stale observations
    // before emitting bytes. An asynchronous bind still needs its own
    // check after the host returns the compiled module.
    pub(super) fn offer_observed(&mut self, plan: crate::jit::region::Plan) -> bool {
        let entry = plan.entry;
        let plan = match self.code.reuse_observed(plan, &self.index, &self.memory) {
            Ok((ticket, slot, cursor)) => {
                self.bind(ticket, slot, cursor);
                return false;
            }
            Err(plan) => plan,
        };
        if !self.code.prepare_observed(plan, &self.index, &self.memory) {
            return false;
        }
        // The same header may also become a bridge while its owner
        // continues resident execution without binding the offer.
        if let Some(id) = self.window.graph.node_at(entry) {
            self.window.graph.requested(id);
        }
        true
    }

    #[cold]
    #[inline(never)]
    pub(super) fn prepare_region(&mut self, entry: u64, backedge: Option<u64>, local_lap: bool) -> bool {
        if self.rules.mode == crate::arch::x86::decode::Mode::Protected { return false; }
        let bridge = backedge.is_none();
        // The caller just checked the arriving bridge before recording the offer.
        if !bridge && self.code.ready(entry, &self.index, &self.memory) {
            return false;
        }
        let allow_local = !bridge && self.static_process && self.linked.is_some()
            && self.environment.local() && !self.acknowledged_enabled()
            && self.memory.local_read_scope();
        let code = &mut self.code;
        if let Some(end) = backedge
            && let Some(plan) = self.window.graph.observed_register_lap(
                entry, end, &self.index, allow_local,
                |pc| code.ready(pc, &self.index, &self.memory),
            )
            && (plan.owner_local() || plan.is_register_lap())
        {
            return self.offer_observed(plan);
        }
        let Some(plan) = self.window.graph.walk_seen_edges(
            entry, &self.index, allow_local, None, backedge.filter(|_| local_lap), Some(&self.memory),
            |pc| code.ready(pc, &self.index, &self.memory),
        ) else {
            return false;
        };
        if local_lap && !plan.returns_to_entry() { return false; }
        // The walk already stopped at every checked handoff. No need
        // to resolve the final direct branch a second time.
        if plan.handoffs == 0 && !plan.worth_dispatch()
            && !plan.operations.iter().any(|op| matches!(op.rule.instruction, Instruction::Syscall))
            && !plan.returns_to_entry() && (bridge || !plan.has_backedge())
            && !(bridge && self.window.graph.sustained(entry))
        {
            if bridge { self.window.graph.wait_for_edges(&plan); }
            return false;
        }
        self.offer_observed(plan)
    }
    /// A synchronous raw owner may decline optional hot compilation. Progress
    /// then comes from one real resident operation, not repeated preparation at
    /// the same PC. A zero budget preserves this one-operation choice.
    pub fn decline_preparation(&mut self, request: u64) -> bool {
        if let Some(declined) = self.decline_handoff(request) {
            return declined;
        }
        if !self.code.decline(request) {
            return false;
        }
        self.cold_pending = false;
        self.resident_once = Some(self.cpu.pc);
        true
    }
    pub fn pending_bytes(&self) -> &[u8] {
        self.code.bytes()
    }
    pub fn pending_request(&self) -> u64 {
        self.code.request()
    }
    pub(crate) fn retain_preparation(&mut self, request: u64, artifact: u32) -> bool {
        if request == 0 || self.code.request() != request || artifact == 0 {
            return false;
        }
        if let Some(shape) = self.code.pending_shape() {
            return self.code.retain_shape(artifact, shape);
        }
        let Some(record) = self.code.pending_record(&self.index, &self.rules) else {
            return false;
        };
        self.code.learn(artifact, record)
    }
    /// The owner has filled a private Wasm slot. Only Code::bind may publish
    /// it after rechecking this pending ticket and every live dependency.
    /// An immutable shared recipe is a candidate, never execution permission.
    pub fn bind(
        &mut self,
        request: u64,
        slot: u32,
        cursor: bool,
    ) -> bool {
        if !self.validate_handoff_reply(request) {
            return false;
        }
        let entry = self.code.pending_entry();
        let template = self
            .code
            .pending_shape()
            .map(|_| self.code.pending_artifact());
        let trace = self.code.pending_trace();
        let was_cold = self.cold_pending;
        self.cold_pending = false;
        let current = request != 0 && self.code.request() == request;
        if !self.code.bind(
            request,
            slot,
            &mut self.index,
            &self.memory,
            cursor,
        ) {
            if current {
                if let Some(pc) = entry {
                    self.code.forget_learned(pc);
                    if let Some(id) = template
                        && let Some(offset) = self.relative_pc(pc)
                    {
                        self.code.forget_shape(pc);
                        self.catalog.forget_plan(offset, id);
                    }
                }
            }
            return false;
        }
        if was_cold {
            if let Some(m) = self.linked.as_mut().and_then(|h| h.meter.as_mut()) {
                m[4] += 1;
            }
        }
        if trace {
            for window in &self.recent {
                if let Some((code, _)) = &window.cached { code.unlink(entry.unwrap()); }
            }
            return true;
        }
        if let Some((plan, heads)) = entry.and_then(|pc| self.code.bound_plan(pc)) {
            if let Environment::Guest(board) = &self.environment
                && let Some(&head) = plan.dependencies.first()
                && let Some(at) = board.image_start(plan.entry, head, &self.index)
            {
                self.rules.image_entries.set(at, Code::image_bucket(plan) as u32);
            }
            for window in &self.recent {
                if let Some((code, _)) = &window.cached {
                    code.unlink(plan.entry);
                    for head in heads.iter().skip(1) {
                        code.unlink(plan.operations[head.ordinal as usize].pc);
                    }
                }
            }
            self.window.graph.compiled(request, plan, heads);
        }
        true
    }
    pub fn released_slot(&mut self) -> Option<u32> {
        self.code.released()
    }
    pub fn entry_version(&self, pc: u64) -> Option<(u64, u64)> {
        self.code.entry(pc)
    }
    pub fn region_work(&self) -> crate::jit::region::Work {
        self.window.graph.work
    }
    pub fn code_work(&self) -> crate::exec::blocks::CompilationCounters {
        self.code.work
    }
    pub fn map_stack(&mut self, base: u64, pages: u32) -> Result<(), Stop> {
        let end = base
            .checked_add(pages as u64 * 4096)
            .ok_or(Stop::Capacity)?;
        self.memory.install_stack(base, pages, &mut self.index, None)
            .map_err(|_| Stop::Capacity)?;
        self.cpu.registers[4] = end;
        Ok(())
    }
}
