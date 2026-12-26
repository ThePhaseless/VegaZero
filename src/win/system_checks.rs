use super::win_util::{KnownFolder, known_folder, wide};
use crate::core::preset::GAME_EXE;
use std::fs;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::GetVolumePathNamesForVolumeNameW;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Registry::*;

const GAME_BIN: &str = r"Software\ready-at-dawn-lone-echo-2\bin\win10";
const MANIFEST: &str = r"Manifests\ready-at-dawn-lone-echo-2";
const VEGA_LAUNCHER: &str = "VEGAPatchlauncher";

fn until_nul(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|&c| c == 0).next().unwrap_or_default())
}

/// `view` is 0, RRF_SUBKEY_WOW6432KEY or RRF_SUBKEY_WOW6464KEY.
fn registry_string(root: HKEY, subkey: &str, value: &str, view: REG_ROUTINE_FLAGS) -> Option<String> {
    let (subkey, value) = (wide(subkey), wide(value));
    let read = |data: *mut u16, bytes: &mut u32| unsafe {
        let flags = RRF_RT_REG_SZ | view;
        RegGetValueW(root, subkey.as_ptr(), value.as_ptr(), flags, null_mut(), data.cast(), bytes) == ERROR_SUCCESS
    };
    let mut bytes = 0;
    if !read(null_mut(), &mut bytes) {
        return None;
    }
    let mut text = vec![0; bytes as usize / 2 + 1]; // +1: the size is odd when the stored value is
    read(text.as_mut_ptr(), &mut bytes).then(|| until_nul(&text))
}

fn registry_subkeys(root: HKEY, subkey: &str) -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let mut key = null_mut();
        if RegOpenKeyExW(root, wide(subkey).as_ptr(), 0, KEY_READ, &mut key) != ERROR_SUCCESS {
            return names;
        }
        loop {
            let mut name = [0; 256];
            let mut len = name.len() as u32;
            let index = names.len() as u32;
            let (none, class) = (null(), null_mut());
            if RegEnumKeyExW(key, index, name.as_mut_ptr(), &mut len, none, class, null_mut(), null_mut())
                != ERROR_SUCCESS
            {
                break;
            }
            names.push(until_nul(&name));
        }
        RegCloseKey(key);
    }
    names
}

/// The Meta app stores a library's location as "\\?\Volume{GUID}\folder"; turn it into "D:\folder".
fn resolve_volume_path(path: String) -> String {
    const VOLUME_LENGTH: usize = r"\\?\Volume{xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx}\".len();
    let Some((volume, rest)) = path.split_at_checked(VOLUME_LENGTH) else { return path };
    if !volume.starts_with(r"\\?\Volume{") {
        return path;
    }
    let mut names = [0; 1024];
    let mut len = 0;
    let found = unsafe {
        GetVolumePathNamesForVolumeNameW(wide(volume).as_ptr(), names.as_mut_ptr(), names.len() as u32, &mut len)
    };
    if found == 0 || names[0] == 0 { path } else { until_nul(&names) + rest }
}

/// Without trailing slashes, except in "D:\": "D:" would mean the current folder on that drive.
fn folder(path: &str) -> PathBuf {
    let trimmed = path.trim_end_matches(['\\', '/']);
    if trimmed.ends_with(':') { format!(r"{trimmed}\").into() } else { trimmed.into() }
}

fn add_unique(folders: &mut Vec<PathBuf>, path: PathBuf) {
    if !folders.iter().any(|f| f.as_os_str().eq_ignore_ascii_case(&path)) {
        folders.push(path);
    }
}

fn contains_ignore_case(path: &Path, needle: &str) -> bool {
    fs::read(path).is_ok_and(|data| data.windows(needle.len()).any(|w| w.eq_ignore_ascii_case(needle.as_bytes())))
}

/// Library roots of the Meta/Oculus PC app, e.g. "C:\Program Files\Oculus\Software", which holds Software\<game> and
/// Manifests\.
pub fn oculus_library_roots() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let libraries = r"Software\Oculus VR, LLC\Oculus\Libraries";
    for name in registry_subkeys(HKEY_CURRENT_USER, libraries) {
        let library = format!(r"{libraries}\{name}");
        candidates.extend(registry_string(HKEY_CURRENT_USER, &library, "OriginalPath", 0));
        // Path is what the Meta app and Revive actually launch from.
        candidates.extend(registry_string(HKEY_CURRENT_USER, &library, "Path", 0).map(resolve_volume_path));
    }
    // The default library sits under the Meta app's install folder.
    if let Some(base) =
        registry_string(HKEY_LOCAL_MACHINE, r"SOFTWARE\Oculus VR, LLC\Oculus", "Base", RRF_SUBKEY_WOW6432KEY)
        && !base.is_empty()
    {
        candidates.push(format!(r"{}\Software", base.trim_end_matches(['\\', '/'])));
    }
    candidates.push(r"C:\Program Files\Oculus\Software".into());

    let mut roots = Vec::new();
    for root in candidates.iter().map(|c| folder(c)).filter(|r| r.is_dir()) {
        add_unique(&mut roots, root);
    }
    roots
}

/// loneecho2.exe under each library root that has the game installed.
pub fn find_game_executables(library_roots: &[PathBuf]) -> Vec<PathBuf> {
    library_roots.iter().map(|root| root.join(GAME_BIN).join(GAME_EXE)).filter(|exe| exe.is_file()).collect()
}

/// Revive/Revived install folders (those holding revive.vrmanifest).
pub fn revive_folders() -> Vec<PathBuf> {
    // Both installers record their folder here, from a 32-bit installer.
    let recorded = [RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY]
        .into_iter()
        .filter_map(|view| registry_string(HKEY_LOCAL_MACHINE, r"SOFTWARE\Revive", "", view))
        .filter(|path| !path.is_empty());
    let usual = [
        r"C:\Program Files\Revive",
        r"C:\Program Files\Revived",
        r"C:\Program Files\Revive\Revived",
        r"C:\Program Files\Revived\Revived",
    ];
    let mut folders = Vec::new();
    for path in recorded.chain(usual.map(String::from)).map(|p| folder(&p)) {
        if path.join("revive.vrmanifest").is_file() {
            add_unique(&mut folders, path);
        }
    }
    folders
}

#[derive(Default)]
pub struct LeftoverReport {
    /// Problems that change how the driver or the game behaves right now.
    pub active: Vec<String>,
    /// Harmless files left behind.
    pub inactive: Vec<String>,
    /// Problems that stop the game from being listed or started, without affecting NVIDIA settings.
    pub launch: Vec<String>,
}

/// Traces of VEGA Patch: swapped NVIDIA database, Meta or Revive entries that start VEGA's launcher, deleted Meta
/// manifests, leftover files.
pub fn find_vega_leftovers(library_roots: &[PathBuf]) -> LeftoverReport {
    let mut report = LeftoverReport::default();

    if let Some(drs) = known_folder(KnownFolder::ProgramData).map(|p| p.join(r"NVIDIA Corporation\Drs")) {
        let any = |files: [&str; 2]| files.iter().any(|f| drs.join(f).is_file());
        if any(["default driver config 0.bin", "default driver config 1.bin"]) {
            report.active.push(format!(
                "NVIDIA's settings database was swapped out and never swapped back: your own copy is still saved as \
                 'default driver config 0.bin' / '1.bin' in {}, and the driver is using VEGA's 2022 copy. Changes made \
                 now would be lost once that is repaired.",
                drs.display()
            ));
        }
        if any(["VEGA Patch 0.bin", "VEGA Patch 1.bin"]) {
            report.inactive.push(format!(
                "VEGA's spare database files 'VEGA Patch 0.bin' / '1.bin' are still in {}.",
                drs.display()
            ));
        }
    }

    for root in library_roots {
        let manifests = ["json", "json.mini"].map(|ext| root.join(format!("{MANIFEST}.{ext}")));
        if let Some(manifest) = manifests.iter().rev().find(|m| contains_ignore_case(m, VEGA_LAUNCHER)) {
            report.active.push(format!(
                "The Meta app starts VEGA's launcher instead of the game ({}). That launcher swaps NVIDIA's database \
                 on every launch and offers to download updates from a domain that no longer exists. Reinstalling Lone \
                 Echo II from the Meta app restores the original.",
                manifest.display()
            ));
        }
        let bin = root.join(GAME_BIN);
        for file in ["VEGAPatchlauncher.exe", "VEGA Patch.dll", "VEGA Patch injector.dll"] {
            let file = bin.join(file);
            if file.is_file() {
                report.inactive.push(format!("VEGA file {}", file.display()));
            }
        }
        // VEGA's Revive mode and its uninstaller delete these, and nothing can list or start the game without them.
        if bin.join(GAME_EXE).is_file() {
            for manifest in manifests.iter().filter(|m| !m.is_file()) {
                report.launch.push(format!(
                    "Lone Echo II is installed in {}, but {} is missing, so the Meta app and Revive/Revived cannot \
                     list or start it. VEGA Patch's Revive mode and uninstaller delete this file. Repair or reinstall \
                     Lone Echo II from the Meta app, then restart Revive/Revived.",
                    root.display(),
                    manifest.display()
                ));
            }
        }
    }

    // Revive/Revived keep their own launch entry for each game and never rebuild it, so after VEGA's Revive mode they
    // keep starting VEGA's launcher even once the Meta manifest is fixed.
    for manifest in revive_folders().iter().map(|f| f.join("revive.vrmanifest")) {
        if contains_ignore_case(&manifest, VEGA_LAUNCHER) {
            report.active.push(format!(
                "Revive/Revived starts VEGA's launcher instead of the game ({}). That launcher swaps NVIDIA's database \
                 on every launch, which hides the settings VegaZero applies. Make sure the Meta manifest is the \
                 original (reinstall Lone Echo II from the Meta app if needed), then reinstall Revive/Revived; its \
                 installer resets this list.",
                manifest.display()
            ));
        }
    }

    if let Some(profile) = known_folder(KnownFolder::Profile) {
        let config = profile.join("VEGA Patch config");
        if config.is_dir() {
            let revive = ["VEGA Patch Revive config.txt", "Revive dashboard config.txt"]
                .iter()
                .any(|file| config.join(file).is_file());
            report.inactive.push(format!(
                "VEGA settings folder {}{}",
                config.display(),
                if revive { " (VEGA was set up for Revive)" } else { "" }
            ));
        }
        let old_config = profile.join(r"Music\VEGA Patch config.txt");
        if old_config.is_file() {
            report.inactive.push(format!("VEGA 1.0 settings file {}", old_config.display()));
        }
        if profile.join(r"Desktop\LE2 with VEGA Patch.lnk").is_file() {
            report.inactive.push("Desktop shortcut 'LE2 with VEGA Patch'".into());
        }
    }
    report
}

/// Names from `watched`, pairs of executable and display name, whose process is running.
fn running_processes(watched: &[(&str, &'static str)]) -> Vec<&'static str> {
    let mut running = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return running;
        }
        let snapshot = OwnedHandle::from_raw_handle(snapshot);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot.as_raw_handle(), &mut entry);
        while more != 0 {
            let exe = until_nul(&entry.szExeFile);
            for (watched_exe, name) in watched {
                if exe.eq_ignore_ascii_case(watched_exe) && !running.contains(name) {
                    running.push(name);
                }
            }
            more = Process32NextW(snapshot.as_raw_handle(), &mut entry);
        }
    }
    running
}

/// Open tools that write NVIDIA profiles themselves and may overwrite VegaZero's changes.
pub fn running_profile_editors() -> Vec<&'static str> {
    running_processes(&[
        ("nvcplui.exe", "NVIDIA Control Panel"),
        ("NVIDIA App.exe", "NVIDIA App"),
        ("nvidiaProfileInspector.exe", "NVIDIA Profile Inspector"),
    ])
}

pub fn is_game_running() -> bool {
    !running_processes(&[(GAME_EXE, "Lone Echo II")]).is_empty()
}
