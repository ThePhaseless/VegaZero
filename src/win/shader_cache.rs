use super::win_util::{KnownFolder, final_path, known_folder, open_no_follow};
use std::fs;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::*;

#[derive(Default)]
pub struct CacheCleanup {
    pub folders: Vec<PathBuf>,
    /// Cache folders that are, or sit behind, a link, or that could not be checked; they were left alone.
    pub refused: Vec<PathBuf>,
    pub deleted: u32,
    /// In use or not deletable.
    pub skipped: u32,
}

/// Empties the NVIDIA DirectX shader cache folders of the current user, without following links.
pub fn clear() -> CacheCleanup {
    let mut result = CacheCleanup::default();
    for (base, tail) in [
        (KnownFolder::LocalAppData, r"NVIDIA\DXCache"),
        (KnownFolder::LocalAppDataLow, r"NVIDIA\PerDriverVersion\DXCache"),
    ] {
        let Some(base) = known_folder(base) else { continue };
        let folder = base.join(tail);
        // exists() follows links, so a junction to a missing folder would look absent.
        if !fs::symlink_metadata(&folder).is_ok_and(|m| !m.is_file()) {
            continue;
        }
        match (fs::canonicalize(&base), fs::canonicalize(&folder)) {
            (Ok(base), Ok(real)) if real.as_os_str().eq_ignore_ascii_case(base.join(tail)) => {
                empty_folder(&real, &real, &mut result);
                result.folders.push(folder);
            }
            _ => result.refused.push(folder),
        }
    }
    result
}

fn empty_folder(dir: &Path, root: &Path, result: &mut CacheCleanup) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        // False for a link to a folder: the link is deleted, never what it points to.
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            empty_folder(&entry.path(), root, result);
        }
        if delete_inside(&entry.path(), root) {
            result.deleted += 1;
        } else {
            result.skipped += 1;
        }
    }
}

/// The check and the deletion use the same handle, so swapping a folder for a junction meanwhile cannot redirect it.
fn delete_inside(path: &Path, root: &Path) -> bool {
    let Ok(file) = open_no_follow(path, DELETE | FILE_READ_ATTRIBUTES) else { return false };
    if !final_path(&file).is_ok_and(|p| p.starts_with(root) && p != root) {
        return false;
    }
    let info = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfoEx,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        ) != 0
    }
}
