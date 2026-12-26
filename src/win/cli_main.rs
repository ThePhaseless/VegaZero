//! vegazero-cli: command-line front end.
//!
//! Never print with the std macros: they panic once the reader of a pipe is gone, which could stop an apply halfway.

use std::env::args_os;
use std::io::{self, Write};
use std::process::ExitCode;
use vegazero::core::preset::{GAME_EXE, VEGA_LOD, parse_lod_bias};
use vegazero::win::actions::{self, Context, VERSION, with_prefix};
use vegazero::win::win_util::is_elevated;

const USAGE: &str = "\
Usage:
  vegazero-cli status                      Show the current settings, backup and VEGA Patch traces
  vegazero-cli apply [--lod-bias N] [-y]   Back up and apply the settings (N: -3 to +3, default +0.5)
  vegazero-cli revert [-y]                 Restore the values from before 'apply'
  vegazero-cli clear-shader-cache [-y]     Delete NVIDIA's DirectX shader cache
  vegazero-cli restore-driver-backup [-y]  Last resort: restore all NVIDIA settings from the full copy
                                           taken when 'apply' last ran without a backup.txt

apply, revert and restore-driver-backup must run from an administrator terminal.
-y answers yes to every question.
--game-exe PATH names a loneecho2.exe outside the Meta app's libraries (status, apply, revert).
You need it only if VegaZero reports more than one matching NVIDIA profile.
Data and log: %ProgramData%\\VegaZero";

fn print(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

fn wrong_usage(message: &str) -> ExitCode {
    let _ = writeln!(io::stderr(), "{message}");
    ExitCode::from(2)
}

fn ask_yes_no(question: &str) -> bool {
    let _ = write!(io::stdout(), "\n{question} [y/N] ");
    let _ = io::stdout().flush();
    let mut answer = String::new();
    io::stdin().read_line(&mut answer).is_ok() && matches!(answer.trim_end(), "y" | "Y" | "yes")
}

fn main() -> ExitCode {
    let mut args = args_os().skip(1);
    let command = args.next().map(|c| c.to_string_lossy().into_owned());
    let command = command.as_deref().unwrap_or_default();
    match command {
        "" | "help" | "--help" | "-h" | "/?" => {
            print(&format!(
                "VegaZero {VERSION} - NVIDIA texture settings from VEGA Patch, for Lone Echo II\n\n{USAGE}"
            ));
            return ExitCode::from(if command.is_empty() { 2 } else { 0 });
        }
        "--version" => {
            print(VERSION);
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    let mut yes = false;
    let mut lod = VEGA_LOD;
    let mut game_exes = Vec::new();
    while let Some(arg) = args.next() {
        let value = match arg.to_str() {
            Some("-y" | "--yes") => {
                yes = true;
                continue;
            }
            Some("--game-exe") => args.next(),
            Some("--lod-bias") if command == "apply" => args.next(),
            _ => None,
        };
        let Some(value) = value else {
            return wrong_usage(&format!(
                "Unknown option or missing value: '{}'. Run vegazero-cli --help.",
                arg.display()
            ));
        };
        if arg == "--lod-bias" {
            let Some(parsed) = value.to_str().and_then(parse_lod_bias) else {
                return wrong_usage("--lod-bias must be a number from -3 to +3, e.g. 0.5");
            };
            lod = parsed;
            continue;
        }
        let Some(exe) = std::path::absolute(&value).ok().filter(|exe| exe.is_file()) else {
            return wrong_usage(&format!("--game-exe: file not found: {}", value.display()));
        };
        if !exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case(GAME_EXE)) {
            return wrong_usage(&format!("--game-exe must name {GAME_EXE}: {}", value.display()));
        }
        game_exes.push(exe);
    }

    let ctx = Context {
        out: &|level, message| print(&with_prefix(level, message)),
        confirm: &|question| yes || ask_yes_no(question),
        game_exes: &game_exes,
    };
    if matches!(command, "apply" | "revert" | "restore-driver-backup") && !is_elevated() {
        return wrong_usage(&format!(
            "'{command}' changes NVIDIA driver settings and must run as administrator.\n\
             Open Terminal as administrator and run it again."
        ));
    }
    let ok = match command {
        "status" => {
            actions::show_status(&ctx);
            true
        }
        "apply" => actions::apply_preset(&ctx, lod),
        "revert" => actions::revert_preset(&ctx),
        "clear-shader-cache" => actions::clear_shader_cache(&ctx),
        "restore-driver-backup" => actions::restore_driver_backup(&ctx),
        _ => return wrong_usage(&format!("Unknown command '{command}'. Run vegazero-cli --help.")),
    };
    ExitCode::from(if ok { 0 } else { 1 })
}
