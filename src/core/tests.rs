use super::engine::*;
use super::fake_store::{FakeStore, MemoryJournal, Profile};
use super::journal::{Journal, JournalEntry};
use super::preset::{setting::*, *};
use super::store::{Find, Origin};
use std::cell::RefCell;
use std::collections::BTreeMap;

const LOD: u32 = LODBIASADJUST;
const QUALITY: u32 = QUALITY_ENHANCEMENTS;
const REPLAY: u32 = AA_MODE_REPLAY;
const AUTO: u32 = AUTO_LODBIASADJUST;
/// A setting VegaZero does not manage.
const OTHER: u32 = 0x10835002;
const T: &str = "2026-10-04T20:00:00Z";
/// No known game path.
const BARE: &[String] = &[];

fn game_profile() -> Profile {
    Profile { predefined: true, ..profile("Lone Echo II", GAME_EXE, &[]) }
}

fn profile(name: &str, app: &str, user: &[(u32, u32)]) -> Profile {
    Profile {
        name: name.into(),
        apps: [app.to_string()].into(),
        user_values: user.iter().copied().collect(),
        ..Profile::default()
    }
}

/// `profiles` after one of another game.
fn store_with(profiles: impl IntoIterator<Item = Profile>) -> FakeStore {
    let other = Profile { predefined: true, ..profile("Some Other Game", "other.exe", &[(LOD, 0xFFFF_FFE8)]) };
    let mut store = FakeStore::default();
    store.committed = [other].into_iter().chain(profiles).collect();
    store
}

fn apply_lod(s: &mut FakeStore, j: &mut MemoryJournal, paths: &[String], lod: i32) -> Outcome {
    let ctx = ApplyContext { timestamp: T.into(), driver_version: "581.42".into() };
    apply(s, j, paths, &make_preset(lod), &ctx, &|_, m| println!("{m}"))
}
fn apply_vega(s: &mut FakeStore, j: &mut MemoryJournal) -> Outcome {
    apply_lod(s, j, BARE, VEGA_LOD)
}
fn revert_with(s: &mut FakeStore, j: &mut MemoryJournal) -> Outcome {
    revert(s, j, BARE, &|_, m| println!("{m}"))
}
fn journal_of(j: &MemoryJournal) -> Journal {
    Journal::parse(j.content.as_ref().unwrap()).unwrap()
}
fn entry(j: &Journal, id: u32) -> JournalEntry {
    *j.entries.iter().find(|e| e.id == id).unwrap()
}
fn make_pending(j: &mut MemoryJournal) {
    j.content = Some(Journal { pending: true, ..journal_of(j) }.serialize());
}

#[test]
fn vega_preset_matches_vega_patch_1_2_0() {
    let p = make_preset(VEGA_LOD);
    assert_eq!(p.key, "vega-1.2");
    let values: Vec<_> = p.entries.iter().map(|e| (e.id, e.value)).collect();
    assert_eq!(values, [(0x00638E8F, 0), (0x00738E8F, 4), (0x00CE2691, 0x14), (0x10D48A85, 8)]);
    assert_eq!(make_preset(-8).entries[1].value, 0xFFFF_FFF8);
    assert_eq!(make_preset(8).key, "lod-+1.000");
}

#[test]
fn lod_bias_parsing() {
    let good = [("+0.5", 4), ("0.5", 4), ("1", 8), (" -3 ", -24), ("3.0", 24), ("0.06", 0), ("0.07", 1)];
    for (text, eighths) in good {
        assert_eq!(parse_lod_bias(text), Some(eighths), "{text}");
    }
    for text in ["3.1", "-3.2", "", "abc", "1x", "+-1", "nan", "inf"] {
        assert_eq!(parse_lod_bias(text), None, "{text}");
    }
    assert_eq!(format_lod_bias(4), "+0.500");
    assert_eq!(format_lod_bias(-24), "-3.000");
    assert_eq!(format_lod_bias(0), "+0.000");
}

#[test]
fn value_descriptions() {
    assert_eq!(describe_value(LOD, 4), "+0.500");
    assert_eq!(describe_value(LOD, 0xFFFF_FFE8), "-3.000");
    assert_eq!(describe_value(QUALITY, 0x14), "High performance");
    assert_eq!(describe_value(QUALITY, 0xFFFF_FFF6), "High quality");
    assert_eq!(describe_value(AUTO, 0), "Off");
    assert_eq!(describe_value(REPLAY, 0x8), "All (0x00000008)");
    assert_eq!(describe_value(REPLAY, 0x23), "0x00000023");
}

/// Backups written by the C++ builds of VegaZero.
const FIXTURES: [&str; 4] = [
    include_str!("../../tests/fixtures/applied.txt"),
    include_str!("../../tests/fixtures/applied-lod-2.txt"),
    include_str!("../../tests/fixtures/created-profile.txt"),
    include_str!("../../tests/fixtures/pending.txt"),
];

#[test]
fn backups_of_the_cpp_builds_round_trip() {
    for text in FIXTURES {
        let lf = text.replace("\r\n", "\n"); // git can check the files out with CRLF on Windows
        assert_eq!(Journal::parse(&lf).unwrap().serialize(), lf);
        assert!(Journal::parse(&lf.replace('\n', "\r\n")).is_ok());
    }
}

#[test]
fn backups_of_the_cpp_builds_revert() {
    let mut original = game_profile();
    original.predefined_values.insert(QUALITY, 0);
    original.user_values.insert(LOD, 0xFFFF_FFF8);
    for (text, lod) in [(FIXTURES[0], 4), (FIXTURES[1], 16), (FIXTURES[3], 4)] {
        let mut applied = original.clone();
        applied.user_values = [(AUTO, 0), (LOD, lod), (QUALITY, 0x14), (REPLAY, 8)].into();
        let mut s = store_with([applied]);
        let mut j = MemoryJournal { content: Some(text.into()), ..Default::default() };
        assert!(revert_with(&mut s, &mut j).changed);
        assert_eq!(s.committed[1], original);
    }
    let ours = profile(CREATED_PROFILE_NAME, GAME_EXE, &[(AUTO, 0), (LOD, 4), (QUALITY, 0x14), (REPLAY, 8)]);
    let mut s = store_with([ours]);
    let mut j = MemoryJournal { content: Some(FIXTURES[2].into()), ..Default::default() };
    assert!(revert_with(&mut s, &mut j).changed);
    assert_eq!(s.committed.len(), 1);
}

#[test]
fn journal_rejects_damaged_files() {
    // The three other settings, so that each case below fails only for the reason it names.
    let rest = "setting=0x00638E8F absent 0x0 0x0\nsetting=0x00CE2691 absent 0x0 0x14\n\
                setting=0x10D48A85 absent 0x0 0x8\n";
    let head = format!("format=1\nstate=applied\nprofile=Lone Echo II\n{rest}");
    let lod = "setting=0x00738E8F user 0x0 0x4\n";
    let body = format!("profile=Lone Echo II\n{rest}{lod}end\n");
    assert!(Journal::parse(&format!("{head}{lod}end\n")).is_ok());
    for (text, why) in [
        (String::new(), "missing format"),
        (format!("{head}end\n"), "not all settings"),
        (format!("format=1\nstate=applied\n{rest}{lod}end\n"), "missing profile name"),
        (format!("{head}{lod}"), "truncated"),
        (format!("format=2\nstate=applied\n{body}"), "unsupported backup format"),
        (format!("format=1\n{body}"), "missing state"),
        (format!("format=1\nstate=done\n{body}"), "bad state"),
        (format!("{head}setting=0x00738E8F user 0x0\nend\n"), "malformed setting"),
        (format!("{head}setting=0x00738E8F mine 0x0 0x4\nend\n"), "malformed setting"),
        (format!("{head}setting=7573135 user 0x0 0x4\nend\n"), "malformed setting"),
        (format!("{head}setting=0x+0738E8F user 0x0 0x4\nend\n"), "malformed setting"),
        (format!("{head}{lod}setting=0x00000001 user 0x0 0x4\nend\n"), "not one VegaZero manages"),
        (format!("{head}{lod}{lod}end\n"), "duplicate setting"),
        (format!("{head}{lod}bogus=1\nend\n"), "unknown key"),
        (format!("{head}{lod}end\nformat=1\n"), "data after end"),
    ] {
        let error = Journal::parse(&text).unwrap_err();
        assert!(error.contains(why), "{error} / {why}");
    }
}

#[test]
fn apply_then_revert_on_nvidia_profile_without_these_settings() {
    let mut s = store_with([game_profile()]);
    let before = s.committed.clone();
    let mut j = MemoryJournal::default();
    let out = apply_vega(&mut s, &mut j);
    assert!(out.ok && out.changed);
    let expected = BTreeMap::from([(AUTO, 0), (LOD, 4), (QUALITY, 0x14), (REPLAY, 8)]);
    assert_eq!(s.profile("Lone Echo II").user_values, expected);
    assert!(j.content.is_some());

    let out = revert_with(&mut s, &mut j);
    assert!(out.ok && out.changed);
    assert_eq!(s.committed, before);
    assert!(j.content.is_none() && j.retired.len() == 1);
}

#[test]
fn revert_restores_predefined_and_user_values_exactly() {
    let mut p = game_profile();
    p.predefined_values = [(QUALITY, 0), (REPLAY, 0x23)].into();
    p.user_values = [(REPLAY, 2), (LOD, 0xFFFF_FFF8)].into();
    let mut s = store_with([p]);
    let before = s.committed.clone();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    let recorded = journal_of(&j);
    assert_eq!(entry(&recorded, QUALITY).origin, Origin::Predefined);
    assert_eq!((entry(&recorded, REPLAY).origin, entry(&recorded, REPLAY).previous), (Origin::User, 2));
    assert_eq!(entry(&recorded, AUTO).origin, Origin::Absent);
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, before);
}

#[test]
fn reapply_keeps_the_first_backup() {
    let mut s = store_with([game_profile()]);
    let before = s.committed.clone();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    let first = j.content.clone();
    let again = apply_vega(&mut s, &mut j);
    assert!(again.ok && !again.changed);
    assert_eq!(j.content, first);

    // A different LOD bias on top must still revert to the original state.
    assert!(apply_lod(&mut s, &mut j, BARE, 16).ok);
    assert_eq!(s.profile("Lone Echo II").user_values[&LOD], 16);
    assert_eq!(entry(&journal_of(&j), LOD).origin, Origin::Absent);
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, before);
}

#[test]
fn already_applied_records_the_values_now_on_the_profile() {
    let mut s = store_with([game_profile()]);
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.committed[1].user_values.insert(LOD, 8); // set in Profile Inspector
    let out = apply_lod(&mut s, &mut j, BARE, 8);
    assert!(out.ok && !out.changed);
    let recorded = journal_of(&j);
    assert_eq!((entry(&recorded, LOD).applied, recorded.preset_key.as_str()), (8, "lod-+1.000"));
    assert_eq!(entry(&recorded, LOD).origin, Origin::Absent);
}

#[test]
fn missing_profile_is_created_and_removed_again() {
    let mut s = store_with([]);
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    let created = s.profile(CREATED_PROFILE_NAME);
    assert!(created.apps.contains(GAME_EXE) && created.user_values[&LOD] == 4);
    assert!(journal_of(&j).created_profile);
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed.len(), 1);
}

#[test]
fn created_profile_is_not_deleted_if_nvidia_now_ships_one() {
    let mut s = FakeStore::default();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    // A driver update replaces our profile with an NVIDIA one carrying our values.
    let mut nv = game_profile();
    nv.user_values = s.committed[0].user_values.clone();
    nv.predefined_values.insert(QUALITY, 0);
    s.committed = vec![nv];
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed.len(), 1);
    assert!(s.committed[0].user_values.is_empty());
    assert_eq!(s.committed[0].predefined_values[&QUALITY], 0);
}

#[test]
fn a_users_own_profile_that_replaced_the_created_one_is_left_alone() {
    let mut s = FakeStore::default();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.committed = vec![profile("Mine", GAME_EXE, &[(LOD, 4)])];
    let before = s.committed.clone();
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, before);
}

#[test]
fn failed_verification_rolls_back() {
    let mut s = store_with([game_profile()]);
    let before = s.committed.clone();
    s.drop_writes_on_save = true;
    let mut j = MemoryJournal::default();
    assert!(!apply_vega(&mut s, &mut j).ok);
    assert_eq!(s.committed, before);
    assert!(j.content.is_none()); // nothing changed, rollback verified, backup retired
}

#[test]
fn failed_save_changes_nothing_and_needs_no_rollback() {
    let mut s = store_with([game_profile()]);
    let before = s.committed.clone();
    s.fail_saves = 2; // a second save would fail too, but none is needed
    let mut j = MemoryJournal::default();
    let out = apply_vega(&mut s, &mut j);
    assert!(!out.ok && out.summary.contains("Nothing was changed"));
    assert_eq!(s.saves, 1);
    assert_eq!(s.committed, before);
    assert!(j.content.is_none());
}

#[test]
fn failed_restore_keeps_the_backup() {
    // The user already had three of the values, so no value left on the profile proves that the save arrived.
    let mut user = game_profile();
    user.user_values = BTreeMap::from([(AUTO, 0), (LOD, 0xFFFF_FFF8), (QUALITY, 0x14), (REPLAY, 8)]);
    let mut s = store_with([user]);
    let before = s.committed[1].clone();
    s.mangle_on_save = Some(LOD); // the save goes through but verification fails...
    s.fail_saves_from = 2; // ...and the rollback cannot save
    let mut j = MemoryJournal::default();
    assert!(!apply_vega(&mut s, &mut j).ok);

    // Once the driver behaves again, Revert uses the kept backup.
    s.fail_saves_from = 0;
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed[1], before);
    assert!(j.content.is_none());
}

#[test]
fn failed_reapply_keeps_the_earlier_preset() {
    let mut s = store_with([game_profile()]);
    let before = s.committed[1].clone();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    let first = j.content.clone();

    s.fail_saves = 1;
    assert!(!apply_lod(&mut s, &mut j, BARE, 16).ok);
    assert_eq!(s.profile("Lone Echo II").user_values[&LOD], 4); // still the first preset
    assert_eq!(j.content, first);

    s.mangle_on_save = Some(LOD); // this save goes through mangled, so the rollback has to restore +0.5
    assert!(!apply_lod(&mut s, &mut j, BARE, 16).ok);
    assert_eq!(s.profile("Lone Echo II").user_values[&LOD], 4);
    assert_eq!(j.content, first);

    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed[1], before);
}

/// As if the process was killed between writing the backup and saving.
fn unsaved_apply() -> (FakeStore, MemoryJournal) {
    // The user already had three of the values, so those cannot show whether the apply reached the driver.
    let user_values = BTreeMap::from([(AUTO, 0), (LOD, 0xFFFF_FFFF), (QUALITY, 0x14), (REPLAY, 8)]);
    let mut s = store_with([Profile { user_values, ..game_profile() }]);
    let before = s.committed.clone();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    j.content = Some(j.writes[0].replace(T, "2026-01-01T00:00:00Z"));
    s.committed = before;
    (s, j)
}

#[test]
fn interrupted_apply_that_changed_nothing_is_discarded() {
    let (mut s, mut j) = unsaved_apply();
    assert!(apply_vega(&mut s, &mut j).ok);
    assert_eq!(j.retired.len(), 1);
    let fresh = journal_of(&j);
    assert!(!fresh.pending && fresh.applied_at == T);
}

#[test]
fn a_user_edit_after_an_unsaved_apply_is_the_original_value() {
    let edited = BTreeMap::from([(LOD, 0xFFFF_FFF8)]);
    let (mut s, mut j) = unsaved_apply();
    s.committed[1].user_values = edited.clone();
    assert!(apply_vega(&mut s, &mut j).ok);
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed[1].user_values, edited);

    // Revert alone must not touch it either.
    let (mut s, mut j) = unsaved_apply();
    s.committed[1].user_values = edited.clone();
    let out = revert_with(&mut s, &mut j);
    assert!(out.ok && !out.changed);
    assert_eq!(s.committed[1].user_values, edited);
    assert!(j.content.is_none());
}

#[test]
fn interrupted_apply_that_reached_the_driver_is_kept() {
    for edited in [false, true] {
        let mut s = store_with([game_profile()]);
        let before = s.committed.clone();
        let mut j = MemoryJournal::default();
        assert!(apply_vega(&mut s, &mut j).ok);
        make_pending(&mut j); // killed after saving, before marking the backup complete
        if edited {
            s.committed[1].user_values.insert(LOD, 24); // the user changed one value since
        }
        let again = apply_vega(&mut s, &mut j);
        assert!(again.ok && again.changed == edited);
        assert!(!journal_of(&j).pending && j.retired.is_empty());
        assert!(revert_with(&mut s, &mut j).ok);
        assert_eq!(s.committed, before);
    }
}

#[test]
fn interrupted_apply_is_kept_when_nvidia_replaced_the_created_profile() {
    let mut s = FakeStore::default();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    make_pending(&mut j);
    s.committed = vec![Profile { user_values: s.committed[0].user_values.clone(), ..game_profile() }];
    assert!(!apply_vega(&mut s, &mut j).ok);
    assert!(j.content.is_some());
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, [game_profile()]);
    assert!(j.content.is_none());
}

const PATH: &str = "D:/Games/LoneEcho2/bin/win10/loneecho2.exe";

#[test]
fn full_path_profile_wins_over_the_bare_name() {
    let mut s = store_with([game_profile(), profile("My Lone Echo", PATH, &[])]);
    let before = s.committed.clone();
    let mut j = MemoryJournal::default();
    assert!(apply_lod(&mut s, &mut j, &[PATH.into()], 4).ok);
    assert_eq!(s.profile("My Lone Echo").user_values[&LOD], 4);
    assert!(s.profile("Lone Echo II").user_values.is_empty());
    // Revert finds the profile by name, so it does not need the path.
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, before);
    assert!(j.content.is_none());
}

#[test]
fn full_path_of_an_unlisted_copy_uses_the_bare_name_profile() {
    let mut s = store_with([game_profile()]);
    let mut j = MemoryJournal::default();
    assert!(apply_lod(&mut s, &mut j, &[PATH.into()], 4).ok);
    assert_eq!(s.profile("Lone Echo II").user_values[&LOD], 4);
}

#[test]
fn created_profile_with_other_settings_is_kept() {
    for swapped in [false, true] {
        let mut s = FakeStore::default();
        let mut j = MemoryJournal::default();
        assert!(apply_vega(&mut s, &mut j).ok);
        if swapped {
            s.committed[0].user_values.remove(&QUALITY); // still four settings
        }
        s.committed[0].user_values.insert(OTHER, 1);
        assert!(revert_with(&mut s, &mut j).ok);
        assert_eq!(s.profile(CREATED_PROFILE_NAME).user_values, BTreeMap::from([(OTHER, 1)]));
    }
}

#[test]
fn created_profile_with_another_program_is_kept() {
    let mut s = FakeStore::default();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.committed[0].apps.insert("other.exe".into());
    assert!(revert_with(&mut s, &mut j).ok);
    assert!(s.profile(CREATED_PROFILE_NAME).user_values.is_empty());
}

#[test]
fn revert_removes_the_created_profile_and_not_the_one_the_game_uses_now() {
    let mut s = FakeStore::default();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.committed[0].apps.clear();
    let mine = profile("Mine", GAME_EXE, &[(LOD, 4), (QUALITY, 0xFFFF_FFF6)]);
    s.committed.push(mine.clone());
    assert!(!apply_lod(&mut s, &mut j, BARE, 16).ok); // the backup covers one profile only
    assert_eq!(s.committed[1], mine);
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, [mine]);
    assert!(j.content.is_none());
}

#[test]
fn revert_leaves_other_values_on_the_profile_that_replaced_the_created_one() {
    let mut s = FakeStore::default();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    let mut nv = Profile { user_values: s.committed[0].user_values.clone(), ..game_profile() };
    nv.user_values.insert(LOD, 0xFFFF_FFF8); // the user's own
    s.committed = vec![nv];
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed[0].user_values, BTreeMap::from([(LOD, 0xFFFF_FFF8)]));
}

#[test]
fn deleted_created_profile_can_be_created_again() {
    let mut s = FakeStore::default();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.committed.clear(); // e.g. a clean driver installation
    assert!(apply_vega(&mut s, &mut j).ok);
    assert_eq!(s.committed.len(), 1);
    assert!(revert_with(&mut s, &mut j).ok);
    assert!(s.committed.is_empty());
}

#[test]
fn backup_of_a_deleted_profile_is_kept() {
    let mut s = store_with([game_profile()]);
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.committed.pop();
    assert!(!revert_with(&mut s, &mut j).ok);
    assert!(!apply_vega(&mut s, &mut j).ok);
    assert!(j.content.is_some());
    assert_eq!(s.committed.len(), 1);
}

#[test]
fn backup_is_tied_to_its_profile() {
    let mut s = store_with([game_profile()]);
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    // The game moves to another profile, e.g. after cleaning up duplicates in Profile Inspector.
    s.committed[1].apps.clear();
    let moved = profile("Moved", GAME_EXE, &[(LOD, 0xFFFF_FFF8)]);
    s.committed.push(moved.clone());
    assert!(!apply_vega(&mut s, &mut j).ok);
    assert_eq!(s.committed[2], moved);
    assert!(revert_with(&mut s, &mut j).ok);
    assert!(s.committed[1].user_values.is_empty());
    assert_eq!(s.committed[2], moved);
    assert!(apply_vega(&mut s, &mut j).ok);
}

#[test]
fn failures_before_the_save_change_nothing() {
    type Break = fn(&mut FakeStore, &mut MemoryJournal);
    let cases: [Break; 4] = [
        |s, _| s.fail_set_on_id = Some(QUALITY),
        |_, j| j.fail_write = true,
        |s, _| s.committed.push(profile("Duplicate", GAME_EXE, &[])), // ambiguous
        |s, _| _ = s.committed[1].non_dword.insert(QUALITY),
    ];
    for case in cases {
        let mut s = store_with([game_profile()]);
        let mut j = MemoryJournal::default();
        case(&mut s, &mut j);
        let before = s.committed.clone();
        assert!(!apply_vega(&mut s, &mut j).ok);
        assert_eq!(s.saves, 0);
        assert_eq!(s.committed, before);
        assert!(j.content.is_none());
    }
}

#[test]
fn a_driver_without_one_of_the_settings_is_refused() {
    let mut s = store_with([game_profile()]);
    let mut j = MemoryJournal::default();
    s.unknown.insert(LOD);
    let out = apply_vega(&mut s, &mut j);
    assert!(!out.ok);
    assert!(out.summary.contains("LOD Bias' (0x00738E8F)") && out.summary.contains("Nothing was changed"));
    assert!(s.saves == 0 && j.content.is_none());

    // Revert still works after a driver update that dropped the setting.
    s.unknown.clear();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.unknown.insert(LOD);
    assert!(revert_with(&mut s, &mut j).ok);
    assert!(s.profile("Lone Echo II").user_values.is_empty());
}

#[test]
fn a_driver_that_cannot_answer_the_check_is_not_refused() {
    let mut s = store_with([game_profile()]);
    let mut j = MemoryJournal::default();
    s.fail_knows_on_id = Some(LOD);
    let warnings = RefCell::new(Vec::new());
    let ctx = ApplyContext { timestamp: T.into(), driver_version: "581.42".into() };
    let out = apply(&mut s, &mut j, BARE, &make_preset(VEGA_LOD), &ctx, &|level, m| {
        if level == Level::Warn {
            warnings.borrow_mut().push(m.to_string());
        }
    });
    assert!(out.ok && out.changed, "{}", out.summary);
    assert_eq!(s.profile("Lone Echo II").user_values[&LOD], 4);
    let warnings = warnings.into_inner();
    assert!(warnings.len() == 1 && warnings[0].contains("LOD Bias' (0x00738E8F)"), "{warnings:?}");

    // A clear "no" for another setting still refuses.
    assert!(revert_with(&mut s, &mut j).ok);
    s.unknown.insert(QUALITY);
    assert!(!apply_vega(&mut s, &mut j).ok);
    assert!(s.profile("Lone Echo II").user_values.is_empty() && j.content.is_none());
}

#[test]
fn ambiguity_resolved_by_full_path() {
    let mut s = store_with([game_profile(), profile("Duplicate", GAME_EXE, &[]), profile("By path", PATH, &[])]);
    let mut j = MemoryJournal::default();
    assert!(apply_lod(&mut s, &mut j, &[PATH.into()], 4).ok);
    assert_eq!(s.profile("By path").user_values[&LOD], 4);
    assert!(s.profile("Lone Echo II").user_values.is_empty());
}

#[test]
fn damaged_backup_blocks_apply_and_revert() {
    let mut s = store_with([game_profile()]);
    let mut j = MemoryJournal { content: Some("format=1\nsetting=0x00738E8F user".into()), ..Default::default() };
    assert!(!apply_vega(&mut s, &mut j).ok);
    assert!(!revert_with(&mut s, &mut j).ok);
    assert!(s.saves == 0 && j.content.is_some());
}

#[test]
fn revert_without_backup_is_a_no_op() {
    let mut s = store_with([game_profile()]);
    let out = revert_with(&mut s, &mut MemoryJournal::default());
    assert!(out.ok && !out.changed && s.saves == 0);
}

#[test]
fn revert_the_driver_does_not_keep_fails_and_keeps_the_backup() {
    let mut s = store_with([game_profile()]);
    let before = s.committed.clone();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.drop_writes_on_save = true;
    assert!(!revert_with(&mut s, &mut j).ok);
    assert!(j.content.is_some());
    s.drop_writes_on_save = false;
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, before);
}

#[test]
fn values_already_set_elsewhere_are_left_alone() {
    let user: Vec<_> = make_preset(4).entries.iter().map(|e| (e.id, e.value)).collect();
    let mut s = store_with([Profile { predefined: true, ..profile("Lone Echo II", GAME_EXE, &user) }]);
    let mut j = MemoryJournal::default();
    let out = apply_vega(&mut s, &mut j);
    assert!(out.ok && !out.changed && j.content.is_none() && s.saves == 0);

    // A missing setting reads as 0, which is also VEGA's value for this one, but it still has to be set.
    s.committed[1].user_values.remove(&AUTO);
    assert!(apply_vega(&mut s, &mut j).changed);
    assert_eq!(s.committed[1].user_values[&AUTO], 0);
}

#[test]
fn revert_overrides_later_manual_changes() {
    let mut s = store_with([game_profile()]);
    let before = s.committed.clone();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    s.committed[1].user_values.insert(LOD, 24);
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, before);
}

#[test]
fn status_reports_each_setting() {
    let mut p = game_profile();
    p.predefined_values.insert(QUALITY, 0);
    let mut s = store_with([p]);
    let mut j = MemoryJournal::default();
    let before = read_status(&mut s, &mut j, BARE, &make_preset(4)).unwrap();
    assert!(matches!(&before.find, Find::Found(p) if p.name == "Lone Echo II"));
    assert!(before.rows.len() == 4 && !before.preset_applied && before.journal == Ok(None));
    assert!(before.rows[2].state.origin == Origin::Predefined && !before.rows[2].matches);

    assert!(apply_vega(&mut s, &mut j).ok);
    let after = read_status(&mut s, &mut j, BARE, &make_preset(4)).unwrap();
    assert!(after.preset_applied && after.journal.unwrap().unwrap().applied_at == T);

    j.content = Some("garbage".into());
    assert!(read_status(&mut s, &mut j, BARE, &make_preset(4)).unwrap().journal.is_err());
}

#[test]
fn an_unsaved_reapply_keeps_the_first_backup() {
    // The user already had three of the values, so only the LOD bias differs between the applies.
    let mut user = game_profile();
    user.user_values = BTreeMap::from([(AUTO, 0), (LOD, 0xFFFF_FFF8), (QUALITY, 0x14), (REPLAY, 8)]);
    let mut s = store_with([user]);
    let before = s.committed.clone();
    let mut j = MemoryJournal::default();
    assert!(apply_vega(&mut s, &mut j).ok);
    let first = s.committed.clone();
    assert!(apply_lod(&mut s, &mut j, BARE, 16).ok);
    // As if the process was killed between writing the backup and saving the second apply.
    j.content = j.writes[2].clone().into();
    s.committed = first;
    assert!(revert_with(&mut s, &mut j).ok);
    assert_eq!(s.committed, before);
}
