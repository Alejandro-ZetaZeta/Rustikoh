use std::path::Path;
use std::ptr;
use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const VALUE_NAME: &str = "Rustikoh";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub fn is_enabled() -> bool {
    is_enabled_for(VALUE_NAME)
}

pub fn label() -> &'static str {
    "Launch at Windows startup"
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    if enabled {
        let Some(command) = current_command() else {
            return Err("could not resolve the current executable path".into());
        };
        set_value(VALUE_NAME, Some(&command))
    } else {
        set_value(VALUE_NAME, None)
    }
}

/// Refresh an existing startup entry so moving the executable doesn't break it.
pub fn refresh_if_enabled() -> Result<(), String> {
    if is_enabled() {
        set_enabled(true)
    } else {
        Ok(())
    }
}

fn current_command() -> Option<String> {
    let path = std::env::current_exe().ok()?;
    Some(command_for_path(&path))
}

fn command_for_path(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

fn open_run_key(access: u32) -> Result<HKEY, u32> {
    let subkey = wide(RUN_KEY);
    let mut key: HKEY = ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &mut key) };
    if status != 0 {
        return Err(status);
    }
    Ok(key)
}

fn create_run_key(access: u32) -> Result<HKEY, String> {
    let subkey = wide(RUN_KEY);
    let mut key: HKEY = ptr::null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            access,
            ptr::null(),
            &mut key,
            ptr::null_mut(),
        )
    };
    if status != 0 {
        return Err(format!("cannot create HKCU Run key: registry error {status}"));
    }
    Ok(key)
}

fn is_enabled_for(name: &str) -> bool {
    let Ok(key) = open_run_key(KEY_QUERY_VALUE) else {
        return false;
    };
    let name = wide(name);
    let mut size = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            ptr::null(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut size,
        )
    };
    unsafe { RegCloseKey(key) };
    status == 0
}

fn set_value(name: &str, command: Option<&str>) -> Result<(), String> {
    let key = match command {
        Some(_) => create_run_key(KEY_SET_VALUE)?,
        None => match open_run_key(KEY_SET_VALUE) {
            Ok(key) => key,
            Err(ERROR_FILE_NOT_FOUND) => return Ok(()),
            Err(status) => {
                return Err(format!("cannot open HKCU Run key: registry error {status}"))
            }
        },
    };
    let name = wide(name);

    let result = match command {
        Some(command) => {
            let value: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
            let status = unsafe {
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    value.as_ptr().cast::<u8>(),
                    (value.len() * 2) as u32,
                )
            };
            (status != 0).then(|| format!("cannot write startup entry: registry error {status}"))
        }
        None => {
            let status = unsafe { RegDeleteValueW(key, name.as_ptr()) };
            (status != 0 && status != ERROR_FILE_NOT_FOUND)
                .then(|| format!("cannot remove startup entry: registry error {status}"))
        }
    };

    unsafe { RegCloseKey(key) };
    match result {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::{command_for_path, is_enabled_for, set_value};
    use std::path::Path;

    #[test]
    fn quotes_the_executable_path() {
        assert_eq!(
            command_for_path(Path::new(r"C:\Program Files\Rustikoh\rustikoh.exe")),
            r#""C:\Program Files\Rustikoh\rustikoh.exe""#
        );
    }

    #[test]
    fn writes_and_removes_a_test_entry() {
        let name = format!("Rustikoh-test-{}", std::process::id());
        let command = r#""C:\test path\rustikoh.exe""#;
        set_value(&name, Some(command)).unwrap();
        assert!(is_enabled_for(&name));
        set_value(&name, None).unwrap();
        assert!(!is_enabled_for(&name));
    }
}
