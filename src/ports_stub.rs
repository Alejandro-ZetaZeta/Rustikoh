use crate::processes;
use std::collections::HashSet;

#[derive(Clone, Debug)]
pub struct PortEntry {
    pub address: String,
    pub port: u16,
    pub pid: u32,
    pub process: String,
    pub exposed: bool,
}
pub fn list(_: &processes::Tree, _: Option<&HashSet<u32>>) -> Vec<PortEntry> {
    Vec::new()
}
pub fn is_system_process(name: &str) -> bool {
    ["systemd", "sshd", "root"].contains(&name.to_ascii_lowercase().as_str())
}
pub fn open(entry: &PortEntry) {
    let host = if entry.address == "0.0.0.0" {
        "127.0.0.1"
    } else {
        &entry.address
    };
    let _ = std::process::Command::new("xdg-open")
        .arg(format!("http://{host}:{}", entry.port))
        .spawn();
}
