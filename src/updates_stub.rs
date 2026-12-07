use std::path::PathBuf;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const NOTES: &[&str] = &[];
pub fn pending() -> Option<PathBuf> {
    None
}
pub fn apply(_: &std::path::Path) -> Result<(), String> {
    Err("In-app updates are only available on Windows".into())
}
