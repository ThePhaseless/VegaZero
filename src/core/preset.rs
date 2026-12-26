/// Executable the NVIDIA profile has to match.
pub const GAME_EXE: &str = "loneecho2.exe";
/// Name used only if the driver has no profile for the game yet.
pub const CREATED_PROFILE_NAME: &str = "Lone Echo II (VegaZero)";

/// NVIDIA driver setting IDs, as published in NVAPI's NvApiDriverSettings.h.
pub mod setting {
    pub const AUTO_LODBIASADJUST: u32 = 0x00638E8F;
    /// In 1/8 mip steps.
    pub const LODBIASADJUST: u32 = 0x00738E8F;
    pub const QUALITY_ENHANCEMENTS: u32 = 0x00CE2691;
    pub const AA_MODE_REPLAY: u32 = 0x10D48A85;
}
use setting::*;

/// Every format=1 backup records these four. A setting added to the preset later goes into `is_managed`, not here,
/// so backups written before it stay valid.
pub const ORIGINAL_SETTINGS: [u32; 4] = [AUTO_LODBIASADJUST, LODBIASADJUST, QUALITY_ENHANCEMENTS, AA_MODE_REPLAY];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresetEntry {
    pub id: u32,
    pub value: u32,
}

#[derive(Clone, Debug)]
pub struct Preset {
    pub key: String,
    pub display_name: String,
    pub entries: Vec<PresetEntry>,
}

/// LOD bias is stored in eighths of a mip level; VEGA Patch 1.2.0 used +0.5.
pub const VEGA_LOD: i32 = 4;
/// +/-3.0, the range NVIDIA Profile Inspector exposes.
const MAX_LOD: i32 = 24;

/// The four values VEGA Patch 1.2.0 wrote into the driver's "Lone Echo II" profile, with this LOD bias.
pub fn make_preset(lod_eighths: i32) -> Preset {
    let lod = format_lod_bias(lod_eighths);
    let vega = lod_eighths == VEGA_LOD;
    Preset {
        key: if vega { "vega-1.2".into() } else { format!("lod-{lod}") },
        display_name: if vega {
            "VEGA Patch 1.2.0 (LOD bias +0.500)".into()
        } else {
            format!("VEGA Patch 1.2.0 with LOD bias {lod}")
        },
        entries: vec![
            PresetEntry { id: AUTO_LODBIASADJUST, value: 0 }, // Off
            PresetEntry { id: LODBIASADJUST, value: lod_eighths as u32 },
            PresetEntry { id: QUALITY_ENHANCEMENTS, value: 0x14 }, // High performance
            PresetEntry { id: AA_MODE_REPLAY, value: 0x8 },        // AA_MODE_REPLAY_MODE_ALL
        ],
    }
}

/// Parses "+0.5", "1", "-0.125" ... into eighths, rounding to the nearest step.
pub fn parse_lod_bias(text: &str) -> Option<i32> {
    let eighths = (text.trim_matches(' ').parse::<f64>().ok()? * 8.0).round();
    // NaN and infinities fail this comparison too.
    (eighths.abs() <= f64::from(MAX_LOD)).then_some(eighths as i32)
}

pub fn format_lod_bias(eighths: i32) -> String {
    format!("{:+.3}", f64::from(eighths) / 8.0)
}

pub fn hex32(value: u32) -> String {
    format!("0x{value:08X}")
}

/// True for the settings VegaZero manages; backups naming anything else are rejected.
pub fn is_managed(id: u32) -> bool {
    ORIGINAL_SETTINGS.contains(&id)
}

pub fn setting_name(id: u32) -> String {
    match id {
        AUTO_LODBIASADJUST => "Texture filtering - Driver Controlled LOD Bias".into(),
        LODBIASADJUST => "Texture filtering - LOD Bias".into(),
        QUALITY_ENHANCEMENTS => "Texture filtering - Quality".into(),
        AA_MODE_REPLAY => "Antialiasing - Transparency Supersampling".into(),
        _ => format!("Setting {}", hex32(id)),
    }
}

pub fn describe_value(id: u32, value: u32) -> String {
    match (id, value) {
        (LODBIASADJUST, _) => return format_lod_bias(value as i32),
        (AUTO_LODBIASADJUST | AA_MODE_REPLAY, 0) => "Off",
        (AUTO_LODBIASADJUST, 1) => "On",
        (QUALITY_ENHANCEMENTS, 0xFFFF_FFF6) => "High quality",
        (QUALITY_ENHANCEMENTS, 0) => "Quality",
        (QUALITY_ENHANCEMENTS, 0xA) => "Performance",
        (QUALITY_ENHANCEMENTS, 0x14) => "High performance",
        (AA_MODE_REPLAY, 0x8) => "All (0x00000008)",
        _ => return hex32(value),
    }
    .into()
}
