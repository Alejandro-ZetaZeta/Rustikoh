use std::collections::HashSet;
use std::ffi::c_void;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ptr;
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID, MIB_TCPROW_OWNER_PID,
    MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::processes;

use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct PortEntry {
    pub address: String,
    pub port: u16,
    pub pid: u32,
    pub process: String,
    pub exposed: bool,
}

pub fn list(tree: &processes::Tree, allowed: Option<&HashSet<u32>>) -> Vec<PortEntry> {
    let names = tree.names();
    let mut entries = tcp4(&names);
    entries.extend(tcp6(&names));
    if let Some(allowed) = allowed {
        entries.retain(|entry| allowed.contains(&entry.pid));
    }
    entries.sort_by_key(|e| (e.port, e.address.clone()));
    entries
}

pub fn is_system_process(name: &str) -> bool {
    const SYSTEM: &[&str] = &[
        "system",
        "svchost.exe",
        "lsass.exe",
        "services.exe",
        "wininit.exe",
        "spoolsv.exe",
        "smss.exe",
        "csrss.exe",
        "fontdrvhost.exe",
        "dwm.exe",
    ];
    SYSTEM.contains(&name.to_ascii_lowercase().as_str())
}

pub fn open(entry: &PortEntry) {
    let host = match entry.address.as_str() {
        "0.0.0.0" => "127.0.0.1".to_string(),
        "::" => "[::1]".to_string(),
        address if address.contains(':') => format!("[{address}]"),
        address => address.to_string(),
    };
    let url = format!("http://{host}:{}", entry.port);
    let operation = wide("open");
    let target = wide(&url);

    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn tcp4(names: &HashMap<u32, String>) -> Vec<PortEntry> {
    let Some(rows) = table4() else {
        return Vec::new();
    };

    rows.iter()
        .map(|row| PortEntry {
            address: Ipv4Addr::from(row.dwLocalAddr.to_le_bytes()).to_string(),
            port: network_port(row.dwLocalPort),
            pid: row.dwOwningPid,
            process: names
                .get(&row.dwOwningPid)
                .cloned()
                .unwrap_or_else(|| "?".to_string()),
            exposed: !Ipv4Addr::from(row.dwLocalAddr.to_le_bytes()).is_loopback(),
        })
        .collect()
}

fn tcp6(names: &HashMap<u32, String>) -> Vec<PortEntry> {
    let Some(rows) = table6() else {
        return Vec::new();
    };

    rows.iter()
        .map(|row| PortEntry {
            address: Ipv6Addr::from(row.ucLocalAddr).to_string(),
            port: network_port(row.dwLocalPort),
            pid: row.dwOwningPid,
            process: names
                .get(&row.dwOwningPid)
                .cloned()
                .unwrap_or_else(|| "?".to_string()),
            exposed: !Ipv6Addr::from(row.ucLocalAddr).is_loopback(),
        })
        .collect()
}

fn table4() -> Option<Vec<MIB_TCPROW_OWNER_PID>> {
    let mut size = 0u32;
    let ret = unsafe {
        GetExtendedTcpTable(
            ptr::null_mut(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if ret != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }

    // Vec<u32> keeps the buffer aligned for MIB_TCPTABLE_OWNER_PID.
    let mut buffer = vec![0u32; (size as usize).div_ceil(4)];
    let ret = unsafe {
        GetExtendedTcpTable(
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut size,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if ret != NO_ERROR {
        return None;
    }

    let table = unsafe { &*buffer.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>() };
    Some(
        unsafe { std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize) }
            .to_vec(),
    )
}

fn table6() -> Option<Vec<MIB_TCP6ROW_OWNER_PID>> {
    let mut size = 0u32;
    let ret = unsafe {
        GetExtendedTcpTable(
            ptr::null_mut(),
            &mut size,
            0,
            AF_INET6 as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if ret != ERROR_INSUFFICIENT_BUFFER {
        return None;
    }

    let mut buffer = vec![0u32; (size as usize).div_ceil(4)];
    let ret = unsafe {
        GetExtendedTcpTable(
            buffer.as_mut_ptr().cast::<c_void>(),
            &mut size,
            0,
            AF_INET6 as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if ret != NO_ERROR {
        return None;
    }

    let table = unsafe { &*buffer.as_ptr().cast::<MIB_TCP6TABLE_OWNER_PID>() };
    Some(
        unsafe { std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize) }
            .to_vec(),
    )
}

fn network_port(value: u32) -> u16 {
    u16::from_be(value as u16)
}

fn wide(value: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{list, network_port};
    use crate::processes::Tree;
    use std::collections::HashSet;
    use std::net::TcpListener;
    use std::time::Duration;

    #[test]
    fn decodes_network_byte_order_port() {
        assert_eq!(network_port(0x5000), 80);
        assert_eq!(network_port(0x901F), 8080);
    }

    #[test]
    fn recognizes_system_processes() {
        assert!(super::is_system_process("svchost.exe"));
        assert!(super::is_system_process("System"));
        assert!(!super::is_system_process("node.exe"));
    }

    #[test]
    fn finds_own_listener() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let pid = std::process::id();

        let found = (0..20).any(|_| {
            if list(&Tree::load(), None)
                .iter()
                .any(|e| e.port == port && e.pid == pid)
            {
                true
            } else {
                std::thread::sleep(Duration::from_millis(100));
                false
            }
        });
        assert!(found, "listener on port {port} (pid {pid}) was not listed");
    }

    #[test]
    fn honors_the_scope_filter() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let pid = std::process::id();
        let own = HashSet::from([pid]);

        let mut visible = false;
        let mut hidden = false;
        for _ in 0..20 {
            let tree = Tree::load();
            visible = list(&tree, Some(&own)).iter().any(|e| e.port == port);
            hidden = !list(&tree, Some(&HashSet::new()))
                .iter()
                .any(|e| e.port == port);
            if visible && hidden {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(visible, "own port should be visible inside the scoped set");
        assert!(hidden, "own port should be hidden outside the scoped set");
    }
}
