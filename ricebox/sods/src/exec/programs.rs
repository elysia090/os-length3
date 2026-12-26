//! The programs of one run: the one it starts with and every static ELF
//! among the declared files. Each gets addresses of its own, so all their
//! read-only pages stay mapped in every process and one translation serves
//! whoever runs the program. A new image then needs only its writable
//! pages. A program linked to addresses that another one has instead
//! replaces everything.
use super::*;
use crate::system::linux::elf::Image;
use std::collections::BTreeMap;

/// Room for the heap behind the first program.
const HEAP: u64 = 256 << 20;
/// Where mappings of a process start.
const MAPPINGS: u64 = 0x7000_0000;

struct Program { image: Image, heap: u64, alone: bool }

#[derive(Default)]
pub(crate) struct Programs {
    all: Vec<Program>,
    /// Programs by the inode of their file.
    files: BTreeMap<u64, usize>,
    /// The pages that every process keeps, in order.
    kept: Vec<(u64, u64)>,
}

impl Programs {
    pub(super) fn first(image: Image) -> Self {
        let kept = image.read_only().map(|s| s.pages()).collect();
        let heap = image.end();
        Self { all: vec![Program { image, heap, alone: false }], files: BTreeMap::new(), kept }
    }
    pub(super) fn kept(&self) -> &[(u64, u64)] { &self.kept }
    pub(super) fn of_file(&self, inode: u64) -> Option<usize> { self.files.get(&inode).copied() }
}

impl Engine {
    /// Make every executable static ELF among the declared files a program.
    /// Others stay files that nothing can run.
    pub(super) fn add_programs(&mut self) -> Result<(), i64> {
        let mut programs = std::mem::take(&mut self.processes.programs);
        let Some(first) = programs.all.first() else { return Ok(()) };
        let (heap, start) = (first.heap, self.window.base);
        let mut next = (heap + HEAP).next_multiple_of(1 << 20);
        let (mut base, mut end) = (start, heap);
        for (inode, bytes) in self.process.files.executables() {
            let same = programs.all.iter().position(|p| p.image.is(bytes));
            let id = if let Some(id) = same { id } else {
                let Ok(image) = Image::parse_at(bytes.to_vec(), None)
                    .and_then(|image| if image.moves { Image::parse_at(bytes.to_vec(), Some(next)) } else { Ok(image) }) else { continue };
                let (lo, hi) = (image.base, image.end());
                if hi > MAPPINGS || hi.max(end) - lo.min(base) > u64::from(u32::MAX) { continue; }
                let alone = !image.moves && (lo < heap + HEAP && start < hi || self.memory.overlaps(lo, hi));
                if image.moves || !alone && hi > next { next = hi.next_multiple_of(1 << 20); }
                (base, end) = (base.min(lo), end.max(hi));
                if !alone {
                    for segment in image.read_only() {
                        self.memory.load_shared(&image, segment, &mut self.index).map_err(|_| -12)?;
                        programs.kept.push(segment.pages());
                    }
                }
                programs.all.push(Program { heap: if alone { hi } else { heap }, image, alone });
                programs.all.len() - 1
            };
            programs.files.insert(inode, id);
        }
        programs.kept.sort_unstable();
        self.memory.loaded(&programs.kept);
        self.processes.programs = programs;
        if (base, end) != (start, heap) { self.widen(base, (end - base) as u32); }
        Ok(())
    }

    /// Accept code in a larger range. Nothing has run yet.
    fn widen(&mut self, base: u64, length: u32) {
        self.window = Window::new(base, length);
        self.hot = HotLoops::new(base, length);
        self.code = Box::new(Code::new(base, length));
        self.catalog = crate::cache::Owner::new(length);
    }

    /// Replace the memory of this process by a new image of a program.
    /// Returns where its heap starts.
    pub(super) fn load_program(&mut self, id: usize) -> Result<u64, &'static str> {
        let programs = std::mem::take(&mut self.processes.programs);
        let loaded = self.load_image(&programs, id);
        self.processes.programs = programs;
        loaded
    }

    fn load_image(&mut self, programs: &Programs, id: usize) -> Result<u64, &'static str> {
        let program = &programs.all[id];
        if program.alone || self.memory.altered() {
            self.memory.keep(&[], &mut self.index);
            let shared = programs.all.iter().filter(|p| if program.alone { std::ptr::eq(*p, program) } else { !p.alone });
            for image in shared.map(|p| &p.image) {
                for segment in image.read_only() { self.memory.load_shared(image, segment, &mut self.index)?; }
            }
            if !program.alone { self.memory.reloaded(); }
        } else { self.memory.keep(&programs.kept, &mut self.index); }
        for segment in program.image.writable() { self.memory.load(&program.image, segment, &mut self.index)?; }
        (self.entry, self.phdr, self.phnum) = (program.image.entry, program.image.phdr, program.image.phnum);
        Ok(program.heap)
    }
}
