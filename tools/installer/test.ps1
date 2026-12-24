# Installs the app, checks it, updates it over itself and removes it. ONLY FOR A VIRTUAL MACHINE: it refuses to run elsewhere.
param([Parameter(Mandatory)][string]$Setup)
$ErrorActionPreference = 'Stop'
$computer = Get-CimInstance Win32_ComputerSystem
if ("$($computer.Manufacturer) $($computer.Model)" -notmatch 'VirtualBox|VMware|Virtual Machine|QEMU') {
    throw "This is not a virtual machine ($($computer.Manufacturer) $($computer.Model)): nothing was done."
}

$script:failed = 0
function Check([string]$What, [bool]$Passed, $Found) {
    if ($Passed) { "ok      $What" } else { $script:failed++; "FAILED  ${What}: $Found" }
}
function Invoke-Setup([string]$Program, [string[]]$More) {
    $process = Start-Process $Program (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') + $More) -PassThru -Wait
    $process.ExitCode
}

$folder = "$env:ProgramFiles\RustyServices"
$shortcut = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\RustyServices.lnk"
$entries = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
function Get-EntryCount { @(Get-ItemProperty $entries | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq 'RustyServices' }).Count }

$other = Join-Path $env:TEMP 'rsvc-elsewhere'
$code = Invoke-Setup $Setup "/DIR=`"$other`""
Check 'it refuses any other folder' ($code -ne 0 -and -not (Test-Path "$other\rsvc-app.exe") -and (Get-EntryCount) -eq 0) $code
$code = Invoke-Setup $Setup @()
Check 'it installs' ($code -eq 0) $code
$files = (Get-ChildItem $folder -File | Sort-Object Name).Name -join ' '
Check '  only the expected files' ($files -eq 'LICENSE.txt rsvc-app.exe rsvc-helper.exe THIRD-PARTY.txt unins000.dat unins000.exe') $files
Check '  in the Start menu' (Test-Path $shortcut) $shortcut
Check '  among the installed apps, once' ((Get-EntryCount) -eq 1) (Get-EntryCount)

# Nobody but Windows and the administrators can replace the files.
$trusted = 'S-1-5-18', 'S-1-5-32-544', 'S-1-3-0', 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464'
$write = [Security.AccessControl.FileSystemRights]'WriteData, AppendData, Delete, DeleteSubdirectoriesAndFiles, ChangePermissions, TakeOwnership'
$open = foreach ($path in @($folder) + (Get-ChildItem $folder -File).FullName) {
    (Get-Acl $path).GetAccessRules($true, $true, [Security.Principal.SecurityIdentifier]) |
        Where-Object { $_.AccessControlType -eq 'Allow' -and $_.IdentityReference.Value -notin $trusted -and ($_.FileSystemRights -band $write) } |
        ForEach-Object { "$path $($_.IdentityReference) $($_.FileSystemRights)" }
}
Check '  a normal user cannot replace the files' (-not $open) ($open -join '; ')

$process = Start-Process "$folder\rsvc-helper.exe" -PassThru -Wait
Check 'the installed helper starts, and refuses to work without the app' ($process.ExitCode -eq 2) $process.ExitCode
$app = Start-Process "$folder\rsvc-app.exe" -PassThru
Start-Sleep 8
$app.Refresh()
$window = if ($app.HasExited) { "ended with $($app.ExitCode)" } else { "'$($app.MainWindowTitle)'" }
# It depends on the graphics of the machine, not on the installer.
"info    the app after 8 seconds: $window"

$code = Invoke-Setup $Setup @()
Check 'it installs again over itself, with the app open' ($code -eq 0) $code
Check '  still once among the installed apps' ((Get-EntryCount) -eq 1) (Get-EntryCount)
$app.Refresh()
Check '  the open app was closed, or its file could not be replaced' $app.HasExited 'still open'
if (-not $app.HasExited) { Stop-Process $app -Force; $app.WaitForExit() }

$code = Invoke-Setup "$folder\unins000.exe" @()
$end = (Get-Date).AddSeconds(20)
# The uninstaller goes on for a moment in a copy of itself.
while ((Test-Path $folder) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 300 }
Check 'it is removed' ($code -eq 0) $code
Check '  with nothing left' (-not (Test-Path $folder) -and -not (Test-Path $shortcut) -and (Get-EntryCount) -eq 0) "$(Test-Path $folder) $(Test-Path $shortcut) $((Get-EntryCount))"
if ($script:failed) { "`nTOTAL: $script:failed FAILED"; exit 1 }
"`nTOTAL: everything passed"
exit 0
