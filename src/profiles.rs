use serde::{Deserialize, Serialize};
use std::env;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Profile {
    #[cfg(windows)]
    PowerShell7,
    #[cfg(windows)]
    WindowsPowerShell,
    #[cfg(windows)]
    Cmd,
    #[cfg(windows)]
    GitBash,
    #[cfg(not(windows))]
    Bash,
    #[cfg(not(windows))]
    Zsh,
    #[cfg(not(windows))]
    Fish,
}

impl Profile {
    pub fn label(self) -> &'static str {
        match self {
            #[cfg(windows)]
            Self::PowerShell7 => "PowerShell 7",
            #[cfg(windows)]
            Self::WindowsPowerShell => "Windows PowerShell",
            #[cfg(windows)]
            Self::Cmd => "Command Prompt",
            #[cfg(windows)]
            Self::GitBash => "Git Bash",
            #[cfg(not(windows))]
            Self::Bash => "Bash",
            #[cfg(not(windows))]
            Self::Zsh => "Zsh",
            #[cfg(not(windows))]
            Self::Fish => "Fish",
        }
    }

    pub fn command(self) -> Option<(PathBuf, Vec<String>)> {
        match self {
            #[cfg(not(windows))]
            Self::Bash | Self::Zsh | Self::Fish => {
                let name = match self {
                    Self::Bash => "bash",
                    Self::Zsh => "zsh",
                    _ => "fish",
                };
                let path = find_in_path(name)?;
                Some((path, Vec::new()))
            }
            #[cfg(windows)]
            Self::PowerShell7 => {
                let path = find_in_path("pwsh.exe")
                    .or_else(|| program_files().map(|p| p.join("PowerShell/7/pwsh.exe")))
                    .filter(|p| p.is_file())?;
                Some((path, Vec::new()))
            }
            #[cfg(windows)]
            Self::WindowsPowerShell => {
                let root = env::var_os("SystemRoot")?;
                let path =
                    PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe");
                path.is_file().then_some((path, Vec::new()))
            }
            #[cfg(windows)]
            Self::Cmd => {
                let path = env::var_os("ComSpec").map(PathBuf::from).or_else(|| {
                    env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32/cmd.exe"))
                })?;
                path.is_file().then_some((path, Vec::new()))
            }
            #[cfg(windows)]
            Self::GitBash => {
                let candidates = [
                    program_files().map(|p| p.join("Git/bin/bash.exe")),
                    local_app_data().map(|p| p.join("Programs/Git/bin/bash.exe")),
                    find_in_path_under("bash.exe", "Git"),
                ];
                let path = candidates.into_iter().flatten().find(|p| p.is_file())?;
                Some((path, vec!["--login".into(), "-i".into()]))
            }
        }
    }

    /// Starting directory for shells that should open on the Desktop.
    pub fn working_directory(self) -> Option<PathBuf> {
        match self {
            #[cfg(windows)]
            Self::PowerShell7 | Self::WindowsPowerShell => env::var_os("USERPROFILE")
                .map(PathBuf::from)
                .map(|home| home.join("Desktop"))
                .filter(|path| path.is_dir()),
            #[cfg(windows)]
            Self::Cmd | Self::GitBash => None,
            #[cfg(not(windows))]
            _ => env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_dir()),
        }
    }

    /// Folder the browser opens at when it has no per-tab history yet.
    pub fn start_directory(self) -> PathBuf {
        self.working_directory()
            .or_else(|| env::var_os("HOME").map(PathBuf::from))
            .or_else(|| env::var_os("USERPROFILE").map(PathBuf::from))
            .or_else(|| env::current_dir().ok())
            .unwrap_or_default()
    }

    /// Quote a path for the shell this profile runs.
    pub fn quote_path(self, path: &Path) -> String {
        let path = path.to_string_lossy();
        let quoted = match self {
            #[cfg(windows)]
            Self::PowerShell7 | Self::WindowsPowerShell => {
                format!("'{}'", path.replace('\'', "''"))
            }
            #[cfg(windows)]
            Self::Cmd => {
                // shortcut: cmd expands %VAR% even inside quotes; rare in real paths.
                format!("\"{path}\"")
            }
            #[cfg(windows)]
            Self::GitBash => format!("'{}'", path.replace('\'', r"'\''")),
            #[cfg(not(windows))]
            _ => format!("'{}'", path.replace('\'', r"'\''")),
        };
        format!("{quoted} ")
    }

    /// Command that moves the shell to `path`.
    pub fn cd_command(self, path: &Path) -> String {
        match self {
            #[cfg(windows)]
            Self::Cmd => format!("cd /d {}\r", self.quote_path(path)),
            #[cfg(windows)]
            Self::PowerShell7 | Self::WindowsPowerShell | Self::GitBash => {
                format!("cd {}\r", self.quote_path(path))
            }
            #[cfg(not(windows))]
            _ => format!("cd {}\r", self.quote_path(path)),
        }
    }
}

pub fn available() -> Vec<Profile> {
    #[cfg(windows)]
    let candidates = [
        Profile::PowerShell7,
        Profile::WindowsPowerShell,
        Profile::Cmd,
        Profile::GitBash,
    ];
    #[cfg(not(windows))]
    let candidates = [Profile::Bash, Profile::Zsh, Profile::Fish];
    candidates
        .into_iter()
        .filter(|p| p.command().is_some())
        .collect()
}

#[cfg(windows)]
fn program_files() -> Option<PathBuf> {
    env::var_os("ProgramFiles").map(PathBuf::from)
}

#[cfg(windows)]
fn local_app_data() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

fn find_in_path(exe: &str) -> Option<PathBuf> {
    find_in_path_under(exe, "")
}

fn find_in_path_under(exe: &str, required_dir: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .map(|dir| dir.join(exe))
        .find(|candidate| {
            candidate.is_file()
                && (required_dir.is_empty()
                    || candidate
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .contains(&required_dir.to_ascii_lowercase()))
        })
}

#[cfg(all(test, windows))]
mod tests {
    use super::Profile;
    use std::path::Path;

    #[test]
    fn quotes_spaces_per_shell() {
        let path = Path::new(r"C:\My Files\shot 1.png");
        assert_eq!(
            Profile::PowerShell7.quote_path(path),
            r"'C:\My Files\shot 1.png' "
        );
        assert_eq!(
            Profile::Cmd.quote_path(path),
            "\"C:\\My Files\\shot 1.png\" "
        );
        assert_eq!(
            Profile::GitBash.quote_path(path),
            r"'C:\My Files\shot 1.png' "
        );
    }

    #[test]
    fn quotes_apostrophes_per_shell() {
        let path = Path::new(r"C:\it's\shot.png");
        assert_eq!(
            Profile::PowerShell7.quote_path(path),
            r"'C:\it''s\shot.png' "
        );
        assert_eq!(Profile::GitBash.quote_path(path), r"'C:\it'\''s\shot.png' ");
    }

    #[test]
    fn cd_handles_cmd_drive_changes() {
        let path = Path::new(r"C:\My Files");
        assert_eq!(
            Profile::WindowsPowerShell.cd_command(path),
            "cd 'C:\\My Files' \r"
        );
        assert_eq!(Profile::Cmd.cd_command(path), "cd /d \"C:\\My Files\" \r");
    }
}
