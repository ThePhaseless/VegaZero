/// Every failure is a sentence for the user.
pub type Result<T> = std::result::Result<T, String>;

/// Where a setting's value on a profile comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Not on the profile; the driver uses the global/base value.
    Absent,
    /// NVIDIA's own value for this profile.
    Predefined,
    /// Set by the user (or a tool) on this profile.
    User,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingState {
    pub origin: Origin,
    /// Effective value; 0 when unknown.
    pub value: u32,
    pub is_dword: bool,
}

#[derive(Clone, Debug)]
pub struct ProfileRef {
    pub handle: usize,
    pub name: String,
    pub predefined: bool,
    /// Applications attached to the profile.
    pub num_apps: u32,
    /// Settings stored on the profile.
    pub num_settings: u32,
}

#[derive(Clone, Debug)]
pub enum Find {
    Found(ProfileRef),
    NotFound,
    Ambiguous,
}

/// Driver settings database (NVIDIA DRS).
/// Changes only reach the driver through `save`; `end` discards an unsaved session.
pub trait DriverStore {
    fn begin(&mut self) -> Result<()>;
    fn end(&mut self);

    /// `app` is an executable name or a fully qualified path.
    fn find_profile_for_app(&mut self, app: &str) -> Result<Find>;
    fn find_profile_by_name(&mut self, name: &str) -> Result<Option<ProfileRef>>;
    fn create_profile_for_app(&mut self, name: &str, exe: &str) -> Result<ProfileRef>;
    fn delete_profile(&mut self, profile: &ProfileRef) -> Result<()>;

    /// False only when the driver clearly has no setting with this ID; an error when it gives no clear answer.
    fn knows_setting(&mut self, id: u32) -> Result<bool>;
    fn get_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<SettingState>;
    fn set_dword(&mut self, profile: &ProfileRef, id: u32, value: u32) -> Result<()>;
    /// Removes the profile's own value so the global/base value applies again.
    fn delete_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<()>;
    /// Puts NVIDIA's predefined value for this profile back.
    fn restore_default_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<()>;

    fn save(&mut self) -> Result<()>;
}

/// Persistent storage for the backup journal. `write` must replace the content atomically.
pub trait JournalStore {
    fn read(&mut self) -> Result<Option<String>>;
    fn write(&mut self, content: &str) -> Result<()>;
    /// Called after a successful revert; implementations may archive instead of deleting.
    fn retire(&mut self) -> Result<()>;
}
