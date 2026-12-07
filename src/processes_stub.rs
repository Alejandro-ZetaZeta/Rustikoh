use std::collections::HashSet;

#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub memory: Option<u64>,
    pub agent: bool,
}

pub struct Tree;
impl Tree {
    pub fn load() -> Self {
        Self
    }
    pub fn descendants(&self, _: u32) -> Vec<ProcessInfo> {
        Vec::new()
    }
    pub fn subtree(&self, roots: &[u32]) -> HashSet<u32> {
        roots.iter().copied().collect()
    }
    pub fn find_names(&self, _: &[&str]) -> Vec<u32> {
        Vec::new()
    }
}
pub fn terminate(pid: u32) -> Result<(), String> {
    let status = std::process::Command::new("kill")
        .arg(pid.to_string())
        .status()
        .map_err(|e| format!("cannot run kill: {e}"))?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| format!("could not terminate process {pid}"))
}
