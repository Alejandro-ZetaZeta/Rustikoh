use crate::profiles::Profile;
use egui_term::{PtyEvent, TerminalBackend};
use std::sync::mpsc::Sender;

pub struct Session {
    pub id: u64,
    pub backend: TerminalBackend,
    pub shell_pid: u32,
    pub job_error: Option<String>,
}

impl Session {
    pub fn new(
        id: u64,
        profile: Profile,
        ctx: egui::Context,
        events: Sender<(u64, PtyEvent)>,
    ) -> Result<Self, String> {
        let (shell, args) = profile
            .command()
            .ok_or_else(|| format!("{} was not found", profile.label()))?;
        let backend = TerminalBackend::new(
            id,
            ctx,
            events,
            egui_term::BackendSettings {
                shell: shell.to_string_lossy().into_owned(),
                args,
                working_directory: profile.working_directory(),
            },
        )
        .map_err(|err| format!("Failed to start {}: {err}", profile.label()))?;
        let shell_pid = backend.pty_id();
        Ok(Self {
            id,
            backend,
            shell_pid,
            job_error: Some("process-tree protection is Windows-only".into()),
        })
    }

    pub fn terminate(&self) {
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &self.shell_pid.to_string()])
            .status();
    }
}
