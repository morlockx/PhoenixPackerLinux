// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::fmt::Write;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use attohttpc::ResponseReader;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::installer::Error;

#[cfg(not(feature = "test-server"))]
const SERVERS: [&str; 2] = ["https://updates.discord.com", PACKAGE_SERVER];
#[cfg(feature = "test-server")]
const SERVERS: [&str; 2] = ["http://127.0.0.1:8099"; 2];

const PACKAGE_SERVER: &str = "https://development.dl2.discordapp.net";
const MANIFEST_PATH: &str = "/distributions/phoenix/manifests/latest?platform=linux&arch=x64&channel=development";
const MAX_MANIFEST: usize = 32 << 20;
const ATTEMPTS: u32 = 5;
const TIMEOUT: Duration = Duration::from_secs(20);

const UNEXPECTED: Error = Error::Message("Discord sent an unexpected response.");
const CHANGED: Error =
    Error::Message("Discord changed how Phoenix is downloaded. You need a newer version of this program.");

pub struct Package {
    path: String,
    sha256: String,
    pub version: String,
    pub size: u64,
}

#[derive(Deserialize)]
struct Manifest {
    full: Full,
}

#[derive(Deserialize)]
struct Full {
    host_version: Vec<u64>,
    package_sha256: String,
    package_size: u64,
    url: String,
}

pub fn latest_package(cancelled: &AtomicBool) -> Result<Package, Error> {
    let mut request = Request::get(&format!("{}{MANIFEST_PATH}", SERVERS[0]), 0)?;
    if request.status != 200 {
        return Err(Error::Http(request.status));
    }
    let mut body = Vec::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        check(cancelled)?;
        match request.read(&mut buffer)? {
            0 => break,
            count => body.extend_from_slice(&buffer[..count]),
        }
        if body.len() > MAX_MANIFEST {
            return Err(UNEXPECTED);
        }
    }

    let Manifest { full } = serde_json::from_slice(&body).map_err(|_| UNEXPECTED)?;
    let version = full.host_version.iter().map(u64::to_string).collect::<Vec<_>>().join(".");
    let path = format!("/distro/phoenix/development/linux/x64/{version}/full.distro");
    if version.is_empty() || full.package_size == 0 || full.url != format!("{PACKAGE_SERVER}{path}") {
        return Err(CHANGED);
    }
    Ok(Package { path, sha256: full.package_sha256, version, size: full.package_size })
}

impl Package {
    pub fn download(
        &self,
        cancelled: &AtomicBool,
        mut sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut hash = Sha256::new();
        let mut received = 0;
        let mut failures = 0;
        while received < self.size {
            let before = received;
            let result = self.download_from(received, cancelled, |data| {
                received += data.len() as u64;
                if received > self.size {
                    return Err(UNEXPECTED);
                }
                hash.update(data);
                sink(data)
            });
            match result {
                Ok(()) if received == self.size => break,
                Ok(()) | Err(Error::Connection) => {}
                Err(error) => return Err(error),
            }
            failures = if received > before { 1 } else { failures + 1 };
            if failures >= ATTEMPTS {
                return Err(Error::Connection);
            }
            for _ in 0..failures * 10 {
                check(cancelled)?;
                thread::sleep(Duration::from_millis(100));
            }
        }

        let digest = hash.finalize().iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        if digest != self.sha256 {
            return Err(Error::Message("The download is corrupted. Please try again."));
        }
        Ok(())
    }

    fn download_from(
        &self,
        start: u64,
        cancelled: &AtomicBool,
        mut sink: impl FnMut(&[u8]) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let mut request = Request::get(&format!("{}{}", SERVERS[1], self.path), start)?;
        if request.status != if start == 0 { 200 } else { 206 } {
            return Err(Error::Http(request.status));
        }
        let mut buffer = vec![0; 256 * 1024];
        loop {
            check(cancelled)?;
            match request.read(&mut buffer)? {
                0 => return Ok(()),
                count => sink(&buffer[..count])?,
            }
        }
    }
}

fn check(cancelled: &AtomicBool) -> Result<(), Error> {
    if cancelled.load(Ordering::Relaxed) { Err(Error::Cancelled) } else { Ok(()) }
}

struct Request {
    body: ResponseReader,
    status: u16,
}

impl Request {
    fn get(url: &str, start: u64) -> Result<Self, Error> {
        let mut request = attohttpc::get(url)
            .follow_redirects(false)
            .connect_timeout(TIMEOUT)
            .read_timeout(TIMEOUT)
            .header("User-Agent", "PhoenixPacker/1.0");
        if start > 0 {
            request = request.header("Range", format!("bytes={start}-"));
        }
        let (status, _, body) = request.send().map_err(|_| Error::Connection)?.split();
        Ok(Self { body, status: status.as_u16() })
    }

    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        self.body.read(buffer).map_err(|_| Error::Connection)
    }
}
