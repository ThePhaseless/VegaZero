#Requires -Version 7.2
# Drives the window of VegaZero.exe against the mock nvapi64.dll (tests/mock_nvapi).
# Same machine requirements as e2e.ps1, plus a desktop. -Shots names a folder for screenshots.
param(
    [Parameter(Mandatory)] [string] $Gui,
    [Parameter(Mandatory)] [string] $MockDll,
    [string] $Shots
)
$ErrorActionPreference = 'Stop'
Add-Type -Namespace VegaZero -Name User32 -MemberDefinition @'
[StructLayout(LayoutKind.Sequential)] public struct GuiThreadInfo {
    public int Size, Flags; public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret; public int Left, Top, Right, Bottom;
}
[DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo info);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, IntPtr process);
[DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")]
static extern IntPtr GetText(IntPtr window, uint message, IntPtr size, System.Text.StringBuilder text);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowW(string name, string title);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string name, string title);
[DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr window, uint message, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr window, int id);
[DllImport("user32.dll")] public static extern bool IsWindowEnabled(IntPtr window);
[DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int command);
[DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
[DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool repaint);
[DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr window);
[DllImport("user32.dll")] static extern int ReleaseDC(IntPtr window, IntPtr dc);
[DllImport("gdi32.dll")] static extern uint GetPixel(IntPtr dc, int x, int y);
public static IntPtr Window(string name, string title = null) { return FindWindowW(name, title); }
public static IntPtr Child(IntPtr parent, string name) { return FindWindowExW(parent, IntPtr.Zero, name, null); }
public static string Text(IntPtr window) {
    var text = new System.Text.StringBuilder(200000);
    GetText(window, 0x0D, (IntPtr)text.Capacity, text);
    return text.ToString();
}
public static string Pixels(IntPtr window) { // a diagonal line through the sign in the preview pictures
    var dc = GetDC(window); var pixels = new uint[80];
    for (var i = 0; i < pixels.Length; i++) pixels[i] = GetPixel(dc, 12 + i * 3 / 2, 8 + i);
    ReleaseDC(window, dc);
    return string.Join(" ", pixels);
}
public static IntPtr Focus(IntPtr window) {
    var info = new GuiThreadInfo(); info.Size = Marshal.SizeOf(info);
    return GetGUIThreadInfo(GetWindowThreadProcessId(window, IntPtr.Zero), ref info) ? info.Focus : IntPtr.Zero;
}
'@
$user32 = [VegaZero.User32]
$APPLY = 100; $REVERT = 101; $REFRESH = 102; $CLEAR_CACHE = 103; $PICKED_LABEL = 104; $PICKED = 105

function Shot([string] $name) {
    if (-not $Shots) { return }
    Start-Sleep -Milliseconds 300 # let the window finish drawing
    Add-Type -AssemblyName System.Drawing, System.Windows.Forms
    New-Item -ItemType Directory -Force $Shots | Out-Null
    $size = [Windows.Forms.Screen]::PrimaryScreen.Bounds.Size
    $image = [Drawing.Bitmap]::new($size.Width, $size.Height)
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $size)
    $image.Save((Join-Path $Shots "$name.png"))
}
function WaitFor([string] $what, [scriptblock] $test) {
    foreach ($try in 1..100) {
        if ($app.HasExited) { throw "VegaZero exited with code $($app.ExitCode) before: $what" }
        if (& $test) { Write-Host "  ok: $what"; return }
        Start-Sleep -Milliseconds 100
    }
    Shot 'timeout'
    throw "Timed out: $what"
}
function Click([int] $id) { $user32::PostMessageW($user32::GetDlgItem($window, $id), 0xF5, 0, 0) | Out-Null } # BM_CLICK
function PressInList([int] $key) { $user32::SendMessageW($lod, 0x100, $key, 0) | Out-Null } # WM_KEYDOWN
function Caption { $user32::Text($user32::GetDlgItem($window, $PICKED_LABEL)) }
function Pixels { $user32::Pixels($user32::GetDlgItem($window, $PICKED)) }
function Log { $user32::Text($log) }
function State { if (Test-Path $state) { Get-Content $state -Raw } else { '' } }

$dll = Join-Path $env:WINDIR 'System32\nvapi64.dll'
if (Test-Path $dll) { throw 'An nvapi64.dll is already installed; refusing to replace it.' }
$state = Join-Path ([IO.Path]::GetTempPath()) 'vegazero-mock-nvapi-gui.txt'
$env:VEGAZERO_MOCK_NVAPI_STATE = $state
Remove-Item $state -ErrorAction SilentlyContinue
Remove-Item -Recurse -Force (Join-Path $env:ProgramData 'VegaZero') -ErrorAction SilentlyContinue
# Junk next to the exe, under the names GDI+ goes by: loading either one would cost the window or its preview.
$planted = 'gdiplus.dll', 'WindowsCodecs.dll' | ForEach-Object { Join-Path (Split-Path (Resolve-Path $Gui)) $_ }
Copy-Item $MockDll $dll
try {
    Set-Content $planted 'not a DLL'
    $app = Start-Process $Gui -PassThru
    WaitFor 'the window opens' { $user32::Window('VegaZeroWindow') -ne 0 }
    $window = $user32::Window('VegaZeroWindow')
    WaitFor 'it has its controls' { $user32::Child($window, 'Edit') -ne 0 } # the log is created last
    $lod = $user32::Child($window, 'ComboBox')
    $log = $user32::Child($window, 'Edit')
    WaitFor 'it shows the status' { (Log) -match 'Preset: not applied' }
    WaitFor 'Revert is disabled without a backup' { -not $user32::IsWindowEnabled($user32::GetDlgItem($window, $REVERT)) }
    WaitFor 'the LOD list has the keyboard' { $user32::Focus($window) -eq $lod }
    WaitFor 'the preview is drawn' { (Caption) -eq '+0.500 (VEGA Patch)' -and (-split (Pixels) | Sort-Object -Unique).Count -gt 9 }
    Shot 'start'

    $first = Pixels
    PressInList 0x28 # VK_DOWN
    WaitFor 'picking another value changes the preview' { (Caption) -eq '+1.000' -and (Pixels) -ne $first }
    PressInList 0x26 # VK_UP
    WaitFor 'picking the first value again brings its preview back' { (Caption) -eq '+0.500 (VEGA Patch)' -and (Pixels) -eq $first }

    Click $APPLY
    WaitFor 'Apply reports success' { (Log) -match 'Preset: applied' }
    WaitFor 'the driver has the LOD bias' { (State) -match "user\t738e8f\t4" }
    WaitFor 'Revert is enabled' { $user32::IsWindowEnabled($user32::GetDlgItem($window, $REVERT)) }
    Shot 'applied'

    PressInList 0x23 # VK_END: +3.000
    WaitFor 'the preview shows +3.000' { (Caption) -like '+3.000*' }
    Click $CLEAR_CACHE
    WaitFor 'clearing the cache asks first' { $user32::Window('#32770', 'VegaZero') -ne 0 }
    Shot 'question'
    WaitFor 'No closes the question' {
        $question = $user32::Window('#32770', 'VegaZero')
        # Again on every try: a question that is still opening ignores the click.
        if ($question -ne 0) { $user32::PostMessageW($user32::GetDlgItem($question, 7), 0xF5, 0, 0) | Out-Null } # IDNO
        $question -eq 0
    }
    WaitFor 'No cancels' { (Log) -match '(?s)Cancelled\..*---- Status ----.*Preset: applied' }
    WaitFor 'the picked LOD bias stays picked' { $user32::SendMessageW($lod, 0x147, 0, 0) -eq 3 } # CB_GETCURSEL

    $user32::SendMessageW($log, 0x102, 1, 0) | Out-Null # WM_CHAR: Ctrl+A
    WaitFor 'Ctrl+A selects the whole log' {
        $selection = [long] $user32::SendMessageW($log, 0xB0, 0, 0) # EM_GETSEL: start, end
        ($selection -band 0xFFFF) -eq 0 -and ($selection -shr 16) -ge (Log).Length
    }

    $button = $user32::GetDlgItem($window, $CLEAR_CACHE)
    WaitFor 'the clicked button has the keyboard again' { $user32::Focus($window) -eq $button }
    $user32::ShowWindow($window, 6) | Out-Null # SW_MINIMIZE
    WaitFor 'it minimizes' { $user32::IsIconic($window) }
    $user32::ShowWindow($window, 9) | Out-Null # SW_RESTORE
    WaitFor 'the keyboard returns to the same button' { $user32::Focus($window) -eq $button }

    Click $REFRESH
    WaitFor 'Refresh puts the applied value back, in the preview too' { (Caption) -eq '+0.500 (VEGA Patch)' }

    Click $REVERT
    WaitFor 'Revert reports success' { (Log) -match '(?s)---- Revert ----.*Preset: not applied' }
    WaitFor 'the driver has no user values' { (State) -notmatch 'user\t' }
    Shot 'reverted'

    $user32::MoveWindow($window, 0, 0, 640, 360, $true) | Out-Null
    WaitFor 'a low window leaves the preview out' { -not $user32::IsWindowVisible($user32::GetDlgItem($window, $PICKED)) }

    $user32::PostMessageW($window, 0x10, 0, 0) | Out-Null # WM_CLOSE
    if (-not $app.WaitForExit(5000) -or $app.ExitCode) { throw 'The window did not close cleanly' }
} finally {
    if ($app -and -not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
    Remove-Item $dll -Force
    Remove-Item $planted -Force -ErrorAction SilentlyContinue
}
Write-Host 'All window checks passed.'
