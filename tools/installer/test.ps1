# Installs the app, checks it, updates it over itself and removes it. ONLY FOR A VIRTUAL MACHINE: it refuses to run elsewhere.
# -Previous is the installer of the last version called RustyServices, 0.2.0.
param([Parameter(Mandatory)][string]$Setup, [string]$Previous)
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

$folder = "$env:ProgramFiles\RustyWinAdmin"
$shortcut = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\RustyWinAdmin.lnk"
$entries = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*'
function Get-EntryCount { @(Get-ItemProperty $entries | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -eq 'RustyWinAdmin' }).Count }

$other = Join-Path $env:TEMP 'rsvc-elsewhere'
$code = Invoke-Setup $Setup "/DIR=`"$other`""
Check 'it refuses any other folder' ($code -ne 0 -and -not (Test-Path "$other\rsvc-app.exe") -and (Get-EntryCount) -eq 0) $code
$code = Invoke-Setup $Setup @()
Check 'it installs' ($code -eq 0) $code
$files = (Get-ChildItem $folder -File | Sort-Object Name).Name -join ' '
Check '  only the expected files' ($files -eq 'LICENSE.txt rsvc-app.exe rsvc-helper.exe rsvc-launcher.exe THIRD-PARTY.txt unins000.dat unins000.exe') $files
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

# In place of the Windows consoles.
Add-Type -Namespace Rsvc -Name Token -MemberDefinition @'
[DllImport("advapi32.dll", SetLastError = true)] static extern bool OpenProcessToken(IntPtr process, uint access, out IntPtr token);
[DllImport("advapi32.dll", SetLastError = true)] static extern bool GetTokenInformation(IntPtr token, int kind, out int value, int size, out int length);
public static int ElevationType() {
    IntPtr token; int value, length;
    if (!OpenProcessToken(System.Diagnostics.Process.GetCurrentProcess().Handle, 8, out token) || !GetTokenInformation(token, 18, out value, 4, out length))
        throw new System.ComponentModel.Win32Exception();
    return value;
}
'@
$association = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey('SOFTWARE\Classes\MSCFile\shell\open\command', $true)
function Get-Association { "$($association.GetValueKind('')) $($association.GetValue('', $null, 'DoNotExpandEnvironmentNames'))" }
function Invoke-Helper([string]$Argument) { (Start-Process "$folder\rsvc-helper.exe" $Argument -PassThru -Wait).ExitCode }
# Opens something and says which program shows it: the first of the two, and nothing else, after the launcher has ended.
function Get-Opened([string]$File, [string[]]$Arguments) {
    $more = if ($Arguments) { @{ ArgumentList = $Arguments } } else { @{} }
    Start-Process $File @more
    $end = (Get-Date).AddSeconds(20)
    do {
        Start-Sleep -Milliseconds 500
        $found = @(Get-Process 'rsvc-app', 'mmc' -ErrorAction SilentlyContinue)
    } while (((Get-Date) -lt $end) -and (-not $found -or (Get-Process 'rsvc-launcher' -ErrorAction SilentlyContinue)))
    # What the launcher tried first may have ended in the meantime.
    Start-Sleep 1
    $found = @(Get-Process 'rsvc-app', 'mmc' -ErrorAction SilentlyContinue)
    $lines = @($found | ForEach-Object { (Get-CimInstance Win32_Process -Filter "ProcessId=$($_.Id)").CommandLine })
    $found | Stop-Process -Force -ErrorAction SilentlyContinue
    $found | ForEach-Object { [void]$_.WaitForExit(10000) }
    [pscustomobject]@{ Name = ($found.Name | Sort-Object) -join ' '; Line = $lines -join ' ; ' }
}
$system = "$env:windir\system32"
$before = Get-Association
Check 'the consoles of Windows are as in a new Windows' ($before -eq 'ExpandString %SystemRoot%\system32\mmc.exe "%1" %*') $before
$opened = Get-Opened "$system\services.msc"
Check '  and they open' ($opened.Name -eq 'mmc') $opened

$association.SetValue('', 'C:\Windows\notepad.exe "%1"', 'String')
$code = Invoke-Helper '--consoles=both'
Check 'the choice of another program is not replaced' ($code -ne 0 -and (Get-Association) -eq 'String C:\Windows\notepad.exe "%1"') "$code $(Get-Association)"
$association.SetValue('', '%SystemRoot%\system32\mmc.exe "%1" %*', 'ExpandString')

$copy = Join-Path $env:TEMP 'rsvc-copy'
Copy-Item $folder $copy -Recurse
$code = (Start-Process "$copy\rsvc-helper.exe" '--consoles=both' -PassThru -Wait).ExitCode
Check 'a copy in another folder cannot replace them' ($code -ne 0 -and (Get-Association) -eq $before) "$code $(Get-Association)"
Remove-Item $copy -Recurse -Force

$code = Invoke-Helper '--consoles=both'
$ours = "ExpandString `"$folder\rsvc-launcher.exe`" --consoles=both `"%1`" %*"
Check 'the app takes the place of the consoles' ($code -eq 0 -and (Get-Association) -eq $ours) "$code $(Get-Association)"
# 2: this user normally has fewer rights, so the launcher has to leave the consoles to Windows.
$raised = [Rsvc.Token]::ElevationType() -eq 2
"info    the test runs with rights given by the permission prompt: $raised"
$expected = if ($raised) { 'mmc' } else { 'rsvc-app' }
$opened = Get-Opened "$system\services.msc"
Check "  services.msc opens $expected" ($opened.Name -eq $expected -and ($raised -or $opened.Line -notmatch '--tasks')) $opened
$opened = Get-Opened "$system\taskschd.msc" '/s'
Check "  taskschd.msc opens $expected, on the tasks" ($opened.Name -eq $expected -and ($raised -or $opened.Line -match '--tasks')) $opened
$opened = Get-Opened 'services.msc'
Check "  without the folder too, as in Win+R" ($opened.Name -eq $expected) $opened
$opened = Get-Opened "$system\services.msc" '/computer=localhost'
Check '  the services of another computer stay to Windows' ($opened.Name -eq 'mmc' -and $opened.Line -match '/computer=localhost') $opened
if (-not $raised) {
    $first = Start-Process "$folder\rsvc-app.exe" -PassThru
    Start-Sleep 8
    foreach ($file in 'services.msc', 'taskschd.msc') {
        Start-Process "$system\$file"
        Start-Sleep 7 # longer than the second copy waits for an answer
    }
    $open = @(Get-Process 'rsvc-app', 'mmc' -ErrorAction SilentlyContinue)
    Check '  with the app already open there is still one window' ($open.Count -eq 1 -and $open[0].Id -eq $first.Id) ($open | ForEach-Object { "$($_.Name) $($_.Id)" })
    $open | Stop-Process -Force
}
# One at a time they would take too long, and what matters is that each gets its own file.
$others = @(Get-ChildItem $system -Filter *.msc -File | Where-Object { $_.Name -notin 'services.msc', 'taskschd.msc' })
$others | ForEach-Object { Start-Process $_.FullName '/s' }
$end = (Get-Date).AddSeconds(40)
do {
    Start-Sleep 1
    $lines = @(Get-CimInstance Win32_Process -Filter "Name='mmc.exe'").CommandLine
    $missing = @($others | Where-Object { $name = $_.Name; -not ($lines -match "\\$([regex]::Escape($name))`" /s") }).Name
} while ($missing -and (Get-Date) -lt $end)
Check "  the other $($others.Count) consoles open as before" (-not $missing -and -not (Get-Process 'rsvc-app' -ErrorAction SilentlyContinue)) ($missing -join ' ')
Get-Process 'mmc' -ErrorAction SilentlyContinue | Stop-Process -Force

# One without the other.
foreach ($only in @{ Choice = 'services'; File = 'services.msc'; Other = 'taskschd.msc' }, @{ Choice = 'tasks'; File = 'taskschd.msc'; Other = 'services.msc' }, @{ Choice = 'events'; File = 'eventvwr.msc'; Other = 'services.msc' }) {
    $code = Invoke-Helper "--consoles=$($only.Choice)"
    $opened = Get-Opened "$system\$($only.File)"
    $other = Get-Opened "$system\$($only.Other)"
    Check "  only the $($only.Choice): $($only.File) opens $expected, $($only.Other) opens mmc" ($code -eq 0 -and $opened.Name -eq $expected -and $other.Name -eq 'mmc') "$code $opened $other"
}
[void](Invoke-Helper '--consoles=both')

# An app that cannot start: its file is replaced for a moment with a program that ends with an error.
if (-not $raised) {
    Move-Item "$folder\rsvc-app.exe" "$folder\rsvc-app.kept"
    Copy-Item "$folder\rsvc-helper.exe" "$folder\rsvc-app.exe"
    $opened = Get-Opened "$system\services.msc"
    Check '  if the app does not start, the console opens' ($opened.Name -eq 'mmc') $opened
    Remove-Item "$folder\rsvc-app.exe"
    $opened = Get-Opened "$system\services.msc"
    Check '  if the app is missing, the console opens' ($opened.Name -eq 'mmc') $opened
    Move-Item "$folder\rsvc-app.kept" "$folder\rsvc-app.exe"
}
$code = Invoke-Helper '--consoles=none'
Check 'turned off, everything is as before' ($code -eq 0 -and (Get-Association) -eq $before) "$code $(Get-Association)"
$opened = Get-Opened "$system\services.msc"
Check '  and the consoles of Windows open' ($opened.Name -eq 'mmc') $opened
$code = Invoke-Helper '--consoles=both'
Check 'turned on again before removing the app' ($code -eq 0 -and (Get-Association) -eq $ours) "$code $(Get-Association)"

$code = Invoke-Setup "$folder\unins000.exe" @()
$end = (Get-Date).AddSeconds(20)
# The uninstaller goes on for a moment in a copy of itself.
while ((Test-Path $folder) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 300 }
Check 'it is removed' ($code -eq 0) $code
Check '  with nothing left' (-not (Test-Path $folder) -and -not (Test-Path $shortcut) -and (Get-EntryCount) -eq 0) "$(Test-Path $folder) $(Test-Path $shortcut) $((Get-EntryCount))"
Check '  and the consoles of Windows are back' ((Get-Association) -eq $before) (Get-Association)
# From the last version with the old name, which had the same AppId in another folder.
if ($Previous) {
    $oldFolder = "$env:ProgramFiles\RustyServices"
    $oldShortcut = "$env:ProgramData\Microsoft\Windows\Start Menu\Programs\RustyServices.lnk"
    $code = Invoke-Setup $Previous @()
    Check 'the version with the old name installs' ($code -eq 0 -and (Test-Path "$oldFolder\rsvc-app.exe")) $code
    $code = (Start-Process "$oldFolder\rsvc-helper.exe" '--consoles=services' -PassThru -Wait).ExitCode
    Check '  and takes the place of a console' ($code -eq 0 -and (Get-Association) -match 'RustyServices') "$code $(Get-Association)"
    $oldData = "$env:LOCALAPPDATA\RustyServices"
    $data = "$env:LOCALAPPDATA\RustyWinAdmin"
    Remove-Item $oldData, $data -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory $oldData | Out-Null
    [IO.File]::WriteAllText("$oldData\rsvc-test.txt", 'kept')
    $app = Start-Process "$oldFolder\rsvc-app.exe" -PassThru
    Start-Sleep 8

    $code = Invoke-Setup $Setup @()
    Check 'this version installs over it, with the old app open' ($code -eq 0 -and (Test-Path "$folder\rsvc-app.exe")) $code
    Check '  nothing is left of the old programs' (-not (Test-Path $oldFolder) -and -not (Test-Path $oldShortcut)) "$(Test-Path $oldFolder) $(Test-Path $oldShortcut)"
    $names = @(Get-ItemProperty $entries | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -match '^Rusty(Services|WinAdmin)$' }).DisplayName
    Check '  once among the installed apps, with the new name' ("$names" -eq 'RustyWinAdmin') "$names"
    $moved = "ExpandString `"$folder\rsvc-launcher.exe`" --consoles=services `"%1`" %*"
    Check '  the same console is replaced, by the new programs' ((Get-Association) -eq $moved) (Get-Association)
    $app.Refresh()
    if (-not $app.HasExited) { Stop-Process $app -Force; $app.WaitForExit() }
    $app = Start-Process "$folder\rsvc-app.exe" -PassThru
    Start-Sleep 8
    Check '  the app moves what the user keeps' ((Test-Path "$data\rsvc-test.txt") -and -not (Test-Path $oldData)) "$(Test-Path $data) $(Test-Path $oldData)"
    if (-not $app.HasExited) { Stop-Process $app -Force; $app.WaitForExit() }
    $code = Invoke-Setup "$folder\unins000.exe" @()
    $end = (Get-Date).AddSeconds(20)
    while ((Test-Path $folder) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 300 }
    Check '  and it is removed as usual' ($code -eq 0 -and -not (Test-Path $folder) -and (Get-Association) -eq $before) "$code $(Get-Association)"
}

if ($script:failed) { "`nTOTAL: $script:failed FAILED"; exit 1 }
"`nTOTAL: everything passed"
exit 0
