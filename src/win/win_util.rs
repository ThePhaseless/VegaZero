use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::SystemInformation::GetSystemTime;
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE, MAXIMUM_ALLOWED};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
use windows_sys::core::w;

pub fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Success of a BOOL-returning Win32 call, or GetLastError().
pub fn win32(ok: i32) -> io::Result<()> {
    if ok != 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

#[derive(Clone, Copy)]
pub enum KnownFolder {
    ProgramData,
    LocalAppData,
    LocalAppDataLow,
    Profile,
}

/// None if the folder cannot be resolved.
pub fn known_folder(which: KnownFolder) -> Option<PathBuf> {
    let id = match which {
        KnownFolder::ProgramData => &FOLDERID_ProgramData,
        KnownFolder::LocalAppData => &FOLDERID_LocalAppData,
        KnownFolder::LocalAppDataLow => &FOLDERID_LocalAppDataLow,
        KnownFolder::Profile => &FOLDERID_Profile,
    };
    unsafe {
        let mut path = null_mut();
        let found = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT as u32, null_mut(), &mut path) >= 0 && !path.is_null();
        let result = found.then(|| {
            let len = (0..).take_while(|&i| *path.add(i) != 0).count();
            OsString::from_wide(std::slice::from_raw_parts(path, len)).into()
        });
        CoTaskMemFree(path.cast());
        result
    }
}

/// Opens a file or folder itself, never what a link points to.
pub fn open_no_follow(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

/// The path of an open file with every link resolved, in the form `fs::canonicalize` returns.
pub fn final_path(file: &File) -> io::Result<PathBuf> {
    let mut buffer = vec![0; 32768];
    let len = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, 0) };
    win32(i32::from(len != 0))?;
    let path = buffer.get(..len as usize).ok_or(io::ErrorKind::InvalidFilename)?;
    Ok(OsString::from_wide(path).into())
}

/// `path` with `suffix` appended to its last component.
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// MoveFileExW: unlike `fs::rename` it can refuse to replace a file, and can write through.
pub fn move_file(from: &Path, to: &Path, flags: MOVE_FILE_FLAGS) -> io::Result<()> {
    win32(unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), flags) })
}

fn utc_now() -> SYSTEMTIME {
    let mut t = SYSTEMTIME::default();
    unsafe { GetSystemTime(&mut t) };
    t
}

/// Current UTC time as "2026-10-04T20:00:00Z".
pub fn utc_timestamp() -> String {
    let t = utc_now();
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

/// Current UTC time for file names: "20261004-200000".
pub fn file_timestamp() -> String {
    let t = utc_now();
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
}

const WRITE_RIGHTS: u32 = FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_EA
    | FILE_WRITE_ATTRIBUTES
    | FILE_DELETE_CHILD
    | DELETE
    | WRITE_DAC
    | WRITE_OWNER
    | GENERIC_WRITE
    | GENERIC_ALL
    | MAXIMUM_ALLOWED;

/// A security descriptor the system allocated.
struct Descriptor(PSECURITY_DESCRIPTOR);
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

fn is_admin_or_system(sid: PSID) -> bool {
    !sid.is_null()
        && [WinBuiltinAdministratorsSid, WinLocalSystemSid]
            .iter()
            .any(|&known| unsafe { IsWellKnownSid(sid, known) } != 0)
}

fn is_reparse_point(metadata: &Metadata) -> bool {
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// Whether Administrators or SYSTEM own `path` and it is not a link. With `check_acl`, also whether nobody else can
/// change it.
fn is_admin_only(path: &Path, check_acl: bool) -> io::Result<bool> {
    let file = open_no_follow(path, READ_CONTROL | FILE_READ_ATTRIBUTES)?;
    if is_reparse_point(&file.metadata()?) {
        return Ok(false);
    }
    unsafe {
        let (mut owner, mut dacl, mut descriptor) = (null_mut(), null_mut(), null_mut());
        let error = GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        );
        let _descriptor = Descriptor(descriptor);
        if error != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        if !is_admin_or_system(owner) || !check_acl {
            return Ok(is_admin_or_system(owner));
        }
        if dacl.is_null() {
            return Ok(false); // no DACL: everyone has full access
        }
        for i in 0..u32::from((*dacl).AceCount) {
            let mut ace = null_mut();
            win32(GetAce(dacl, i, &mut ace))?;
            let kind = u32::from((*ace.cast::<ACE_HEADER>()).AceType);
            if kind == ACCESS_DENIED_ACE_TYPE {
                continue;
            }
            let allowed = ace.cast::<ACCESS_ALLOWED_ACE>();
            if kind != ACCESS_ALLOWED_ACE_TYPE
                || ((*allowed).Mask & WRITE_RIGHTS != 0 && !is_admin_or_system((&raw mut (*allowed).SidStart).cast()))
            {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Fails when `dir` exists.
fn create_admin_only_dir(dir: &Path) -> io::Result<()> {
    // Owner Administrators; protected DACL: SYSTEM and Administrators full control, Users read and execute.
    let sddl = w!("O:BAD:PAI(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)");
    unsafe {
        let mut descriptor = null_mut();
        win32(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl,
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ))?;
        let descriptor = Descriptor(descriptor);
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        win32(CreateDirectoryW(wide(dir).as_ptr(), &attributes))
    }
}

/// Renames `path` to "<path>.untrusted-<time>[-n]" and returns the new name.
fn move_aside(path: &Path) -> io::Result<PathBuf> {
    let base = with_suffix(path, &format!(".untrusted-{}", file_timestamp()));
    let mut target = base.clone();
    for n in 1..100 {
        match move_file(path, &target, 0) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => target = with_suffix(&base, &format!("-{n}")),
            done => return done.map(|()| target),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// %ProgramData%\VegaZero, where the backups and the log live.
#[derive(Default)]
pub struct DataDirectory {
    /// None when there is no usable folder.
    pub path: Option<PathBuf>,
    /// True only for elevated processes, when nobody else can have changed the content.
    pub writable: bool,
    /// Something the user should know, e.g. that an untrusted folder was renamed. Empty when there is nothing.
    pub note: String,
}

/// Elevated: creates the folder so that only Administrators and SYSTEM can change it (everyone can read). An existing
/// folder others could change is never used for writing, and nothing is deleted.
/// Not elevated: uses an existing folder read-only and never creates one.
///
/// `may_move` allows renaming such a folder and creating a new one. It must be false for `status`, which the window
/// runs by itself at start-up: it would use up the one refusal that tells the user about a backup in the old folder.
pub fn open_data_directory(may_move: bool) -> DataDirectory {
    let Some(dir) = known_folder(KnownFolder::ProgramData).map(|p| p.join("VegaZero")) else {
        return DataDirectory { note: "Cannot locate the ProgramData folder.".into(), ..Default::default() };
    };
    let claimed = if is_elevated() { claim(&dir, may_move) } else { Err(String::new()) };
    let writable = claimed.is_ok();
    let (Ok(note) | Err(note)) = claimed;
    DataDirectory { path: dir.is_dir().then_some(dir), writable, note }
}

/// Ok when only administrators have ever been able to change `dir`. Ok and Err both hold a note for the user.
fn claim(dir: &Path, may_move: bool) -> Result<String, String> {
    let name = dir.display();
    match create_admin_only_dir(dir) {
        Ok(()) => return Ok(String::new()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("Cannot create {name}: {e}")),
    }
    let real_folder = fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !is_reparse_point(&m));
    if real_folder && is_admin_only(dir, true).unwrap_or(false) {
        return set_aside_untrusted_entries(dir);
    }

    // Changing the permissions is not enough: whoever created the folder can keep a handle that still controls it.
    let problem = |can: &str, is: &str| {
        if real_folder {
            format!("Other accounts on this PC {can} change {name}")
        } else {
            format!("{name} {is} not a normal folder")
        }
    };
    if !may_move {
        return Err(format!("{}. The next Apply or Revert renames it and uses a new folder.", problem("can", "is")));
    }
    let moved = move_aside(dir).map_err(|e| {
        format!(
            "{}, and it could not be renamed: {e}. Nothing was changed. Restart the PC and try again.",
            problem("can", "is")
        )
    })?;
    let renamed = format!("{}, so it was renamed to {}", problem("could", "was"), moved.display());
    // Looked up only now, when nobody can add one under the old name any more. When in doubt, assume there is one.
    let backup = if moved.join("backup.txt").try_exists().unwrap_or(true) {
        " The old folder holds a backup.txt. If VegaZero made it, copy it and the driver-settings-before-vegazero files \
         into the new folder before you use Apply or Revert again."
    } else {
        ""
    };
    if let Err(e) = create_admin_only_dir(dir) {
        return Err(format!("{renamed}, but a new folder could not be created: {e}.{backup} Nothing was changed."));
    }
    let note = format!("{renamed} and a new folder is used.");
    if backup.is_empty() { Ok(note) } else { Err(format!("{note}{backup} Nothing was changed.")) }
}

/// Renames every entry that is a link or was not created by an administrator, so it is not used. Err when one could
/// not be renamed, so the folder must not be used.
fn set_aside_untrusted_entries(dir: &Path) -> Result<String, String> {
    let entries = fs::read_dir(dir)
        .and_then(Iterator::collect::<io::Result<Vec<_>>>)
        .map_err(|e| format!("Cannot list {}: {e}", dir.display()))?;
    let (mut notes, mut ok) = (Vec::new(), true);
    for entry in entries {
        if entry.file_name().to_string_lossy().contains(".untrusted-") {
            continue;
        }
        let path = entry.path();
        match is_admin_only(&path, false) {
            Ok(true) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue, // another VegaZero just renamed its temporary file
            _ => {}
        }
        let result = match move_aside(&path) {
            Ok(moved) => format!("was set aside as {}", moved.display()),
            Err(_) => {
                ok = false;
                "could not be set aside; restart the PC and try again".into()
            }
        };
        notes.push(format!("{} {result} (not created by an administrator).", path.display()));
    }
    let notes = notes.join(" ");
    if ok { Ok(notes) } else { Err(notes) }
}

fn open_token(process: HANDLE) -> Option<OwnedHandle> {
    let mut token = null_mut();
    unsafe { (OpenProcessToken(process, TOKEN_QUERY, &mut token) != 0).then(|| OwnedHandle::from_raw_handle(token)) }
}

pub fn is_elevated() -> bool {
    let Some(token) = open_token(unsafe { GetCurrentProcess() }) else { return false };
    let mut elevation = TOKEN_ELEVATION::default();
    let size = size_of::<TOKEN_ELEVATION>() as u32;
    let ok = unsafe {
        GetTokenInformation(token.as_raw_handle(), TokenElevation, (&raw mut elevation).cast(), size, &mut 0)
    };
    ok != 0 && elevation.TokenIsElevated != 0
}

/// The SID of the account a process runs as.
fn user_of(process: HANDLE) -> Option<Vec<u8>> {
    let token = open_token(process)?;
    // Room for TOKEN_USER and the largest SID (68 bytes), aligned for the pointer in it.
    let mut buffer = [0u64; 16];
    unsafe {
        let size = size_of_val(&buffer) as u32;
        if GetTokenInformation(token.as_raw_handle(), TokenUser, buffer.as_mut_ptr().cast(), size, &mut 0) == 0 {
            return None;
        }
        let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        Some(std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec())
    }
}

/// True when this process runs as a different Windows account than the desktop (Explorer), e.g. after entering another
/// administrator's password at the UAC prompt.
pub fn runs_as_different_user() -> bool {
    unsafe {
        let mut shell_pid = 0;
        GetWindowThreadProcessId(GetShellWindow(), &mut shell_pid);
        if shell_pid == 0 {
            return false;
        }
        let shell = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, shell_pid);
        if shell.is_null() {
            // An elevated process may open its own account's Explorer, so a refusal means another account.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let shell = OwnedHandle::from_raw_handle(shell);
        let own = user_of(GetCurrentProcess());
        own.is_some() && own != user_of(shell.as_raw_handle())
    }
}
