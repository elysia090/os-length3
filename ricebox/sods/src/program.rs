//! A program image is the same resident CPU plus owned load bytes and an entry.
//! Section assembly appends definitions; existing function and data indices
//! retain their meaning. No x86 execution semantics live in this layer.
pub(crate) mod origin;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Format,
    Capacity,
    Interface,
}
fn uint(mut n: u32, out: &mut Vec<u8>) {
    loop {
        let b = (n & 127) as u8;
        n >>= 7;
        out.push(b | if n != 0 { 128 } else { 0 });
        if n == 0 {
            break;
        }
    }
}
fn signed(mut n: i64, out: &mut Vec<u8>) {
    loop {
        let b = (n & 127) as u8;
        n >>= 7;
        let done = n == 0 && b & 64 == 0 || n == -1 && b & 64 != 0;
        out.push(b | if done { 0 } else { 128 });
        if done {
            break;
        }
    }
}
fn len(n: usize) -> Result<u32, Error> {
    u32::try_from(n).map_err(|_| Error::Capacity)
}
fn bytes(b: &[u8], out: &mut Vec<u8>) -> Result<(), Error> {
    uint(len(b.len())?, out);
    out.extend_from_slice(b);
    Ok(())
}
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }
    fn byte(&mut self) -> Result<u8, Error> {
        let b = *self.bytes.get(self.at).ok_or(Error::Format)?;
        self.at += 1;
        Ok(b)
    }
    fn uint(&mut self) -> Result<u32, Error> {
        let mut n = 0;
        for shift in (0..35).step_by(7) {
            let b = self.byte()?;
            if shift == 28 && b & 0xf0 != 0 {
                return Err(Error::Format);
            }
            n |= ((b & 127) as u32) << shift;
            if b & 128 == 0 {
                return Ok(n);
            }
        }
        Err(Error::Format)
    }
    fn bytes(&mut self) -> Result<&'a [u8], Error> {
        let n = self.uint()? as usize;
        let end = self.at.checked_add(n).ok_or(Error::Format)?;
        let b = self.bytes.get(self.at..end).ok_or(Error::Format)?;
        self.at = end;
        Ok(b)
    }
    fn rest(&self) -> &'a [u8] {
        &self.bytes[self.at..]
    }
}
// A relocatable entry object has public PC labels followed by private
// callees. Recover the definition count from the actual framed code.
pub(crate) fn definition_count(code: &[u8]) -> Result<u32, Error> {
    let mut r = Reader::new(code);
    let mut count = 0u32;
    while !r.rest().is_empty() {
        r.bytes()?;
        count = count.checked_add(1).ok_or(Error::Capacity)?;
    }
    Ok(count)
}

fn vector(b: &[u8]) -> Result<(u32, &[u8]), Error> {
    if b.is_empty() {
        return Ok((0, &[]));
    }
    let mut r = Reader::new(b);
    Ok((r.uint()?, r.rest()))
}
fn extend_vector(old: &[u8], count: u32, extra: &[u8]) -> Result<Vec<u8>, Error> {
    let (n, rest) = vector(old)?;
    let mut out = Vec::new();
    uint(n.checked_add(count).ok_or(Error::Capacity)?, &mut out);
    out.extend_from_slice(rest);
    out.extend_from_slice(extra);
    Ok(out)
}
fn call(index: u32, out: &mut Vec<u8>) {
    out.push(0x10);
    uint(index, out);
}
fn i32_const(value: u32, out: &mut Vec<u8>) {
    out.push(0x41);
    signed(value as i32 as i64, out);
}
fn export(name: &str, kind: u8, index: u32, out: &mut Vec<u8>) -> Result<(), Error> {
    bytes(name.as_bytes(), out)?;
    out.push(kind);
    uint(index, out);
    Ok(())
}

/// Validates the append-only binary framing and the exact resident interface.
/// The engine is a trusted build artifact, never a user-supplied guest module.
pub struct Builder {
    sections: BTreeMap<u8, Vec<u8>>,
    exports: BTreeMap<String, (u8, u32)>,
    imported_functions: u32,
}
impl Builder {
    pub fn new(module: &[u8]) -> Result<Self, Error> {
        if module.get(..8) != Some(b"\0asm\x01\0\0\0") {
            return Err(Error::Format);
        }
        let mut r = Reader::new(&module[8..]);
        let mut sections = BTreeMap::new();
        while !r.rest().is_empty() {
            let id = r.byte()?;
            let payload = r.bytes()?;
            if id == 0 {
                if Reader::new(payload).bytes()? == b"sods.engine" {
                    return Err(Error::Interface);
                }
                continue;
            }
            if id > 12 || sections.insert(id, payload.to_vec()).is_some() {
                return Err(Error::Format);
            }
        }
        let mut imports = Reader::new(sections.get(&2).ok_or(Error::Interface)?);
        let imported_functions = imports.uint()?;
        if imported_functions != 1
            || imports.bytes()? != b"io"
            || imports.bytes()? != b"write"
            || imports.byte()? != 0
        {
            return Err(Error::Interface);
        }
        imports.uint()?; // Function type index. The Wasm validator checks its type.
        if !imports.rest().is_empty() {
            return Err(Error::Interface);
        }
        let mut e = Reader::new(sections.get(&7).ok_or(Error::Interface)?);
        let mut exports = BTreeMap::new();
        for _ in 0..e.uint()? {
            let name = std::str::from_utf8(e.bytes()?)
                .map_err(|_| Error::Format)?
                .to_string();
            let kind = e.byte()?;
            let index = e.uint()?;
            if exports.insert(name, (kind, index)).is_some() {
                return Err(Error::Format);
            }
        }
        if !e.rest().is_empty() {
            return Err(Error::Format);
        }
        let builder = Self {
            sections,
            exports,
            imported_functions,
        };
        for name in [
            "sods_input",
            "sods_program_load",
            "sods_program_start",
            "sods_program_resume",
            "sods_program_strings",
            "sods_program_address",
            "sods_register",
            "sods_flags",
        ] {
            builder.function(name)?;
        }
        if builder.exports.get("sods_lengths").map(|e| e.0) != Some(3) {
            return Err(Error::Interface);
        }
        Ok(builder)
    }
    fn section(&self, id: u8) -> &[u8] {
        self.sections.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }
    fn function(&self, name: &str) -> Result<u32, Error> {
        match self.exports.get(name) {
            Some(&(0, n)) => Ok(n),
            _ => Err(Error::Interface),
        }
    }
    /// `input` was admitted by the same engine before this call. A passive segment
    /// gives the raw Wasm root independent ownership; no JS source link is needed.
    pub fn image(&self, input: &[u8], bias: Option<u64>) -> Result<Vec<u8>, Error> {
        let engine = crate::process::launch_input::Program::parse(input)
            .and_then(|p| p.load(bias))
            .map_err(|_| Error::Format)?;
        let entry = crate::tier::entry::Object::discover(&engine.memory, engine.cpu.pc);
        drop(engine);
        self.linked_image(input, bias, &entry)
    }
    pub(crate) fn linked_image(
        &self,
        input: &[u8],
        bias: Option<u64>,
        entry: &crate::tier::entry::Object,
    ) -> Result<Vec<u8>, Error> {
        let mut sections = self.sections.clone();
        let type_count = vector(self.section(1))?.0;
        let function_count = vector(self.section(3))?.0;
        let data_count = vector(self.section(11))?.0;
        let global_count = vector(self.section(6))?.0;
        let init_index = self
            .imported_functions
            .checked_add(function_count)
            .ok_or(Error::Capacity)?;
        let run_index = init_index.checked_add(1).ok_or(Error::Capacity)?;
        let resume_index = init_index.checked_add(2).ok_or(Error::Capacity)?;
        let evidence = origin::Evidence {
            owner: global_count.checked_add(17).ok_or(Error::Capacity)?,
            segment: data_count.checked_add(1).ok_or(Error::Capacity)?,
            length: len(input.len())?,
        };
        let read_index = init_index.checked_add(3).ok_or(Error::Capacity)?;
        let release_index = init_index.checked_add(4).ok_or(Error::Capacity)?;
        // Existing entry types, plus (offset: i32) -> scratch address.
        sections.insert(
            1,
            extend_vector(
                self.section(1),
                5,
                &[
                    0x60, 0, 0, 0x60, 5, 0x7f, 0x7f, 0x7f, 0x7e, 0x7e, 1, 0x7f, 0x60, 0, 1, 0x7f,
                    0x60, 1, 0x7f, 1, 0x7f, 0x60, 2, 0x7f, 0x7f, 1, 0x7f,
                ],
            )?,
        );
        let mut funcs = Vec::new();
        uint(type_count, &mut funcs);
        uint(
            type_count.checked_add(1).ok_or(Error::Capacity)?,
            &mut funcs,
        );
        uint(
            type_count.checked_add(2).ok_or(Error::Capacity)?,
            &mut funcs,
        );
        uint(
            type_count.checked_add(3).ok_or(Error::Capacity)?,
            &mut funcs,
        );
        uint(type_count, &mut funcs);
        let first = release_index.checked_add(1).ok_or(Error::Capacity)?;
        let entry_type = type_count.checked_add(4).ok_or(Error::Capacity)?;
        let n = entry.count;
        for _ in 0..entry.definitions {
            uint(entry_type, &mut funcs);
        }
        sections.insert(3, extend_vector(self.section(3), 5 + entry.definitions, &funcs)?);
        // The resident owns a single growable table. Reserve a disjoint
        // suffix before any clocks, dynamic recipes or service hooks attach.
        let (tables, body) = vector(self.section(4))?;
        let mut table = Reader::new(body);
        if tables != 1 || table.byte()? != 0x70 || table.byte()? != 0 {
            return Err(Error::Interface);
        }
        let base = table.uint()?;
        if !table.rest().is_empty() || base == 0 {
            return Err(Error::Interface);
        }
        let mut enlarged = vec![1, 0x70, 0];
        uint(base.checked_add(n).ok_or(Error::Capacity)?, &mut enlarged);
        sections.insert(4, enlarged);
        let mut elements = vec![0];
        i32_const(base, &mut elements);
        elements.push(0x0b);
        uint(n, &mut elements);
        for id in 0..n {
            uint(first.checked_add(id).ok_or(Error::Capacity)?, &mut elements);
        }
        sections.insert(9, extend_vector(self.section(9), 1, &elements)?);
        let mut globals = Vec::new();
        for _ in 0..17 {
            globals.extend_from_slice(&[0x7e, 1, 0x42, 0, 0x0b]);
        }
        evidence.globals(&mut globals, bias);
        sections.insert(6, extend_vector(self.section(6), 21, &globals)?);
        let mut exports = Vec::new();
        export("run", 0, run_index, &mut exports)?;
        export("resume", 0, resume_index, &mut exports)?;
        export(
            "strings",
            0,
            self.function("sods_program_strings")?,
            &mut exports,
        )?;
        export(
            "address",
            0,
            self.function("sods_program_address")?,
            &mut exports,
        )?;
        export("lengths", 3, self.exports["sods_lengths"].1, &mut exports)?;
        for i in 0..16 {
            export(&format!("g{i}"), 3, global_count + i, &mut exports)?;
        }
        export("rflags", 3, global_count + 16, &mut exports)?;
        evidence.exports(&mut exports, read_index, release_index)?;
        sections.insert(7, extend_vector(self.section(7), 27, &exports)?);
        let mut init = vec![1, 1, 0x7f]; // One pointer local.
        if let Some(old) = sections.get(&8) {
            let mut r = Reader::new(old);
            let start = r.uint()?;
            if !r.rest().is_empty() {
                return Err(Error::Format);
            }
            call(start, &mut init);
        }
        i32_const(len(input.len())?, &mut init);
        call(self.function("sods_input")?, &mut init);
        init.extend_from_slice(&[0x22, 0, 0x45, 0x04, 0x40, 0, 0x0b]); // Reject allocation failure.
        init.extend_from_slice(&[0x20, 0]);
        i32_const(0, &mut init);
        i32_const(len(input.len())?, &mut init);
        init.extend_from_slice(&[0xfc, 8]);
        uint(evidence.segment, &mut init);
        uint(0, &mut init);
        init.push(0x42);
        signed(bias.unwrap_or(0) as i64, &mut init);
        i32_const(u32::from(bias.is_some()), &mut init);
        call(self.function("sods_program_load")?, &mut init);
        init.extend_from_slice(&[0x41, 1, 0x47, 0x04, 0x40, 0, 0x0b]);
        let record_len = len(entry.records.len())?;
        i32_const(record_len, &mut init);
        call(self.function("sods_input")?, &mut init);
        init.extend_from_slice(&[0x22, 0, 0x45, 0x04, 0x40, 0, 0x0b, 0x20, 0]);
        i32_const(0, &mut init);
        i32_const(record_len, &mut init);
        init.extend_from_slice(&[0xfc, 8]);
        uint(data_count, &mut init);
        uint(0, &mut init);
        init.extend_from_slice(&[0xfc, 9]);
        uint(data_count, &mut init);
        i32_const(base, &mut init);
        call(self.function("sods_entry_bind")?, &mut init);
        init.extend_from_slice(&[0x41, 1, 0x47, 0x04, 0x40, 0, 0x0b]);
        evidence.capture(&mut init, self.function("sods_owner")?);
        init.push(0x0b);
        let mut run = vec![1, 1, 0x7f]; // Five parameters and result local5.
        call(release_index, &mut run);
        for i in 0..5 {
            run.extend_from_slice(&[0x20, i]);
        }
        call(self.function("sods_program_start")?, &mut run);
        run.extend_from_slice(&[0x21, 5]);
        let observe = |body: &mut Vec<u8>, result| -> Result<(), Error> {
            for i in 0..16 {
                i32_const(i, body);
                call(self.function("sods_register")?, body);
                body.push(0x24);
                uint(global_count + i, body);
            }
            call(self.function("sods_flags")?, body);
            body.push(0x24);
            uint(global_count + 16, body);
            // A real unprepared cold entry is a resumable -2. A semantic fault
            // is -1 and traps only after architectural observations are saved.
            body.extend_from_slice(&[
                0x20, result, 0x41, 0x7f, 0x46, 0x04, 0x40, 0, 0x0b, 0x20, result, 0x0b,
            ]);
            Ok(())
        };
        observe(&mut run, 5)?;
        let mut resume = vec![1, 1, 0x7f];
        call(self.function("sods_program_resume")?, &mut resume);
        resume.extend_from_slice(&[0x21, 0]);
        observe(&mut resume, 0)?;
        let mut code = Vec::new();
        bytes(&init, &mut code)?;
        bytes(&run, &mut code)?;
        bytes(&resume, &mut code)?;
        bytes(
            &evidence.read(self.function("sods_program_origin_buffer")?),
            &mut code,
        )?;
        bytes(&evidence.release(), &mut code)?;
        code.extend_from_slice(
            &entry
                .link(first, self.function("sods_region_read")?)
                .ok_or(Error::Format)?,
        );
        sections.insert(10, extend_vector(self.section(10), 5 + entry.definitions, &code)?);
        let mut count = Vec::new();
        uint(
            data_count.checked_add(2).ok_or(Error::Capacity)?,
            &mut count,
        );
        sections.insert(12, count);
        let mut start = Vec::new();
        uint(init_index, &mut start);
        sections.insert(8, start);
        let mut result = b"\0asm\x01\0\0\0".to_vec();
        // DataCount precedes Code by the Wasm binary grammar, not its numeric ID.
        for id in [1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 10] {
            if let Some(payload) = sections.get(&id) {
                result.push(id);
                bytes(payload, &mut result)?;
            }
        }
        // The last passive segment owns the input. Append its payload only
        // to the final module, not to two intermediate section buffers.
        let mut passive = vec![1];
        bytes(&entry.records, &mut passive)?;
        passive.push(1);
        uint(evidence.length, &mut passive);
        let prefix = extend_vector(self.section(11), 2, &passive)?;
        let size = prefix
            .len()
            .checked_add(input.len())
            .ok_or(Error::Capacity)?;
        result.push(11);
        uint(len(size)?, &mut result);
        result.reserve_exact(size);
        result.extend_from_slice(&prefix);
        result.extend_from_slice(input);
        Ok(result)
    }
}
