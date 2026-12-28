// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use std::env;
use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const ENTRY: &str = "discord-phoenix.desktop";
const ICON_EXTENSIONS: [&str; 2] = ["svg", "png"];
const ICON_NAMES: [&str; 3] = ["discord", "icon", "logo"];
const FAVORITES: [&str; 2] = ["org.gnome.shell", "favorite-apps"];

pub fn claim_single_instance() -> Option<File> {
    let folder = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).or_else(data_home)?;
    fs::create_dir_all(&folder).ok()?;
    let lock = File::create(folder.join("phoenix-packer.lock")).ok()?;
    lock.try_lock().is_ok().then_some(lock)
}

fn home() -> Option<PathBuf> {
    env::home_dir().filter(|path| path.is_absolute())
}

pub fn data_home() -> Option<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(home()?.join(".local/share")))
}

pub fn free_space(folder: &Path) -> Option<u64> {
    let stats = rustix::fs::statvfs(folder).ok()?;
    stats.f_bavail.checked_mul(stats.f_frsize)
}

pub fn is_running(folder: &Path) -> bool {
    let (Ok(folder), Ok(processes)) = (folder.canonicalize(), fs::read_dir("/proc")) else { return false };
    processes
        .flatten()
        .filter_map(|process| fs::read_link(process.path().join("exe")).ok())
        .any(|exe| exe.starts_with(&folder))
}

pub fn launch(exe: &Path) {
    let folder = exe.parent().unwrap_or(exe);
    let _ = Command::new(exe)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
}

fn run(program: &str, args: &[&OsStr]) -> Option<String> {
    let output = Command::new(program).args(args).stdin(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn applications() -> Option<PathBuf> {
    Some(data_home()?.join("applications"))
}

fn desktop_folder() -> Option<PathBuf> {
    let home = home()?;
    run("xdg-user-dir", &["DESKTOP".as_ref()])
        .map(PathBuf::from)
        .or_else(|| Some(home.join("Desktop")))
        .filter(|path| path.is_dir() && *path != home)
}

fn refresh_menu(applications: &Path) {
    run("update-desktop-database", &["-q".as_ref(), applications.as_ref()]);
}

pub fn create_shortcuts(folder: &Path, exe: &Path) -> io::Result<()> {
    let applications = applications().ok_or(io::ErrorKind::NotFound)?;
    let icon = find_icon(folder);
    let entry = desktop_entry(exe, icon.as_deref()).ok_or(io::ErrorKind::InvalidFilename)?;
    fs::create_dir_all(&applications)?;
    fs::write(applications.join(ENTRY), &entry)?;
    refresh_menu(&applications);

    if let Some(desktop) = desktop_folder() {
        let shortcut = desktop.join(ENTRY);
        fs::write(&shortcut, &entry)?;
        fs::set_permissions(&shortcut, Permissions::from_mode(0o755))?;
        run("gio", &["set".as_ref(), shortcut.as_ref(), "metadata::trusted".as_ref(), "true".as_ref()]);
    }
    Ok(())
}

pub fn remove_shortcuts() {
    for folder in [applications(), desktop_folder()].into_iter().flatten() {
        let _ = fs::remove_file(folder.join(ENTRY));
    }
    if let Some(applications) = applications() {
        refresh_menu(&applications);
    }
    unpin();
}

fn desktop_entry(exe: &Path, icon: Option<&Path>) -> Option<String> {
    let exec = quote_exec(exe.to_str()?);
    let path = escape(exe.parent()?.to_str()?);
    let icon = icon.and_then(Path::to_str).map_or_else(|| "discord".to_owned(), escape);
    if [&exec, &path, &icon].iter().any(|value| value.contains(char::is_control)) {
        return None;
    }
    Some(format!(
        "[Desktop Entry]\nType=Application\nName=Discord Phoenix\nComment=Chat, voice and video\nExec={exec}\n\
         Path={path}\nIcon={icon}\nTerminal=false\nCategories=Network;InstantMessaging;\n"
    ))
}

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\")
}

fn quote_exec(path: &str) -> String {
    let mut quoted = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
        if c == '%' {
            quoted.push('%');
        }
    }
    quoted.push('"');
    escape(&quoted)
}

fn find_icon(folder: &Path) -> Option<PathBuf> {
    let mut best: Option<(usize, u64, PathBuf)> = None;
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for item in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = item.path();
            let Ok(metadata) = item.metadata() else { continue };
            if metadata.is_dir() {
                folders.push(path);
                continue;
            }
            let part = |part: Option<&OsStr>| part.unwrap_or_default().to_string_lossy().to_lowercase();
            let (name, extension) = (part(path.file_stem()), part(path.extension()));
            let rank = ICON_NAMES.iter().position(|icon| name.contains(icon));
            let Some(rank) = rank.filter(|_| ICON_EXTENSIONS.contains(&extension.as_str())) else { continue };
            let better = best
                .as_ref()
                .is_none_or(|(best_rank, size, _)| rank < *best_rank || (rank == *best_rank && metadata.len() > *size));
            if better {
                best = Some((rank, metadata.len(), path));
            }
        }
    }
    best.map(|(_, _, path)| path)
}

pub fn can_pin() -> bool {
    env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop == "GNOME"))
        && favorites().is_some()
}

fn favorites() -> Option<Vec<String>> {
    let [schema, key] = FAVORITES;
    parse_list(&run("gsettings", &["get".as_ref(), schema.as_ref(), key.as_ref()])?)
}

fn set_favorites(favorites: &[String]) -> bool {
    let [schema, key] = FAVORITES;
    let list = format_list(favorites);
    run("gsettings", &["set".as_ref(), schema.as_ref(), key.as_ref(), list.as_ref()]).is_some()
}

pub fn pin() -> bool {
    let Some(mut favorites) = favorites() else { return false };
    if favorites.iter().any(|favorite| favorite == ENTRY) {
        return true;
    }
    favorites.push(ENTRY.to_owned());
    set_favorites(&favorites)
}

fn unpin() {
    if let Some(mut favorites) = favorites().filter(|_| can_pin()) {
        let count = favorites.len();
        favorites.retain(|favorite| favorite != ENTRY);
        if favorites.len() != count {
            set_favorites(&favorites);
        }
    }
}

fn parse_list(text: &str) -> Option<Vec<String>> {
    let items = text.trim().trim_start_matches("@as ").strip_prefix('[')?.strip_suffix(']')?.trim();
    if items.is_empty() {
        return Some(Vec::new());
    }
    items
        .split(',')
        .map(|item| {
            let item = item.trim().strip_prefix('\'')?.strip_suffix('\'')?;
            (!item.contains(['\'', '"', '\\'])).then(|| item.to_owned())
        })
        .collect()
}

fn format_list(items: &[String]) -> String {
    let items: Vec<String> = items.iter().map(|item| format!("'{item}'")).collect();
    format!("[{}]", items.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_special_paths() {
        assert_eq!(quote_exec("/home/a b/Discord"), r#""/home/a b/Discord""#);
        assert_eq!(quote_exec(r"/a$b`c%d\e"), r#""/a\\$b\\`c%%d\\\\e""#);
        assert!(desktop_entry(Path::new("/a\nExec=x/b"), None).is_none());
    }

    #[test]
    fn edits_favorite_lists() {
        for (text, expected) in [("@as []", vec![]), ("['a.desktop', 'b.desktop']", vec!["a.desktop", "b.desktop"])] {
            assert_eq!(parse_list(text).unwrap(), expected);
        }
        assert_eq!(format_list(&["a".into(), "b".into()]), "['a', 'b']");
        for text in ["", "nothing", "['a'", r#"["it's"]"#] {
            assert!(parse_list(text).is_none(), "{text}");
        }
    }
}
