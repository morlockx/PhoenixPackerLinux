// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

mod access;
mod elf;
mod experiments;
mod expiry;

use std::fmt;

pub use access::patch_access;
pub use experiments::patch_experiments;
pub use expiry::patch_expiry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchError {
    Invalid(&'static str),
    Unsupported(&'static str),
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (Self::Invalid(reason) | Self::Unsupported(reason)) = self;
        f.write_str(reason)
    }
}

impl std::error::Error for PatchError {}
