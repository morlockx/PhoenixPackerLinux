// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::fs;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

use crate::desktop;
use crate::download::latest_package;
use crate::unpack::{EXECUTABLES, Unpacker};

const FOLDER: &str = "discordphoenix";
const MARKER: &str = ".phoenixpacker";

const BUSY: Error =
    Error::Message("Discord Phoenix is running. Quit it completely (check the system tray) and try again.");

#[derive(Debug)]
pub enum Error {
    Cancelled,
    Connection,
    Http(u16),
    Io(io::Error),
    Message(&'static str),
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Cancelled. Nothing was changed."),
            Self::Connection => f.write_str("Couldn't connect to Discord. Check your connection and try again."),
            Self::Http(status) => write!(f, "Discord's server returned an error (HTTP {status})."),
            Self::Io(error) if error.kind() == io::ErrorKind::StorageFull => f.write_str("Not enough disk space."),
            Self::Io(error) if error.get_ref().is_some() => write!(f, "{error}"),
            Self::Io(error) => write!(f, "Couldn't write the files: {error}"),
            Self::Message(text) => f.write_str(text),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    Running,
    Installed,
    Removed,
    Failed,
    Cancelled,
}

#[derive(Clone, Default)]
pub struct Status {
    pub stage: Stage,
    pub text: String,
    pub progress: Option<f32>,
    pub notices: Vec<String>,
}

#[derive(Clone)]
pub struct Installation {
    pub exe: PathBuf,
    pub version: String,
}

impl Installation {
    pub fn find() -> Option<Self> {
        let folder = Folders::new().ok()?.current;
        let version = fs::read_to_string(folder.join(MARKER)).ok()?.trim().to_owned();
        Some(Self { exe: executable(&folder)?, version })
    }
}

struct Folders {
    current: PathBuf,
    staging: PathBuf,
    previous: PathBuf,
}

impl Folders {
    fn new() -> Result<Self, Error> {
        let base = desktop::data_home().ok_or(Error::Message("Couldn't find your home folder."))?;
        let named = |suffix| base.join(format!("{FOLDER}{suffix}"));
        Ok(Self { current: named(""), staging: named(".new"), previous: named(".old") })
    }

    fn recover(&self) -> io::Result<()> {
        if self.previous.exists() {
            if self.current.exists() {
                fs::remove_dir_all(&self.previous)?;
            } else {
                fs::rename(&self.previous, &self.current)?;
            }
        }
        if self.staging.exists() {
            fs::remove_dir_all(&self.staging)?;
        }
        Ok(())
    }

    fn set_aside(&self) -> Result<Option<String>, Error> {
        if !self.current.exists() {
            return Ok(None);
        }
        let empty = fs::read_dir(&self.current)?.next().is_none();
        if empty || self.current.join(MARKER).is_file() {
            fs::rename(&self.current, &self.previous)?;
            return Ok(None);
        }
        let mut number = 1;
        loop {
            let name = format!("{FOLDER}-backup{number}");
            let backup = self.current.with_file_name(&name);
            if !backup.exists() {
                fs::rename(&self.current, &backup)?;
                return Ok(Some(name));
            }
            number += 1;
        }
    }
}

fn executable(folder: &Path) -> Option<PathBuf> {
    EXECUTABLES.iter().map(|name| folder.join(name)).find(|path| path.is_file())
}

fn ensure_closed(folder: &Path) -> Result<(), Error> {
    if desktop::is_running(folder) { Err(BUSY) } else { Ok(()) }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Shared {
    status: Arc<Mutex<Status>>,
    cancelled: Arc<AtomicBool>,
    wake: Wake,
}

impl Shared {
    fn status(&self) -> MutexGuard<'_, Status> {
        self.status.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn set(&self, status: Status) {
        *self.status() = status;
        (self.wake)();
    }

    fn step(&self, text: impl Into<String>, progress: Option<f32>) {
        self.set(Status { stage: Stage::Running, text: text.into(), progress, notices: Vec::new() });
    }

    fn install(&self, experiments: bool, pin: bool) -> Result<Status, Error> {
        let folders = Folders::new()?;
        folders.recover()?;
        ensure_closed(&folders.current)?;

        self.step("Looking for the latest version…", None);
        let package = latest_package(&self.cancelled)?;
        let base = folders.current.parent().unwrap_or(&folders.current);
        fs::create_dir_all(base)?;
        if desktop::free_space(base).is_some_and(|free| free < package.size.saturating_mul(4)) {
            return Err(io::Error::from(io::ErrorKind::StorageFull).into());
        }

        fs::create_dir(&folders.staging)?;
        let mut unpacker = Unpacker::new(&folders.staging, experiments);
        let mut received = 0;
        package.download(&self.cancelled, |data| {
            unpacker.feed(data)?;
            received += data.len() as u64;
            let text = format!("Downloading and injecting… {} of {} MB", received >> 20, package.size >> 20);
            self.step(text, Some((received as f64 / package.size as f64) as f32));
            Ok(())
        })?;
        let unpacked = unpacker.finish()?;
        fs::write(folders.staging.join(MARKER), &package.version)?;

        self.step("Installing…", None);
        let mut notices = Vec::new();
        if let Some(name) = folders.set_aside()? {
            notices.push(format!("Another {FOLDER} folder already existed. It was kept as {name}."));
        }
        if fs::rename(&folders.staging, &folders.current).is_err() {
            folders.recover()?;
            return Err(Error::Message("Couldn't move the Discord folder into place."));
        }
        let _ = fs::remove_dir_all(&folders.previous);

        let shortcuts = executable(&folders.current).map(|exe| desktop::create_shortcuts(&folders.current, &exe));
        if !matches!(shortcuts, Some(Ok(()))) {
            notices.push("Some shortcuts couldn't be created.".into());
        }
        if pin && !desktop::pin() {
            notices.push("It couldn't be pinned to the dock.".into());
        }
        if unpacked.expiry_failed {
            notices.push("The build expiry couldn't be disabled. Update again if Discord says it has expired.".into());
        }
        if unpacked.experiments_failed {
            notices.push("Experiments couldn't be enabled in this version. Everything else works as usual.".into());
        }
        Ok(Status { stage: Stage::Installed, text: "Discord Phoenix is installed.".into(), progress: None, notices })
    }

    fn uninstall(&self) -> Result<Status, Error> {
        let folders = Folders::new()?;
        folders.recover()?;
        if !folders.current.join(MARKER).is_file() {
            return Err(Error::Message("Discord Phoenix wasn't installed with this program."));
        }
        ensure_closed(&folders.current)?;
        fs::rename(&folders.current, &folders.previous)?;
        desktop::remove_shortcuts();
        fs::remove_dir_all(&folders.previous)?;
        Ok(Status { stage: Stage::Removed, text: "Discord Phoenix was uninstalled.".into(), ..Status::default() })
    }
}

pub struct Installer {
    shared: Shared,
    thread: Option<JoinHandle<()>>,
}

impl Installer {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            shared: Shared { status: Arc::default(), cancelled: Arc::default(), wake: Arc::new(wake) },
            thread: None,
        }
    }

    pub fn status(&self) -> Status {
        self.shared.status().clone()
    }

    pub fn install(&mut self, experiments: bool, pin: bool) {
        self.start("Preparing…", move |shared| shared.install(experiments, pin));
    }

    pub fn uninstall(&mut self) {
        self.start("Uninstalling…", Shared::uninstall);
    }

    pub fn cancel(&self) {
        self.shared.cancelled.store(true, Ordering::Relaxed);
    }

    fn start(&mut self, text: &str, work: impl FnOnce(&Shared) -> Result<Status, Error> + Send + 'static) {
        if self.status().stage == Stage::Running {
            return;
        }
        self.wait();
        self.shared.cancelled.store(false, Ordering::Relaxed);
        self.shared.step(text, None);
        let shared = self.shared.clone();
        self.thread = Some(thread::spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| work(&shared)))
                .unwrap_or(Err(Error::Message("The program ran into an unexpected error.")));
            shared.set(result.unwrap_or_else(|error| {
                if let Ok(folders) = Folders::new() {
                    let _ = fs::remove_dir_all(folders.staging);
                }
                let stage = if matches!(error, Error::Cancelled) { Stage::Cancelled } else { Stage::Failed };
                Status { stage, text: error.to_string(), ..Status::default() }
            }));
        }));
    }

    fn wait(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Installer {
    fn drop(&mut self) {
        self.cancel();
        self.wait();
    }
}
