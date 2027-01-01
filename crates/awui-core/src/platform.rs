//! Where settings and running state live, and how a leading `~` expands. One
//! home for the OS differences, so every module asks the same place.
use std::path::{Path, PathBuf};

/// This account's home folder, when the platform names one.
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| if cfg!(windows) { std::env::var_os("USERPROFILE") } else { None })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Windows names the home folder `USERPROFILE`, while awui and several agents read `HOME`. Called first in `main`,
/// this gives the process and everything it starts the one name; it does nothing elsewhere or when `HOME` is set.
pub fn adopt_home() {
    #[cfg(windows)]
    if std::env::var_os("HOME").is_none_or(|home| home.is_empty())
        && let Some(profile) = std::env::var_os("USERPROFILE")
    {
        // SAFETY: the first statement of main, before any other thread exists.
        unsafe { std::env::set_var("HOME", profile) };
    }
}

/// Put the folders agents install themselves into at the end of `PATH`. A program started from a menu or a service often
/// never saw them: a shell's startup file adds them, or the installer did after this session began. Listed whether or not
/// they exist yet, so an agent installed while awui runs is found by its next check. The person's own order comes first.
/// Called right after `adopt_home`, for the same reason.
pub fn adopt_user_programs() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if let Some(longer) = with_user_programs(&path, &home_dir(), |name| std::env::var_os(name).filter(|dir| !dir.is_empty()).map(PathBuf::from)) {
        // SAFETY: called from the first lines of main, before any other thread exists.
        unsafe { std::env::set_var("PATH", longer) };
    }
}

fn with_user_programs(path: &std::ffi::OsStr, home: &Path, folder: impl Fn(&str) -> Option<PathBuf>) -> Option<std::ffi::OsString> {
    let mut dirs: Vec<PathBuf> = std::env::split_paths(path).collect();
    let before = dirs.len();
    let mut known = vec![home.join(".local").join("bin"), home.join(".bun").join("bin"), home.join(".opencode").join("bin")];
    if cfg!(windows) {
        known.extend(folder("APPDATA").map(|dir| dir.join("npm")));
        known.extend(folder("LOCALAPPDATA").map(|dir| dir.join("Microsoft").join("WinGet").join("Links")));
        // npm's own programs are scripts that ask for node.
        known.extend(folder("ProgramFiles").map(|dir| dir.join("nodejs")));
    } else {
        known.push(home.join(".npm-global").join("bin"));
    }
    for dir in known { if dir.is_absolute() && !dirs.contains(&dir) { dirs.push(dir); } }
    if dirs.len() == before { None } else { std::env::join_paths(dirs).ok() }
}

/// The process's variables. Windows compares names without case and spells this one `Path`; every map built from
/// these compares exactly, so it gets the name the rest of the code asks for.
pub fn environment() -> impl Iterator<Item = (String, String)> {
    std::env::vars().map(|(name, value)| if cfg!(windows) && name.eq_ignore_ascii_case("PATH") { ("PATH".to_string(), value) } else { (name, value) })
}

/// A path with its links resolved, as people and other programs write it. `std::fs::canonicalize` answers
/// `\\?\C:\…` on Windows, which git, node and `cmd` refuse and no typed path ever equals.
pub fn real_path(path: impl AsRef<Path>) -> std::io::Result<PathBuf> { dunce::canonicalize(path) }

/// `real_path` off the async workers, as `tokio::fs` does its own.
pub async fn real_path_async(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let path = path.as_ref().to_owned();
    tokio::task::spawn_blocking(move || dunce::canonicalize(path)).await.map_err(std::io::Error::other)?
}

/// Which file a path or an open handle is, to tell a swap from the file that was checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileIdentity {
    pub device: u64,
    pub inode: u64,
}

impl FileIdentity {
    /// The file or folder a path leads to, through links.
    pub fn of_path(path: &Path) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::metadata(path)?;
            Ok(Self { device: meta.dev(), inode: meta.ino() })
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;
            // A folder only opens with the backup flag, and asking for no access reads nothing.
            Self::of_file(&std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?)
        }
    }

    pub fn of_file(file: &std::fs::File) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = file.metadata()?;
            Ok(Self { device: meta.dev(), inode: meta.ino() })
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
            let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: the handle is open for the whole call and `info` is the type it writes.
            if unsafe { GetFileInformationByHandle(file.as_raw_handle() as _, &mut info) } == 0 { return Err(std::io::Error::last_os_error()); }
            Ok(Self { device: info.dwVolumeSerialNumber.into(), inode: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow) })
        }
    }
}

/// The open flag that never follows a link in the last component. Windows opens the link itself instead of
/// failing, so a caller there still sees that it is not a regular file, or not the file it checked.
#[cfg(unix)]
pub const NO_FOLLOW: i32 = libc::O_NOFOLLOW;
#[cfg(windows)]
pub const NO_FOLLOW: u32 = windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

/// Read a file without following a link in its last component.
pub fn open_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;
    #[cfg(windows)]
    use std::os::windows::fs::OpenOptionsExt;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(NO_FOLLOW).open(path)?;
    if cfg!(windows) && file.metadata()?.file_type().is_symlink() { return Err(std::io::Error::other("the path is a link")); }
    Ok(file)
}

fn config_base(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    if let Some(xdg) = env("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg);
    }
    if cfg!(windows) {
        return env("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"));
    }
    home.join(".config")
}

fn state_base(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    if let Some(xdg) = env("XDG_STATE_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg);
    }
    if cfg!(windows) {
        return env("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"));
    }
    home.join(".local").join("state")
}

/// Default awui settings folder: `$XDG_CONFIG_HOME/awui` (or `%APPDATA%\awui`).
pub fn default_config_dir(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    config_base(env, home).join("awui")
}

/// Default awui state folder: `$XDG_STATE_HOME/awui` (or `%LOCALAPPDATA%\awui`).
pub fn default_state_dir(env: &dyn Fn(&str) -> Option<String>, home: &Path) -> PathBuf {
    state_base(env, home).join("awui")
}

/// Whether a path a client or a repository names could leave the project it is read against: absolute, or through
/// `..`. Windows also reads `\\` as a separator and `C:x` as another drive's folder.
pub fn leaves_project(path: &str) -> bool {
    let separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    path.starts_with(separator) || path.split(separator).any(|part| part == "..") || (cfg!(windows) && path.contains(':'))
}

/// What this computer calls itself, when the system says: `/etc/hostname`, or `COMPUTERNAME` on Windows.
pub fn computer_name() -> Option<String> {
    let name = if cfg!(windows) { std::env::var("COMPUTERNAME").ok()? } else { std::fs::read_to_string("/etc/hostname").ok()? };
    let name: String = name.trim().chars().take(128).filter(|c| !c.is_control()).collect();
    let mut chars = name.chars();
    Some(chars.next()?.to_uppercase().collect::<String>() + chars.as_str())
}

/// Expand a leading `~` or `~/` against `home`. `~user` is left alone (not this account).
pub fn expand_home(p: &str, home: &Path) -> PathBuf {
    if p == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = p.strip_prefix("~/").or_else(|| if cfg!(windows) { p.strip_prefix("~\\") } else { None }) {
        if rest.is_empty() {
            return home.to_path_buf();
        }
        return home.join(rest);
    }
    PathBuf::from(p)
}

/// Let the shells started after this be stopped with Ctrl+C. Windows hands a process's "ignore Ctrl+C" on to
/// everything it starts, and a server launched by ssh, a service or a scheduled task was itself started that way:
/// every program in its terminals would then run on through the key. Nothing to do elsewhere.
pub fn let_children_take_ctrl_c() {
    // SAFETY: a null handler with FALSE only clears this process's own ignore flag; no pointer is kept.
    #[cfg(windows)]
    unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0); }
}

/// Hermes's own default profile folder: `~/.hermes`, and on Windows `%LOCALAPPDATA%\hermes`, as its
/// `hermes_constants.py` decides it. `HERMES_HOME` goes before this, at the caller.
pub fn hermes_home(home: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        // The variable names the signed-in account's folder, so it counts only while `home` is that account's:
        // a server given another home (a test's scratch folder) must not read the person's Hermes.
        let account = std::env::var_os("USERPROFILE").map(PathBuf::from);
        let local = std::env::var_os("LOCALAPPDATA").filter(|dir| !dir.is_empty()).map(PathBuf::from);
        match local {
            Some(local) if account.as_deref() == Some(home) => local.join("hermes"),
            _ => home.join("AppData").join("Local").join("hermes"),
        }
    }
    #[cfg(not(windows))]
    home.join(".hermes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_agents_install_into_follow_the_persons_own_path() {
        let home = std::env::temp_dir().join("awui-home");
        let own = std::env::join_paths([home.join("first"), home.join(".bun").join("bin")]).unwrap();
        let longer = with_user_programs(&own, &home, |_| None).unwrap();
        let dirs: Vec<PathBuf> = std::env::split_paths(&longer).collect();
        assert_eq!(dirs[..2], [home.join("first"), home.join(".bun").join("bin")]);
        assert!(dirs.contains(&home.join(".local").join("bin")));
        assert_eq!(dirs.iter().filter(|dir| dir.ends_with(".bun/bin")).count(), 1);
        assert!(with_user_programs(&longer, &home, |_| None).is_none(), "a second start adds nothing");
    }

    #[test]
    fn a_path_that_leaves_the_project_is_told_from_one_that_stays() {
        for path in ["/etc/passwd", "../x", "src/../../x", ".."] { assert!(leaves_project(path), "{path}"); }
        for path in ["src/a.rs", "a..b/c", ".awui/x", "src/..hidden"] { assert!(!leaves_project(path), "{path}"); }
        // A backslash and a colon are ordinary letters of a file name everywhere but Windows.
        for path in ["C:\\x", "c:x", "\\x", "src\\..\\..\\x", "a.txt:stream"] { assert_eq!(leaves_project(path), cfg!(windows), "{path}"); }
    }

    #[test]
    fn hermes_lives_where_its_own_installer_puts_it() {
        let home = Path::new(if cfg!(windows) { "C:\\scratch\\nobody" } else { "/scratch/nobody" });
        let expected = if cfg!(windows) { home.join("AppData").join("Local").join("hermes") } else { home.join(".hermes") };
        assert_eq!(hermes_home(home), expected, "another home never reads the signed-in person's Hermes");
    }

    #[test]
    fn a_real_path_is_spelled_the_way_people_type_it() {
        let real = real_path(std::env::temp_dir()).unwrap();
        assert!(!real.to_string_lossy().starts_with("\\\\?\\"), "{}", real.display());
    }

    #[test]
    fn a_files_identity_follows_the_file_and_not_its_name() {
        let dir = std::env::temp_dir().join(format!("awui-identity-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let (one, two) = (dir.join("one"), dir.join("two"));
        std::fs::write(&one, "1").unwrap();
        std::fs::write(&two, "2").unwrap();
        let first = FileIdentity::of_path(&one).unwrap();
        assert_eq!(first, FileIdentity::of_file(&open_no_follow(&one).unwrap()).unwrap());
        assert_ne!(first, FileIdentity::of_path(&two).unwrap());
        assert!(FileIdentity::of_path(&dir).is_ok(), "a folder has one too");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
