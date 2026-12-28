// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::collections::HashSet;
use std::ops::Range as Span;

use super::PatchError;
use super::elf::{ElfImage, Range, Section, find_references};

const TITLES: [&str; 3] = ["DESKTOP_EXPERIMENTS", "Build Overrides", "Developer Options"];
const MAX_PANELS: i64 = 256;
const RETURN_TRUE: [u8; 3] = [0xb0, 0x01, 0xc3];

pub fn patch_experiments(exe: &mut [u8]) -> Result<(), PatchError> {
    let (source, target) = find_entries(exe)?;
    exe.copy_within(source, target);
    Ok(())
}

fn find_entries(exe: &[u8]) -> Result<(Span<usize>, usize), PatchError> {
    let image = ElfImage::parse(exe)?;
    let code = image.code()?;
    let constants = image.constants()?;
    let titles = find_title_table(&image, &code, &constants)?;

    let last = titles.panels.into_iter().max().unwrap_or_default();
    let nearby: HashSet<i64> = (last + 1..=MAX_PANELS).map(|count| titles.address + count * 4).collect();

    let mut found = Vec::new();
    for reference in find_references(&code, &nearby) {
        let Some(dispatch) = Dispatch::read(&code, reference.range.start - code.address) else { continue };
        if dispatch.table.address != reference.target {
            continue;
        }
        let [experiments, overrides, developer] = titles.panels.map(|panel| panel - dispatch.first_panel);
        if [experiments, overrides, developer].iter().any(|index| !(0..dispatch.count).contains(index)) {
            continue;
        }
        let range = dispatch.function(&image, &code)?;
        let targets = read_targets(&constants, dispatch.table.address, range, dispatch.count);
        if targets.len() as i64 != dispatch.count {
            continue;
        }

        let visible = |target: i64| dispatch.returns_true(&code, target, range.start);
        let own = targets[experiments as usize];
        let restricted: Vec<i64> = [overrides, developer]
            .map(|index| targets[index as usize])
            .into_iter()
            .filter(|target| !visible(*target))
            .collect();
        let shown: Vec<i64> = (0..dispatch.count)
            .filter(|index| *index != experiments)
            .map(|index| targets[index as usize])
            .filter(|target| visible(*target))
            .collect();
        let Some(first) = shown.first() else { continue };
        if restricted.is_empty() || !(restricted.contains(&own) || shown.contains(&own)) {
            continue;
        }
        let source = targets.iter().position(|target| target == first).unwrap_or_default();
        let base = constants.file_offset + (dispatch.table.address - constants.address) as usize;
        found.push((base + source * 4..base + source * 4 + 4, base + experiments as usize * 4));
    }
    match found.pop() {
        Some(entries) if found.is_empty() => Ok(entries),
        _ => Err(PatchError::Unsupported("Couldn't find the Experiments visibility entry.")),
    }
}

#[derive(Clone, Copy)]
struct JumpTable {
    address: i64,
    end: i64,
    index: u8,
    table: u8,
    target: u8,
}

impl JumpTable {
    fn read(code: &Section, offset: i64) -> Option<Self> {
        let start = usize::try_from(offset).ok()?;
        let at: &[u8; 16] = code.data.get(start..start + 16)?.try_into().ok()?;
        if at[0] & 0xfb != 0x48 || at[1] != 0x8d || at[2] & 0xc7 != 5 {
            return None;
        }
        let (rex, operand, sib) = (at[7], at[9], at[10]);
        let table = (at[0] & 4) << 1 | at[2] >> 3 & 7;
        let target = (rex & 4) << 1 | operand >> 3 & 7;
        let index = (rex & 2) << 2 | sib >> 3 & 7;
        if table & 7 == 5 || [table, index, target].contains(&4) || table == index || target == table {
            return None;
        }
        let load = [
            0x48 | target >> 3 << 2 | index >> 3 << 1 | table >> 3,
            0x63,
            4 | (target & 7) << 3,
            0x80 | (index & 7) << 3 | table & 7,
        ];
        let opcode = at[12];
        let (reg, rm) = match opcode {
            0x01 => (table, target),
            0x03 => (target, table),
            _ => return None,
        };
        let add = [0x48 | reg >> 3 << 2 | rm >> 3, opcode, 0xc0 | (reg & 7) << 3 | rm & 7];
        if at[7..11] != load || at[11..14] != add {
            return None;
        }
        let jump: &[u8] = if target < 8 { &[0xff, 0xe0 | target] } else { &[0x41, 0xff, 0xe0 | target & 7] };
        if !code.matches(offset + 14, jump) {
            return None;
        }
        Some(Self {
            address: code.address + offset + 7 + i64::from(code.i32(offset + 3)?),
            end: offset + 14 + jump.len() as i64,
            index,
            table,
            target,
        })
    }
}

struct Dispatch {
    table: JumpTable,
    start: i64,
    first_panel: i64,
    count: i64,
    split: bool,
}

impl Dispatch {
    fn read(code: &Section, offset: i64) -> Option<Self> {
        let table = JumpTable::read(code, offset)?;
        if [table.index, table.table, table.target].contains(&0) {
            return None;
        }
        Self::read_single(code, offset, table).or_else(|| Self::read_split(code, offset, table))
    }

    fn read_single(code: &Section, offset: i64, table: JumpTable) -> Option<Self> {
        let index = table.index & 7;
        let extended = i64::from(table.index >= 8);
        let compare = offset - 5;
        let lea = compare - 3 - extended * 2;
        let start = lea - 2;
        let operand = code.byte(lea + extended + 1)?;
        let first_panel = -i64::from(code.byte(lea + extended + 2)? as i8);
        let limit = code.byte(compare + 2)?;

        let known_one = code.matches(start, &[0xb0, 0x01]);
        let byte_load = code.matches(lea - 4, &[0x40, 0x0f, 0xb6]) || code.matches(lea - 4, &[0x0f, 0xb6]);
        let prefixes = extended == 0 || (code.matches(lea, &[0x44]) && code.matches(compare - 1, &[0x41]));
        let valid = start >= 0
            && (known_one || byte_load)
            && prefixes
            && code.matches(lea + extended, &[0x8d])
            && operand & 0xf8 == 0x40 | index << 3
            && operand & 7 != 4
            && first_panel >= 0
            && limit <= 0x7f
            && code.matches(compare, &[0x83, 0xf8 | index, limit, 0x77]);
        valid.then_some(Self { table, start, first_panel, count: i64::from(limit) + 1, split: false })
    }

    fn read_split(code: &Section, offset: i64, table: JumpTable) -> Option<Self> {
        if offset < 49 || table.index != 1 {
            return None;
        }
        let limit = code.byte(offset - 3)?;
        let count = i64::from(limit) + 1;
        let first_panel = -i64::from(code.byte(offset - 6)? as i8);
        let other = JumpTable::read(code, offset - 31)?;
        let valid = code.matches(offset - 49, &[0xf6, 0xc2, 0x01, 0x74, 0x1f])
            && code.matches(offset - 13, &[0x44, 0x0f, 0xb6, 0xc9, 0x41, 0x8d, 0x49])
            && code.matches(offset - 5, &[0x83, 0xf9, limit, 0x77])
            && first_panel > 0
            && count <= 128
            && other.address == table.address + count * 4;
        valid.then_some(Self { table, start: offset - 13, first_panel, count, split: true })
    }

    fn function(&self, image: &ElfImage, code: &Section) -> Result<Range, PatchError> {
        let reference = Range { start: code.address + self.start, end: code.address + self.table.end };
        image.function(code, reference, 0)
    }

    fn returns_true(&self, code: &Section, target: i64, function_start: i64) -> bool {
        let offset = target - code.address;
        if code.matches(offset, &RETURN_TRUE) {
            return true;
        }
        let framed = || code.matches(function_start - code.address, &[0x55, 0x48, 0x89, 0xe5]);
        !self.split && (code.matches(offset, &[0xc3]) || (code.matches(offset, &[0x5d, 0xc3]) && framed()))
    }
}

fn read_targets(constants: &Section, table: i64, function: Range, count: i64) -> Vec<i64> {
    let offset = table - constants.address;
    (0..count)
        .map_while(|entry| constants.i32(offset + entry * 4))
        .map(|displacement| table + i64::from(displacement))
        .take_while(|target| (function.start..function.end).contains(target))
        .collect()
}

struct TitleTable {
    address: i64,
    panels: [i64; 3],
}

fn find_title_table(image: &ElfImage, code: &Section, constants: &Section) -> Result<TitleTable, PatchError> {
    let labels = TITLES.map(|title| constants.find(title));
    let references = find_references(code, &labels.iter().flatten().copied().collect());
    let mut checked = HashSet::new();
    let mut found = Vec::new();
    for reference in references.iter().filter(|reference| labels[0].contains(&reference.target)) {
        let function = image.function(code, reference.range, 0)?;
        if !checked.insert(function.start) {
            continue;
        }
        let within: Vec<_> = references
            .iter()
            .filter(|other| other.range.start >= function.start && other.range.end <= function.end)
            .collect();
        let branches: [Vec<i64>; 3] = std::array::from_fn(|title| {
            within.iter().filter(|other| labels[title].contains(&other.target)).map(|other| other.range.start).collect()
        });
        let Some(first_title) = within.iter().map(|other| other.range.start - code.address).min() else { continue };
        if branches.iter().any(Vec::is_empty) {
            continue;
        }

        for offset in function.start - code.address..first_title {
            let Some(table) = JumpTable::read(code, offset).filter(|table| table.end <= first_title) else { continue };
            let cases = Range { start: code.address + table.end, end: function.end };
            let entries = read_targets(constants, table.address, cases, MAX_PANELS);
            let [Some(a), Some(b), Some(c)] = branches.each_ref().map(|starts| title_panel(&entries, starts)) else {
                continue;
            };
            if a != b && a != c && b != c {
                found.push(TitleTable { address: table.address, panels: [a, b, c] });
            }
        }
    }
    match found.pop() {
        Some(table) if found.is_empty() => Ok(table),
        _ => Err(PatchError::Unsupported("Couldn't find the settings panels.")),
    }
}

fn title_panel(entries: &[i64], references: &[i64]) -> Option<i64> {
    let mut panel = None;
    for reference in references {
        let target = entries.iter().filter(|entry| *entry <= reference).max()?;
        let mut matches = entries.iter().enumerate().filter(|(_, entry)| *entry == target);
        let index = matches.next()?.0 as i64;
        if matches.next().is_some() || panel.is_some_and(|panel| panel != index) {
            return None;
        }
        panel = Some(index);
    }
    panel
}
