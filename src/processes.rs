use std::collections::{HashMap, HashSet};
use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, PROCESS_QUERY_INFORMATION, PROCESS_TERMINATE, PROCESS_VM_READ,
};

const AGENTS: &[&str] = &["claude", "opencode", "codex", "aider", "agy"];

#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    pub memory: Option<u64>,
    pub agent: bool,
}

struct Row {
    pid: u32,
    parent: u32,
    name: String,
}

pub struct Tree {
    rows: Vec<Row>,
}

impl Tree {
    pub fn load() -> Self {
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Self { rows: Vec::new() };
        }

        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut rows = Vec::new();
        let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while ok {
            rows.push(Row {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                name: utf16z(&entry.szExeFile),
            });
            ok = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }

        unsafe { CloseHandle(snapshot) };
        Self { rows }
    }

    pub fn names(&self) -> HashMap<u32, String> {
        self.rows
            .iter()
            .map(|row| (row.pid, row.name.clone()))
            .collect()
    }

    pub fn descendants(&self, root: u32) -> Vec<ProcessInfo> {
        let ids = self.subtree(&[root]);
        self.rows
            .iter()
            .filter(|row| row.pid != root && ids.contains(&row.pid))
            .map(|row| ProcessInfo {
                pid: row.pid,
                name: row.name.clone(),
                memory: memory(row.pid),
                agent: is_agent(&row.name),
            })
            .collect()
    }

    /// All processes in the trees rooted at `roots`, including the roots.
    pub fn subtree(&self, roots: &[u32]) -> HashSet<u32> {
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for row in &self.rows {
            children.entry(row.parent).or_default().push(row.pid);
        }

        let mut seen: HashSet<u32> = roots.iter().copied().collect();
        let mut pending = roots.to_vec();
        while let Some(parent) = pending.pop() {
            for pid in children.get(&parent).into_iter().flatten() {
                if seen.insert(*pid) {
                    pending.push(*pid);
                }
            }
        }
        seen
    }

    pub fn find_names(&self, needles: &[&str]) -> Vec<u32> {
        let needles: Vec<String> = needles
            .iter()
            .map(|needle| needle.to_ascii_lowercase())
            .collect();
        self.rows
            .iter()
            .filter(|row| {
                let name = row.name.to_ascii_lowercase();
                needles.iter().any(|needle| name.contains(needle))
            })
            .map(|row| row.pid)
            .collect()
    }
}

pub fn is_agent(name: &str) -> bool {
    let stem = name
        .strip_suffix(".exe")
        .unwrap_or(name)
        .to_ascii_lowercase();
    AGENTS.contains(&stem.as_str())
}

pub fn terminate(pid: u32) -> Result<(), String> {
    let process = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
    if process.is_null() {
        return Err(format!(
            "OpenProcess({pid}): {}",
            std::io::Error::last_os_error()
        ));
    }
    let terminated = unsafe { TerminateProcess(process, 1) } != 0;
    unsafe { CloseHandle(process) };
    if terminated {
        Ok(())
    } else {
        Err(format!(
            "TerminateProcess({pid}): {}",
            std::io::Error::last_os_error()
        ))
    }
}

fn memory(pid: u32) -> Option<u64> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        GetProcessMemoryInfo(
            handle,
            &mut counters,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    } != 0;
    unsafe { CloseHandle(handle) };
    ok.then_some(counters.WorkingSetSize as u64)
}

fn utf16z(value: &[u16]) -> String {
    let len = value.iter().position(|c| *c == 0).unwrap_or(value.len());
    String::from_utf16_lossy(&value[..len])
}

#[cfg(test)]
mod tests {
    use super::{is_agent, terminate, ProcessInfo, Row, Tree};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    #[test]
    fn recognizes_agent_names() {
        assert!(is_agent("claude.exe"));
        assert!(is_agent("OpenCode"));
        assert!(!is_agent("node.exe"));
        assert!(!is_agent("bun.exe"));
    }

    #[test]
    fn walks_a_synthetic_tree() {
        let tree = Tree {
            rows: vec![
                Row {
                    pid: 10,
                    parent: 1,
                    name: "root.exe".into(),
                },
                Row {
                    pid: 11,
                    parent: 10,
                    name: "child.exe".into(),
                },
                Row {
                    pid: 12,
                    parent: 11,
                    name: "grandchild.exe".into(),
                },
                Row {
                    pid: 13,
                    parent: 1,
                    name: "unrelated.exe".into(),
                },
            ],
        };
        let ids = tree.subtree(&[10]);
        assert!(ids.contains(&10));
        assert!(ids.contains(&11));
        assert!(ids.contains(&12));
        assert!(!ids.contains(&13));
    }

    #[test]
    fn finds_spawned_child() {
        let mut child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let root = std::process::id();

        let found = (0..20).any(|_| {
            if Tree::load()
                .descendants(root)
                .iter()
                .any(|p: &ProcessInfo| p.pid == child.id())
            {
                true
            } else {
                std::thread::sleep(Duration::from_millis(100));
                false
            }
        });

        child.kill().ok();
        child.wait().ok();
        assert!(found, "child process was not found in the tree");
    }

    #[test]
    fn terminates_a_process() {
        let mut child = Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();

        terminate(child.id()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut exited = false;
        while Instant::now() < deadline {
            if child.try_wait().unwrap().is_some() {
                exited = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !exited {
            child.kill().ok();
            child.wait().ok();
        }
        assert!(exited, "terminate did not end the process");
    }
}
