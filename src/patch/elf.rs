// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::collections::HashSet;

use super::PatchError;

const LOAD: u32 = 1;
const PROGBITS: u32 = 1;
const STRTAB: u32 = 3;
const RELA: u32 = 4;
const NOBITS: u32 = 8;
const ALLOC: u32 = 2;
const EXECINSTR: u32 = 4;
const R_X86_64_RELATIVE: u64 = 8;

const OUTSIDE: PatchError = PatchError::Invalid("Read outside the executable.");

#[derive(Clone, Copy)]
pub struct Section<'a> {
    pub address: i64,
    pub file_offset: usize,
    pub data: &'a [u8],
}

impl<'a> Section<'a> {
    pub fn len(&self) -> i64 {
        self.data.len() as i64
    }

    pub fn end(&self) -> i64 {
        self.address + self.len()
    }

    fn slice(&self, offset: i64, len: usize) -> Option<&'a [u8]> {
        let start = usize::try_from(offset).ok()?;
        self.data.get(start..start.checked_add(len)?)
    }

    fn array<const N: usize>(&self, offset: i64) -> Option<[u8; N]> {
        self.slice(offset, N)?.try_into().ok()
    }

    pub fn byte(&self, offset: i64) -> Option<u8> {
        self.array::<1>(offset).map(|[byte]| byte)
    }

    pub fn i32(&self, offset: i64) -> Option<i32> {
        self.array(offset).map(i32::from_le_bytes)
    }

    pub fn u64(&self, offset: i64) -> Option<u64> {
        self.array(offset).map(u64::from_le_bytes)
    }

    fn u16(&self, offset: i64) -> Result<u16, PatchError> {
        self.array(offset).map(u16::from_le_bytes).ok_or(OUTSIDE)
    }

    fn u32(&self, offset: i64) -> Result<u32, PatchError> {
        self.array(offset).map(u32::from_le_bytes).ok_or(OUTSIDE)
    }

    fn word(&self, offset: i64) -> Result<i64, PatchError> {
        self.u64(offset)
            .filter(|value| *value < 1 << 53)
            .map(|value| value as i64)
            .ok_or(PatchError::Invalid("Invalid value in the ELF headers."))
    }

    pub fn matches(&self, offset: i64, expected: &[u8]) -> bool {
        self.slice(offset, expected.len()) == Some(expected)
    }

    pub fn offsets_of(&self, bytes: &[u8]) -> impl Iterator<Item = i64> {
        self.data
            .windows(bytes.len())
            .enumerate()
            .filter(move |(_, window)| *window == bytes)
            .map(|(offset, _)| offset as i64)
    }

    pub fn find(&self, text: &str) -> HashSet<i64> {
        self.offsets_of(text.as_bytes()).map(|offset| self.address + offset).collect()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Copy, Debug)]
pub struct Reference {
    pub range: Range,
    pub target: i64,
}

#[derive(Clone, Copy)]
pub struct Relocation {
    pub address: i64,
    pub target: i64,
}

struct Header<'a> {
    name: &'a [u8],
    kind: u32,
    flags: u32,
    address: i64,
    offset: i64,
    size: i64,
}

struct Load<'a> {
    section: Section<'a>,
    executable: bool,
}

pub struct ElfImage<'a> {
    file: Section<'a>,
    loads: Vec<Load<'a>>,
    headers: Vec<Header<'a>>,
}

impl<'a> ElfImage<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, PatchError> {
        let file = Section { address: 0, file_offset: 0, data: bytes };
        if !file.matches(0, b"\x7fELF\x02\x01\x01") || file.u16(16)? != 3 || file.u16(18)? != 0x3e {
            return Err(PatchError::Invalid("Not an x64 Linux executable."));
        }

        let mut loads = Vec::new();
        for header in table(&file, file.word(32)?, file.u16(54)?, file.u16(56)?, 56)? {
            if file.u32(header)? != LOAD {
                continue;
            }
            let offset = file.word(header + 8)?;
            let size = file.word(header + 32)?;
            let data = file.slice(offset, size as usize).ok_or(OUTSIDE)?;
            if size > file.word(header + 40)? {
                return Err(PatchError::Invalid("Invalid ELF load segment."));
            }
            if size > 0 {
                let address = file.word(header + 16)?;
                loads.push(Load {
                    section: Section { address, file_offset: offset as usize, data },
                    executable: file.u32(header + 4)? & 1 != 0,
                });
            }
        }

        let headers = table(&file, file.word(40)?, file.u16(58)?, file.u16(60)?, 64)?;
        let names =
            *headers.get(usize::from(file.u16(62)?)).ok_or(PatchError::Invalid("Missing ELF section names."))?;
        let names_size = file.word(names + 32)? as usize;
        let names = file
            .slice(file.word(names + 24)?, names_size)
            .filter(|_| file.u32(names + 4) == Ok(STRTAB))
            .ok_or(PatchError::Invalid("Invalid ELF section names."))?;
        let headers = headers
            .into_iter()
            .map(|header| {
                let name = names.get(file.u32(header)? as usize..).ok_or(OUTSIDE)?;
                Ok(Header {
                    name: name.split(|byte| *byte == 0).next().unwrap_or_default(),
                    kind: file.u32(header + 4)?,
                    flags: file.u32(header + 8)?,
                    address: file.word(header + 16)?,
                    offset: file.word(header + 24)?,
                    size: file.word(header + 32)?,
                })
            })
            .collect::<Result<_, PatchError>>()?;
        Ok(Self { file, loads, headers })
    }

    fn mapped(&self, header: &Header, executable: bool) -> Result<Section<'a>, PatchError> {
        let loaded = self.loads.iter().any(|load| {
            let delta = header.offset - load.section.file_offset as i64;
            (!executable || load.executable)
                && delta >= 0
                && delta <= load.section.len() - header.size
                && delta == header.address - load.section.address
        });
        self.file
            .slice(header.offset, header.size as usize)
            .filter(|data| loaded && !data.is_empty())
            .map(|data| Section { address: header.address, file_offset: header.offset as usize, data })
            .ok_or(PatchError::Invalid("ELF section outside its load segment."))
    }

    fn section(&self, name: &str) -> Result<Section<'a>, PatchError> {
        self.headers
            .iter()
            .find(|header| header.name == name.as_bytes())
            .filter(|header| header.flags & ALLOC != 0 && header.kind != NOBITS)
            .ok_or(PatchError::Invalid("Missing ELF section."))
            .and_then(|header| self.mapped(header, false))
    }

    pub fn code(&self) -> Result<Section<'a>, PatchError> {
        self.headers
            .iter()
            .find(|header| header.name == b".text")
            .filter(|header| header.flags & (ALLOC | EXECINSTR) == ALLOC | EXECINSTR && header.kind == PROGBITS)
            .ok_or(PatchError::Invalid("Missing .text section."))
            .and_then(|header| self.mapped(header, true))
    }

    pub fn constants(&self) -> Result<Section<'a>, PatchError> {
        self.section(".rodata")
    }

    pub fn data_segments(&self) -> impl Iterator<Item = &Section<'a>> {
        self.loads.iter().filter(|load| !load.executable).map(|load| &load.section)
    }

    pub fn relocations(&self) -> Result<Vec<Relocation>, PatchError> {
        let mut relocations = Vec::new();
        for header in self.headers.iter().filter(|header| header.kind == RELA && header.flags & ALLOC != 0) {
            if header.size == 0 {
                continue;
            }
            let (entries, rest) = self.mapped(header, false)?.data.as_chunks::<24>();
            if !rest.is_empty() {
                return Err(PatchError::Invalid("Invalid ELF relocation section."));
            }
            relocations.extend(entries.iter().filter_map(|entry| {
                let (words, _) = entry.as_chunks::<8>();
                let [address, info, target] = [0, 1, 2].map(|index| u64::from_le_bytes(words[index]));
                (info == R_X86_64_RELATIVE).then_some(Relocation { address: address as i64, target: target as i64 })
            }));
        }
        Ok(relocations)
    }

    pub fn function(&self, code: &Section, reference: Range, patch_size: i64) -> Result<Range, PatchError> {
        let table = self.section(".eh_frame_hdr")?;
        let frame = self.section(".eh_frame")?;
        if !table.matches(0, &[0x01, 0x1b, 0x03, 0x3b]) {
            return Err(PatchError::Invalid("Unsupported .eh_frame_hdr encoding."));
        }
        let count = i64::from(table.u32(8)?);
        if count > (table.len() - 12) / 8 {
            return Err(PatchError::Invalid("Truncated .eh_frame_hdr."));
        }
        let entry = |offset| table.i32(offset).map(|value| table.address + i64::from(value)).ok_or(OUTSIDE);

        let (mut low, mut high) = (0, count);
        while low < high {
            let middle = (low + high) / 2;
            if entry(12 + middle * 8)? <= reference.start {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        if low == 0 {
            return Err(PatchError::Invalid("Reference without a function boundary."));
        }

        let start = entry(12 + (low - 1) * 8)?;
        let record = entry(16 + (low - 1) * 8)?;
        let offset = record - frame.address;
        let size = i64::from(frame.u32(offset)?);
        let first = record + 8 + i64::from(frame.i32(offset + 8).ok_or(OUTSIDE)?);
        let length = i64::from(frame.i32(offset + 12).ok_or(OUTSIDE)?);
        if size < 12 || size > frame.len() - offset - 4 || first != start || length <= 0 {
            return Err(PatchError::Invalid("Unsupported .eh_frame function record."));
        }

        let range = Range { start, end: start + length };
        if start < code.address || range.end > code.end() || reference.end > range.end || patch_size > length {
            return Err(PatchError::Invalid("Reference outside a patchable function."));
        }
        Ok(range)
    }
}

fn table(file: &Section, start: i64, stride: u16, count: u16, min_stride: u16) -> Result<Vec<i64>, PatchError> {
    let (stride, count) = (i64::from(stride), i64::from(count));
    if start < 64 || stride < i64::from(min_stride) || start + stride * count > file.len() {
        return Err(PatchError::Invalid("Invalid ELF header table."));
    }
    Ok((0..count).map(|index| start + index * stride).collect())
}

pub fn find_references(code: &Section, targets: &HashSet<i64>) -> Vec<Reference> {
    code.data
        .windows(7)
        .enumerate()
        .filter(|(_, bytes)| matches!(bytes[0], 0x48 | 0x4c) && matches!(bytes[1], 0x8b | 0x8d) && bytes[2] & 0xc7 == 5)
        .filter_map(|(offset, bytes)| {
            let start = code.address + offset as i64;
            let displacement = i32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]);
            let target = start + 7 + i64::from(displacement);
            targets.contains(&target).then_some(Reference { range: Range { start, end: start + 7 }, target })
        })
        .collect()
}
