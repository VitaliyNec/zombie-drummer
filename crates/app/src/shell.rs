//! Проводник и папки Windows.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Storage::UserDataPaths;

/// Папка «Музыка» человека, даже если её перенесли в OneDrive или на другой диск.
pub fn music() -> Option<PathBuf> {
    let found = UserDataPaths::GetDefault().and_then(|paths| paths.Music());
    found.ok().map(|path| path.to_string_lossy().into())
}

/// Открывает файл или папку тем, что для них назначено в Windows.
pub fn open(path: &Path) -> io::Result<()> {
    // Код выхода у проводника не говорит об успехе, поэтому и ждать его незачем
    Command::new("explorer.exe").arg(path).spawn().map(drop)
}
