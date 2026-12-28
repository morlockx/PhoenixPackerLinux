// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::collections::{BTreeSet, HashSet};

use super::PatchError;
use super::elf::{ElfImage, Relocation, Section, find_references};

const EXPERIMENTS: [&str; 9] = [
    "2026-11-phoenix-app-access",
    "2026-12-phoenix-app-access",
    "2026-12-phoenix-app-access-desktop",
    "2027-01-phoenix-app-access",
    "2027-01-phoenix-app-access-desktop",
    "2027-02-phoenix-app-access",
    "2027-02-phoenix-app-access-desktop",
    "2027-03-phoenix-app-access",
    "2027-03-phoenix-app-access-desktop",
];

const RETURN_TRUE: [u8; 3] = [0xb0, 0x01, 0xc3];

pub fn patch_access(exe: &mut [u8]) -> Result<usize, PatchError> {
    let offsets = find_functions(exe)?;
    for &offset in &offsets {
        exe[offset..offset + RETURN_TRUE.len()].copy_from_slice(&RETURN_TRUE);
    }
    Ok(offsets.len())
}

fn find_functions(exe: &[u8]) -> Result<BTreeSet<usize>, PatchError> {
    let image = ElfImage::parse(exe)?;
    let code = image.code()?;
    let constants = image.constants()?;
    let relocations = image.relocations()?;
    let mut offsets = BTreeSet::new();
    for experiment in EXPERIMENTS {
        let slots = experiment_slots(&image, &constants, &relocations, experiment);
        for reference in find_references(&code, &slots) {
            let function = image.function(&code, reference.range, RETURN_TRUE.len() as i64)?;
            offsets.insert(code.file_offset + (function.start - code.address) as usize);
        }
    }
    if offsets.is_empty() {
        return Err(PatchError::Unsupported("This version of Discord has changed and the patch doesn't recognize it."));
    }
    Ok(offsets)
}

fn experiment_slots(image: &ElfImage, constants: &Section, relocations: &[Relocation], name: &str) -> HashSet<i64> {
    let strings = constants.find(name);
    if strings.is_empty() {
        return HashSet::new();
    }
    let segments: Vec<&Section> = image.data_segments().collect();
    let length_at = |segment: &Section, address: i64| segment.u64(address - segment.address + 8);
    let named = |segment: &Section, address| length_at(segment, address) == Some(name.len() as u64);

    let mut names = HashSet::new();
    for segment in &segments {
        let first = (8 - segment.address % 8) % 8;
        for offset in (first..segment.len()).step_by(8) {
            let address = segment.address + offset;
            if named(segment, address) && segment.u64(offset).is_some_and(|value| strings.contains(&(value as i64))) {
                names.insert(address);
            }
        }
    }
    names.extend(
        relocations
            .iter()
            .filter(|relocation| strings.contains(&relocation.target) && relocation.address % 8 == 0)
            .map(|relocation| relocation.address)
            .filter(|address| segments.iter().any(|segment| *address >= segment.address && named(segment, *address))),
    );

    let image_end = segments.iter().map(|segment| segment.end()).fold(constants.end(), i64::max);
    let is_data = |pointer: i64| (constants.address..image_end).contains(&pointer);
    let mut definitions = names.clone();
    for name in &names {
        let Some(segment) = segments.iter().find(|segment| (segment.address..segment.end()).contains(name)) else {
            continue;
        };
        for previous in [name - 16, name - 32] {
            if previous < segment.address
                || !length_at(segment, previous).is_some_and(|length| (1..=256).contains(&length))
            {
                break;
            }
            let inline = segment.u64(previous - segment.address).is_some_and(|value| is_data(value as i64));
            let relocated =
                || relocations.iter().any(|relocation| relocation.address == previous && is_data(relocation.target));
            if !inline && !relocated() {
                break;
            }
            definitions.insert(previous);
        }
    }

    let mut slots = definitions.clone();
    slots.extend(
        relocations
            .iter()
            .filter(|relocation| definitions.contains(&relocation.target) && relocation.address % 8 == 0)
            .map(|relocation| relocation.address),
    );
    slots
}
