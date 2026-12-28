// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::collections::HashSet;
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use brotli_decompressor::DecompressorWriter;

use crate::patch::{PatchError, patch_access, patch_experiments, patch_expiry};

const BLOCK: usize = 512;
const MAX_NAME: u64 = 32 * 1024;
const MAX_EXECUTABLE: u64 = 1 << 30;
pub const EXECUTABLES: [&str; 2] = ["bin/DiscordDevelopment", "bin/discord-phoenix"];

pub struct Unpacker(DecompressorWriter<TarWriter>);

pub struct Unpacked {
    pub expiry_failed: bool,
    pub experiments_failed: bool,
}

impl Unpacker {
    pub fn new(folder: &Path, experiments: bool) -> Self {
        Self(DecompressorWriter::new(TarWriter::new(folder.to_owned(), experiments), 256 * 1024))
    }

    pub fn feed(&mut self, data: &[u8]) -> io::Result<()> {
        self.0.write_all(data)
    }

    pub fn finish(mut self) -> io::Result<Unpacked> {
        self.0.close()?;
        let tar = self.0.get_ref();
        if !matches!(tar.state, State::End) {
            return Err(invalid());
        }
        if !tar.has_executable {
            return Err(patch_failed(PatchError::Unsupported("The package doesn't contain the Discord executable.")));
        }
        Ok(Unpacked { expiry_failed: tar.expiry_failed, experiments_failed: tar.experiments_failed })
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "The Discord package has an unknown format.")
}

fn patch_failed(error: PatchError) -> io::Error {
    io::Error::new(io::ErrorKind::Unsupported, error)
}

enum Entry {
    LongName(Vec<u8>),
    File(File),
    Executable { file: File, bytes: Vec<u8> },
    Skip,
}

enum State {
    Header(Vec<u8>),
    Data { entry: Entry, remaining: u64, padding: u64 },
    End,
}

struct TarWriter {
    folder: PathBuf,
    experiments: bool,
    state: State,
    long_name: Option<String>,
    names: HashSet<String>,
    has_executable: bool,
    expiry_failed: bool,
    experiments_failed: bool,
}

impl TarWriter {
    fn new(folder: PathBuf, experiments: bool) -> Self {
        Self {
            folder,
            experiments,
            state: State::Header(Vec::with_capacity(BLOCK)),
            long_name: None,
            names: HashSet::new(),
            has_executable: false,
            expiry_failed: false,
            experiments_failed: false,
        }
    }

    fn begin(&mut self, header: &[u8]) -> io::Result<State> {
        if header.iter().all(|byte| *byte == 0) {
            return Ok(State::End);
        }
        let sum: u64 = header
            .iter()
            .enumerate()
            .map(|(index, byte)| if (148..156).contains(&index) { 32 } else { u64::from(*byte) })
            .sum();
        if sum != octal(&header[148..156])? {
            return Err(invalid());
        }

        let size = octal(&header[124..136])?;
        let entry = if header[156] == b'L' {
            if size > MAX_NAME {
                return Err(invalid());
            }
            Entry::LongName(Vec::new())
        } else {
            let path = match self.long_name.take() {
                Some(name) => name,
                None => text(&header[..100])?,
            };
            if path == "delta_manifest.json" {
                Entry::Skip
            } else {
                let name =
                    path.strip_prefix("files/").filter(|_| matches!(header[156], 0 | b'0')).ok_or_else(invalid)?;
                self.begin_file(name, size, octal(&header[100..108])? as u32)?
            }
        };
        self.advance(entry, size, size.wrapping_neg() % BLOCK as u64)
    }

    fn begin_file(&mut self, name: &str, size: u64, mode: u32) -> io::Result<Entry> {
        if !is_safe_name(name) || !self.names.insert(name.to_owned()) {
            return Err(invalid());
        }
        let path: PathBuf = self.folder.iter().chain(name.split('/').map(AsRef::as_ref)).collect();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = File::create(path)?;
        if !EXECUTABLES.contains(&name) {
            file.set_permissions(Permissions::from_mode(mode & 0o777 | 0o600))?;
            return Ok(Entry::File(file));
        }
        if size > MAX_EXECUTABLE {
            return Err(invalid());
        }
        self.has_executable = true;
        file.set_permissions(Permissions::from_mode(0o755))?;
        Ok(Entry::Executable { file, bytes: Vec::with_capacity(size as usize) })
    }

    fn advance(&mut self, entry: Entry, remaining: u64, padding: u64) -> io::Result<State> {
        if remaining > 0 {
            return Ok(State::Data { entry, remaining, padding });
        }
        match entry {
            Entry::LongName(bytes) => self.long_name = Some(text(&bytes)?),
            Entry::Executable { mut file, mut bytes } => {
                patch_access(&mut bytes).map_err(patch_failed)?;
                self.expiry_failed |= patch_expiry(&mut bytes).is_err();
                self.experiments_failed |= self.experiments && patch_experiments(&mut bytes).is_err();
                file.write_all(&bytes)?;
            }
            Entry::File(_) | Entry::Skip => {}
        }
        Ok(match padding {
            0 => State::Header(Vec::with_capacity(BLOCK)),
            _ => State::Data { entry: Entry::Skip, remaining: padding, padding: 0 },
        })
    }
}

impl Write for TarWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match std::mem::replace(&mut self.state, State::End) {
            State::End => Ok(data.len()),
            State::Header(mut header) => {
                let count = data.len().min(BLOCK - header.len());
                header.extend_from_slice(&data[..count]);
                self.state = if header.len() == BLOCK { self.begin(&header)? } else { State::Header(header) };
                Ok(count)
            }
            State::Data { mut entry, remaining, padding } => {
                let count = data.len().min(usize::try_from(remaining).unwrap_or(usize::MAX));
                match &mut entry {
                    Entry::LongName(bytes) | Entry::Executable { bytes, .. } => bytes.extend_from_slice(&data[..count]),
                    Entry::File(file) => file.write_all(&data[..count])?,
                    Entry::Skip => {}
                }
                self.state = self.advance(entry, remaining - count as u64, padding)?;
                Ok(count)
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn text(field: &[u8]) -> io::Result<String> {
    let bytes = field.split(|byte| *byte == 0).next().unwrap_or_default();
    String::from_utf8(bytes.to_vec()).map_err(|_| invalid())
}

fn octal(field: &[u8]) -> io::Result<u64> {
    u64::from_str_radix(text(field)?.trim(), 8).map_err(|_| invalid())
}

fn is_safe_name(name: &str) -> bool {
    name.split('/').all(|part| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && !part.contains(|c: char| c.is_control() || c == '\\' || c == ':')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_names_outside_the_folder() {
        for name in ["../a", "a/../b", "/a", "a//b", "a\\..\\b", "C:a", "a/.", "..", "", "a\0b"] {
            assert!(!is_safe_name(name), "{name:?}");
        }
        for name in ["bin/DiscordDevelopment", "lib/libfoo.so.1", "long folder/ñ.txt", ".config", "a..b"] {
            assert!(is_safe_name(name), "{name:?}");
        }
    }

    #[test]
    fn reads_octal_fields() {
        assert_eq!(octal(b"0000755\0").unwrap(), 0o755);
        assert_eq!(octal(b" 1750 \0\0").unwrap(), 0o1750);
        assert!(octal(b"0000008\0").is_err());
        assert!(octal(b"\0\0\0\0").is_err());
    }
}
