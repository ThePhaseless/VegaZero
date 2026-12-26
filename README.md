# VegaZero

An unofficial rewrite of [VEGA Patch](https://www.vegapatch.net/home) for **Lone Echo II**, for current
Windows 10/11 and NVIDIA drivers.

> **Not yet checked on a real NVIDIA GPU.** VegaZero passes its automated tests, but they run against a stand-in
> NVIDIA driver. Use it at your own risk. If something looks wrong, click **Revert**. If
> that fails, open the profile named in VegaZero's status (normally "Lone Echo II") in
> [NVIDIA Profile Inspector](https://github.com/Orbmu2k/nvidiaProfileInspector) and restore its defaults, or delete
> it if it is "Lone Echo II (VegaZero)", which VegaZero created.

VEGA Patch was discontinued and stopped working on modern Windows. Taking the released builds apart
([analysis](docs/vega-patch-analysis.md)) showed that it never patched the game. Its whole effect was four
NVIDIA driver settings on the game's "Lone Echo II" profile. To get them there, it swapped NVIDIA's entire
settings database for a 2022 copy every time the game started, and redirected the Meta app to an unsigned batch
launcher. VegaZero sets the same four values directly through NVIDIA's supported API (NVAPI) and keeps a backup:

| NVIDIA setting | VEGA Patch 1.2.0 value |
|---|---|
| Texture filtering - LOD Bias | +0.500 |
| Texture filtering - Driver Controlled LOD Bias | Off |
| Texture filtering - Quality | High performance |
| Antialiasing - Transparency Supersampling | 0x00000008 (all) |

There is no launcher, no file swapping, no change to the game or the Meta app, no reboot and no network access.
NVIDIA matches the profile by executable name, so it should apply to `loneecho2.exe` however it is started:
Meta app (Link or Air Link), Virtual Desktop, or [Revive](https://github.com/LibreVR/Revive) /
[Revived](https://github.com/cfm-miku-en/Revived) in OpenVR or OpenXR mode. Both start the game's own
`loneecho2.exe`, so no "Revive mode" is needed.

> **Trade-off.** A positive LOD bias makes textures slightly blurrier, by design. VEGA Patch listed "Low res
> menus" as a known issue: "this is a trade off and it is well worth it as it improves performance a considerable
> amount". Nobody has confirmed yet that current drivers apply these settings to this DirectX 12 game, or measured a
> gain. Use the [test guide](docs/TESTING.md) to check whether it helps on your PC.

## Requirements

- Windows 10 or 11, 64-bit
- An NVIDIA GPU with a current driver (AMD and Intel GPUs are not supported, same as VEGA Patch)
- Administrator rights (NVIDIA only lets administrators save driver settings)

## Use

Download the newest release (see [Downloads](#downloads)), unzip it anywhere, and run **`VegaZero.exe`**.

- **Apply** backs up the current values and writes the preset. The LOD bias list also offers +1.0, +2.0 and
  +3.0; +3.0 is deliberately very blurry, which makes it easy to check that the setting reaches the game.
  Before Apply writes any setting, it asks the driver whether it has all four, and stops if one is missing.
- **Revert** restores exactly what was there before the first Apply, including NVIDIA's own defaults.
- **Clear shader cache** empties NVIDIA's DirectX shader cache. Some DirectX 12 games only pick up texture
  filtering changes after that.
- Restart Lone Echo II after any change; the driver reads profiles when a game starts.

The same actions are available on the command line. Open a terminal as administrator in the unzipped folder. In
PowerShell, the Windows Terminal default, start each command with `.\`:

```
.\vegazero-cli status
.\vegazero-cli apply [--lod-bias 0.5] [-y]
.\vegazero-cli revert [-y]
.\vegazero-cli clear-shader-cache [-y]
.\vegazero-cli restore-driver-backup [-y]
```

Builds are not code-signed yet, so Windows SmartScreen will warn ("More info", then "Run anyway"). If Smart App
Control is **On**, Windows blocks unsigned programs entirely.

### What VegaZero stores

Everything is in `%ProgramData%\VegaZero`, a folder that only administrators can change. If Apply, Revert or
`restore-driver-backup` finds that other accounts can change it, VegaZero renames it to `VegaZero.untrusted-<time>`
and uses a new one. If it cannot do that, it changes nothing. In a folder with the right permissions, it only renames
the files a non-administrator created.

If the old folder holds a `backup.txt`, VegaZero also stops there, before it changes any setting. If VegaZero made
that backup, copy it and the `driver-settings-before-vegazero` files into the new folder before you use Apply or
Revert again.

| File | Purpose |
|---|---|
| `backup.txt` | The values from before the first Apply; Revert uses it, then archives it as `backup-reverted-*.txt` |
| `driver-settings-before-vegazero.bin` | A copy of *all* NVIDIA settings (NVIDIA's own format), taken when Apply starts and there is no `backup.txt`. An existing copy stays if the profile already has VEGA's values then. `vegazero-cli restore-driver-backup` puts it back and archives `backup.txt`; use it only if Revert fails or `backup.txt` is damaged, as it also undoes any later NVIDIA setting changes. A `.txt` file next to it records the driver version and the date |
| `vegazero.log` | What VegaZero did and when |

### Leftovers from VEGA Patch

`status` checks for VEGA Patch traces. These are the ones that matter:

- **`default driver config 0.bin` in `C:\ProgramData\NVIDIA Corporation\Drs`**: VEGA swapped NVIDIA's settings
  database and never swapped it back, so the driver is still using VEGA's 2022 copy. VegaZero does not repair
  this yet. Don't run VEGA Patch's uninstaller to fix it, because it never puts those files back. Ask in an issue
  before deleting or renaming anything there.
- **A Meta manifest that starts `VEGAPatchlauncher.exe`**: the Meta app still runs VEGA's launcher instead of the
  game. Reinstalling Lone Echo II from the Meta app restores the original.
- **A Revive/Revived entry that starts `VEGAPatchlauncher.exe`** (`revive.vrmanifest` in the Revive folder): left
  by VEGA's Revive mode. Revive never rebuilds an existing entry, so it keeps starting VEGA's launcher, which swaps
  NVIDIA's database and hides VegaZero's settings. After the Meta manifest is the original again, reinstall
  Revive/Revived; its installer resets that list.
- **Missing Meta manifests** (`ready-at-dawn-lone-echo-2.json`/`.json.mini`) next to an installed game: VEGA's
  Revive mode and uninstaller delete them, and then neither the Meta app nor Revive can list the game. Repair or
  reinstall the game from the Meta app.

If your copy of the game is outside the Meta app's libraries and VegaZero reports more than one matching NVIDIA
profile, name it with `vegazero-cli ... --game-exe "<folder>\bin\win10\loneecho2.exe"`.

## Downloads

Get `VegaZero-<version>-win-x64.zip` from the newest entry on the
[Releases page](https://github.com/ThePhaseless/VegaZero/releases).
`SHA256SUMS.txt` next to the zip holds its checksum. The builds are not signed.

## Building

You need stable [Rust](https://www.rust-lang.org/tools/install) with the MSVC toolchain.

```
git clone https://github.com/ThePhaseless/VegaZero
cd VegaZero
cargo build --release
cargo test --lib
```

Both exes end up in `target/release`. The core logic (`src/core`) has no Windows dependencies, so `cargo test --lib`
also runs on Linux. With MinGW-w64 installed, Linux can cross-compile the exes too:

```
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

`tests/e2e.ps1` runs the CLI, and `tests/gui.ps1` the window, against a stand-in `nvapi64.dll` on machines without an
NVIDIA GPU. They need PowerShell 7.2 and administrator rights, and they replace files in System32, so only run them on a disposable machine such as a CI runner. The stand-in (`tests/mock_nvapi`) is the only
part that needs CMake, Visual Studio's C++ compiler and the `external/nvapi` submodule:

```
git submodule update --init
cmake -S tests/mock_nvapi -B build/mock -A x64
cmake --build build/mock --config Release
./tests/e2e.ps1 -Cli target/release/vegazero-cli.exe -MockDll build/mock/Release/nvapi64.dll
./tests/gui.ps1 -Gui target/release/VegaZero.exe -MockDll build/mock/Release/nvapi64.dll
```

## Credits

- **VEGA Patch** by Aldin (Aldin101, now ComfyHotCoco), who brought these settings to Lone Echo II and shipped
  them to the community. VegaZero is an independent reimplementation of its behaviour; it contains no VEGA Patch
  code or files and is not affiliated with or endorsed by its author.
- **NVAPI** headers by NVIDIA (MIT). The declarations in `src/win/nvapi_store.rs` follow them, and the test stand-in
  is compiled against them (submodule `external/nvapi`).

Lone Echo II is a trademark of its owners. VegaZero does not modify or redistribute any game files.

## License

[MIT](LICENSE). Third-party notices: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
