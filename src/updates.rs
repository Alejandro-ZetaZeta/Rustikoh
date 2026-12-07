use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const NOTES: &[&str] = &[
    "Plain mouse drags now go to mouse-aware TUIs, so OpenCode selects and copies natively; Shift+drag keeps terminal selection.",
    "Drag-selecting auto-scrolls terminal scrollback; TUIs handle their own edge scrolling.",
    "Ctrl+Space opens a folder browser: Enter changes directory, Shift+Enter inserts the path.",
    "+ opens the default profile immediately; the new dropdown menu holds profiles and settings.",
    "New PowerShell tabs start in ~/Desktop.",
    "TerminalRust now runs from a stable install folder, so a taskbar pin survives updates.",
];

/// A newer complete executable staged next to the running one.
pub fn pending() -> Option<PathBuf> {
    pending_in(&std::env::current_exe().ok()?)
}

fn pending_in(current: &Path) -> Option<PathBuf> {
    let candidate = current.parent()?.join("updates").join("terminal-rust.exe");
    let staged = fs::metadata(&candidate).ok()?;
    let running = fs::metadata(current).ok()?;
    if staged.modified().ok()? <= running.modified().ok()? {
        return None;
    }
    let mut magic = [0u8; 2];
    fs::File::open(&candidate)
        .ok()?
        .read_exact(&mut magic)
        .ok()?;
    (magic == *b"MZ").then_some(candidate)
}

/// Replace the running executable and relaunch it after this process exits.
pub fn apply(update: &Path) -> Result<(), String> {
    let current =
        std::env::current_exe().map_err(|err| format!("cannot locate the current app: {err}"))?;
    let script =
        std::env::temp_dir().join(format!("terminal-rust-update-{}.cmd", std::process::id()));
    fs::write(&script, helper_script(&current, update, std::process::id()))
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

fn batch_path(path: &Path) -> String {
    path.to_string_lossy().replace('%', "%%")
}

#[cfg(test)]
mod tests {
    use super::pending_in;
    use std::time::Duration;

    #[test]
    fn helper_script_copies_then_starts() {
        let script = super::helper_script(
            std::path::Path::new(r"C:\Program Files\TerminalRust\terminal-rust.exe"),
            std::path::Path::new(r"C:\Update\terminal-rust.exe"),
            42,
        );
        assert!(script.contains(r#"copy /Y "C:\Update\terminal-rust.exe" "C:\Program Files\TerminalRust\terminal-rust.exe""#));
        assert!(script.contains(r#"tasklist /FI "PID eq 42""#));
        assert!(script.contains(r#"start "" /D"#));
    }

    #[test]
    fn only_offers_a_newer_executable() {
        let root =
            std::env::temp_dir().join(format!("terminal-rust-update-test-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("updates")).unwrap();
        let current = root.join("terminal-rust.exe");
        let staged = root.join("updates").join("terminal-rust.exe");

        std::fs::write(&current, b"MZ").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&staged, b"MZ").unwrap();
        assert_eq!(pending_in(&current), Some(staged.clone()));

        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&current, b"MZ").unwrap();
        assert_eq!(pending_in(&current), None);

        std::fs::remove_dir_all(root).ok();
    }
}
