//! One module per system, all with the same shape: a type called `Native`.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::Native;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Native;

#[cfg(not(any(windows, target_os = "macos")))]
mod preview;
#[cfg(not(any(windows, target_os = "macos")))]
pub use preview::Native;

#[cfg(any(windows, target_os = "macos"))]
mod undo {
    //! Remembers what to put back if we are killed before we can do it ourselves.
    use std::{fs, io, path::PathBuf};

    fn file() -> io::Result<PathBuf> {
        let dir = shutproof_core::settings::folder().ok_or_else(|| io::Error::other("no home folder"))?;
        fs::create_dir_all(&dir)?;
        Ok(dir.join("undo"))
    }

    pub fn save(text: &str) -> io::Result<()> {
        fs::write(file()?, text)
    }

    pub fn load() -> Option<String> {
        fs::read_to_string(file().ok()?).ok()
    }

    pub fn clear() {
        if let Ok(path) = file() {
            let _ = fs::remove_file(path);
        }
    }
}
