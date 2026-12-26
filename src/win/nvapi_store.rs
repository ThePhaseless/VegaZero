//! `DriverStore` backed by the NVIDIA driver through NVAPI's DRS functions. nvapi64.dll is loaded from System32 at
//! runtime, so nothing links against NVIDIA's libraries. The declarations below follow NVIDIA's nvapi.h and
//! nvapi_interface.h; tests/mock_nvapi is compiled against those headers and rejects other IDs and struct versions.

use crate::core::store::{DriverStore, Find, Origin, ProfileRef, Result, SettingState};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_sys::{s, w};

type Handle = *mut c_void;
type UnicodeString = [u16; 2048];
type ShortString = [u8; 64];
/// NVDRS_BINARY_SETTING, the largest member of the value unions, as 32-bit words. The first is the DWORD value.
type Value = [u32; 1025];

#[repr(C)]
struct Setting {
    version: u32,
    name: UnicodeString,
    id: u32,
    kind: u32,
    location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined: Value,
    current: Value,
}

#[repr(C)]
struct Profile {
    version: u32,
    name: UnicodeString,
    gpu_support: u32,
    is_predefined: u32,
    num_apps: u32,
    num_settings: u32,
}

/// NVDRS_APPLICATION_V4
#[repr(C)]
struct Application {
    version: u32,
    is_predefined: u32,
    app_name: UnicodeString,
    friendly_name: UnicodeString,
    launcher: UnicodeString,
    file_in_folder: UnicodeString,
    flags: u32,
    command_line: UnicodeString,
}

/// MAKE_NVAPI_VERSION
const fn version<T>(number: u32) -> u32 {
    size_of::<T>() as u32 | number << 16
}
const SETTING_VER: u32 = version::<Setting>(1);
const PROFILE_VER: u32 = version::<Profile>(1);
const APPLICATION_VER: u32 = version::<Application>(4);
// The values NVIDIA's own header gives.
const _: () = assert!(SETTING_VER == 0x13020 && PROFILE_VER == 0x11014 && APPLICATION_VER == 0x4500C);

const DWORD_TYPE: u32 = 0;
const CURRENT_PROFILE_LOCATION: u32 = 0;

const OK: i32 = 0;
const INVALID_USER_PRIVILEGE: i32 = -137;
const SETTING_NOT_FOUND: i32 = -160;
const PROFILE_NOT_FOUND: i32 = -163;
const PROFILE_NAME_IN_USE: i32 = -164;
const EXECUTABLE_NOT_FOUND: i32 = -166;
const ACCESS_DENIED: i32 = -175;
const EXECUTABLE_PATH_IS_AMBIGUOUS: i32 = -182;

type Query = unsafe extern "C" fn(u32) -> *const c_void;

macro_rules! nvapi {
    ($table:ident: $($field:ident = $id:literal $name:literal ($($arg:ty),*);)*) => {
        /// NVAPI functions with the IDs nvapi_interface.h gives them.
        struct $table { $($field: unsafe extern "C" fn($($arg),*) -> i32,)* }
        impl $table {
            unsafe fn load(query: Query) -> Result<Self> {
                Ok(Self { $($field: {
                    let function = unsafe { query($id) };
                    if function.is_null() {
                        return Err(format!("This NVIDIA driver does not provide {}.", $name));
                    }
                    unsafe { std::mem::transmute::<*const c_void, unsafe extern "C" fn($($arg),*) -> i32>(function) }
                },)* })
            }
        }
    };
}
// Looked up before NvAPI_Initialize; the other two tables only once it has succeeded.
nvapi! { StartApi:
    initialize = 0x0150e828 "NvAPI_Initialize" ();
    get_error_message = 0x6c2d048c "NvAPI_GetErrorMessage" (i32, *mut ShortString);
}
nvapi! { StopApi:
    unload = 0xd22bdd7e "NvAPI_Unload" ();
}
nvapi! { Api:
    get_driver_version = 0x2926aaad "NvAPI_SYS_GetDriverAndBranchVersion" (*mut u32, *mut ShortString);
    enum_gpus = 0xe5ac921f "NvAPI_EnumPhysicalGPUs" (*mut [Handle; 64], *mut u32);
    get_full_name = 0xceee8e9f "NvAPI_GPU_GetFullName" (Handle, *mut ShortString);
    create_session = 0x0694d52e "NvAPI_DRS_CreateSession" (*mut Handle);
    destroy_session = 0xdad9cff8 "NvAPI_DRS_DestroySession" (Handle);
    load_settings = 0x375dbd6b "NvAPI_DRS_LoadSettings" (Handle);
    save_settings = 0xfcbc7e14 "NvAPI_DRS_SaveSettings" (Handle);
    load_settings_from_file = 0xd3ede889 "NvAPI_DRS_LoadSettingsFromFile" (Handle, *const UnicodeString);
    save_settings_to_file = 0x2be25df8 "NvAPI_DRS_SaveSettingsToFile" (Handle, *const UnicodeString);
    create_profile = 0xcc176068 "NvAPI_DRS_CreateProfile" (Handle, *mut Profile, *mut Handle);
    delete_profile = 0x17093206 "NvAPI_DRS_DeleteProfile" (Handle, Handle);
    get_profile_info = 0x61cd6fd6 "NvAPI_DRS_GetProfileInfo" (Handle, Handle, *mut Profile);
    find_profile_by_name = 0x7e4a9a0b "NvAPI_DRS_FindProfileByName" (Handle, *const UnicodeString, *mut Handle);
    create_application = 0x4347a9de "NvAPI_DRS_CreateApplication" (Handle, Handle, *mut Application);
    find_application = 0xeee566b2 "NvAPI_DRS_FindApplicationByName"
        (Handle, *const UnicodeString, *mut Handle, *mut Application);
    get_setting = 0x73bf8338 "NvAPI_DRS_GetSetting" (Handle, Handle, u32, *mut Setting);
    set_setting = 0x577dd202 "NvAPI_DRS_SetSetting" (Handle, Handle, *mut Setting);
    delete_setting = 0xe4a26362 "NvAPI_DRS_DeleteProfileSetting" (Handle, Handle, u32);
    restore_default_setting = 0x53f0381e "NvAPI_DRS_RestoreProfileDefaultSetting" (Handle, Handle, u32);
}
/// NvAPI_DRS_GetSettingNameFromId. Looked up only when Apply needs it, so its absence cannot block Revert.
const GET_SETTING_NAME: u32 = 0xd61cbe6e;
type GetSettingName = unsafe extern "C" fn(u32, *mut UnicodeString) -> i32;

/// All NVAPI structs are plain data for which zero is the documented starting state.
fn zeroed<T>() -> Box<T> {
    unsafe { Box::<T>::new_zeroed().assume_init() }
}

fn to_nv(text: &str) -> Result<Box<UnicodeString>> {
    let mut out: Box<UnicodeString> = zeroed();
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() >= out.len() {
        return Err(format!("name too long for NVAPI: {text}"));
    }
    out[..units.len()].copy_from_slice(&units);
    Ok(out)
}

fn path_to_nv(path: &Path) -> Result<Box<UnicodeString>> {
    to_nv(path.to_str().ok_or_else(|| format!("{} is not valid Unicode", path.display()))?)
}

fn from_nv(text: &UnicodeString) -> String {
    let len = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..len])
}

fn from_short(text: &ShortString) -> String {
    let len = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf8_lossy(&text[..len]).into()
}

#[derive(Default)]
pub struct DriverInfo {
    /// E.g. "581.42".
    pub version: String,
    /// E.g. "r580_00".
    pub branch: String,
    pub gpus: Vec<String>,
}

struct Library {
    module: HMODULE,
    /// Set once NvAPI_Initialize has succeeded.
    stop: Option<StopApi>,
}
impl Drop for Library {
    fn drop(&mut self) {
        if let Some(stop) = &self.stop {
            unsafe { (stop.unload)() };
        }
        unsafe { FreeLibrary(self.module) };
    }
}

impl StartApi {
    fn check(&self, status: i32, what: &str) -> Result<()> {
        if status == OK {
            return Ok(());
        }
        let mut text: ShortString = [0; 64];
        let known = unsafe { (self.get_error_message)(status, &mut text) } == OK;
        let text = if known { from_short(&text) } else { "unknown error".into() };
        let hint = if matches!(status, INVALID_USER_PRIVILEGE | ACCESS_DENIED) {
            "; run VegaZero as administrator"
        } else {
            ""
        };
        Err(format!("{what} failed: {text} ({status}){hint}"))
    }
}

pub struct NvApiStore {
    _library: Library,
    query: Query,
    start: StartApi,
    api: Api,
    session: Handle,
}

impl NvApiStore {
    pub fn open() -> Result<Self> {
        // System32 only: never pick up an nvapi64.dll planted next to the executable.
        let module = unsafe { LoadLibraryExW(w!("nvapi64.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(
                "NVIDIA driver not found (nvapi64.dll could not be loaded). VegaZero needs an NVIDIA GPU.".into()
            );
        }
        let mut library = Library { module, stop: None };
        let query = unsafe { GetProcAddress(module, s!("nvapi_QueryInterface")) }
            .ok_or("nvapi64.dll does not export nvapi_QueryInterface.")?;
        let query = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(query) };
        let start = unsafe { StartApi::load(query)? };
        start.check(unsafe { (start.initialize)() }, "NvAPI_Initialize")?;
        library.stop = Some(unsafe { StopApi::load(query)? });
        let api = unsafe { Api::load(query)? };
        Ok(NvApiStore { _library: library, query, start, api, session: null_mut() })
    }

    fn check(&self, status: i32, what: &str) -> Result<()> {
        self.start.check(status, what)
    }

    fn profile_ref(&self, profile: Handle) -> Result<ProfileRef> {
        let mut info: Box<Profile> = zeroed();
        info.version = PROFILE_VER;
        let status = unsafe { (self.api.get_profile_info)(self.session()?, profile, &mut *info) };
        self.check(status, "NvAPI_DRS_GetProfileInfo")?;
        Ok(ProfileRef {
            handle: profile as usize,
            name: from_nv(&info.name),
            predefined: info.is_predefined != 0,
            num_apps: info.num_apps,
            num_settings: info.num_settings,
        })
    }

    fn session(&self) -> Result<Handle> {
        if self.session.is_null() { Err("no NVAPI session".into()) } else { Ok(self.session) }
    }

    fn create_session(&mut self) -> Result<()> {
        if !self.session.is_null() {
            return Err("NVAPI session already open".into());
        }
        let status = unsafe { (self.api.create_session)(&mut self.session) };
        self.check(status, "NvAPI_DRS_CreateSession")
    }

    pub fn driver_info(&self) -> DriverInfo {
        let mut info = DriverInfo::default();
        let (mut version, mut text) = (0, [0; 64]);
        if unsafe { (self.api.get_driver_version)(&mut version, &mut text) } == OK {
            info.version = format!("{}.{:02}", version / 100, version % 100);
            info.branch = from_short(&text);
        }
        let (mut gpus, mut count) = ([null_mut(); 64], 0);
        if unsafe { (self.api.enum_gpus)(&mut gpus, &mut count) } == OK {
            for gpu in gpus.iter().take(count as usize) {
                if unsafe { (self.api.get_full_name)(*gpu, &mut text) } == OK {
                    info.gpus.push(from_short(&text));
                }
            }
        }
        info
    }

    /// Copies the whole driver settings database to `path`, in NVIDIA's own format.
    pub fn export_all(&mut self, path: &Path) -> Result<()> {
        let file = path_to_nv(path)?;
        self.begin()?;
        let status = unsafe { (self.api.save_settings_to_file)(self.session()?, &*file) };
        self.end();
        self.check(status, "NvAPI_DRS_SaveSettingsToFile")
    }

    /// Replaces the whole driver settings database with the contents of `path`.
    pub fn import_all(&mut self, path: &Path) -> Result<()> {
        let file = path_to_nv(path)?;
        self.create_session()?;
        let status = unsafe { (self.api.load_settings_from_file)(self.session()?, &*file) };
        let done = self.check(status, "NvAPI_DRS_LoadSettingsFromFile").and_then(|()| self.save());
        self.end();
        done
    }
}

impl Drop for NvApiStore {
    fn drop(&mut self) {
        self.end();
    }
}

impl DriverStore for NvApiStore {
    fn begin(&mut self) -> Result<()> {
        self.create_session()?;
        let status = unsafe { (self.api.load_settings)(self.session()?) };
        self.check(status, "NvAPI_DRS_LoadSettings").inspect_err(|_| self.end())
    }

    fn end(&mut self) {
        if !self.session.is_null() {
            unsafe { (self.api.destroy_session)(self.session) };
            self.session = null_mut();
        }
    }

    fn find_profile_for_app(&mut self, app: &str) -> Result<Find> {
        let name = to_nv(app)?;
        let mut application: Box<Application> = zeroed();
        application.version = APPLICATION_VER;
        let mut profile = null_mut();
        let status = unsafe { (self.api.find_application)(self.session()?, &*name, &mut profile, &mut *application) };
        match status {
            EXECUTABLE_NOT_FOUND | PROFILE_NOT_FOUND => Ok(Find::NotFound),
            EXECUTABLE_PATH_IS_AMBIGUOUS => Ok(Find::Ambiguous),
            _ => {
                self.check(status, "NvAPI_DRS_FindApplicationByName")?;
                self.profile_ref(profile).map(Find::Found)
            }
        }
    }

    fn find_profile_by_name(&mut self, name: &str) -> Result<Option<ProfileRef>> {
        let mut profile = null_mut();
        let status = unsafe { (self.api.find_profile_by_name)(self.session()?, &*to_nv(name)?, &mut profile) };
        if status == PROFILE_NOT_FOUND {
            return Ok(None);
        }
        self.check(status, "NvAPI_DRS_FindProfileByName")?;
        self.profile_ref(profile).map(Some)
    }

    fn create_profile_for_app(&mut self, name: &str, exe: &str) -> Result<ProfileRef> {
        let mut info: Box<Profile> = zeroed();
        info.version = PROFILE_VER;
        info.name = *to_nv(name)?;
        let mut profile = null_mut();
        let mut status = unsafe { (self.api.create_profile)(self.session()?, &mut *info, &mut profile) };
        if status == PROFILE_NAME_IN_USE {
            // Left over from an earlier run; reuse it.
            status = unsafe { (self.api.find_profile_by_name)(self.session()?, &info.name, &mut profile) };
        }
        self.check(status, "NvAPI_DRS_CreateProfile")?;

        // Only the version and name, as NVIDIA Profile Inspector does when it adds an application.
        let mut application: Box<Application> = zeroed();
        application.version = APPLICATION_VER;
        application.app_name = *to_nv(exe)?;
        let status = unsafe { (self.api.create_application)(self.session()?, profile, &mut *application) };
        self.check(status, "NvAPI_DRS_CreateApplication")?;
        self.profile_ref(profile)
    }

    fn delete_profile(&mut self, profile: &ProfileRef) -> Result<()> {
        let status = unsafe { (self.api.delete_profile)(self.session()?, profile.handle as Handle) };
        self.check(status, "NvAPI_DRS_DeleteProfile")
    }

    fn knows_setting(&mut self, id: u32) -> Result<bool> {
        let function = unsafe { (self.query)(GET_SETTING_NAME) };
        if function.is_null() {
            return Err("This NVIDIA driver does not provide NvAPI_DRS_GetSettingNameFromId.".into());
        }
        let get_setting_name = unsafe { std::mem::transmute::<*const c_void, GetSettingName>(function) };
        let status = unsafe { get_setting_name(id, &mut *zeroed()) };
        if status == SETTING_NOT_FOUND {
            return Ok(false);
        }
        self.check(status, "NvAPI_DRS_GetSettingNameFromId")?;
        Ok(true)
    }

    fn get_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<SettingState> {
        let mut setting: Box<Setting> = zeroed();
        setting.version = SETTING_VER;
        let status = unsafe { (self.api.get_setting)(self.session()?, profile.handle as Handle, id, &mut *setting) };
        if status == SETTING_NOT_FOUND {
            return Ok(SettingState { origin: Origin::Absent, value: 0, is_dword: true });
        }
        self.check(status, "NvAPI_DRS_GetSetting")?;
        let is_dword = setting.kind == DWORD_TYPE;
        Ok(SettingState {
            origin: if setting.location != CURRENT_PROFILE_LOCATION {
                Origin::Absent // inherited from the global or base profile
            } else if setting.is_current_predefined != 0 {
                Origin::Predefined
            } else {
                Origin::User
            },
            value: if is_dword { setting.current[0] } else { 0 },
            is_dword,
        })
    }

    fn set_dword(&mut self, profile: &ProfileRef, id: u32, value: u32) -> Result<()> {
        let mut setting: Box<Setting> = zeroed();
        setting.version = SETTING_VER;
        setting.id = id;
        setting.kind = DWORD_TYPE;
        setting.current[0] = value;
        let status = unsafe { (self.api.set_setting)(self.session()?, profile.handle as Handle, &mut *setting) };
        self.check(status, "NvAPI_DRS_SetSetting")
    }

    fn delete_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<()> {
        match unsafe { (self.api.delete_setting)(self.session()?, profile.handle as Handle, id) } {
            SETTING_NOT_FOUND => Ok(()),
            status => self.check(status, "NvAPI_DRS_DeleteProfileSetting"),
        }
    }

    fn restore_default_setting(&mut self, profile: &ProfileRef, id: u32) -> Result<()> {
        match unsafe { (self.api.restore_default_setting)(self.session()?, profile.handle as Handle, id) } {
            // NVIDIA no longer predefines this setting for the profile; just drop ours.
            SETTING_NOT_FOUND => self.delete_setting(profile, id),
            status => self.check(status, "NvAPI_DRS_RestoreProfileDefaultSetting"),
        }
    }

    fn save(&mut self) -> Result<()> {
        self.check(unsafe { (self.api.save_settings)(self.session()?) }, "NvAPI_DRS_SaveSettings")
    }
}
