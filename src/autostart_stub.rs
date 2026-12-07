use std::fs;
use std::path::PathBuf;

pub fn label() -> &'static str {
    "Launch at login"
}
pub fn is_enabled() -> bool {
    path().is_some_and(|path| path.is_file())
}
pub fn refresh_if_enabled() -> Result<(), String> {
    if is_enabled() {
        set_enabled(true)
    } else {
        Ok(())
    }
}
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let path = path().ok_or("cannot locate XDG autostart directory")?;
    if enabled {
        let exe = std::env::current_exe().map_err(|e| format!("cannot locate executable: {e}"))?;
        fs::create_dir_all(path.parent().unwrap())
            .map_err(|e| format!("cannot create autostart directory: {e}"))?;
        let command = exe
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        fs::write(
            path,
            format!("[Desktop Entry]\nType=Application\nName=TerminalRust\nExec=\"{command}\"\n"),
        )
        .map_err(|e| format!("cannot write autostart entry: {e}"))
    } else {
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("cannot remove autostart entry: {e}")),
        }
    }
}

fn path() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(config.join("autostart/terminal-rust.desktop"))
}
