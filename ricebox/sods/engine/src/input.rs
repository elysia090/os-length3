//! Owned process input framing. Compact ELF source and declared file bytes travel together;
//! both admission and each fresh process use this one checked decoder.
use crate::{elf::Image, fs::InputEntry, runtime::Engine, source::Source};

pub(crate) struct Program {
    source: Source,
    files: Vec<InputEntry>,
}
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], ()> {
        let out = self.0.get(..length).ok_or(())?;
        self.0 = &self.0[length..];
        Ok(out)
    }
    fn u32(&mut self) -> Result<u32, ()> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, ()> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}
impl Program {
    pub fn parse(bytes: &[u8]) -> Result<Self, ()> {
        let mut r = Reader(bytes);
        let elf_length = r.u32()? as usize;
        let count = r.u32()? as usize;
        if elf_length == 0 || elf_length > 64 * 1024 * 1024 || count > crate::fs::MAX_INPUT_ENTRIES
        {
            return Err(());
        }
        let source = Source::decode(r.take(elf_length)?).map_err(|_| ())?;
        let files = read_files(&mut r, count)?;
        Ok(Self { source, files })
    }
    pub fn load(self, bias: Option<u64>) -> Result<Engine, ()> {
        let image = Image::parse_source(self.source, bias).map_err(|_| ())?;
        let mut engine = Engine::from_image(image).map_err(|_| ())?;
        engine.static_process();
        engine.namespace(self.files).map_err(|_| ())?;
        Ok(engine)
    }
    /// Namespace framing has no ELF policy. The caller transfers only this
    /// small record after the Rust range reader has admitted the source.
    pub fn files(bytes: &[u8]) -> Result<Vec<InputEntry>, ()> {
        let mut r = Reader(bytes);
        let count = r.u32()? as usize;
        if count > crate::fs::MAX_INPUT_ENTRIES {
            return Err(());
        }
        read_files(&mut r, count)
    }
    pub fn frame(source: &Source, namespace: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + source.encoded_len() + namespace.len());
        out.extend_from_slice(&(source.encoded_len() as u32).to_le_bytes());
        out.extend_from_slice(&namespace[..4]);
        source.append_encoding(&mut out);
        out.extend_from_slice(&namespace[4..]);
        out
    }
}
fn read_files(r: &mut Reader<'_>, count: usize) -> Result<Vec<InputEntry>, ()> {
    let mut files = Vec::with_capacity(count);
    let mut size_budget = crate::fs::NamespaceSize::default();
    for _ in 0..count {
        let length = r.u32()? as usize;
        let mode = r.u32()?;
        let uid = r.u32()?;
        let gid = r.u32()?;
        let size = r.u64()?;
        let data_length = r.u32()?;
        let complete = match r.u32()? {
            0 => false,
            1 => true,
            _ => return Err(()),
        };
        if length > 4095 || data_length != u32::MAX && data_length > 16384 {
            return Err(());
        }
        size_budget
            .include(
                length,
                if data_length == u32::MAX {
                    0
                } else {
                    data_length as usize
                },
            )
            .map_err(|_| ())?;
        let path = r.take(length)?.to_vec();
        let bytes = if data_length == u32::MAX {
            None
        } else {
            Some(r.take(data_length as usize)?.to_vec())
        };
        files.push(InputEntry {
            path,
            mode,
            uid,
            gid,
            size,
            bytes,
            complete,
        });
    }
    if !r.0.is_empty() {
        return Err(());
    }
    Ok(files)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn framing_requires_exact_lengths_and_complete_consumption() {
        assert!(Program::files(&[0; 4]).unwrap().is_empty());
        let mut data = Program::frame(&Source::whole(vec![42]), &[0; 4]);
        assert!(Program::parse(&data).unwrap().load(None).is_err());
        data.push(0);
        assert!(Program::parse(&data).is_err());
        data.pop();
        for n in 0..data.len() {
            assert!(Program::parse(&data[..n]).is_err());
        }
        data[4..8].copy_from_slice(&1025u32.to_le_bytes());
        assert!(Program::parse(&data).is_err());
    }
}
