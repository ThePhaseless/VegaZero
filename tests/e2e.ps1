#Requires -Version 7.2
# End-to-end test of vegazero-cli.exe against the mock nvapi64.dll (tests/mock_nvapi).
# Needs an elevated shell on a disposable Windows machine without an NVIDIA driver (e.g. a CI runner):
# it copies the mock into System32, deletes %ProgramData%\VegaZero* and empties NVIDIA's shader cache.
param(
    [Parameter(Mandatory)] [string] $Cli,
    [Parameter(Mandatory)] [string] $MockDll
)
$ErrorActionPreference = 'Stop'

$system32Dll = Join-Path $env:WINDIR 'System32\nvapi64.dll'
if (Test-Path $system32Dll) {
    $description = (Get-Item $system32Dll).VersionInfo.FileDescription
    if ($description) { throw "A real nvapi64.dll ($description) is installed; refusing to replace it." }
}
Copy-Item $MockDll $system32Dll -Force
try {

$state = Join-Path ([IO.Path]::GetTempPath()) 'vegazero-mock-nvapi.txt'
$env:VEGAZERO_MOCK_NVAPI_STATE = $state
$data = Join-Path $env:ProgramData 'VegaZero'
Remove-Item -Recurse -Force $data, "$data.untrusted-*" -ErrorAction SilentlyContinue
Remove-Item -Force $state -ErrorAction SilentlyContinue

$script:failures = 0
function Invoke-Cli([string[]] $arguments) {
    $output = (& $Cli @arguments 2>&1 | Out-String)
    $code = $LASTEXITCODE
    Write-Host "> vegazero-cli $($arguments -join ' ')  [exit $code]"
    Write-Host $output
    return [pscustomobject]@{ Code = $code; Out = $output }
}
function Expect([bool] $condition, [string] $what) {
    if ($condition) { Write-Host "  ok: $what" } else { Write-Host "  FAILED: $what"; $script:failures++ }
}
function MovedFolders { Get-ChildItem $env:ProgramData -Directory -Filter 'VegaZero.untrusted-*' }
function State { if (Test-Path $state) { Get-Content $state -Raw } else { '' } }

$r = Invoke-Cli @('status')
Expect ($r.Code -eq 0) 'status succeeds'
Expect ($r.Out -match 'Preset: not applied') 'status reports not applied'

$r = Invoke-Cli @('apply', '-y')
Expect ($r.Code -eq 0) 'apply succeeds'
Expect (Test-Path (Join-Path $data 'backup.txt')) 'backup written'
Expect (Test-Path (Join-Path $data 'driver-settings-before-vegazero.bin')) 'full driver backup written'
Expect ((State) -match "user\t738e8f\t4") 'LOD bias +0.5 saved'
Expect ((State) -match "user\tce2691\t14") 'texture quality High performance saved'

$r = Invoke-Cli @('status')
Expect ($r.Out -match 'Preset: applied \(same values as VEGA Patch 1.2.0\)') 'status reports applied'

$r = Invoke-Cli @('apply', '--lod-bias', '1', '-y')
Expect ($r.Code -eq 0) 'apply with custom LOD bias succeeds'
Expect ((State) -match "user\t738e8f\t8") 'LOD bias +1.0 saved'

$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0) 'revert succeeds'
Expect (-not ((State) -match 'user')) 'no user values left'
Expect ((State) -match "pre\tce2691\t0") 'predefined value untouched'
Expect (-not (Test-Path (Join-Path $data 'backup.txt'))) 'backup retired'
Expect ((Get-ChildItem $data -Filter 'backup-reverted-*.txt').Count -ge 1) 'retired backup archived'

$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0 -and $r.Out -match 'Nothing to revert') 'second revert is a no-op'

$env:VEGAZERO_MOCK_NVAPI_DENY_SAVE = '1'
$r = Invoke-Cli @('apply', '-y')
Remove-Item Env:\VEGAZERO_MOCK_NVAPI_DENY_SAVE
Expect ($r.Code -eq 1) 'apply fails when the driver refuses to save'
Expect ($r.Out -match 'administrator') 'failure mentions administrator rights'
Expect ($r.Out -match 'Nothing was changed') 'failure says nothing was changed'
Expect (-not (Test-Path (Join-Path $data 'backup.txt'))) 'no backup is left behind'
Expect (-not ((State) -match 'user')) 'state unchanged after failed apply'
$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0 -and $r.Out -match 'Nothing to revert') 'revert after failed apply has nothing to do'

$r = Invoke-Cli @('apply', '-y')
$r = Invoke-Cli @('restore-driver-backup', '-y')
Expect ($r.Code -eq 0) 'restore-driver-backup succeeds'
Expect (-not ((State) -match 'user')) 'full restore removed the preset'
Expect (-not (Test-Path (Join-Path $data 'backup.txt'))) 'full restore retired the backup'

Set-Content -Path $state -Value "profile`tBase Profile`t1" -NoNewline
$r = Invoke-Cli @('apply', '-y')
Expect ($r.Code -eq 0 -and (State) -match 'Lone Echo II \(VegaZero\)') 'missing profile is created'
$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0 -and -not ((State) -match 'VegaZero')) 'created profile is removed on revert'

# The game moves to a profile of the user's own: Revert removes VegaZero's profile and leaves the user's value.
Set-Content -Path $state -Value "profile`tBase Profile`t1" -NoNewline
$r = Invoke-Cli @('apply', '-y')
$moved = (State) -replace "app`tloneecho2.exe`n", ''
Set-Content -Path $state -Value "${moved}profile`tMine`t0`napp`tloneecho2.exe`nuser`t738e8f`tfffffff8`n" -NoNewline
$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0 -and -not ((State) -match 'VegaZero')) 'created profile is found by name and removed'
Expect ((State) -match "Mine\t0\napp\tloneecho2.exe\nuser\t738e8f\tfffffff8") "the user's own profile is untouched"

# A damaged backup.txt: every command says so, and restore-driver-backup is the way out.
$game = "profile`tBase Profile`t1`nprofile`tLone Echo II`t1`napp`tloneecho2.exe`n"
$backup = Join-Path $data 'backup.txt'
$fullCopy = Join-Path $data 'driver-settings-before-vegazero.bin'
Set-Content -Path $state -Value $game -NoNewline
$r = Invoke-Cli @('apply', '-y')
Set-Content -Path $backup -Value 'format=1' -NoNewline
$r = Invoke-Cli @('status')
Expect ($r.Out -match 'Backup: damaged' -and $r.Out -notmatch 'Backup: none') 'status reports the damaged backup'
$r = Invoke-Cli @('apply', '-y')
Expect ($r.Code -eq 1 -and $r.Out -match 'restore-driver-backup') 'apply refuses and names the way out'
$r = Invoke-Cli @('restore-driver-backup', '-y')
Expect ($r.Code -eq 0 -and -not ((State) -match 'user')) 'restore-driver-backup succeeds with a damaged backup'
Expect (-not (Test-Path $backup)) 'the damaged backup is archived'

# Deleting backup.txt and applying again must not replace the clean full copy with VegaZero's values.
$r = Invoke-Cli @('apply', '-y')
Remove-Item $backup
$r = Invoke-Cli @('apply', '--lod-bias', '1', '-y')
Expect ($r.Code -eq 0 -and (Get-Content $fullCopy -Raw) -notmatch 'user') 'the clean full copy is kept'
$r = Invoke-Cli @('restore-driver-backup', '-y')
Expect ($r.Code -eq 0 -and -not ((State) -match 'user')) 'the clean full copy restores the original values'

$r = Invoke-Cli @('apply', '--lod-bias', '7', '-y')
Expect ($r.Code -eq 2) 'out-of-range LOD bias is rejected'

# The data folder must be changeable only by administrators.
$acl = Get-Acl $data
Expect $acl.AreAccessRulesProtected 'data folder does not inherit permissions'
Expect ($acl.Owner -match 'Administrators') 'data folder is owned by Administrators'
$write = [System.Security.AccessControl.FileSystemRights]::Write
$usersCanWrite = $acl.Access | Where-Object {
    $_.AccessControlType -eq 'Allow' -and $_.IdentityReference -notmatch 'Administrators|SYSTEM' -and ($_.FileSystemRights -band $write)
}
Expect (-not $usersCanWrite) 'only administrators can write to the data folder'

# A folder others can change is not used, not even when it cannot be renamed because a planted file is in use.
Remove-Item -Recurse -Force $data
New-Item -ItemType Directory $data | Out-Null
Set-Content -Path $fullCopy -Value 'planted'
Set-Content -Path $state -Value $game -NoNewline
$inUse = [IO.File]::Open($fullCopy, 'Open', 'Read', 'Read')
foreach ($try in 'first', 'second') {
    $r = Invoke-Cli @('apply', '-y')
    Expect ($r.Code -eq 1 -and $r.Out -match 'could not be renamed') "apply refuses a folder it cannot rename ($try try)"
    Expect (-not ((State) -match 'user')) "nothing was applied from that folder ($try try)"
}
$inUse.Close()
$r = Invoke-Cli @('apply', '-y')
Expect ($r.Code -eq 0 -and $r.Out -match 'was renamed to') 'apply renames a folder others can change'
$moved = @(MovedFolders)
Expect ($moved.Count -eq 1 -and (Get-ChildItem $moved | Get-Content -Raw) -match 'planted') 'the planted file is in the renamed folder'
Expect ((Get-Content $fullCopy -Raw) -match 'Lone Echo II') 'the new folder has a real copy of the settings'
Expect ((Get-Acl $data).AreAccessRulesProtected) 'the new folder does not inherit permissions'
$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0) 'revert succeeds in the new folder'

# A folder that others can change and that holds a backup: status leaves it in place, Revert says where the backup went.
MovedFolders | Remove-Item -Recurse -Force
$r = Invoke-Cli @('apply', '-y')
icacls $data /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null # BUILTIN\Users
$r = Invoke-Cli @('status')
Expect ($r.Code -eq 0 -and $r.Out -match 'can change') 'status warns about a folder others can change'
Expect ($r.Out -match 'Backup: original values saved') 'status still shows the backup in it'
Expect (-not (MovedFolders)) 'status does not rename the folder'
$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 1 -and $r.Out -match 'holds a backup\.txt') 'revert refuses and names the old backup'
Expect ((State) -match "user\t738e8f\t4") 'the refused revert leaves the values'
MovedFolders | ForEach-Object { Copy-Item (Join-Path $_.FullName 'backup.txt') $data }
$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0 -and -not ((State) -match 'user')) 'revert works with the copied backup'
MovedFolders | Remove-Item -Recurse -Force

# A file a standard user planted in a good folder is not used.
Set-Content -Path $backup -Value 'planted'
icacls $backup /setowner '*S-1-5-32-545' | Out-Null
$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0 -and $r.Out -match 'Nothing to revert') 'a planted backup is not used'
Expect (@(Get-ChildItem $data -Filter 'backup.txt.untrusted-*').Count -eq 1) 'the planted backup is renamed'
$r = Invoke-Cli @('status')
Expect ($r.Out -notmatch 'WARNING') 'status has no warnings once the folder is set up'

# A backup.txt written by a C++ build of VegaZero.
$r = Invoke-Cli @('apply', '-y')
Copy-Item (Join-Path $PSScriptRoot 'fixtures/applied.txt') $backup # overwriting keeps the file's owner
Set-Content -Path $state -Value "${game}pre`tce2691`t0`nuser`t638e8f`t0`nuser`t738e8f`t4`nuser`tce2691`t14`nuser`t10d48a85`t8`n" -NoNewline
$r = Invoke-Cli @('revert', '-y')
$userLines = (State) -split "`n" -match '^user'
Expect ($r.Code -eq 0 -and ($userLines -join '|') -eq "user`t738e8f`tfffffff8") 'a C++ backup restores the original values'
Expect ((State) -match "pre\tce2691\t0") 'and leaves the predefined value'

# A driver without one of the settings: Apply refuses, Revert still works.
Set-Content -Path $state -Value $game -NoNewline
$env:VEGAZERO_MOCK_NVAPI_UNKNOWN_SETTING = '738e8f'
$r = Invoke-Cli @('apply', '-y')
Expect ($r.Code -eq 1 -and $r.Out -match '0x00738E8F') 'apply names the setting the driver does not have'
Expect (-not (Test-Path $backup) -and -not ((State) -match 'user')) 'and changes nothing'
Remove-Item Env:\VEGAZERO_MOCK_NVAPI_UNKNOWN_SETTING
$r = Invoke-Cli @('apply', '-y')
Expect ($r.Code -eq 0) 'apply succeeds when the driver has every setting'
$env:VEGAZERO_MOCK_NVAPI_UNKNOWN_SETTING = '738e8f'
$r = Invoke-Cli @('revert', '-y')
Remove-Item Env:\VEGAZERO_MOCK_NVAPI_UNKNOWN_SETTING
Expect ($r.Code -eq 0 -and -not ((State) -match 'user')) 'revert works on a driver without the setting'

# A Revive/Revived launch entry left pointing at VEGA's launcher is reported as active.
$revived = Join-Path $env:ProgramFiles 'Revived'
$createdRevived = -not (Test-Path $revived)
New-Item -ItemType Directory -Force $revived | Out-Null
Set-Content -Path (Join-Path $revived 'revive.vrmanifest') -Value '{"applications":[{"arguments":"/app ready-at-dawn-lone-echo-2 \"Software\\ready-at-dawn-lone-echo-2\\bin\\win10\\VEGAPatchlauncher.exe\""}]}'
$r = Invoke-Cli @('status')
Expect ($r.Out -match 'Revive/Revived found') 'Revive/Revived install is detected'
Expect ($r.Out -match 'WARNING: VEGA Patch: Revive/Revived starts VEGA') "Revive's VEGA launcher entry is reported"
if ($createdRevived) { Remove-Item -Recurse -Force $revived } else { Remove-Item -Force (Join-Path $revived 'revive.vrmanifest') }

$gameFolder = Join-Path ([IO.Path]::GetTempPath()) 'vegazero-gra-żółć' # letters outside the runner's code page
New-Item -ItemType Directory -Force $gameFolder | Out-Null
Set-Content -Path (Join-Path $gameFolder 'loneecho2.exe') -Value ''
$r = Invoke-Cli @('status', '--game-exe', (Join-Path $gameFolder 'loneecho2.exe'))
Expect ($r.Code -eq 0 -and $r.Out -match 'Game found: .*vegazero-gra-') '--game-exe accepts a non-ASCII path'
Remove-Item -Recurse -Force $gameFolder

$r = Invoke-Cli @('status', '--game-exe', 'C:\does-not-exist\loneecho2.exe')
Expect ($r.Code -eq 2) '--game-exe rejects a missing file'

# A profile that lists the full path of the game wins over NVIDIA's, which lists only the file name.
New-Item -ItemType Directory -Force $gameFolder | Out-Null
$gameExe = Join-Path $gameFolder 'loneecho2.exe'
$otherExe = Join-Path $gameFolder 'other.exe'
Set-Content -Path $gameExe, $otherExe -Value ''
Set-Content -Path $state -Value "${game}profile`tMine`t0`napp`t$gameExe`n" -NoNewline
$r = Invoke-Cli @('apply', '--game-exe', $gameExe, '-y')
Expect ($r.Code -eq 0 -and (State) -match "Lone Echo II\t1\napp\tloneecho2.exe\nprofile\tMine\t0\napp\t[^\n]+\nuser\t") 'apply writes only to the profile with the full path'
$r = Invoke-Cli @('revert', '-y')
Expect ($r.Code -eq 0 -and -not ((State) -match 'user\t')) 'revert restores that profile'
$r = Invoke-Cli @('status', '--game-exe', $otherExe)
Expect ($r.Code -eq 2) '--game-exe rejects a file with another name'
Remove-Item -Recurse -Force $gameFolder

# Clearing the shader cache never reaches through a link.
$nvidia = Join-Path $env:LOCALAPPDATA 'NVIDIA'
$createdNvidia = -not (Test-Path $nvidia)
$cache = Join-Path $nvidia 'DXCache'
$outside = Join-Path ([IO.Path]::GetTempPath()) 'vegazero-outside'
$outsideFile = Join-Path $outside 'keep.txt'
$readOnly = Join-Path $cache 'read-only.bin'
New-Item -ItemType Directory -Force (Join-Path $cache 'folder'), $outside | Out-Null
Set-Content -Path $outsideFile, $readOnly, (Join-Path $cache 'folder\file.bin') -Value 'x'
Set-ItemProperty $readOnly IsReadOnly $true
New-Item -ItemType Junction (Join-Path $cache 'link') -Target $outside | Out-Null
$r = Invoke-Cli @('clear-shader-cache', '-y')
Expect ($r.Code -eq 0 -and (Test-Path $cache) -and -not (Get-ChildItem $cache -Force)) 'the shader cache is emptied'
Expect (Test-Path $outsideFile) 'a file behind a link in the cache is kept'
Remove-Item -Recurse -Force $cache
New-Item -ItemType Junction $cache -Target $outside | Out-Null
$r = Invoke-Cli @('clear-shader-cache', '-y')
Expect ($r.Code -eq 1 -and $r.Out -match 'is a link') 'a cache folder that is a link is refused'
Expect (Test-Path $outsideFile) 'the file in the linked folder is kept'
[IO.Directory]::Delete($cache) # the junction only
Remove-Item -Recurse -Force $outside
if ($createdNvidia) { Remove-Item -Recurse -Force $nvidia }

} finally {
    Remove-Item $system32Dll -Force -ErrorAction SilentlyContinue
}
if ($script:failures) { throw "$script:failures end-to-end check(s) failed" }
Write-Host 'All end-to-end checks passed.'
exit 0
