use super::win_util::{file_timestamp, move_file, utc_timestamp, with_suffix};
use crate::core::engine::Level;
use crate::core::store::{JournalStore, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

const MAX_JOURNAL_BYTES: u64 = 1 << 20;
const MAX_LOG_BYTES: u64 = 1 << 20;

fn failed(what: &str, path: &Path) -> impl Fn(io::Error) -> String {
    move |e| format!("cannot {what} {}: {e}", path.display())
}

/// Journal kept as a text file; writes go through a flushed temp file and an atomic rename.
pub struct FileJournal {
    path: PathBuf,
}

impl FileJournal {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl JournalStore for FileJournal {
    fn read(&mut self) -> Result<Option<String>> {
        let file = match File::open(&self.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            file => file.map_err(failed("open", &self.path))?,
        };
        let mut content = Vec::new();
        file.take(MAX_JOURNAL_BYTES + 1).read_to_end(&mut content).map_err(failed("read", &self.path))?;
        if content.len() as u64 > MAX_JOURNAL_BYTES {
            return Err(format!("{} is too large to be a VegaZero backup", self.path.display()));
        }
        // Lossy, so that the parser reports a damaged file.
        Ok(Some(String::from_utf8_lossy(&content).into_owned()))
    }

    fn write(&mut self, content: &str) -> Result<()> {
        let temp = with_suffix(&self.path, ".tmp");
        // Not shared, so two VegaZero processes cannot mix their backups in one file.
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(&temp)
            .map_err(failed("create", &temp))?;
        file.write_all(content.as_bytes()).map_err(failed("write", &temp))?;
        file.sync_all().map_err(failed("flush", &temp))?;
        drop(file);
        move_file(&temp, &self.path, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)
            .map_err(failed("replace", &self.path))
    }

    /// Renames the file to backup-reverted-<time>.txt so past backups stay inspectable.
    fn retire(&mut self) -> Result<()> {
        let archived = self.path.with_file_name(format!("backup-reverted-{}.txt", file_timestamp()));
        match move_file(&self.path, &archived, MOVEFILE_WRITE_THROUGH).or_else(|_| fs::remove_file(&self.path)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(failed("remove", &self.path)(e)),
            _ => Ok(()),
        }
    }
}

/// Appends lines to a log file, rotating it at 1 MB. Logging must never break an operation, so errors are ignored.
pub struct FileLog {
    path: PathBuf,
}

impl FileLog {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn write(&self, level: Level, message: &str) {
        if fs::metadata(&self.path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
            let _ = move_file(&self.path, &with_suffix(&self.path, ".old"), MOVEFILE_REPLACE_EXISTING);
        }
        let tag = match level {
            Level::Error => "ERROR",
            Level::Warn => "WARN ",
            Level::Info => "INFO ",
        };
        let line = format!("{} {tag} {message}\r\n", utc_timestamp());
        if let Ok(mut file) = OpenOptions::new().append(true).create(true).open(&self.path) {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_file_lifecycle() {
        let dir = std::env::temp_dir().join(format!("vegazero-journal-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("backup.txt");
        let mut journal = FileJournal::new(path.clone());
        assert_eq!(journal.read(), Ok(None));
        journal.write("first\n").unwrap();
        journal.write("second\n").unwrap();
        assert_eq!(journal.read(), Ok(Some("second\n".into())));
        journal.retire().unwrap();
        assert_eq!(journal.read(), Ok(None));
        journal.retire().unwrap();
        let archived = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        assert_eq!(fs::read_to_string(archived).unwrap(), "second\n");

        fs::write(&path, b"profile=\xFF").unwrap();
        assert_eq!(journal.read(), Ok(Some("profile=\u{FFFD}".into())));
        fs::write(&path, vec![b'x'; MAX_JOURNAL_BYTES as usize + 1]).unwrap();
        assert!(journal.read().unwrap_err().contains("too large"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
