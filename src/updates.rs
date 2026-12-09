use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const API: &str = "https://api.github.com/repos/Alejandro-ZetaZeta/Rustikoh/releases/latest";
const DOWNLOAD_ROOT: &str = "https://github.com/Alejandro-ZetaZeta/Rustikoh/releases/download/";
const MAX_DOWNLOAD: u64 = 200 * 1024 * 1024;

pub const NOTES: &[&str] = &[
    "GitHub Releases now provide ready-to-install Windows and Linux builds.",
    "The app checks releases online and verifies update downloads with SHA-256.",
    "Linux user-installed binaries can update in-app; Debian packages remain managed by apt.",
];

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// Check GitHub in the background and stage a verified executable if newer.
pub fn check(sender: Sender<Result<Option<PathBuf>, String>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        let _ = sender.send(check_and_stage());
        ctx.request_repaint();
    });
}

/// A previously downloaded update that has not been applied yet.
pub fn pending() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    if !user_install(&current) {
        return None;
    }

    let directory = current.parent()?.join("updates");
    if let Some(version) = fs::read_to_string(directory.join("version"))
        .ok()
        .and_then(|value| Version::parse(value.trim()).ok())
    {
        if version > Version::parse(VERSION).ok()? {
            if let Some(filename) = update_filename() {
                let staged = directory.join(filename);
                if valid_executable(&staged) {
                    return Some(staged);
                }
            }
        }
    }
    #[cfg(windows)]
    return pending_local(&current);
    #[cfg(not(windows))]
    None
}

fn check_and_stage() -> Result<Option<PathBuf>, String> {
    let current =
        std::env::current_exe().map_err(|err| format!("cannot locate the current app: {err}"))?;
    // Debian-installed apps are owned by the package manager and may require root to replace.
    if !user_install(&current) {
        return Ok(None);
    }
    if let Some(staged) = pending() {
        return Ok(Some(staged));
    }

    let current_version =
        Version::parse(VERSION).map_err(|err| format!("invalid app version: {err}"))?;
    let release: Release = ureq::get(API)
        .header("User-Agent", "TerminalRust")
        .call()
        .map_err(|err| format!("cannot check GitHub releases: {err}"))?
        .into_body()
        .read_json()
        .map_err(|err| format!("cannot read GitHub release: {err}"))?;
    let version = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name);
    let version = Version::parse(version)
        .map_err(|err| format!("invalid release tag {}: {err}", release.tag_name))?;
    if version <= current_version {
        return Ok(None);
    }

    let Some(filename) = update_filename() else {
        return Ok(None);
    };
    let binary = release
        .assets
        .iter()
        .find(|asset| asset.name == filename)
        .ok_or_else(|| format!("release {} has no {filename} asset", release.tag_name))?;
    let checksum_name = format!("{filename}.sha256");
    let checksum = release
        .assets
        .iter()
        .find(|asset| asset.name == checksum_name)
        .ok_or_else(|| format!("release {} has no {checksum_name} asset", release.tag_name))?;
    let binary_url = checked_url(&binary.browser_download_url)?;
    let checksum_url = checked_url(&checksum.browser_download_url)?;

    let directory = current
        .parent()
        .ok_or("current executable has no parent directory")?
        .join("updates");
    fs::create_dir_all(&directory)
        .map_err(|err| format!("cannot create update directory: {err}"))?;
    let staged = directory.join(&filename);
    let marker = directory.join("version");
    if fs::read_to_string(&marker).is_ok_and(|value| value.trim() == version.to_string())
        && valid_executable(&staged)
    {
        return Ok(Some(staged));
    }

    let checksum_text = download_text(&checksum_url)?;
    let temporary = directory.join(format!(".download-{}", std::process::id()));
    let result = (|| {
        let bytes = download_bytes(&binary_url)?;
        if !checksum_matches(&bytes, &checksum_text) {
            return Err("downloaded update failed SHA-256 verification".to_string());
        }
        let magic_ok = if cfg!(windows) {
            bytes.starts_with(b"MZ")
        } else {
            bytes.starts_with(b"\x7fELF")
        };
        if !magic_ok {
            return Err("downloaded update is not a valid executable".to_string());
        }
        fs::write(&temporary, &bytes).map_err(|err| format!("cannot stage update: {err}"))?;
        set_executable(&temporary)?;
        if staged.exists() {
            fs::remove_file(&staged)
                .map_err(|err| format!("cannot replace previous staged update: {err}"))?;
        }
        fs::rename(&temporary, &staged)
            .map_err(|err| format!("cannot finish staging update: {err}"))?;
        fs::write(&marker, version.to_string())
            .map_err(|err| format!("cannot record staged version: {err}"))?;
        Ok(Some(staged.clone()))
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

fn update_filename() -> Option<&'static str> {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    return Some("terminal-rust-windows-x86_64.exe");
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    return Some("terminal-rust-linux-x86_64");
    #[allow(unreachable_code)]
    None
}

fn checked_url(url: &str) -> Result<String, String> {
    url.starts_with(DOWNLOAD_ROOT)
        .then(|| url.to_string())
        .ok_or_else(|| "release asset URL is not on the expected GitHub repository".into())
}

#[cfg(windows)]
fn pending_local(current: &Path) -> Option<PathBuf> {
    let candidate = current.parent()?.join("updates").join("terminal-rust.exe");
    let staged = fs::metadata(&candidate).ok()?;
    let running = fs::metadata(current).ok()?;
    if staged.modified().ok()? <= running.modified().ok()? {
        return None;
    }
    valid_executable(&candidate).then_some(candidate)
}

fn checksum_matches(bytes: &[u8], checksum: &str) -> bool {
    let Some(expected) = checksum
        .split_whitespace()
        .next()
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    else {
        return false;
    };
    format!("{:x}", Sha256::digest(bytes)).eq_ignore_ascii_case(expected)
}

fn download_text(url: &str) -> Result<String, String> {
    let bytes = download_bytes(url)?;
    String::from_utf8(bytes).map_err(|err| format!("invalid checksum text: {err}"))
}

fn download_bytes(url: &str) -> Result<Vec<u8>, String> {
    let response = ureq::get(url)
        .header("User-Agent", "TerminalRust")
        .call()
        .map_err(|err| format!("download failed: {err}"))?;
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_DOWNLOAD + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("cannot read download: {err}"))?;
    if bytes.len() as u64 > MAX_DOWNLOAD {
        return Err("release asset exceeds the 200 MiB update limit".into());
    }
    Ok(bytes)
}

fn valid_executable(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0; 4];
    if file.read_exact(&mut magic).is_err() {
        return false;
    }
    if cfg!(windows) {
        &magic[..2] == b"MZ"
    } else {
        &magic == b"\x7fELF"
    }
}

fn user_install(current: &Path) -> bool {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    home.is_some_and(|home| {
        let home = PathBuf::from(home);
        if current.starts_with(&home) {
            return true;
        }
        let home = fs::canonicalize(&home).unwrap_or(home);
        let current = fs::canonicalize(current).unwrap_or_else(|_| current.to_path_buf());
        current.starts_with(home)
    })
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .map_err(|err| format!("cannot make update executable: {err}"))
}

#[cfg(windows)]
fn set_executable(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Replace the running executable and relaunch it.
pub fn apply(update: &Path) -> Result<(), String> {
    let current =
        std::env::current_exe().map_err(|err| format!("cannot locate the current app: {err}"))?;
    if !user_install(&current) {
        return Err("system-installed apps must be updated with the system package manager".into());
    }

    #[cfg(windows)]
    return apply_windows(&current, update);
    #[cfg(target_os = "linux")]
    {
        fs::rename(update, &current)
            .map_err(|err| format!("cannot replace application; update manually: {err}"))?;
        std::process::Command::new(&current)
            .current_dir(current.parent().unwrap_or_else(|| Path::new(".")))
            .spawn()
            .map_err(|err| format!("updated app but could not restart it: {err}"))?;
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    Err("in-app updates are not supported on this platform".into())
}

#[cfg(windows)]
fn apply_windows(current: &Path, update: &Path) -> Result<(), String> {
    let script =
        std::env::temp_dir().join(format!("terminal-rust-update-{}.cmd", std::process::id()));
    fs::write(&script, helper_script(current, update, std::process::id()))
        .map_err(|err| format!("cannot write the update helper: {err}"))?;

    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd.exe")
        .arg("/c")
        .arg(&script)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|err| format!("cannot start the update helper: {err}"))?;
    Ok(())
}

#[cfg(windows)]
fn helper_script(current: &Path, update: &Path, pid: u32) -> String {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| current.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let current = batch_path(current);
    let update = batch_path(update);
    let home = batch_path(&home);
    format!(
        "@echo off\r\n\
         :wait\r\n\
         tasklist /FI \"PID eq {pid}\" 2>nul | find \"{pid}\" >nul\r\n\
         if not errorlevel 1 (\r\n\
           ping -n 2 127.0.0.1 >nul\r\n\
           goto wait\r\n\
         )\r\n\
         copy /Y \"{update}\" \"{current}\" >nul\r\n\
         if errorlevel 1 (\r\n\
           start \"\" /D \"{home}\" \"{current}\"\r\n\
           exit /b 1\r\n\
         )\r\n\
         del \"{update}\" >nul 2>nul\r\n\
         start \"\" /D \"{home}\" \"{current}\"\r\n\
         del \"%~f0\" >nul 2>nul\r\n"
    )
}

#[cfg(windows)]
fn batch_path(path: &Path) -> String {
    path.to_string_lossy().replace('%', "%%")
}

#[cfg(test)]
mod tests {
    use super::{checked_url, checksum_matches, user_install, valid_executable};
    use std::fs;
    use std::path::Path;

    #[cfg(windows)]
    use super::pending_local;

    #[test]
    fn limits_download_urls_to_this_repository() {
        assert!(checked_url(
            "https://github.com/Alejandro-ZetaZeta/Rustikoh/releases/download/v1.0.0/app"
        )
        .is_ok());
        assert!(checked_url("https://example.com/app").is_err());
    }

    #[test]
    fn verifies_download_checksum() {
        let bytes = b"terminal-rust";
        assert!(checksum_matches(
            bytes,
            "fed8ffa07496de1ca68cfa18efba05f37f7fc2bfdb9be2efa7f6fd5357a03bd9  app"
        ));
        assert!(!checksum_matches(bytes, "not-a-checksum"));
    }

    #[test]
    fn only_updates_binaries_inside_the_user_home() {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        assert!(user_install(
            &Path::new(&home).join(".local/bin/terminal-rust")
        ));
        assert!(!user_install(Path::new(if cfg!(windows) {
            r"C:\Program Files\TerminalRust\terminal-rust.exe"
        } else {
            "/usr/bin/terminal-rust"
        })));
    }

    #[test]
    fn checks_the_platform_executable_magic() {
        let path = std::env::temp_dir().join(format!("terminal-rust-magic-{}", std::process::id()));
        fs::write(&path, if cfg!(windows) { b"MZxx" } else { b"\x7fELF" }).unwrap();
        assert!(valid_executable(&path));
        fs::write(&path, b"nope").unwrap();
        assert!(!valid_executable(&path));
        fs::remove_file(path).ok();
    }

    #[cfg(windows)]
    #[test]
    fn finds_a_locally_staged_executable() {
        let root =
            std::env::temp_dir().join(format!("terminal-rust-update-test-{}", std::process::id()));
        let updates = root.join("updates");
        fs::create_dir_all(&updates).unwrap();
        let current = root.join("terminal-rust.exe");
        let staged = updates.join("terminal-rust.exe");
        fs::write(&current, b"MZxx").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&staged, b"MZxx").unwrap();
        assert_eq!(pending_local(&current), Some(staged));
        fs::remove_dir_all(root).ok();
    }

    #[cfg(windows)]
    #[test]
    fn helper_script_copies_then_starts() {
        let script = super::helper_script(
            Path::new(r"C:\Program Files\TerminalRust\terminal-rust.exe"),
            Path::new(r"C:\Update\terminal-rust-windows-x86_64.exe"),
            42,
        );
        assert!(script.contains(r#"copy /Y "C:\Update\terminal-rust-windows-x86_64.exe" "C:\Program Files\TerminalRust\terminal-rust.exe""#));
        assert!(script.contains(r#"tasklist /FI "PID eq 42""#));
        assert!(script.contains(r#"start "" /D"#));
    }
}
