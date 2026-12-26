# VegaZero: rewriting VEGA Patch for current Windows 11 (technical briefing)

> **Status:** This is the research briefing written for the project owner on 2026-10-04, before any code existed. "You" is the owner. Sections 6, 8 and 9 are the plan as it stood then (6.8 now describes the current language and CI), and section 7 summarises the owner's answers. VegaZero implements Tier 1 with these differences: it is written in Rust and built with cargo, so the C++20, CMake and `vzcore` parts of the plan no longer apply; the builds are unsigned; `VegaZero.exe` asks for administrator rights when it starts, and `vegazero-cli` needs an administrator terminal to change driver settings (there is no `runas` relaunch); there is no `doctor`, and `status` checks for VEGA leftovers and broken launch entries but reads no Code Integrity or Defender events; the first `apply` saves a copy of all NVIDIA settings, and `restore-driver-backup` puts that copy back (there is no `export` command); releases carry SHA-256 checksums but no build provenance attestations; the log file is on by default. The [README](../README.md) describes what VegaZero does today. To help test it, follow [docs/TESTING.md](TESTING.md) and report the results in a GitHub issue.

Date: 2026-10-04. I wrote this in a Linux container with no Windows and no VR headset. Every VEGA Patch binary was downloaded from `update.vegapatch.net` and analysed statically; none was executed.

Re-verified by hand after the research pass:
- the 1.2.0 installer and launcher batch scripts
- the two "injector" DLLs: they contain no `0x00` bytes, and their MD5s equal the values the launcher expects (`479f92cd…`, `f4f2f799…`)
- the four DRS records just before the UTF-16 `Lone Echo II` profile name in `VEGA Patch 0.bin`: IDs `0x00638E8F`=0, `0x00738E8F`=4, `0x00CE2691`=0x14 and `0x10D48A85`=8, each with flag `0x1002`. `0x00638E8F` and `0x00738E8F` appear nowhere else in the database.

Confidence labels: **[CONFIRMED]** means the claim was verified against a primary artifact or source, with a quote or byte evidence. **[LIKELY]** means a strong inference from several confirmed facts. **[SPECULATIVE]** means an untested hypothesis. **[UNVERIFIED]** means the claim comes only from search snippets or secondary reports.

## 1. TL;DR

- Yes, it can be rewritten, and the job is much smaller than the VEGA site suggests. I analysed every released build (1.0.0 to 1.2.0), all of which can still be downloaded from `update.vegapatch.net`. No released build injected code or patched game memory. **[CONFIRMED]** The whole runtime effect was two things:
  1. On every launch, a batch script renamed NVIDIA's driver-settings database (`C:\ProgramData\NVIDIA Corporation\Drs\nvdrsdb0.bin` and `nvdrsdb1.bin`) out of the way, put a frozen copy from 2022 (driver 526.98) in its place, and renamed everything back when the game exited. In that copy, the NVIDIA profile `Lone Echo II` (the profile for `loneecho2.exe`) has exactly four user settings:
     - LOD bias +0.5
     - Driver-controlled LOD bias Off
     - Texture filtering quality "High performance"
     - Transparency supersampling 0x8
  2. It rewrote the Oculus manifest's `launchFile` so that the Meta app starts that batch launcher instead of the game.

  The two "injector" DLLs are 32-bit, byte-mangled and shorter than their own headers say they should be. Nothing ever loads them.
- The core of VegaZero would be a small, signed, 64-bit tool. It writes those four values to the `Lone Echo II` profile once, through NVIDIA's supported NVAPI DRS API, keeps an exact backup, and can revert. It needs no file swap, no launcher, no manifest edit, no reboot and no update server, which removes VEGA's known failure modes by design. NVIDIA applies a per-app profile to `loneecho2.exe` no matter what launches it, so the tool works the same over Link/Air Link, Virtual Desktop and Revive. **[LIKELY: design inference, not yet tested on hardware]**
- You can test the whole effect today without any code from me: set the same four values in NVIDIA Profile Inspector (Phase 2 in section 8).
- Confidence levels:
  - High (about 85%) that VegaZero can reproduce everything the released VEGA Patch did, on current Windows 11 with current NVIDIA drivers.
  - Low to medium that this brings back the improvement people remember. A positive LOD bias makes textures blurrier on purpose. Community reports were mixed: "the game becomes actually playable" versus "not seeing a difference in performance. 3080ti". Nobody has tested whether the driver's LOD-bias override still reaches this Direct3D 12 game on 2025 and 2026 drivers, and the evidence points both ways.
- The biggest unknown is whether those four driver settings were, and still are, the source of a real benefit. If the Phase 2 A/B test shows nothing, then a real fix for Lone Echo II's texture pop-in would be a new mod working inside the game engine (an in-process DLL plus reverse-engineering `loneecho2.exe`). That would be a research project with an uncertain outcome rather than a rewrite.
- Nothing documents why VEGA stopped working on Windows 11. The site says only "Vega patch doesn't work on modern versions of windows 11". Section 3 ranks the hypotheses. The best supported is that Defender, SmartScreen or Smart App Control blocks the unsigned IExpress launcher, which VEGA had made the game's launch file. The next is that NVIDIA driver-database changes or folder permissions break the swap of a 2022 database. VegaZero does not depend on knowing the answer.
- Next steps at the time (sections 7 and 8): a read-only diagnostics run on your PC, one A/B test of about an hour (Phase 2), and decisions on scope, license and code signing.

## 2. What VEGA Patch actually did

### 2.1 The artifacts

**[CONFIRMED]** Every executable is an unsigned x64 Microsoft IExpress (wextract) self-extractor:
- the installer and uninstaller
- `VEGAPatchlauncher.exe`
- `reboot.EXE`

All of them share the same stock wextract `.text` section (md5 `60800deac1fde21b98089f2241ee6168`) and have an empty Authenticode directory, so they are unsigned. Each declares `requestedExecutionLevel asInvoker` and therefore runs as the current user without elevation. The only logic in any of them is in batch files:
- Installer: `RUNPROGRAM "cmd /c installscript.bat"`
- Launcher: `RUNPROGRAM "cmd /c VEGAPatchlauncher.bat"` and `POSTRUNPROGRAM 'cmd /c "VEGA Patch error handler.bat"'`
- Uninstaller: `cmd /c uninstallscript.bat`
- `reboot.EXE`: runs `test.bat`, whose entire content is `exit`. It has `REBOOT=3` and `FINISHMSG 'Finished installing, enjoy!'`.

The 1.2.0 installer cabinet contains:

| File | Size (bytes) | What it is |
|---|---|---|
| `installscript.bat` | 16,750 | Install, modify and uninstall menu logic |
| `VEGAPatchlauncher.exe` | 89,088 | IExpress wrapper around `VEGAPatchlauncher.bat`, `VEGA Patch error handler.bat` and `VEGA Patch verifier.bat` |
| `VEGA Patch 0.bin`, `VEGA Patch 1.bin` | 2,302,468 each | NVIDIA DRS database. The two files are identical. sha256 `dbc1d7e2…77cf4`, md5 `3bf9241cd3c3f39df1e6afd7f1c0f2d9`, header `DVSReal r526_91 526.98 DVS-Applications`. The file is identical in all six released versions. |
| `ready-at-dawn-lone-echo-2.json` / `.json.mini` | 2,300,790 / 1,695 | The Oculus manifest. Only `launchFile` is changed. |
| `VEGA Patch.dll` | 28,629 | Unused: never loaded, not loadable (section 2.5) |
| `VEGA Patch injector.dll` | 170,885 | Unused: a rebranded 32-bit Valve `steam_api.dll` |
| `reboot.EXE` | 87,040 | A dummy IExpress package whose only job is to show the restart prompt |

### 2.2 What the installer did (`installscript.bat`, 1.2.0) **[CONFIRMED]**

- Refuses to run on anything but NVIDIA: `if not exist "C:\ProgramData\NVIDIA Corporation\Drs\nvdrsdb0.bin" ( echo Nvidia driver profiles not found. Currently AMD and Intel are not supported.`
- Finds the game: the path is hard-coded as `C:\Program Files\Oculus\Software\Software\ready-at-dawn-lone-echo-2`. If it isn't there, the installer asks the user to type a path.
- Moves files into place:
  - `VEGAPatchlauncher.exe`, `VEGA Patch.dll` and `VEGA Patch injector.dll` go to `%gamePath%\bin\win10\`.
  - Both manifests go to `%gamePath%\..\..\Manifests`, overwriting Meta's copies.
  - `VEGA Patch 0.bin` and `VEGA Patch 1.bin` go to `C:\ProgramData\NVIDIA Corporation\Drs`.
- Writes its own state to `%USERPROFILE%\VEGA Patch config\`. Version 1.0.x used `%USERPROFILE%\Music` instead. The files are:
  - `VEGA Patch config.txt` (the game path)
  - `Current Version.txt`
  - `VEGA Patch Revive config.txt`
  - `Revive dashboard config.txt`
  - `vdash.txt`
  - `noupdate`
- Creates a shortcut `LE2 with VEGA Patch.lnk` on the desktop, which is the only thing it uses PowerShell for.
- Makes no registry changes. The only `reg add` lines are Oculus Link encoder tweaks (`HKCU\SOFTWARE\Oculus\RemoteHeadset` BitrateMbps 0x12c, EncodeWidth 0xfa0, DBR 0, DBRMax 0x12c), and every one is commented out with `@REM`.
- Asks for a reboot through IExpress, with no technical need behind it. Installers 1.0.0 to 1.1.2 and every uninstaller set `REBOOT=3`. The 1.2.0 installer instead runs the dummy `reboot.EXE`, and passes `/r:n` when updating so no reboot happens. **[CONFIRMED]** VEGA never says why a reboot was needed. The database swap happens on every launch with no reboot, so the reboot cannot be for the database. A plausible reason is that it made Meta's service re-read the edited manifest. **[SPECULATIVE]**

### 2.3 What happened on every launch (`VEGAPatchlauncher.bat`, 1.2.0) **[CONFIRMED]**

Line numbers refer to the extracted file.

1. Lines 7 to 22: the update check, done entirely over DNS. The script runs `ping -n 1 120.vegapatch.ml`, then pings `update.vegapatch.ml`, then `120safe.vegapatch.ml`. If every ping fails it prints `Failed to check for updates, you are either offline or the update server is down.` and carries on to `:no`. The real update path is `(echo set type=txt && echo update.vegapatch.ml && echo exit) | nslookup`, which returns a URL that the script fetches with `curl -s %download% --output ...vegapatchinstaller.exe` and then runs with `start /B`. There is no hash or signature check.
2. Lines 32 to 35: the database swap, which happens before the game starts.
   ```
   rename "C:\ProgramData\NVIDIA Corporation\Drs\nvdrsdb1.bin" "default driver config 1.bin"
   rename "C:\ProgramData\NVIDIA Corporation\Drs\nvdrsdb0.bin" "default driver config 0.bin"
   rename "C:\ProgramData\NVIDIA Corporation\Drs\VEGA Patch 1.bin" "nvdrsdb1.bin"
   rename "C:\ProgramData\NVIDIA Corporation\Drs\VEGA Patch 0.bin" "nvdrsdb0.bin"
   ```
   No result is checked. The output isn't redirected, so an error such as "Access is denied" would appear in the visible console window, but the script would continue anyway.
3. Lines 38 to 48: start the game, by one of three paths.
   - Revive: replay the command that `%LOCALAPPDATA%\Revive\ReviveInjector.txt` recorded after `Launched injector with:`.
   - Virtual Desktop, if `VirtualDesktop.Server.exe` is running: `"C:\Program Files\Virtual Desktop Streamer\VirtualDesktop.Streamer.exe" "%gamepath%\bin\win10\loneecho2.exe"`.
   - Otherwise: `start /b "" "%gamepath%\bin\win10\loneecho2.exe"`.
4. Lines 49 to 56: wait for the game. It polls `tasklist` every second until `loneecho2.exe` appears. There is no timeout, so if the game never starts, the swapped database stays in place.
5. The DLL "check". It runs `certutil -hashfile ... MD5` on both DLLs and compares the results with `f4f2f79902700e36fcd85f56e933577c` (injector) and `479f92cd4a8c059d10dcc5acbb412e5f` (`VEGA Patch.dll`; earlier versions used `7cc50ca8…`). It kills the game if `Cheat Engine.exe` is running. The label `:hook` (line 96) is followed directly by `:gamerunning` (line 97); nothing in between injects anything. The same empty `:hook` label appears in every version from 1.0.0 to 1.2.0.
6. Lines 113 to 119: restore on exit. When `loneecho2.exe` exits, the script reverses the four renames.
7. The error handler runs as the IExpress post-run step. If `default driver config 0.bin` still exists, it renames the files back and MD5-checks VEGA's database. The uninstaller never restores leftover `default driver config *.bin` files; it only deletes `VEGA Patch 0/1.bin`.

### 2.4 The real payload: four NVIDIA per-game settings

The profile record sits at offset `0x16AFB8` of `VEGA Patch 0.bin`, followed by the UTF-16 name `Lone Echo II`, and applies to `loneecho2.exe`:

| NVAPI setting ID | NVAPI name | Name in NVIDIA Profile Inspector (NPI) | VEGA value | Meaning |
|---|---|---|---|---|
| `0x00638E8F` | `AUTO_LODBIASADJUST` | Texture Filtering - LOD Bias Auto-Adjust (for SGSSAA) | `0x0` | Off: the driver does not adjust the bias itself |
| `0x00738E8F` | `LODBIASADJUST` | Texture Filtering - LOD Bias (DX) | `0x4` | +0.5000, in 1/8-mip steps (NPI maps `0x4` to "+0.5000" and `0xFFFFFFE8` to "-3.0000") |
| `0x00CE2691` | `QUALITY_ENHANCEMENTS` | Texture Filtering - Quality | `0x14` | `QUALITY_ENHANCEMENTS_HIGHPERFORMANCE` ("High performance") |
| `0x10D48A85` | `AA_MODE_REPLAY` | Antialiasing - Transparency Supersampling | `0x8` | `AA_MODE_REPLAY_MODE_ALL` (the value has no friendly name in NPI) |

The IDs have been stable. NVIDIA's public `NvApiDriverSettings.h` has 14 revisions from R530 to R615, and all of them give these four settings the same IDs and display names. NVIDIA can still drop a setting: nine others disappeared from the header in that time, although six of them, all reserved DLSS keys, came back one revision later. So before Apply writes a setting, VegaZero asks the driver about each ID with `NvAPI_DRS_GetSettingNameFromId`. If the driver answers `NVAPI_SETTING_NOT_FOUND`, Apply refuses. Any other error is only logged as a warning, because it does not show that the setting is missing, and Apply still reads the values back after it saves them.

What is and isn't established about these settings:

- **[CONFIRMED]** These four are the only entries on that profile with flag `0x1002`, and only six entries in the whole database have that flag. The other two (FXAA on Steam WebHelper, and a setting on NVIDIA Broadcast) have nothing to do with the game.
- **[LIKELY]** Flag `0x1002` means "set by the user". I infer this from the flag distribution: 22,841 entries have `0x1000` and only six have `0x1002`. The profile itself looks like one NVIDIA ships: its profile flag `0x110` is shared by 5,473 of the 6,627 profiles. Nobody has compared the file against a stock 526.98 database.
- **[LIKELY]** These values are a milder version of a known community "positive LOD bias for performance" recipe. FR33THYFR33THY/LOD-Bias has a "LOD: Positive" preset that sets the same four settings, with bias +3.0, and says it makes "Textures will look worse, potential performance gain". Setting Transparency Supersampling to 0x8 to make a forced LOD bias take effect is a widely repeated community workaround that NVIDIA does not document.
- **[LIKELY]** This setup matches VEGA's own known issue *"Low res menus"*, whose status reads *"Will not fix, this is a trade off and it is well worth it as it improves performance a considerable amount."* A +0.5 bias that actually takes effect would make UI textures blurrier, which suggests the override did reach this D3D12 game on drivers from 2022 and 2023.
- **[SPECULATIVE]** A blurrier bias could still have reduced "stuck low-detail" pop-in. If Ready At Dawn's texture streamer decides which mip levels to load based on what the GPU actually samples, a positive bias lowers the demand for high mips and the pressure on VRAM. Nobody has checked this.

### 2.5 The DLLs did nothing **[CONFIRMED]**

- Neither file contains a single `0x00` byte; every zero appears to have been replaced with `0x20`. The MD5 values the launcher expects match these mangled files exactly, so this is how they were shipped. My extraction did not cause it: every other file in the same cabinet keeps its zero bytes (`VEGA Patch 0.bin` has 1,158,179 of them).
- If you read `0x20` back as `0x00`, the headers describe 32-bit i386 DLLs (machine type `0x14C`). Lone Echo II is a 64-bit process: it ships the x64 build of D3D12Core plus `amd_ags_x64.dll` and `BugSplat64.dll`. Both files are also shorter than their own section tables require, so they cannot be rebuilt:
  - `VEGA Patch.dll`: the sections end at `0xAA00`, but the file is `0x6FD5` bytes long.
  - The injector: the sections end at `0x38C00`, but the file is `0x29B85` bytes long.
- The injector contains `c:\buildslave\steam_rel_client_win32\build\src\steam_api\Release\steam_api.pdb` and a `VLV` signature block. Its version info was edited to read `InternalName Lone Echo 2 injector`, so it is a rebranded Valve `steam_api.dll`.
- Between versions 1.1.1 and 1.1.2, the database, both manifests and the injector are byte-identical. Yet the 1.1.2 changelog claims *"Fixed an issue that could cause the game to crash if you opened the Oculus Dash while the in-game menu was open."* The only payload change was to the DLL that is never loaded, so no shipped file can have delivered that fix.

### 2.6 What the site claimed versus what shipped

| Site, FAQ or portfolio claim | What the shipped files show |
|---|---|
| "using an external program to edit the game's memory and patch in optimizations", "search the game's memory for predictable patterns" (comfyhotcoco.dev) | No process-memory access anywhere. No `LoadLibrary`, `rundll32`, `CreateRemoteThread` or injector call in any script. The launcher is stock wextract with no custom code. **[CONFIRMED]** |
| "The injector is also locked to only load the mod provided with VEGA Patch" (FAQ) | The "injector" cannot be loaded at all. **[CONFIRMED]** |
| "the game is streaming higher resolution textures then intended ... 8 gigs of VRAM is recommended" (FAQ) | The only effect on the game is a *positive* LOD bias plus "High performance" filtering. Both tend to make the game sample *lower*-detail textures. **[CONFIRMED that this is the payload; how it affects streaming is unknown]** |
| "replaces driver configuration files during operation and restores them when closing the game" (After Launch Reflection article) | Exactly right: the NVIDIA DRS database swap. **[CONFIRMED]** |

It is unknown whether the developer had private code that really patched memory and was never shipped, such as debug tools or the promised "VEGA Mod Loader". Only the developer could answer that.

## 3. Why it broke on Windows 11

### 3.1 What is known

- The only statements are on the project's own pages, and none gives a cause:
  - /download: *"Vega patch doesn't work on modern versions of windows 11 and has been discontinued"*
  - The banner on every page: *"This project has been discontinued and is no longer available. This site is here for archival only."*
  - The developer's portfolio: *"This mod no longer function on the current patch of Windows 10 and 11"*

  The wording "Windows 10 and 11" points to something both share, such as Defender, NVIDIA drivers or the Meta app, rather than a feature only Windows 11 24H2/25H2 has. **[CONFIRMED quotes; the reasoning is LIKELY]**
- Timeline:
  - Common Crawl captures from 2025-02-16 show no banner, and the 1.2.0 download button still works.
  - "Discontinued" was being repeated publicly by 2025-07-23.
  - The download button was gone by 2025-09-11.
  - The earliest verbatim report of the Windows 11 sentence is 2026-05-09 ("the web site says it doesn't work on modern Windows 11").
  - I could not view the Wayback Machine snapshots that would narrow this down (20250323, 20250324, 20250714, 20251025): web.archive.org reset every connection from this container. **[CONFIRMED / LIKELY]**
- No game update caused it. The newest public build is still 1.1.561021.2 (versionCode 987, 2021-11-11), the same build VEGA's manifest targets. **[CONFIRMED]**
- The dead update server is not the cause either. `vegapatch.ml` returns NXDOMAIN today, so both pings fail and the launcher continues to a normal launch. **[CONFIRMED]**
- No removed or deprecated Windows feature is involved. The scripts use no WMIC, VBScript, PowerShell 2.0, AppInit_DLLs, IFEO, kernel driver or injection, and there is no Windows-version check. They use only `ping`, `nslookup`, `curl`, `certutil -hashfile`, `tasklist`, `taskkill`, `find`/`findstr`, `timeout`, `rename`/`move`/`del`, `start`, and PowerShell for the shortcut. **[CONFIRMED]**
- User reports are thin and ambiguous:
  - Failure reports: "Win 11 seems to make problems with the patch", "it didn't work for me", "crashes on launch" (OS unknown).
  - Success reports: "seemed to work on Windows 11" (2026-05-10).
  - Many reports say "blurry" or "no change", which also fits the patch working exactly as designed, since it blurs textures. No one ever posted an error message or a log. **[CONFIRMED]**

### 3.2 Ranked hypotheses (none tested)

| # | Hypothesis | Evidence for | Gaps and evidence against | Confidence | How your machine can settle it |
|---|---|---|---|---|---|
| 1 | Defender, SmartScreen or Smart App Control (SAC) blocks or quarantines the unsigned IExpress installer or launcher. VEGA made `VEGAPatchlauncher.exe` the game's `launchFile`, so if it is blocked, the Meta app cannot start Lone Echo II at all. | VirusTotal flags the 1.2.0 installer (`27e1615f…`) as a generic trojan with most vendors, and Chrome blocks the download (both April 2025, inside the discontinuation window). Defender definitions ship to Windows 10 *and* 11. Microsoft says SAC blocks "unknown, unsigned code" and that "There is currently no way to bypass Smart App Control protection for individual apps". In June 2026 SAC was found blocking Lone Echo II's *own* files. The developer had to submit every build to Microsoft so Defender would let it run. | The Microsoft engine's verdict on VirusTotal was not retrieved. Some users in 2026 got the installer to run. SAC exists only on Windows 11 and is often off. | Best supported, still SPECULATIVE | Defender Protection History; CodeIntegrity events 3077/3033; whether `VEGAPatchlauncher.exe` still exists; your SAC state |
| 2 | NVIDIA driver changes break swapping in a 2022 (526.98) database. Possible causes: database format or selector changes (`nvdrssel.bin`), profile updates NVIDIA pushes over the air (`Drs\update.bin`), the NVIDIA App or display service holding the files open, or the folder being recreated with new permissions. | The swapped file is frozen at 526.98; current drivers are R570 and later. NVIDIA 572.83 (2025-03-18) fixed "Some NVIDIA Control Panel / NVIDIA App settings changes immediately get reset or give error [5160516]". NVIDIA Profile Inspector issues from March 2025 report `DRS_SaveSettings failed`, worked around by deleting `Drs`. Current NPI source reads `Drs\update.bin` as "Last OTA profile update". | That NVIDIA bug was temporary and has been fixed. Nothing links it to VEGA. Nobody has tested a 526.98 database on an R57x or R58x driver. | SPECULATIVE | A listing and ACL of the `Drs` folder; your driver version; whether NVIDIA App is installed |
| 3 | Permission drift. The scripts run without elevation (`asInvoker`) but rename NVIDIA-owned files in `ProgramData\NVIDIA Corporation\Drs` and move files into `Program Files\Oculus\...`. If default ACLs changed, or the Meta app moved its library, these steps fail on both Windows 10 and 11. The script then carries on with a half-done state. | The VEGA 1.1.1 notes say admin is "not needed". NPI itself requests `requireAdministrator` to write DRS settings. | Untested. Today's default ACLs are unknown. | SPECULATIVE | `icacls` on both folders |
| 4 | Changes in the Meta PC app: a new library path (new installs may use `C:\Program Files\Meta Horizon\...`), different handling of manifests and `launchFile`, or it no longer tolerating the game running as a grandchild of a redirected launcher. | The app has been renamed. Forum snippets mention new paths. VEGA hard-codes `C:\Program Files\Oculus\Software\Software`. | Only search snippets back this up; Meta's forums returned 403. | SPECULATIVE / UNVERIFIED | Library registry key, Meta app version, the current manifest's `launchFile` |
| 5 | A system-wide side effect. While the game runs, *every* process that starts the NVIDIA driver gets the 2022 database, including Link's encoder and compositor, the VD streamer and browsers. Newer runtimes could break under it. This may also explain Link's "black gradient". | The swap really is system-wide. The December 2022 stale-database incident needed Windows Recovery or Safe Mode to fix ("repeat untill you get to the windows recovery environment"), which suggests a wrong database can even stop a normal boot. | Not tested. | SPECULATIVE | Not needed for the rewrite |
| 6 | Not caused by VEGA at all. Base-game problems on Windows 11 got blamed on the patch: SAC blocking game files, the invisible main menu over Link in 2025, crashes after 20 to 30 minutes, a hang with adaptive resolution. | Many such reports exist with no VEGA involved. | | LIKELY to explain *some* reports | Your symptom description |

For the rewrite, the root cause mostly doesn't matter. VegaZero drops every mechanism in the table: no unsigned self-extractor, no database swap, no manifest redirect and no writes as an unelevated user. The cause on a given PC still matters if an old VEGA install left the NVIDIA database renamed; `vegazero-cli status` reports that case (see [Leftovers from VEGA Patch](../README.md#leftovers-from-vega-patch) in the README).

## 4. Is the original source or binary available?

- Source code: not public. **[CONFIRMED]**
  - The developer (Aldin, now `ComfyHotCoco` on GitHub) promised to open-source it: *"VEGA Patch will become open source after the shutdown date"* (EVR article). They also said they were waiting on "a license holder for a library I use" (Project Update article).
  - That never happened. None of the account's public repos (11 original, 13 including forks) is related to VEGA.
  - GitHub searches for `VEGAPatchlauncher`, `"VEGA Mod Loader"` and `vegapatch` return nothing relevant.
  - `sdk.vegapatch.net` redirects to a Google sign-in page for a private site (`sites.google.com/view/vegamodloader`).
  - `vegapatch.ml` returns NXDOMAIN; it has been down since 2023-07-24, per the project's statuspage.
- Binaries: still online, on GitHub Pages behind Cloudflare, with Last-Modified 2026-02-22. **[CONFIRMED]**

  | URL (under `https://update.vegapatch.net/`) | Notes |
  |---|---|
  | `VEGA%20Patch%20versions/1.2.0/VEGA%20Patch%20installer.exe` | 1,425,920 bytes, sha256 `27e1615fc20e1cca0a10eef045210386c19282eb752374da3479ccdb44c86c4c`. Also archived on the Wayback Machine at 20260226221824. |
  | `VEGA%20Patch%20versions/1.2.0/VEGA%20Patch%20uninstaller.exe` | 541,184 bytes, sha256 `ee9415de6ff8caaa84045b36709aa3614089ecfa437a3cb898f99b7e53f89264` |
  | `VEGA%20Patch%20versions/1.0.0/VEGA%20Patch%20installer.exe` | sha256 `0dd0d9aa0ea39d53e8611276b5670284dab8d25849e1fdc6ea421c5aa9a3d4fb` |
  | `VEGA%20Patch%20versions/1.1.2/VEGA%20Patch%20installer.exe` | sha256 `d9f84a0b59a261b8c10b58339034e8b8ca0247ae43235c5fc82cb0e4f56c7011` |
  | Installers for 1.0.1, 1.1.0 and 1.1.1; uninstallers for 1.0.0, 1.1.0, 1.1.1 and 1.1.2 | Available (HTTP 200). The 1.0.1 uninstaller and everything for 1.2.1 return 404. |
  | `VEGA%20Patch%20versions/1.2.0/patchnotes.txt` | Changelog |
  | `ready-at-dawn-lone-echo-2.json`, `ready-at-dawn-lone-echo-2.json.mini` | Meta's original, unmodified manifests (`launchFile` = `\bin\win10\loneecho2.exe`; sha256 of the .json is `5b9b5b75…`) |

- What's inside: batch scripts, which are effectively the source code, plus the NVIDIA database and the two unused DLLs (section 2). The original Discord-hosted repair tool (`VEGA_Patch_error_handler.bat`) now returns 404.
- License: none. No open-source license was ever published; the installer's "LICENSE" resource is an FAQ, with lines such as *"This is because I did not buy a code signing certificate"*. Treat everything as all rights reserved. VegaZero must be a clean-room reimplementation of the behaviour, which comes down to four documented NVIDIA setting values. It must not copy the scripts or redistribute VEGA's binaries, its NVIDIA database (that is NVIDIA's data) or the Meta manifests (Meta's and Ready At Dawn's data).
- The installers were analysed from local copies that were never executed. Those copies, the extracted scripts and the database dumps are not part of this repository.

## 5. Current state of Lone Echo II on PC

| Topic | State | Confidence |
|---|---|---|
| Store | Meta's PC (Rift) store. appId `1711938725528735`, canonical name `ready-at-dawn-lone-echo-2`. Still for sale: `appCanBeBought:true`, €39.99, platforms `RIFT`, `LAGUNA` (Rift S). OculusDB data last updated 2026-09-28. | CONFIRMED |
| Build | Newest public build is 1.1.561021.2, versionCode 987, uploaded 2021-11-11. The LIVE channel tag also appears on the older builds 973, 978 and 980. Builds 988 to 991 (December 2021 to January 2022) were never released. `loneecho2.exe` is 33,439,232 bytes, sha256 `132d973ac5125fb4e37da3fdf94fd022ad2f3aea1af4b5dfef6aa902d175218b`. The install is 5,255 files totalling 22,592,429,349 bytes. | CONFIRMED |
| Developer | On 2022-07-15 Ready At Dawn said: *"we have no plans for additional patches or updates to Lone Echo II in the future."* Meta closed the studio on 2024-08-07. No further patches are expected. | CONFIRMED |
| Renderer | 64-bit Direct3D 12. The game ships `bin\win10\d3d12\d3d12core.dll`, which matches byte for byte the x64 `D3D12Core.dll` from Agility SDK 1.4.10. Microsoft says *"When an OS has a more recent D3D12Core than what a game shipped with, the OS version of D3D12Core gets loaded instead"*, so on 24H2/25H2 the system copy is almost certainly the one used. D3D11-only tools such as vrperfkit don't apply. | CONFIRMED / LIKELY |
| Install layout | Default library `C:\Program Files\Oculus\Software`. Game at `<lib>\Software\ready-at-dawn-lone-echo-2\bin\win10\loneecho2.exe`; manifests at `<lib>\Manifests\`. Libraries are listed under `HKCU\Software\Oculus VR, LLC\Oculus\Libraries\{GUID}\OriginalPath`. The game folder also has `pnsovr.dll`, `BugSplat64.dll`, `amd_ags_x64.dll`, and `scripts\` with 5,223 DLLs. Logs go to `<game>\_local\r14logs\`. | CONFIRMED |
| Settings | `%LOCALAPPDATA%\rad\loneecho2\settings.json`. Known fix: set both `adaptiveresolution` entries to `false` to cure the black-screen hang after Jack reboots. | UNVERIFIED (PCGamingWiki snippets only) |
| Meta PC app | Link and Air Link work. The app's name has changed over time (e.g. "Meta Quest Link 79.0.0.1143.381" in October 2025). Newer installs may use a "Meta Horizon" path. | CONFIRMED / UNVERIFIED |
| Virtual Desktop | Works, and users rate it highly ("better visuals than link or airlink"). Its VDXR emulates the LibOVR runtime. | CONFIRMED (user reports) |
| Revive | MIT-licensed; last commit on master 2023-08-29. Reported working on Windows 11 with SteamVR/PSVR2 (2024) and in OpenXR mode (2025). A counter-report from October 2025 says it doesn't work on Windows 11. A fork exists: `cfm-miku-en/Revived`. | CONFIRMED (reports) |
| Windows Mixed Reality | Removed in Windows 11 24H2, which ends the WMR plus Revive route. | CONFIRMED |
| Linux | RiftLift (GPL-3.0) lists "Lone Echo 2 ✅ Working". | CONFIRMED (project's own claim) |
| Live issues | Smart App Control blocking game files: *"It was the windows defender smart app control ... blocking game files ... turned it off, and everything works now"* (2026-06-18). Invisible main menu over Link in 2025; a claimed fix in a Meta app update was disputed the same day ("Updated now, and no effect, still no menu"). Crashes after about 30 minutes for some users. Ongoing texture pop-in. Heavy VRAM use, which hurts 8 GB cards. | CONFIRMED (reports) |
| Other mods | Nexus has only translations (Spanish, Russian, French). `HarlockBcn/loe2-i18n` (MIT) documents the ZSTD manifest and package formats, and the game loads repacked data. There is no maintained performance mod. | CONFIRMED |

## 6. Proposed VegaZero architecture

### 6.1 Principles

Each principle answers one of VEGA's failure modes:
- Use supported interfaces: NVAPI DRS instead of swapping database files.
- Hold no state during play. A persistent per-app profile leaves nothing to restore after a crash.
- Don't intercept the launch. With no manifest edit and no wrapper, Link, Virtual Desktop and Revive all behave the same.
- Elevate only for the step that needs it.
- Ship signed native binaries, with no self-extractor, no `cmd` and no scripts.
- Never auto-download and run anything.
- Open source, x64 only, scoped to `loneecho2.exe`.

### 6.2 Tiers

| Tier | What it is | Status |
|---|---|---|
| 0: No code | Set the four values by hand in NVIDIA Profile Inspector (NPI, MIT-licensed). This is the experiment that decides everything else. | Ready now (Phase 2) |
| 1: VegaZero core | A signed x64 tool that applies or reverts the "VEGA preset", plus other presets, on the `Lone Echo II` profile through NVAPI DRS, with exact backups, verification and diagnostics. Also detects and cleans up old VEGA installs. | Proposed: the actual rewrite |
| 1b: Optional | Settings levers that work on any GPU vendor: a backed-up editor for `settings.json` (adaptive resolution, quality levels), and possibly launch arguments (Echo-engine flags such as `-vrscale` and `-usercfgpath` are documented for Lone Echo 1 and Echo VR but untested on LE2). | Needs your `settings.json` |
| 2: Optional research | A real engine-level mod: an in-process x64 proxy DLL (`dxgi.dll` in `bin\win10`) that patches how texture streaming and LOD behave in build 987. Works on any GPU vendor. Only worth it if Tier 0 shows the driver trick is not enough. | Research; heavy use of your Windows PC and headset |

### 6.3 Tier 1 components

- `vzcore`: portable C++20 library with no Windows dependencies. It contains:
  - The preset model: setting ID, type and value, plus a human-readable name and rationale.
  - The backup and journal format (JSON).
  - The apply/revert state machine.
  - VEGA-remnant detection rules.
  - Later, the `settings.json` patcher.

  It builds and unit-tests on Linux (in this container and in CI) and on Windows.
- `vzdrs`: Windows-only adapter around the NVAPI DRS functions, behind an `IDriverProfileStore` interface so the core can be tested against a fake. Uses NVIDIA's NVAPI SDK (headers and library are MIT, `github.com/NVIDIA/nvapi`) as a pinned git submodule.
- `vegazero.exe`: x64 command-line tool; a small Win32 GUI can come later. Commands:
  - `status`: read-only. Shows the current values on the profile, the driver version, whether NVIDIA App or Control Panel is running, and any VEGA leftovers.
  - `apply --preset vega-1.2`
  - `revert`
  - `doctor`: read-only diagnostics of VEGA leftovers, the launch setup and Code Integrity or Defender blocks.
  - `export`
- Elevation: the exe runs as the current user (`asInvoker`). For the database write only, `apply` and `revert` relaunch themselves elevated with the `runas` verb. NPI asks for administrator rights to write DRS, and `NVAPI_ACCESS_DENIED` happens without them, so elevation is expected to be needed (to be confirmed). Anything that reads `HKCU` or `%USERPROFILE%` runs unelevated. Under Windows 11's new "Administrator protection" (KB5120998, off by default), elevated processes run in "a hidden, system-generated, profile-separated user account", so they cannot see your per-user settings. Backups go to `%ProgramData%\VegaZero\` because the DRS database is machine-wide.
- No installer and no uninstaller. VegaZero is a portable signed exe inside a zip, and `revert` puts everything back.

### 6.4 Apply and revert

This is the documented NVAPI flow. The DRS guide says the driver *"loads and applies its settings only at the time the process is initializing the NVIDIA dll"*, so restarting the game is enough and no reboot is needed.

```
NvAPI_Initialize
refuse if nvcplui.exe or the NVIDIA App is running (NVAPI does not merge concurrent sessions; one writer would overwrite the other)
NvAPI_DRS_CreateSession -> NvAPI_DRS_LoadSettings
NvAPI_DRS_FindApplicationByName(L"loneecho2.exe") -> profile
    (expected to be the predefined "Lone Echo II"; if missing, CreateProfile + CreateApplication)
for each preset setting: NvAPI_DRS_GetSetting -> record {id, present, value, isCurrentPredefined, settingLocation}
write the backup journal atomically:
    temp file + FlushFileBuffers + MoveFileExW(REPLACE_EXISTING | WRITE_THROUGH)
for each preset setting: NvAPI_DRS_SetSetting(NVDRS_DWORD_TYPE, value)
NvAPI_DRS_SaveSettings -> NvAPI_DRS_DestroySession
verify: open a new session, LoadSettings, GetSetting for each setting must equal the preset; otherwise report and auto-revert
optional, only with the user's consent: clear the NVIDIA DirectX shader cache
    (a guide reports that "Some DX12 games may require the shader cache files to be deleted before LOD optimization is applied")
```

Revert: for each setting in the journal, if it was originally predefined or absent, call `NvAPI_DRS_RestoreProfileDefaultSetting`; otherwise call `SetSetting(previous value)`. Then save, verify, and mark the journal as reverted.

### 6.5 Crash safety

- Nothing changes while the game runs. The profile values persist, so if the game, VegaZero or Windows crashes, there is nothing half-done to repair. The driver only ever applies its own current-format database. This removes the cause of VEGA's "Windows corruption" incident.
- Every database write is a journaled transaction: back up, write, save, verify. Saving is atomic on NVIDIA's side through `NvAPI_DRS_SaveSettings`.
- Re-running `apply` is safe because it does not overwrite the first backup.
- `doctor` detects and explains VEGA leftovers before touching anything:
  - `Drs\default driver config 0.bin` or `1.bin`: your real database was left renamed, and a 2022 database is active.
  - `Drs\VEGA Patch *.bin`
  - `bin\win10\VEGAPatchlauncher.exe`
  - a manifest whose `launchFile` points to the launcher
  - `%USERPROFILE%\VEGA Patch config\`

  Automatic repair would be a separate, explicit, confirmed command (Phase 8), because restoring renamed DRS files needs care.

### 6.6 How the game is launched

VegaZero doesn't touch the launch at all. The profile is keyed to `loneecho2.exe`, so it applies whether the Meta app, Virtual Desktop's streamer, Revive or a shortcut starts the game. VEGA's `launchFile` redirect broke both of the non-Link routes: its own known issues list "Lone Echo 2 not showing up in the Virtual Desktop dashboard" and Revive "infinitely opening the VEGA Patch launcher". It also forced a reboot. VegaZero edits no manifest and needs no reboot.

For Tier 2 (an in-process DLL), the plan would be a `dxgi.dll` proxy in `bin\win10`, which Windows loads automatically through the normal DLL search order. `dxgi.dll` is not a KnownDLL, and the application folder is searched before System32. Reasons and caveats:
- Why `dxgi.dll`: it is a new file, not one listed in Meta's manifest. Replacing a listed, hash-checked file such as `d3d12core.dll`, `BugSplat64.dll` or `pnsovr.dll` would invite Meta's "verify/repair" to revert it.
- Why not an app-local `D3D12Core.dll`: the newer copy that ships with Windows overrides the game's own, so a proxy in that position would never load. **[CONFIRMED per Microsoft]**
- Still to check: that `loneecho2.exe` imports `dxgi.dll` statically (needs its import table), and how it interacts with Revive's own injection.
- Hooking: safetyhook (C++23) or MinHook (BSD-2), with libhat for pattern scans. Every patch is gated on the exe's SHA-256 being `132d973a…`. Nothing runs in `DllMain` beyond starting a worker thread.
- Rejected options: global injectors, AppInit_DLLs (disabled under Secure Boot), kernel drivers (blocked by the vulnerable-driver blocklist and HVCI), and replacing the manifest.

### 6.7 Defender, SmartScreen, Smart App Control and signing

- Sign every binary (exe and any DLL) with an RFC 3161 timestamp. According to Microsoft, SAC blocks *"unknown, unsigned code"* and *"There is currently no way to bypass Smart App Control protection for individual apps"*. SAC accepts code signed by a certificate authority in Microsoft's Trusted Root Program when it has no cloud verdict.
- Signing routes:
  - Azure Artifact Signing: about $9.99/month and works from CI. Individuals can use it only in the USA and Canada.
  - SignPath Foundation: free for open source. The certificate is issued to "SignPath Foundation". Its terms ban software that "circumvent[s] security measures". Tier 1, a driver-settings tool, should be acceptable; a Tier 2 game-memory patcher might be refused.
  - Your own OV certificate. EV certificates no longer skip SmartScreen ("That behavior was removed in 2024"), so reputation has to be built across consecutive signed releases either way.
- Submit every release to Microsoft's WDSI portal using the "Software Developer" path. VEGA's developer did this too.
- No IExpress, `.bat` files, PowerShell, self-extractors or packers. These all score badly with antivirus heuristics, and App Control restricts scripts.
- Distribution: GitHub Releases with a zip, `SHA256SUMS`, and build provenance attestations (`actions/attest-build-provenance`). There is no auto-update; at most, a check of the GitHub Releases API tells you a new version exists. This avoids VEGA's DNS-TXT-download-then-execute design, which becomes remote code execution for any remaining VEGA installs if someone re-registers `vegapatch.ml`.

### 6.8 Language and CI

- Rust, built with cargo for `x86_64-pc-windows-msvc`, with the C runtime linked statically. NVAPI is a plain C interface reached through one exported function, and everything else is Win32, so nothing in Tier 1 needs C++. The core logic has no `unsafe` code. The hooking libraries considered for Tier 2 are C++ (safetyhook, MinHook, Detours), so that choice would have to be made again there.
- The mock `nvapi64.dll` for the end-to-end test stays in C++. It is compiled against NVIDIA's own headers and rejects wrong struct versions and function IDs, which checks the hand-written Rust declarations independently. A Rust mock would share their mistakes. Only this test uses CMake and the `external/nvapi` submodule, and no C++ code ships.
- CI on GitHub Actions (`.github/workflows/build.yml`), with Renovate proposing updates to the actions and runner images:
  - `windows-2025` runs clippy and the core tests, builds both exes and the mock, runs the command-line and window tests against the mock, and uploads the zip. A pushed `v*` tag that matches the version in `Cargo.toml` also publishes the zip and `SHA256SUMS.txt` as a GitHub release. GitHub updates this image weekly, so the compiler can change without a Renovate pull request. The `rustc -V` line in the log names the compiler that built each zip.
  - `ubuntu-26.04` checks the formatting, runs the core tests, and cross-builds the Windows exes with the `x86_64-pc-windows-gnu` target.
  - Not done yet: signing the exe and attaching a build provenance attestation on release tags. Actions are pinned by commit SHA.
- In this container I can write all the code, run the core tests, and maintain the documentation and research tools. I can't run NVAPI, the game or a headset; those steps need your PC.

### 6.9 How VegaZero avoids each VEGA failure mode

| VEGA failure mode | Evidence | VegaZero |
|---|---|---|
| A whole database frozen at driver 526.98 swapped under newer drivers | Header `DVSReal r526_91 526.98` | Writes four settings through NVAPI into *your* current-format database |
| Unchecked renames, a wait loop with no timeout, everything depending on the restore at exit; "Windows corruption" fixed through Recovery or Safe Mode | Launcher lines 32 to 56 and 113 to 119; the /revive page | Persistent settings with nothing to restore; journaled, verified writes; exact revert |
| Database swap affects *every* process during play | Swapping is system-wide | Only the `Lone Echo II` profile changes |
| `launchFile` redirect broke Virtual Desktop and Revive and needed a reboot | Known Issues page | No launch interception, no reboot |
| Unsigned IExpress launcher made the game's launch file, then flagged and blocked (VirusTotal "generic trojan", SAC) | Section 3 | Native exe outside the launch path; not signed yet |
| Auto-updater using DNS TXT records, now a dead domain and a hijack risk | `nslookup` → `curl` → `start /B` | No auto-update; GitHub Releases with hashes |
| Hard-coded `C:\Program Files\Oculus\...` path | `installscript.bat` | Tier 1 doesn't need the game path. Diagnostics read the Oculus Libraries registry key. |
| Writes as an unelevated user to `ProgramData` and `Program Files` | `asInvoker` | Explicit, minimal elevation |
| Unused DLLs, MD5 "checks" and Cheat Engine kill | Section 2.5 | Open source and auditable, nothing hidden |
| 32-bit DLLs aimed at a 64-bit game | PE machine `0x14C` | x64 only |
| 300 MB of logs per 30 minutes (pre-release launcher) | Reflection article | Size-capped log file, off by default |

## 7. Questions for the owner (answered)

Before any code existed, this section asked the project owner for a read-only diagnostics run, hardware and launch details, a few files, and decisions on scope, license, naming and code signing. It is trimmed for publication. The answers shaped VegaZero: Tier 1 first, the MIT license, the VegaZero name with credit to the original author, and no code signing yet.

To help test VegaZero, follow [docs/TESTING.md](TESTING.md) and report the results in a GitHub issue. Issues are public, so first remove your Windows user name from every path, including in the status text and the files you attach. Don't attach game files, Meta manifests or VEGA Patch files.

## 8. Roadmap

Columns: **C** = can be done in this Linux container; **W** = needs your Windows PC; **VR** = needs the headset and the game.

| Phase | Work | Where | Gate or output |
|---|---|---|---|
| 0. Research | Static analysis of every VEGA build, community and engine research (this report) | C (done) | This report |
| 1. Baseline | Read-only diagnostics on your PC; save an NPI export of the stock profile | W (about 15 minutes) | Root cause on your PC; VEGA leftovers found and handled first |
| 2. Zero-code test (the decisive step) | **A** = stock profile; **B** = VEGA preset set in NPI; optionally **C** = B with NVIDIA's DirectX shader cache cleared. Same save/checkpoint, same in-game settings, 3 runs × 2 to 3 minutes each. Record app GPU frame time and dropped frames (Oculus Debug Tool Performance HUD for Link, VD's performance overlay, or fpsVR for SteamVR/Revive), VRAM use (Task Manager or `nvidia-smi`), count of pop-in or stuck-LOD events at fixed spots, and whether menus look blurrier, which is a cheap sign the override is taking effect on D3D12 with your driver. Revert with NPI's "restore profile defaults" or by importing your export. | W + VR (about 1 hour) | Decision: (a) clear benefit → Tier 1 is the whole product; (b) override applies but no benefit → VEGA's effect was marginal, so consider Tier 1b or 2; (c) override doesn't apply (no blur) → it is not supported on current drivers or D3D12, so Tier 1 is pointless and only Tier 1b or 2 remain |
| 3. Scaffold | Repo layout, CMake, MIT license, README with credits and safety notes, NVAPI submodule, CI (Windows with MSVC; Ubuntu for core tests), this report under `docs/` | C | CI passing |
| 4. VegaZero 0.1 | `status`, `doctor`, `apply`, `revert` and `export`; journaled backups; post-write verification; VEGA-leftover detection; unit tests against a fake DRS store | C to write; W to accept: apply, check values in NPI, play, revert, check values are back, repeat with SAC On | Unsigned test build passes on your PC |
| 5. Signing and 1.0 | Signing setup (Artifact Signing or SignPath); a signing step in CI; WDSI submission; test on a clean Windows 11 install with SAC On; GitHub Release with `SHA256SUMS` and attestations | C (CI) + W (SAC test) + you (identity checks) | Signed 1.0 release |
| 6. Optional 1b | Backed-up editor for `settings.json`; tests of launch arguments (`-vrscale`, `-usercfgpath` and others, which are unverified for LE2) | C + W + VR | Only if Phase 2 shows the settings matter |
| 7. Optional Tier 2 research | Static analysis of `loneecho2.exe` build 987 with Ghidra on your PC (the binary stays there; only derived data such as offsets and notes is shared); find the texture-streaming and LOD code (the engine has a `CTextureStreamingCRWin10` component; Echo-engine symbol and type hashes carry over); prototype a `dxgi.dll` proxy with a hash gate | Mostly W + VR; derived analysis can happen in C | Go/no-go after a prototype; outcome uncertain |
| 8. Optional VEGA cleanup | Confirmed repair: restore the manifest's `launchFile` to `\bin\win10\loneecho2.exe` (backup first, minimal edit); guided restore of renamed DRS files | C + W | Only if you want to support other users |

Rough effort, as an estimate only: Phases 3 to 5 take about 3 to 5 working days of my time, plus your test cycles and however long certificate identity validation takes (days for Artifact Signing, possibly weeks for SignPath). Tier 2 has no reliable estimate.

## 9. Risks, legal and ethical notes

- Will it help? VEGA's benefit was never measured. The only reports are anecdotes, mixed both ways, and the shipped effect is a trade-off that reduces texture sharpness. That's why Phase 2 comes before any code. **[Main project risk]**
- Meta's store and platform terms typically restrict modifying or reverse-engineering apps. I did not retrieve or check the current text, so treat this as a risk to read yourself.
  - Tier 1 touches no game file and no game memory. It only uses NVIDIA's own user-facing per-application settings, as the NVIDIA Control Panel does, which makes it the lowest-risk design.
  - Tier 2 changes the game's process memory. That is common in single-player modding, but it is the part to weigh.
  - VegaZero will never touch entitlement or DRM (`pnsovr.dll`), Oculus runtime signature checks, or anything else that enables piracy.
- Lone Echo II is single-player, and I found no anti-cheat in it. **[LIKELY]** The real concern is Echo VR, which uses the same engine and is still played on community servers (EchoRelay, NEVR) after the official shutdown on 2023-08-01. Tier 2 code must refuse to run unless the process is `loneecho2.exe` with SHA-256 `132d973a…`, and it must not ship a general-purpose injector or offset toolkit. This keeps the original developer's ethical line ("I will not allow for my tools to be used for cheating").
- Don't redistribute anything that isn't ours: no game files, no Meta manifests (VEGA shipped a full 2.3 MB copy of Meta's manifest; VegaZero won't), no NVIDIA database files, no VEGA binaries or scripts. VegaZero ships only its own code, the MIT NVAPI headers, and published setting IDs from `NvApiDriverSettings.h`.
- VEGA has no license, so we reimplement the behaviour from first principles: four documented NVIDIA settings, with no copied code. Credit Aldin/ComfyHotCoco as the original author, and say clearly that VegaZero is unofficial and not endorsed by him. Check the license of every dependency; NVAPI is MIT, NPI is MIT, MinHook is BSD-2.
- Per-application driver settings are low risk and fully reversible. The risks are user-visible blur (by design) and the NVIDIA App overwriting the values when both write at once (VegaZero checks for that). VegaZero will not touch the global profile or database files.
- Users who still have VEGA installed have a launcher that would download and run whatever a re-registered `vegapatch.ml` points to, after a y/N prompt. VegaZero's `doctor` should flag this and recommend removing the redirect. Signed releases, no auto-execution, and reproducible CI with attestations protect VegaZero's own users.
- SignPath could refuse Tier 2 as a "security circumvention" tool. Artifact Signing is limited by geography for individuals. Without signing, SAC-enabled systems will block VegaZero exactly as they did VEGA.
- The Meta PC app, NVIDIA drivers (including over-the-air profile updates) and Windows security features keep changing. Tier 1 relies only on a supported, long-stable NVIDIA API, which is the most change-tolerant choice available.

## 10. Sources

**VEGA Patch, primary**
- https://www.vegapatch.net/home · https://www.vegapatch.net/download · https://www.vegapatch.net/download/1-0-0 · https://www.vegapatch.net/download/1-0-1 · https://www.vegapatch.net/download/1-1-1 · https://www.vegapatch.net/download/1-1-2 · https://www.vegapatch.net/download/1-2-0 · https://www.vegapatch.net/download/1-2-1
- https://www.vegapatch.net/FAQ · https://www.vegapatch.net/issues · https://www.vegapatch.net/uninstall · https://www.vegapatch.net/revive · https://www.vegapatch.net/status
- https://www.vegapatch.net/articles/reflection · https://www.vegapatch.net/articles/EVR · https://www.vegapatch.net/articles/projectupdate
- https://update.vegapatch.net/ · https://update.vegapatch.net/VEGA%20Patch%20versions/1.2.0/VEGA%20Patch%20installer.exe · https://update.vegapatch.net/VEGA%20Patch%20versions/1.2.0/VEGA%20Patch%20uninstaller.exe · https://update.vegapatch.net/VEGA%20Patch%20versions/1.2.0/patchnotes.txt · https://update.vegapatch.net/ready-at-dawn-lone-echo-2.json · https://update.vegapatch.net/ready-at-dawn-lone-echo-2.json.mini
- https://vegapatch.statuspage.io/ · https://vegapatch.statuspage.io/api/v2/incidents.json · https://vegapatch.statuspage.io/api/v2/components.json
- https://sdk.vegapatch.net/ · https://dns.google/resolve?name=update.vegapatch.ml&type=TXT · https://crt.sh/?q=%25.vegapatch.ml · https://crt.sh/?q=vegapatch.net
- https://comfyhotcoco.dev/ · https://github.com/ComfyHotCoco · https://www.youtube.com/watch?v=ompFbww6QVE
- https://archive.org/wayback/available?url=www.vegapatch.net/download&timestamp=20251201 · https://index.commoncrawl.org/CC-MAIN-2024-26-index?url=vegapatch.net&matchType=domain&output=json · https://data.commoncrawl.org/crawl-data/CC-MAIN-2025-08/

**NVIDIA and driver settings**
- https://github.com/NVIDIA/nvapi (NvApiDriverSettings.h, License.txt) · https://raw.githubusercontent.com/NVIDIA/nvapi/main/NvApiDriverSettings.h
- https://github.com/Orbmu2k/nvidiaProfileInspector · https://github.com/Orbmu2k/nvidiaProfileInspector/issues/298 · https://github.com/Orbmu2k/nvidiaProfileInspector/issues/299 · https://github.com/Orbmu2k/nvidiaProfileInspector/issues/303 · https://github.com/Orbmu2k/nvidiaProfileInspector/issues/504
- https://us.download.nvidia.com/Windows/572.83/572.83-win10-win11-nsd-release-notes.pdf · https://www.dsogaming.com/news/nvidia-geforce-572-83-whql-driver-is-available-for-download/
- https://github.com/FR33THYFR33THY/LOD-Bias · https://x.com/CapFrameX/status/1620484859419578368
- https://forums.guru3d.com/threads/nvidia-profile-inspector-does-nothing-with-lod-bias.443932/ · https://forums.guru3d.com/threads/access-denied-when-trying-to-change-3d-settings-on-the-nvidia-control-panel-solved.456053/ (search snippets only; 403)
- https://steamcommunity.com/discussions/forum/11/601902639910836054/

**Lone Echo II, store, engine and runtimes**
- https://oculusdb.rui2015.me/api/v1/id/1711938725528735 · https://oculusdb.rui2015.me/api/v1/connected/1711938725528735
- https://medium.com/echo-games-blog/echo-combat-lone-echo-ii-developer-log-july-15-2022-17b3c15b12a8 · https://medium.com/echo-games-blog/lone-echo-ii-patch-notes-november-11-2021-5618ed221f0d
- https://www.gematsu.com/2024/08/ready-at-dawn-shuts-down · https://www.uploadvr.com/ready-at-dawn-horizon-sunset/
- https://www.pcgamingwiki.com/wiki/Lone_Echo_II (snippets only)
- https://www.nuget.org/packages/Microsoft.Direct3D.D3D12/1.4.10 · https://api.nuget.org/v3-flatcontainer/microsoft.direct3d.d3d12/1.4.10/microsoft.direct3d.d3d12.1.4.10.nupkg · https://devblogs.microsoft.com/directx/gettingstarted-dx12agility/
- https://github.com/LibreVR/Revive · https://github.com/LibreVR/Revive/issues/1864 · https://github.com/LibreVR/Revive/issues/1747 · https://github.com/cfm-miku-en/Revived · https://github.com/Villagers654/RiftLift · https://github.com/TesseractCat/libovr-openxr-rs · https://github.com/fholger/vrperfkit
- https://github.com/HarlockBcn/loe2-i18n · https://github.com/lovemakerz/LoneEcho_2_Traduction_FR · https://www.nexusmods.com/games/loneecho2/mods
- https://github.com/Graicc/WriteAPI · https://github.com/NtsFranz/Spark · https://github.com/Dualgame/lone_echo_blender · https://github.com/Dualgame/pyoodle · https://github.com/konsti219/Lone-Echo-on-Linux
- https://github.com/EchoTools/EchoLoader · https://github.com/EchoTools/nevr-runtime · https://github.com/EchoTools/EchoXR · https://github.com/EchoTools/evrFileTools · https://github.com/EchoTools/SymbolPatch · https://github.com/Xenomega/EchoRelay

**Community reports**
- https://www.reddit.com/r/oculus/comments/zxgtbf/lone_echo_2_community_patch/ · https://www.reddit.com/r/EchoArena/comments/zxgswo/lone_echo_community_patch/ · https://x.com/Flat2VR/status/1608525996915060737
- https://www.reddit.com/r/oculus/comments/1k28zzv/lone_echo_2_community_patch_flagged_as_a_virus/ · https://www.reddit.com/r/oculus/comments/1ib4df6/
- https://www.reddit.com/r/oculus/comments/1u8wgs2/lone_echo_2_broken_main_menublack_screenliv_not/ · https://www.reddit.com/r/oculus/comments/1m57eul/lone_echo_2_broken_main_menu/
- https://www.reddit.com/r/virtualreality/comments/1ndbcfj/lone_echo_2_in_2025/ · https://www.reddit.com/r/virtualreality/comments/1ur38qx/ · https://www.reddit.com/r/virtualreality/comments/1oin316/ · https://www.reddit.com/r/virtualreality/comments/1d976n7/ · https://www.reddit.com/r/virtualreality/comments/1wu0dmf/
- https://www.reddit.com/r/LoneEcho2/comments/1t8izyz/ · https://www.reddit.com/r/LoneEcho2/comments/1t98ydh/
- https://steamcommunity.com/app/2580190/discussions/0/592888629473359322/

**Windows security, signing and tooling**
- https://learn.microsoft.com/en-us/windows/apps/develop/smart-app-control/overview · https://learn.microsoft.com/en-us/windows/apps/develop/smart-app-control/code-signing-for-smart-app-control · https://support.microsoft.com/en-us/topic/what-is-smart-app-control-285ea03d-fa88-4d56-882e-6698afdb7003 · https://www.bleepingcomputer.com/news/microsoft/windows-11-kb5079391-update-rolls-out-smart-app-control-improvements/
- https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation · https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options · https://signpath.org/terms.html · https://www.microsoft.com/en-us/wdsi/filesubmission
- https://learn.microsoft.com/en-us/defender-endpoint/attack-surface-reduction-rules-reference · https://learn.microsoft.com/en-us/windows/security/application-security/application-control/app-control-for-business/design/microsoft-recommended-driver-block-rules · https://learn.microsoft.com/en-us/windows/win32/dlls/secure-boot-and-appinit-dlls · https://learn.microsoft.com/en-us/windows/security/application-security/application-control/administrator-protection/
- https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order · https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-best-practices · https://learn.microsoft.com/en-us/windows/win32/procthread/process-security-and-access-rights · https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-movefileexw · https://learn.microsoft.com/en-us/windows/whats-new/removed-features · https://learn.microsoft.com/en-us/windows/win32/direct3d12/memory-management-strategies
- https://github.com/actions/runner-images/issues/14017 · https://github.com/ThirteenAG/Ultimate-ASI-Loader/issues/215 · https://github.com/cursey/safetyhook · https://github.com/TsudaKageyu/minhook · https://github.com/BasedInc/libhat · https://github.com/microsoft/detours

**Local evidence:** everything above can be re-derived by downloading the installers listed in section 4 and extracting the cabinet that follows the `MSCF` signature, for example with `cabextract`. Never run them.
