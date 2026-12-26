use super::store::{DriverStore, Find, JournalStore, Origin, ProfileRef, Result, SettingState};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub predefined: bool,
    pub apps: BTreeSet<String>,
    pub predefined_values: BTreeMap<u32, u32>,
    pub user_values: BTreeMap<u32, u32>,
    pub non_dword: BTreeSet<u32>,
}

/// In-memory model of the NVIDIA DRS database with session semantics:
/// begin() copies the committed state, save() commits it, end() drops it.
#[derive(Default)]
pub struct FakeStore {
    pub committed: Vec<Profile>,
    /// Setting IDs this driver does not have.
    pub unknown: BTreeSet<u32>,
    // Failure injection.
    /// Number of upcoming save() calls that fail.
    pub fail_saves: u32,
    /// When > 0, every save() from this (1-based) call on fails.
    pub fail_saves_from: u32,
    /// save() succeeds but keeps the old state.
    pub drop_writes_on_save: bool,
    /// The next save() stores this setting's user value + 1.
    pub mangle_on_save: Option<u32>,
    pub fail_set_on_id: Option<u32>,
    pub fail_knows_on_id: Option<u32>,
    pub saves: u32,
    working: Option<Vec<Profile>>,
}

impl FakeStore {
    pub fn profile(&self, name: &str) -> &Profile {
        self.committed.iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no profile {name}"))
    }
    fn session(&mut self) -> Result<&mut Vec<Profile>> {
        self.working.as_mut().ok_or_else(|| "no session".into())
    }
    // Handles are 1-based indices into the working copy.
    fn at(&mut self, profile: &ProfileRef) -> Result<&mut Profile> {
        self.session()?.get_mut(profile.handle.wrapping_sub(1)).ok_or_else(|| "stale profile handle".into())
    }
    fn profile_ref(&mut self, index: usize) -> Result<ProfileRef> {
        let p = &self.session()?[index];
        Ok(ProfileRef {
            handle: index + 1,
            name: p.name.clone(),
            predefined: p.predefined,
            num_apps: p.apps.len() as u32,
            num_settings: (p.user_values.len() + p.predefined_values.len()) as u32,
        })
    }
}

fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

impl DriverStore for FakeStore {
    fn begin(&mut self) -> Result<()> {
        if self.working.is_some() {
            return Err("session already active".into());
        }
        self.working = Some(self.committed.clone());
        Ok(())
    }
    fn end(&mut self) {
        self.working = None;
    }

    // As nvapi.h documents it: a full path always gives the profile the driver would apply to that file (one listing
    // the path before one listing the bare name); a bare name that fits several profiles is ambiguous.
    fn find_profile_for_app(&mut self, app: &str) -> Result<Find> {
        let profiles = self.session()?;
        let full_path = base_name(app) != app;
        let hits: Vec<usize> = if full_path {
            let listing = |name: &str| profiles.iter().position(|p| p.apps.contains(name));
            listing(app).or_else(|| listing(base_name(app))).into_iter().collect()
        } else {
            (0..profiles.len()).filter(|&i| profiles[i].apps.iter().any(|a| base_name(a) == app)).collect()
        };
        Ok(match hits[..] {
            [] => Find::NotFound,
            [index] => Find::Found(self.profile_ref(index)?),
            _ => Find::Ambiguous,
        })
    }

    fn find_profile_by_name(&mut self, name: &str) -> Result<Option<ProfileRef>> {
        let index = self.session()?.iter().position(|p| p.name == name);
        index.map(|i| self.profile_ref(i)).transpose()
    }

    fn create_profile_for_app(&mut self, name: &str, exe: &str) -> Result<ProfileRef> {
        let profiles = self.session()?;
        profiles.push(Profile { name: name.into(), apps: [exe.to_string()].into(), ..Profile::default() });
        let last = profiles.len() - 1;
        self.profile_ref(last)
    }

    fn delete_profile(&mut self, profile: &ProfileRef) -> Result<()> {
        self.at(profile)?;
        self.session()?.remove(profile.handle - 1);
        Ok(())
    }

    fn knows_setting(&mut self, id: u32) -> Result<bool> {
        if self.fail_knows_on_id == Some(id) {
            return Err("injected GetSettingNameFromId failure".into());
        }
        Ok(!self.unknown.contains(&id))
    }

    fn get_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<SettingState> {
        let p = self.at(profile)?;
        let (origin, value) = match (p.user_values.get(&id), p.predefined_values.get(&id)) {
            (Some(v), _) => (Origin::User, *v),
            (None, Some(v)) => (Origin::Predefined, *v),
            (None, None) => (Origin::Absent, 0),
        };
        Ok(SettingState { origin, value, is_dword: !p.non_dword.contains(&id) })
    }

    fn set_dword(&mut self, profile: &ProfileRef, id: u32, value: u32) -> Result<()> {
        if self.fail_set_on_id == Some(id) {
            return Err("injected SetSetting failure".into());
        }
        self.at(profile)?.user_values.insert(id, value);
        Ok(())
    }

    fn delete_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<()> {
        self.at(profile)?.user_values.remove(&id);
        Ok(())
    }

    fn restore_default_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<()> {
        self.delete_setting(profile, id)
    }

    fn save(&mut self) -> Result<()> {
        let working = self.session()?.clone();
        self.saves += 1;
        if self.fail_saves > 0 {
            self.fail_saves -= 1;
            return Err("injected SaveSettings failure".into());
        }
        if self.fail_saves_from > 0 && self.saves >= self.fail_saves_from {
            return Err("injected SaveSettings failure".into());
        }
        if self.drop_writes_on_save {
            return Ok(());
        }
        self.committed = working;
        if let Some(id) = self.mangle_on_save.take() {
            for value in self.committed.iter_mut().filter_map(|p| p.user_values.get_mut(&id)) {
                *value += 1;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct MemoryJournal {
    pub content: Option<String>,
    pub retired: Vec<String>,
    /// Everything ever written, oldest first.
    pub writes: Vec<String>,
    pub fail_write: bool,
}

impl JournalStore for MemoryJournal {
    fn read(&mut self) -> Result<Option<String>> {
        Ok(self.content.clone())
    }
    fn write(&mut self, content: &str) -> Result<()> {
        if self.fail_write {
            return Err("injected journal write failure".into());
        }
        self.content = Some(content.into());
        self.writes.push(content.into());
        Ok(())
    }
    fn retire(&mut self) -> Result<()> {
        self.retired.extend(self.content.take());
        Ok(())
    }
}
