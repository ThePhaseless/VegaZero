use super::file_journal::{FileJournal, FileLog};
use super::nvapi_store::{DriverInfo, NvApiStore};
use super::win_util::{move_file, open_data_directory, runs_as_different_user, utc_timestamp, with_suffix};
use super::{shader_cache, system_checks};
use crate::core::engine::{self, ApplyContext, Level, Log, StatusReport, read_status};
use crate::core::preset::{VEGA_LOD, describe_value, format_lod_bias, make_preset, setting, setting_name};
use crate::core::store::{Find, JournalStore, Origin, Result, SettingState};
use std::fs;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};

pub const VERSION: &str = env!("VEGAZERO_VERSION");

const JOURNAL_FILE: &str = "backup.txt";
const DRIVER_BACKUP_FILE: &str = "driver-settings-before-vegazero.bin";
const DRIVER_BACKUP_INFO: &str = "driver-settings-before-vegazero.txt";
const LOG_FILE: &str = "vegazero.log";

/// What a front end (console or window) provides to the actions.
pub struct Context<'a> {
    pub out: Log<'a>,
    pub confirm: &'a dyn Fn(&str) -> bool,
    /// loneecho2.exe paths given by the user, for copies outside the Meta app's libraries.
    pub game_exes: &'a [PathBuf],
}

#[derive(Default)]
pub struct StatusSummary {
    pub driver_available: bool,
    /// LOD bias on the profile, when the other three VEGA settings are on it too.
    pub lod_eighths: Option<i32>,
    pub backup_present: bool,
}

/// How both front ends show a message.
pub fn with_prefix(level: Level, message: &str) -> String {
    let prefix = match level {
        Level::Error => "ERROR: ",
        Level::Warn => "WARNING: ",
        Level::Info => "",
    };
    format!("{prefix}{message}")
}

/// Sends every message to the front end and to %ProgramData%\VegaZero\vegazero.log.
struct Logger<'a> {
    ctx: &'a Context<'a>,
    /// None when there is no usable data folder.
    dir: Option<PathBuf>,
    writable: bool,
    file: Option<FileLog>,
}

impl<'a> Logger<'a> {
    /// `may_move`: see `open_data_directory`.
    fn open(ctx: &'a Context, may_move: bool) -> Self {
        let data = open_data_directory(may_move);
        let file = data.path.as_ref().filter(|_| data.writable).map(|dir| FileLog::new(dir.join(LOG_FILE)));
        let log = Logger { ctx, dir: data.path, writable: data.writable, file };
        if !data.note.is_empty() {
            log.warn(&data.note);
        }
        log
    }

    fn emit(&self, level: Level, message: &str) {
        (self.ctx.out)(level, message);
        if let Some(file) = &self.file {
            file.write(level, message);
        }
    }

    fn info(&self, message: &str) {
        self.emit(Level::Info, message);
    }

    fn warn(&self, message: &str) {
        self.emit(Level::Warn, message);
    }

    fn error(&self, message: &str) {
        self.emit(Level::Error, message);
    }

    fn confirm(&self, question: &str) -> bool {
        let yes = (self.ctx.confirm)(question);
        if let Some(file) = &self.file {
            file.write(Level::Info, &format!("{question} -> {}", if yes { "yes" } else { "no" }));
        }
        yes
    }

    /// The data folder, when it can hold backups, which needs an elevated process.
    fn writable_dir(&self) -> Option<&Path> {
        self.dir.as_deref().filter(|_| self.writable)
    }

    /// The result of an action, with its error logged.
    fn finish(&self, what: &str, result: Result<bool>) -> bool {
        result.unwrap_or_else(|e| {
            self.error(&format!("{what} failed: {e}"));
            false
        })
    }

    fn cancelled(&self) -> Result<bool> {
        self.info("Cancelled.");
        Ok(false)
    }

    fn open_store(&self) -> Option<NvApiStore> {
        NvApiStore::open().inspect_err(|e| self.error(e)).ok()
    }
}

/// Stands in for the backup when there is no data folder.
struct NoJournal;
impl JournalStore for NoJournal {
    fn read(&mut self) -> Result<Option<String>> {
        Ok(None)
    }
    fn write(&mut self, _: &str) -> Result<()> {
        Ok(())
    }
    fn retire(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Installs the user named plus any found in the Meta libraries.
fn game_executables(ctx: &Context, roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut exes = ctx.game_exes.to_vec();
    exes.extend(system_checks::find_game_executables(roots));
    exes
}

fn profile_paths(exes: &[PathBuf]) -> Vec<String> {
    exes.iter()
        .flat_map(|exe| {
            let path = exe.display().to_string();
            let documented = path.replace('\\', "/"); // the form NVAPI's documentation uses
            [path, documented]
        })
        .collect()
}

fn describe_state(id: u32, state: SettingState) -> String {
    match state.origin {
        Origin::Absent => "driver default".into(),
        Origin::Predefined => describe_value(id, state.value) + " (NVIDIA)",
        Origin::User => describe_value(id, state.value) + " (user)",
    }
}

/// The LOD bias on the profile, or None unless the other settings hold VEGA Patch's values.
fn applied_lod(report: &StatusReport) -> Option<i32> {
    let (lod, others): (Vec<_>, Vec<_>) = report.rows.iter().partition(|r| r.target.id == setting::LODBIASADJUST);
    let state = lod.first()?.state;
    (state.origin != Origin::Absent && others.iter().all(|r| r.matches)).then_some(state.value as i32)
}

/// Asks before continuing while a tool that saves NVIDIA profiles is open.
fn editors_closed_or_accepted(log: &Logger) -> bool {
    let names = system_checks::running_profile_editors().join(", ");
    if names.is_empty() {
        return true;
    }
    log.warn(&format!("{names} is open. If it saves its own settings later, it can undo this change."));
    log.confirm(&format!(
        "{names} is open and may overwrite these settings when it saves. Close it first if you can.\n\nContinue anyway?"
    ))
}

fn driver_label(info: &DriverInfo) -> String {
    match (info.version.as_str(), info.branch.as_str()) {
        ("", _) => "unknown".into(),
        (version, "") => version.into(),
        (version, branch) => format!("{version} ({branch})"),
    }
}

/// Copies the whole NVIDIA settings database next to the backup, replacing an older copy only once the new one is
/// complete, and records which driver it came from.
fn export_driver_settings(store: &mut NvApiStore, log: &Logger, dir: &Path, driver: &str) {
    let path = dir.join(DRIVER_BACKUP_FILE);
    let temp = with_suffix(&path, ".tmp");
    let _ = fs::remove_file(&temp);
    let mut export = || {
        store.export_all(&temp)?;
        move_file(&temp, &path, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH).map_err(|e| e.to_string())?;
        FileJournal::new(dir.join(DRIVER_BACKUP_INFO))
            .write(&format!("driver={driver}\r\ntaken={}\r\n", utc_timestamp()))
    };
    match export() {
        Ok(()) => log.info(&format!("Saved a copy of all NVIDIA settings to {}.", path.display())),
        Err(e) => {
            let _ = fs::remove_file(&temp);
            log.warn(&format!("Could not save a copy of all NVIDIA settings: {e}"));
        }
    }
}

pub fn show_status(ctx: &Context) -> StatusSummary {
    let log = Logger::open(ctx, false);
    let mut summary = StatusSummary::default();
    if let Err(e) = try_status(ctx, &log, &mut summary) {
        log.error(&format!("Status failed: {e}"));
    }
    summary
}

fn try_status(ctx: &Context, log: &Logger, summary: &mut StatusSummary) -> Result<()> {
    log.info(&format!("VegaZero {VERSION} - NVIDIA texture settings from VEGA Patch, for Lone Echo II"));
    if runs_as_different_user() {
        log.warn(
            "VegaZero runs as a different Windows account than the one signed in, so the game folder, VEGA Patch \
             traces and shader cache below are that account's. NVIDIA settings are shared.",
        );
    }
    let roots = system_checks::oculus_library_roots();
    let exes = game_executables(ctx, &roots);
    for exe in &exes {
        log.info(&format!("Game found: {}", exe.display()));
    }
    for folder in system_checks::revive_folders() {
        log.info(&format!(
            "Revive/Revived found: {} (it starts the same loneecho2.exe, so the NVIDIA profile applies there too)",
            folder.display()
        ));
    }
    if exes.is_empty() {
        log.info(
            "Game not found in a Meta/Oculus library. The NVIDIA profile still applies to loneecho2.exe wherever it \
             is installed.",
        );
    }

    if let Some(mut store) = log.open_store() {
        summary.driver_available = true;
        report_driver(&mut store, log, &exes, summary)?;
    }

    let leftovers = system_checks::find_vega_leftovers(&roots);
    for item in &leftovers.active {
        log.warn(&format!("VEGA Patch: {item}"));
    }
    for item in &leftovers.launch {
        log.warn(item);
    }
    for item in &leftovers.inactive {
        log.info(&format!("VEGA Patch leftover (harmless): {item}"));
    }
    if leftovers.active.is_empty() && leftovers.launch.is_empty() && leftovers.inactive.is_empty() {
        log.info("VEGA Patch: no traces found.");
    }

    for editor in system_checks::running_profile_editors() {
        log.warn(&format!("{editor} is open; it can overwrite NVIDIA profile changes when it saves."));
    }
    if system_checks::is_game_running() {
        log.info("Lone Echo II is running; it picks up profile changes only when it starts.");
    }
    Ok(())
}

/// The part of the status that needs the NVIDIA driver: the profile and the backup.
fn report_driver(store: &mut NvApiStore, log: &Logger, exes: &[PathBuf], summary: &mut StatusSummary) -> Result<()> {
    let info = store.driver_info();
    for gpu in &info.gpus {
        log.info(&format!("GPU: {gpu}"));
    }
    log.info(&format!("Driver: {}", driver_label(&info)));

    let journal_path = log.dir.as_ref().map(|dir| dir.join(JOURNAL_FILE)).unwrap_or_default();
    let mut journals: Box<dyn JournalStore> =
        if log.dir.is_some() { Box::new(FileJournal::new(journal_path.clone())) } else { Box::new(NoJournal) };
    let report = read_status(store, &mut *journals, &profile_paths(exes), &make_preset(VEGA_LOD))?;
    match &report.find {
        Find::NotFound => log.info("NVIDIA profile: none for loneecho2.exe yet (Apply creates one)."),
        Find::Ambiguous => log.warn("NVIDIA profile: more than one profile lists loneecho2.exe."),
        Find::Found(profile) => {
            let source = if profile.predefined { " (shipped by NVIDIA)" } else { "" };
            log.info(&format!("NVIDIA profile: '{}'{source}", profile.name));
            for row in &report.rows {
                let id = row.target.id;
                let vega = describe_value(id, row.target.value);
                let note = if row.matches {
                    "[same as VEGA]".into()
                } else if id == setting::LODBIASADJUST && row.state.origin != Origin::Absent {
                    format!("[custom; VEGA: {vega}]")
                } else {
                    format!("[VEGA: {vega}]")
                };
                log.info(&format!("  {:<46} {:<24} {note}", setting_name(id), describe_state(id, row.state)));
            }
            summary.lod_eighths = applied_lod(&report);
            log.info(&match summary.lod_eighths {
                Some(_) if report.preset_applied => "Preset: applied (same values as VEGA Patch 1.2.0).".into(),
                Some(lod) => format!("Preset: applied with LOD bias {}.", format_lod_bias(lod)),
                None => "Preset: not applied.".into(),
            });
        }
    }
    match &report.journal {
        Err(e) => log.error(&format!(
            "Backup: damaged ({e}): {}. Run 'vegazero-cli restore-driver-backup' to put back the full copy of \
             NVIDIA's settings.",
            journal_path.display()
        )),
        Ok(Some(journal)) => {
            summary.backup_present = true;
            let interrupted = if journal.pending { " (That apply was interrupted.)" } else { "" };
            log.info(&format!(
                "Backup: original values saved {}; Revert restores them.{interrupted}",
                journal.applied_at
            ));
        }
        Ok(None) => log.info("Backup: none."),
    }
    Ok(())
}

pub fn apply_preset(ctx: &Context, lod_eighths: i32) -> bool {
    let log = Logger::open(ctx, true);
    log.finish("Apply", try_apply(ctx, &log, lod_eighths))
}

fn try_apply(ctx: &Context, log: &Logger, lod_eighths: i32) -> Result<bool> {
    let preset = make_preset(lod_eighths);
    log.info(&format!("Applying {}...", preset.display_name));
    let Some(dir) = log.writable_dir() else {
        log.error("Nothing was changed: there is nowhere to keep the backup.");
        return Ok(false);
    };
    if !editors_closed_or_accepted(log) {
        return log.cancelled();
    }
    let roots = system_checks::oculus_library_roots();
    let leftovers = system_checks::find_vega_leftovers(&roots);
    if !leftovers.active.is_empty() {
        for item in &leftovers.active {
            log.warn(&format!("VEGA Patch: {item}"));
        }
        if !log.confirm(
            "VEGA Patch is still active on this PC (details in the log). Applying now may not behave as \
             expected.\n\nContinue anyway?",
        ) {
            return log.cancelled();
        }
    }

    let Some(mut store) = log.open_store() else { return Ok(false) };
    let driver = driver_label(&store.driver_info());
    let mut journal = FileJournal::new(dir.join(JOURNAL_FILE));
    let paths = profile_paths(&game_executables(ctx, &roots));
    // A copy of the entire NVIDIA settings database as a last resort, taken while VegaZero has nothing applied.
    // Without a backup.txt the profile can still hold VegaZero's values, e.g. when the user deleted a damaged one;
    // then an existing copy is the clean one and stays.
    if !dir.join(JOURNAL_FILE).is_file() {
        let has_copy = dir.join(DRIVER_BACKUP_FILE).is_file();
        if !has_copy || applied_lod(&read_status(&mut store, &mut journal, &paths, &preset)?).is_none() {
            export_driver_settings(&mut store, log, dir, &driver);
        }
    }

    let context = ApplyContext { timestamp: utc_timestamp(), driver_version: driver };
    let outcome = engine::apply(&mut store, &mut journal, &paths, &preset, &context, &|l, m| log.emit(l, m));
    if outcome.ok && system_checks::is_game_running() {
        log.info("Lone Echo II is running: close and start it again to use the new settings.");
    }
    Ok(outcome.ok)
}

pub fn revert_preset(ctx: &Context) -> bool {
    let log = Logger::open(ctx, true);
    log.info("Reverting...");
    let Some(dir) = log.writable_dir() else {
        log.error("Nothing was changed: VegaZero cannot use its data folder, so it cannot read the backup.");
        return false;
    };
    if !editors_closed_or_accepted(&log) {
        log.info("Cancelled.");
        return false;
    }
    let Some(mut store) = log.open_store() else { return false };
    let mut journal = FileJournal::new(dir.join(JOURNAL_FILE));
    let paths = profile_paths(&game_executables(ctx, &system_checks::oculus_library_roots()));
    engine::revert(&mut store, &mut journal, &paths, &|l, m| log.emit(l, m)).ok
}

pub fn clear_shader_cache(ctx: &Context) -> bool {
    let log = Logger::open(ctx, false);
    if system_checks::is_game_running() {
        log.error("Close Lone Echo II first.");
        return false;
    }
    if runs_as_different_user() {
        log.error(
            "VegaZero runs as a different Windows account than the one signed in, so it would clear that account's \
             cache instead of yours. Run 'vegazero-cli clear-shader-cache' from a normal (not administrator) terminal.",
        );
        return false;
    }
    if !log.confirm(
        "Delete NVIDIA's DirectX shader cache?\n\nSome DirectX 12 games only pick up texture filtering changes after \
         this. Games rebuild the cache, so their next start can stutter briefly.",
    ) {
        log.info("Cancelled.");
        return false;
    }
    let result = shader_cache::clear();
    for folder in &result.refused {
        log.error(&format!("{} is a link or cannot be checked, so it was not cleared.", folder.display()));
    }
    for folder in &result.folders {
        log.info(&format!("Cleared {}", folder.display()));
    }
    if !result.folders.is_empty() {
        let skipped = if result.skipped > 0 { format!(", skipped {} in use", result.skipped) } else { String::new() };
        log.info(&format!("Deleted {} item(s){skipped}.", result.deleted));
    } else if result.refused.is_empty() {
        log.info("No NVIDIA shader cache folders found.");
    }
    result.refused.is_empty()
}

pub fn restore_driver_backup(ctx: &Context) -> bool {
    let log = Logger::open(ctx, true);
    log.finish("Restore", try_restore(&log))
}

fn try_restore(log: &Logger) -> Result<bool> {
    let Some(dir) = log.writable_dir() else {
        log.error("Nothing was changed: VegaZero cannot use its data folder.");
        return Ok(false);
    };
    let full_backup = dir.join(DRIVER_BACKUP_FILE);
    if !full_backup.is_file() {
        log.error(&format!(
            "There is no full copy of NVIDIA's settings ({}). If backup.txt is damaged too, restore the game \
             profile's defaults in NVIDIA Profile Inspector and delete backup.txt.",
            full_backup.display()
        ));
        return Ok(false);
    }
    let Some(mut store) = log.open_store() else { return Ok(false) };
    let current = driver_label(&store.driver_info());
    // Written by export_driver_settings; an unreadable one only makes the question less precise.
    let info = FileJournal::new(dir.join(DRIVER_BACKUP_INFO)).read().ok().flatten().unwrap_or_default();
    let recorded = |key| info.lines().find_map(|line| line.strip_prefix(key)).filter(|value| !value.is_empty());
    let saved = recorded("taken=").map_or("earlier".into(), |taken| format!("on {taken}"));
    let mut question = format!(
        "This replaces all NVIDIA settings, for every game and the global profile, with the copy VegaZero saved \
         {saved}. Changes you made in NVIDIA Control Panel or the NVIDIA App since then are lost."
    );
    if let Some(exported) = recorded("driver=").filter(|exported| *exported != current) {
        question += &format!(
            "\n\nThe copy was taken with NVIDIA driver {exported}, and this PC now runs {current}. NVIDIA's own game \
             profiles from the older driver come back with it."
        );
    }
    question += "\n\nUse this only if Revert does not work. Continue?";
    if !log.confirm(&question) || !editors_closed_or_accepted(log) {
        return log.cancelled();
    }
    store.import_all(&full_backup)?;
    log.info(&format!("Restored all NVIDIA settings from {}.", full_backup.display()));

    // The copy replaced everything, so the backup has nothing left to undo, even a damaged one.
    FileJournal::new(dir.join(JOURNAL_FILE)).retire()?;
    Ok(true)
}
