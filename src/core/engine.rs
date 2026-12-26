use super::journal::{Journal, JournalEntry};
use super::preset::{CREATED_PROFILE_NAME, GAME_EXE, Preset, PresetEntry, describe_value, hex32, setting_name};
use super::store::{DriverStore, Find, JournalStore, Origin, ProfileRef, Result, SettingState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}
pub type Log<'a> = &'a dyn Fn(Level, &str);

pub struct SettingRow {
    pub target: PresetEntry,
    pub state: SettingState,
    pub matches: bool,
}

pub struct StatusReport {
    pub find: Find,
    pub rows: Vec<SettingRow>,
    pub preset_applied: bool,
    /// Err when a journal exists but cannot be parsed.
    pub journal: Result<Option<Journal>>,
}

pub struct ApplyContext {
    pub timestamp: String,
    pub driver_version: String,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub ok: bool,
    pub changed: bool,
    pub summary: String,
}

const AMBIGUOUS: &str = "More than one NVIDIA profile lists loneecho2.exe, and VegaZero could not tell which one the \
    driver uses for your copy of the game. Remove the duplicate in NVIDIA Profile Inspector, or tell VegaZero where \
    the game is (vegazero-cli ... --game-exe \"<folder>\\loneecho2.exe\"), and try again.";

/// Keeps begin/end paired on every way out.
struct Session<'a>(&'a mut dyn DriverStore);

impl<'a> Session<'a> {
    fn open(store: &'a mut dyn DriverStore) -> Result<Self> {
        store.begin()?;
        Ok(Session(store))
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        self.0.end();
    }
}

/// `paths` are fully qualified paths of known installs.
fn locate(store: &mut dyn DriverStore, paths: &[String]) -> Result<Find> {
    // Only a fully qualified path is guaranteed to return the profile the driver applies at launch
    // (a profile listing the full path wins over NVIDIA's bare loneecho2.exe entry).
    for path in paths {
        // A driver that rejects this path form must not break apply; the bare name follows.
        if let Ok(found @ Find::Found(_)) = store.find_profile_for_app(path) {
            return Ok(found);
        }
    }
    store.find_profile_for_app(GAME_EXE)
}

fn holds(state: SettingState, value: u32) -> bool {
    state.origin != Origin::Absent && state.is_dword && state.value == value
}

fn describe(id: u32, state: SettingState) -> String {
    match state.origin {
        Origin::Absent => "not set on the profile".into(),
        Origin::Predefined => describe_value(id, state.value) + " (NVIDIA default)",
        Origin::User => describe_value(id, state.value) + " (user)",
    }
}

fn gone_profile(journal: &Journal) -> String {
    format!(
        "The NVIDIA profile '{}' no longer exists, so its original values cannot be restored. If you removed that \
         profile, delete backup.txt in %ProgramData%\\VegaZero to start over.",
        journal.profile_name
    )
}

fn load_journal(journals: &mut dyn JournalStore) -> Result<Option<Journal>> {
    journals.read()?.map(|text| Journal::parse(&text)).transpose().map_err(|error| {
        format!(
            "The backup cannot be read ({error}). Nothing was changed. Run 'vegazero-cli restore-driver-backup' to put \
             back the full copy of NVIDIA's settings that VegaZero saved."
        )
    })
}

/// Refuses to write settings this driver does not have. NVIDIA has never changed the ID of a published setting, but
/// it has dropped some.
fn check_driver_knows(store: &mut dyn DriverStore, preset: &Preset, log: Log) -> Result<()> {
    let mut unknown = Vec::new();
    for entry in &preset.entries {
        let setting = format!("'{}' ({})", setting_name(entry.id), hex32(entry.id));
        match store.knows_setting(entry.id) {
            Ok(true) => {}
            Ok(false) => unknown.push(setting),
            // Some drivers may fail this query for settings they do have; the check after the save still catches a loss.
            Err(e) => log(Level::Warn, &format!("Could not check whether this driver has the setting {setting}: {e}")),
        }
    }
    if unknown.is_empty() {
        return Ok(());
    }
    Err(format!(
        "this NVIDIA driver does not have the setting {}, so VegaZero cannot apply its preset. Nothing was changed. \
         Check for a newer VegaZero, or use an older NVIDIA driver.",
        unknown.join(" and ")
    ))
}

/// A driver update can replace the profile VegaZero created with one from NVIDIA that carries VegaZero's values over.
/// Then the journal to undo names NVIDIA's profile, and only the values there that are still VegaZero's.
/// In every other case it is `journal` itself.
fn follow_created_profile(store: &mut dyn DriverStore, paths: &[String], journal: &Journal) -> Result<Journal> {
    let s = Session::open(store)?;
    if !journal.created_profile || s.0.find_profile_by_name(&journal.profile_name)?.is_some() {
        return Ok(journal.clone());
    }
    let profile = match locate(s.0, paths)? {
        Find::Ambiguous => return Err(AMBIGUOUS.into()),
        // Values on a profile the user made are the user's, even when they equal VegaZero's.
        Find::Found(profile) if profile.predefined => profile,
        _ => return Ok(journal.clone()),
    };
    let mut entries = Vec::new();
    for e in &journal.entries {
        let state = s.0.get_setting(&profile, e.id)?;
        if state.origin == Origin::User && holds(state, e.applied) {
            entries.push(JournalEntry { origin: Origin::Absent, previous: 0, ..*e });
        }
    }
    if entries.is_empty() {
        return Ok(journal.clone());
    }
    Ok(Journal { profile_name: profile.name, created_profile: false, entries, ..journal.clone() })
}

/// Whether the save an unfinished `journal` was written for reached the driver. Saves are all or nothing, so one value
/// that only VegaZero's save explains is enough; later edits by the user to the other settings do not matter.
fn reached_driver(store: &mut dyn DriverStore, journal: &Journal) -> Result<bool> {
    let s = Session::open(store)?;
    let Some(profile) = s.0.find_profile_by_name(&journal.profile_name)? else { return Ok(false) };
    for e in &journal.entries {
        let state = s.0.get_setting(&profile, e.id)?;
        let was_there_before = e.origin == Origin::User && e.previous == e.applied;
        if state.origin == Origin::User && holds(state, e.applied) && !was_there_before {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Loads the backup. One left by an interrupted apply counts as complete when its values reached the driver, so Revert
/// can still undo it, and is retired when they did not.
fn load_settled_journal(
    store: &mut dyn DriverStore,
    journals: &mut dyn JournalStore,
    paths: &[String],
    log: Log,
) -> Result<Option<Journal>> {
    let Some(mut journal) = load_journal(journals)? else { return Ok(None) };
    if journal.pending {
        let followed = follow_created_profile(store, paths, &journal)?;
        if !reached_driver(store, &followed)? {
            journals.retire()?;
            log(
                Level::Info,
                &format!("Discarded an unfinished backup from {}; it never changed anything.", journal.applied_at),
            );
            return Ok(None);
        }
        journal.pending = false;
    }
    Ok(Some(journal))
}

/// Read-only check that the driver holds what `journal` recorded as the original state.
/// `log` receives the reasons when it does not.
fn matches_original(store: &mut dyn DriverStore, journal: &Journal, log: Log) -> Result<bool> {
    let s = Session::open(store)?;
    let Some(profile) = s.0.find_profile_by_name(&journal.profile_name)? else {
        // A profile VegaZero created and removed again, or one that was never saved.
        if !journal.created_profile {
            log(Level::Error, &gone_profile(journal));
        }
        return Ok(journal.created_profile);
    };
    let mut ok = true;
    for e in &journal.entries {
        let state = s.0.get_setting(&profile, e.id)?;
        let (restored, expected) = match e.origin {
            Origin::User => (holds(state, e.previous), describe_value(e.id, e.previous)),
            // Without a user value the driver falls back to NVIDIA's predefined or global value,
            // and either can change with a driver update, so only check ours is gone.
            Origin::Predefined => (state.origin != Origin::User, "the NVIDIA default".into()),
            Origin::Absent => (state.origin != Origin::User, "not set on the profile".into()),
        };
        if !restored {
            ok = false;
            let is = describe(e.id, state);
            log(Level::Error, &format!("{} is {is} instead of {expected}.", setting_name(e.id)));
        }
    }
    Ok(ok)
}

/// Puts back what `journal` recorded and checks the result.
fn restore(store: &mut dyn DriverStore, journal: &Journal, log: Log) -> Result<bool> {
    {
        let s = Session::open(store)?;
        // By name, not through the game: the game can use another profile by now, or its path can be unknown.
        let Some(profile) = s.0.find_profile_by_name(&journal.profile_name)? else {
            if journal.created_profile {
                log(Level::Info, "The profile VegaZero created no longer exists.");
            } else {
                log(Level::Error, &gone_profile(journal));
            }
            return Ok(journal.created_profile);
        };

        // Remove a profile VegaZero created only while it still holds nothing but the game and our settings;
        // the NVIDIA Control Panel may since have saved other settings for the game into it.
        let ours = journal.created_profile && !profile.predefined;
        let mut our_settings = 0;
        for e in &journal.entries {
            our_settings += u32::from(s.0.get_setting(&profile, e.id)?.origin != Origin::Absent);
        }
        if ours && profile.num_apps <= 1 && profile.num_settings <= our_settings {
            s.0.delete_profile(&profile)?;
            log(Level::Info, &format!("Removed the profile '{}' that VegaZero created.", profile.name));
        } else {
            if ours {
                log(
                    Level::Info,
                    &format!(
                        "Kept the profile '{}' because it now holds other settings; removed only VegaZero's values.",
                        profile.name
                    ),
                );
            }
            for e in &journal.entries {
                match e.origin {
                    Origin::User => s.0.set_dword(&profile, e.id, e.previous)?,
                    Origin::Predefined => s.0.restore_default_setting(&profile, e.id)?,
                    Origin::Absent => s.0.delete_setting(&profile, e.id)?,
                }
            }
        }
        s.0.save()?;
    }
    matches_original(store, journal, log)
}

pub fn read_status(
    store: &mut dyn DriverStore,
    journals: &mut dyn JournalStore,
    paths: &[String],
    preset: &Preset,
) -> Result<StatusReport> {
    let journal = journals.read()?.map(|text| Journal::parse(&text)).transpose();
    let s = Session::open(store)?;
    let find = locate(s.0, paths)?;
    let mut rows = Vec::new();
    if let Find::Found(profile) = &find {
        for target in &preset.entries {
            let state = s.0.get_setting(profile, target.id)?;
            rows.push(SettingRow { target: *target, state, matches: holds(state, target.value) });
        }
    }
    let preset_applied = !rows.is_empty() && rows.iter().all(|r| r.matches);
    Ok(StatusReport { find, rows, preset_applied, journal })
}

/// What a failed apply has to put back.
struct Undo {
    /// The driver's state when this apply started.
    before: Journal,
    /// The journal of a completed earlier apply this one builds on.
    previous: Option<Journal>,
}

/// Backs up the current values, writes the preset, saves and verifies. On a failed verification or save the
/// original values are restored.
pub fn apply(
    store: &mut dyn DriverStore,
    journals: &mut dyn JournalStore,
    paths: &[String],
    preset: &Preset,
    ctx: &ApplyContext,
    log: Log,
) -> Outcome {
    let mut undo = None;
    match try_apply(store, journals, paths, preset, ctx, log, &mut undo) {
        Ok(out) => {
            log(Level::Info, &out.summary);
            out
        }
        Err(e) => {
            let mut summary = format!("Apply failed: {e}");
            log(Level::Error, &summary);
            // Undo only this apply. An earlier completed apply stays applied, with its journal.
            if let Some(undo) = undo {
                summary += roll_back(store, journals, &undo, log);
            }
            Outcome { summary, ..Outcome::default() }
        }
    }
}

fn try_apply(
    store: &mut dyn DriverStore,
    journals: &mut dyn JournalStore,
    paths: &[String],
    preset: &Preset,
    ctx: &ApplyContext,
    log: Log,
    undo: &mut Option<Undo>,
) -> Result<Outcome> {
    check_driver_knows(store, preset, log)?;
    let existing = load_settled_journal(store, journals, paths, log)?;
    let mut journal;
    let profile_name;
    {
        let s = Session::open(store)?;
        let found = match locate(s.0, paths)? {
            Find::Ambiguous => return Err(AMBIGUOUS.into()),
            Find::Found(profile) => Some(profile),
            Find::NotFound => None,
        };
        // One backup covers one profile. Only a profile VegaZero created itself can simply be created again.
        if let Some(existing) = &existing {
            let same = match &found {
                Some(profile) => profile.name == existing.profile_name,
                None => existing.created_profile,
            };
            if !same {
                return Err(format!(
                    "the VegaZero backup belongs to the NVIDIA profile '{}', which loneecho2.exe no longer uses. \
                     Nothing was changed. Revert first, then apply again.",
                    existing.profile_name
                ));
            }
        }

        let created = found.is_none();
        let profile: ProfileRef = match found {
            Some(profile) => {
                let source = if profile.predefined { " (shipped by NVIDIA)" } else { "" };
                log(Level::Info, &format!("Using NVIDIA profile '{}'{source}.", profile.name));
                profile
            }
            None => {
                log(
                    Level::Info,
                    &format!("The driver has no profile for loneecho2.exe; creating '{CREATED_PROFILE_NAME}'."),
                );
                s.0.create_profile_for_app(CREATED_PROFILE_NAME, GAME_EXE)?
            }
        };

        let mut before = Journal {
            profile_name: profile.name.clone(),
            created_profile: created,
            applied_at: ctx.timestamp.clone(),
            driver_version: ctx.driver_version.clone(),
            ..Journal::default()
        };
        // Re-applying keeps the values recorded the first time, so revert always
        // returns to the state before VegaZero was ever used.
        journal = existing.clone().unwrap_or_else(|| before.clone());
        journal.preset_key = preset.key.clone();

        let mut all_match = true;
        for target in &preset.entries {
            let state = s.0.get_setting(&profile, target.id)?;
            if !state.is_dword {
                return Err(format!("{} has an unexpected type on this driver.", setting_name(target.id)));
            }
            let now = JournalEntry { id: target.id, origin: state.origin, previous: state.value, applied: state.value };
            before.entries.push(now);
            match journal.entries.iter_mut().find(|e| e.id == target.id) {
                Some(recorded) => recorded.applied = target.value,
                None => journal.entries.push(JournalEntry { applied: target.value, ..now }),
            }
            all_match &= holds(state, target.value);
        }
        if all_match && !created {
            let summary = if existing.is_some() {
                // The values can match because of an edit outside VegaZero, so the journal can still differ.
                journals.write(&journal.serialize())?;
                "This preset is already applied."
            } else {
                "These values are already set on the profile (not by VegaZero); nothing to do."
            };
            return Ok(Outcome { ok: true, changed: false, summary: summary.into() });
        }

        // With an earlier apply behind it, this backup is needed whether or not this save arrives.
        journal.pending = existing.is_none();
        journals.write(&journal.serialize())?;
        *undo = Some(Undo { before, previous: existing });
        for target in &preset.entries {
            s.0.set_dword(&profile, target.id, target.value)?;
        }
        s.0.save()?;
        // The save arrived, so from here on this backup is needed, whatever the check below finds.
        journal.pending = false;
        if let Err(e) = journals.write(&journal.serialize()) {
            // The pending journal on disk still describes the values correctly.
            log(Level::Warn, &format!("Could not mark the backup as complete: {e}"));
        }
        profile_name = profile.name;
    }

    let mut verified = true;
    {
        let s = Session::open(store)?;
        if let Find::Found(profile) = locate(s.0, paths)? {
            for target in &preset.entries {
                let state = s.0.get_setting(&profile, target.id)?;
                if !holds(state, target.value) {
                    verified = false;
                    let (name, is) = (setting_name(target.id), describe(target.id, state));
                    let wanted = describe_value(target.id, target.value);
                    log(Level::Error, &format!("{name} reads back as {is} instead of {wanted}."));
                }
            }
        } else {
            verified = false;
            log(Level::Error, "The profile could not be found again after saving.");
        }
    }
    if !verified {
        return Err("the driver did not keep the new values.".into());
    }

    Ok(Outcome {
        ok: true,
        changed: true,
        summary: format!(
            "Applied {} to '{profile_name}'. Restart Lone Echo II for it to take effect.",
            preset.display_name
        ),
    })
}

/// After a failed apply: puts the driver and the journal back. Returns a sentence for the summary.
fn roll_back(store: &mut dyn DriverStore, journals: &mut dyn JournalStore, undo: &Undo, log: Log) -> &'static str {
    let mut attempt = || -> Result<Option<&'static str>> {
        // A failed save leaves the driver untouched; then there is nothing to undo.
        let done = if matches_original(store, &undo.before, &|_, _| {})? {
            " Nothing was changed."
        } else {
            log(Level::Info, "Restoring the previous values...");
            if !restore(store, &undo.before, log)? {
                return Ok(None);
            }
            " The previous values were restored."
        };
        match &undo.previous {
            Some(previous) => journals.write(&previous.serialize())?,
            None => journals.retire()?,
        }
        Ok(Some(done))
    };
    match attempt() {
        Ok(Some(done)) => {
            log(Level::Info, done.trim_start());
            return done;
        }
        Ok(None) => {}
        Err(e) => log(Level::Error, &format!("Restore failed: {e}")),
    }
    log(Level::Warn, "The backup was kept; use Revert once the problem is fixed.");
    " Restoring the previous values also failed; the backup was kept, so try Revert."
}

/// Restores what the journal recorded and retires it.
pub fn revert(store: &mut dyn DriverStore, journals: &mut dyn JournalStore, paths: &[String], log: Log) -> Outcome {
    match try_revert(store, journals, paths, log) {
        Ok(out) => {
            log(Level::Info, &out.summary);
            out
        }
        Err(e) => {
            let summary = format!("Revert failed: {e} The backup was kept.");
            log(Level::Error, &summary);
            Outcome { summary, ..Outcome::default() }
        }
    }
}

fn try_revert(
    store: &mut dyn DriverStore,
    journals: &mut dyn JournalStore,
    paths: &[String],
    log: Log,
) -> Result<Outcome> {
    let Some(journal) = load_settled_journal(store, journals, paths, log)? else {
        let summary = "Nothing to revert: there is no VegaZero backup.";
        return Ok(Outcome { ok: true, changed: false, summary: summary.into() });
    };
    log(Level::Info, &format!("Restoring the values backed up on {}...", journal.applied_at));
    let followed = follow_created_profile(store, paths, &journal)?;
    if !restore(store, &followed, log)? {
        return Err("the original values are not back.".into());
    }
    journals.retire()?;
    Ok(Outcome { ok: true, changed: true, summary: "Reverted. Restart Lone Echo II for it to take effect.".into() })
}
