// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use super::PatchError;
use super::elf::{ElfImage, Section};

const DEADLINE_GUARD: [u8; 9] = [0x80, 0x7f, 0x11, 0x00, 0x74, 0x03, 0x31, 0xc0, 0xc3];
const STATE_GUARD: [u8; 12] = [0x31, 0xc0, 0x80, 0x7e, 0x11, 0x00, 0x75, 0x1d, 0x0f, 0xb6, 0x4e, 0x12];
const DISABLED_STATE: [u8; 6] = [0x89, 0x07, 0x48, 0x89, 0xf8, 0xc3];
const WEEK: u32 = 7 * 24 * 60 * 60 * 1000;
const NOP: u8 = 0x90;
const JMP: u8 = 0xeb;

pub fn patch_expiry(exe: &mut [u8]) -> Result<(), PatchError> {
    let (deadline, state) = find_branches(exe)?;
    exe[deadline..deadline + 2].fill(NOP);
    exe[state] = JMP;
    Ok(())
}

fn find_branches(exe: &[u8]) -> Result<(usize, usize), PatchError> {
    let code = ElfImage::parse(exe)?.code()?;
    let deadline = single(code.offsets_of(&DEADLINE_GUARD).filter(|offset| compares_dates(&code, *offset)))?;
    let state = single(code.offsets_of(&STATE_GUARD).filter(|offset| {
        let target = offset + 8 + i64::from(STATE_GUARD[7]);
        code.matches(target, &DISABLED_STATE) && compares_dates(&code, *offset)
    }))?;
    Ok((code.file_offset + deadline as usize + 4, code.file_offset + state as usize + 6))
}

fn compares_dates(code: &Section, offset: i64) -> bool {
    let start = offset as usize;
    let body = &code.data[start..code.data.len().min(start + 256)];
    let position = |value: u32| body.windows(4).position(|window| window == value.to_le_bytes());
    matches!((position(2 * WEEK), position(WEEK)), (Some(expiry), Some(warning)) if expiry < warning)
}

fn single(mut offsets: impl Iterator<Item = i64>) -> Result<i64, PatchError> {
    match (offsets.next(), offsets.next()) {
        (Some(offset), None) => Ok(offset),
        _ => Err(PatchError::Unsupported("Couldn't find the build expiry checks.")),
    }
}
