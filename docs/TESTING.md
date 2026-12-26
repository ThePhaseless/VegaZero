# Testing VegaZero on your PC

This guide checks that VegaZero changes the NVIDIA settings safely and whether those settings help Lone Echo II on
your hardware. It takes about 30 to 45 minutes with the headset.

## 1. Before changing anything

1. Run `VegaZero.exe` and allow the administrator prompt. The window shows the status.
2. Click in the log, press Ctrl+A then Ctrl+C, and save the text. It shows your GPU, driver, the current values
   on the "Lone Echo II" profile and any VEGA Patch leftovers.
3. If the status shows a **WARNING** about VEGA Patch, stop and report it before going further.

## 2. Baseline run (A)

1. Start Lone Echo II the way you normally do.
2. Turn on a performance overlay for the VR runtime the game ends up on:
   - Meta app over Link/Air Link: Oculus Debug Tool → Performance HUD → "Performance Summary".
   - Virtual Desktop, including Revive/Revived in OpenXR mode on VDXR: Virtual Desktop's performance overlay.
   - SteamVR, i.e. Revive/Revived in OpenVR mode or OpenXR with SteamVR as the runtime: fpsVR, or SteamVR
     Settings → Developer → Advanced Frame Timing.
   Revived picks OpenXR by itself whenever an OpenXR runtime is installed; its log
   (`%LOCALAPPDATA%\Revived\ReviveInjector.txt`, or `...\Revive\...` for upgraded installs) says which.
3. Load the same save each time and pick an area with texture pop-in. Outdoor areas are the worst.
4. Play about 3 minutes on a fixed route and note:
   - frame time or FPS, and dropped/reprojected frames
   - GPU memory in Task Manager (Performance → GPU → Dedicated GPU memory)
   - how many textures stay blurry or pop in late at 3 or 4 fixed spots
   - how sharp the menus and text look
5. Quit the game.

## 3. VEGA settings run (B)

1. In VegaZero, keep LOD bias at **+0.500 (VEGA Patch)** and click **Apply**.
2. Click **Clear shader cache**. Some DirectX 12 games only pick up texture filtering changes after it.
3. Start the game again (it must be restarted) and repeat the same route, noting the same things.

## 4. Check whether the setting reaches the game

1. Choose **+3.000 (very blurry; shows the setting works)**, click **Apply**, click **Clear shader cache**, and
   restart the game. Without clearing the cache, the game may keep its old filtering, and the setting would wrongly
   seem to have no effect.
2. Textures should look clearly blurry. If they look the same as in run A, the driver override does not reach the
   game on your driver, and the VEGA settings cannot help on your PC. That result is worth reporting too.

## 5. Undo

1. Close the game, click **Revert**, then **Clear shader cache**. The status should show the same values as in step 1.
2. Start the game once more to confirm it looks like run A.

## What to send back

Post the results in a GitHub issue. Issues are public, so first remove your Windows user name from every path,
including in the status text and the files you attach. Don't attach game files, Meta manifests or VEGA Patch files.

- The status text from steps 1 and 5
- Your numbers for A and B, and whether +3.0 was visibly blurry
- How you launch the game and which headset. For Revive/Revived: which one and its version, OpenVR or OpenXR mode,
  the runtime (SteamVR, VDXR or Meta), and `ReviveInjector.txt` from the folder above
- Anything odd: errors in the VegaZero log, crashes, settings that did not come back after Revert
- `%ProgramData%\VegaZero\vegazero.log` if something failed
