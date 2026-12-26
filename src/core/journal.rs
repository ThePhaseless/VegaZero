use super::preset::{ORIGINAL_SETTINGS, hex32, is_managed};
use super::store::{Origin, Result};
use std::fmt::Write;

const FORMAT: &str = "1";

/// What a setting looked like before VegaZero first touched it, and what VegaZero last wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalEntry {
    pub id: u32,
    pub origin: Origin,
    pub previous: u32,
    pub applied: u32,
}

/// Backup written before the driver is modified, consumed by revert.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Journal {
    /// Set while an apply is in progress. A journal left pending by an interrupted apply is discarded if
    /// its values never reached the driver, and otherwise treated as applied.
    pub pending: bool,
    pub preset_key: String,
    pub profile_name: String,
    pub created_profile: bool,
    pub applied_at: String,
    pub driver_version: String,
    pub entries: Vec<JournalEntry>,
}

impl Journal {
    pub fn serialize(&self) -> String {
        let clean = |s: &str| s.replace(['\r', '\n'], " ");
        let mut out = String::from("# VegaZero backup of NVIDIA profile settings. Used by 'revert'; do not edit.\n");
        let _ = write!(
            out,
            "format={FORMAT}\nstate={}\npreset={}\nprofile={}\ncreated_profile={}\napplied_at={}\ndriver={}\n",
            if self.pending { "pending" } else { "applied" },
            clean(&self.preset_key),
            clean(&self.profile_name),
            u8::from(self.created_profile),
            clean(&self.applied_at),
            clean(&self.driver_version),
        );
        for e in &self.entries {
            let origin = match e.origin {
                Origin::Absent => "absent",
                Origin::Predefined => "predefined",
                Origin::User => "user",
            };
            let _ = writeln!(out, "setting={} {origin} {} {}", hex32(e.id), hex32(e.previous), hex32(e.applied));
        }
        out + "end\n"
    }

    pub fn parse(text: &str) -> Result<Journal> {
        let mut j = Journal::default();
        let (mut saw_format, mut saw_state, mut saw_end) = (false, false, false);
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if saw_end {
                return Err("data after end marker".into());
            }
            if line == "end" {
                saw_end = true;
                continue;
            }
            let (key, value) = line.split_once('=').ok_or_else(|| format!("malformed line: {line}"))?;
            match key {
                "format" if value == FORMAT => saw_format = true,
                "format" => return Err(format!("unsupported backup format {value}")),
                "state" => {
                    j.pending = match value {
                        "pending" => true,
                        "applied" => false,
                        _ => return Err("bad state value".into()),
                    };
                    saw_state = true;
                }
                "preset" => j.preset_key = value.into(),
                "profile" => j.profile_name = value.into(),
                "created_profile" => {
                    j.created_profile = match value {
                        "0" => false,
                        "1" => true,
                        _ => return Err("bad created_profile value".into()),
                    }
                }
                "applied_at" => j.applied_at = value.into(),
                "driver" => j.driver_version = value.into(),
                "setting" => {
                    let entry = parse_entry(value).ok_or_else(|| format!("malformed setting line: {value}"))?;
                    if !is_managed(entry.id) {
                        return Err(format!("setting {} is not one VegaZero manages", hex32(entry.id)));
                    }
                    if j.entries.iter().any(|e| e.id == entry.id) {
                        return Err(format!("duplicate setting {}", hex32(entry.id)));
                    }
                    j.entries.push(entry);
                }
                _ => return Err(format!("unknown key: {key}")),
            }
        }
        if !saw_format {
            return Err("missing format line".into());
        }
        if !saw_state {
            return Err("missing state line".into());
        }
        if !saw_end {
            return Err("missing end marker; the file is truncated".into());
        }
        if j.profile_name.is_empty() {
            return Err("missing profile name".into());
        }
        if !ORIGINAL_SETTINGS.iter().all(|id| j.entries.iter().any(|e| e.id == *id)) {
            return Err("not all settings are recorded".into());
        }
        Ok(j)
    }
}

fn parse_entry(value: &str) -> Option<JournalEntry> {
    let hex = |s: &str| {
        let digits = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
        // from_str_radix would also take a sign.
        if digits.len() > 8 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(digits, 16).ok()
    };
    let fields: Vec<&str> = value.split_ascii_whitespace().collect();
    let [id, origin, previous, applied] = fields[..] else { return None };
    let origin = match origin {
        "absent" => Origin::Absent,
        "predefined" => Origin::Predefined,
        "user" => Origin::User,
        _ => return None,
    };
    Some(JournalEntry { id: hex(id)?, origin, previous: hex(previous)?, applied: hex(applied)? })
}
