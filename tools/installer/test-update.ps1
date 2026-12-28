# Updates the installed app to a later version from its window, after some releases that it must refuse. The releases are invented, and
# come from this PC: see build-update-kit.ps1. ONLY FOR A VIRTUAL MACHINE: it refuses to run elsewhere.
# The machines of GitHub have no permission prompt. With the prompt it is tested on Windows 11: see tools\vm\windows\hand.ps1.
param([Parameter(Mandatory)][string]$Kit, [string]$Pictures = "$PSScriptRoot\pictures")
$ErrorActionPreference = 'Stop'
$computer = Get-CimInstance Win32_ComputerSystem
if ("$($computer.Manufacturer) $($computer.Model)" -notmatch 'VirtualBox|VMware|Virtual Machine|QEMU') {
    throw "This is not a virtual machine ($($computer.Manufacturer) $($computer.Model)): nothing was done."
}
. "$Kit\driver.ps1"
New-Item -ItemType Directory -Force $Pictures | Out-Null
$Pictures = (Resolve-Path $Pictures).Path
$folder = "$env:ProgramFiles\RustyServices"
$program = "$folder\rsvc-app.exe"
$waiting = "$env:LOCALAPPDATA\RustyServices\update"
$site = Join-Path $env:TEMP 'rsvc-releases'
$script:failed = 0; $script:picture = 0

function Step([string]$What, [scriptblock]$Do) {
    try { & $Do | Out-Null; "ok      $What" }
    catch { $script:failed++; "FAILED  ${What}: $_" }
    $script:picture++
    if ($script:app -and -not $script:app.HasExited) { Save-Picture ('{0}\{1:00}.png' -f $Pictures, $script:picture) }
}
function Assert([string]$What, $Found, $Expected) { if ("$Found" -ne "$Expected") { throw "${What}: '$Found' and not '$Expected'" } }
function Invoke-Setup([string]$Program) { (Start-Process $Program '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru -Wait).ExitCode }
function Get-Version { (Get-Item $program).VersionInfo.ProductVersion.Trim() }
function Get-Hashes { (Get-ChildItem $folder -File -Filter 'rsvc-*.exe' | Sort-Object Name | ForEach-Object { (Get-FileHash $_.FullName).Hash }) -join ' ' }
function Set-Site([string]$Name) {
    Remove-Item $site -Recurse -Force -ErrorAction SilentlyContinue
    if ($Name) { Copy-Item "$Kit\update\releases\$Name" $site -Recurse }
}
function Test-Offered { [bool](Find-All '^Update to ') }
# From the settings, then what they and the status bar say. They are closed, or they would be over the button of the status bar.
function Search-Update([string]$Answer) {
    Push-Button '^Settings$'
    Push-Button '^Check for updates now$'
    [void](Wait-Element $Answer 60)
    Send-Key 0x1B
    Start-Sleep 1
}
function Close-App { [void]$script:app.CloseMainWindow(); if (-not $script:app.WaitForExit(10000)) { throw 'the app did not close' } }
# The app that was opened by the one of before.
function Find-NewApp([int]$Before) {
    $script:app = Wait-For 'the new app opens' { Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Where-Object { $_.Id -ne $Before -and $_.MainWindowHandle -ne 0 } | Select-Object -First 1 } 120
    $script:window = $script:app.MainWindowHandle
    Start-Sleep 3
    $script:root = [Windows.Automation.AutomationElement]::FromHandle($script:window)
}

Assert 'the installer of before' (Invoke-Setup "$Kit\update\old.exe") 0
$old = Get-Version
$hashes = Get-Hashes
$server = $null
try {
    # So that the app does not look by itself while the test does.
    New-Item -ItemType Directory -Force (Split-Path $waiting) | Out-Null
    [IO.File]::WriteAllText("$(Split-Path $waiting)\updates.json", '{"automatic":false}')
    Start-App $program
    "info    from the version $old"
    Step 'without a server it says so, and works as before' {
        Search-Update '^Could not look for a new version: there is no connection'
        if (Test-Offered) { throw 'an update is offered' }
    }
    $server = Start-Process powershell '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$Kit\update\serve.ps1`"", '-Folder', "`"$site`"" -PassThru -WindowStyle Hidden
    Start-Sleep 5
    foreach ($case in @('', 'the server answered 404'), @('older', "^RustyServices $([regex]::Escape($old)) is the latest version"),
        @('same', "^RustyServices $([regex]::Escape($old)) is the latest version"), @('stranger', 'the signature is not the one of RustyServices'),
        @('damaged', 'the downloaded file is damaged'), @('interrupted', 'the downloaded file is damaged')) {
        Step "a release that must not be offered: $(if ($case[0]) { $case[0] } else { 'none' })" {
            Set-Site $case[0]
            Search-Update $case[1]
            if (Test-Offered) { throw 'an update is offered' }
            if (Test-Path "$waiting\setup.exe") { throw 'the file was kept' }
        }
    }
    Step 'an installer that fails: the programs of before are still there' {
        Set-Site 'fails'
        Search-Update '^Update to 98\.0\.0'
        Push-Button '^Update to 98\.0\.0'
        [void](Wait-Element '^The new version was not installed: the installer ended with the code 2' 90)
        Assert 'the programs' (Get-Hashes) $hashes
        if ($script:app.HasExited) { throw 'the app has ended' }
        Send-Key 0x1B
        Wait-For 'the helper ends' { -not (Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue) } 40
    }
    Step 'a file changed while it waits is not installed' {
        Set-Site 'good'
        Search-Update '^Update to 99\.0\.0'
        [IO.File]::WriteAllBytes("$waiting\setup.exe", [IO.File]::ReadAllBytes("$env:windir\System32\whoami.exe"))
        Push-Button '^Update to 99\.0\.0'
        [void](Wait-Element '^The new version was not installed: the downloaded file is damaged' 30)
        Assert 'the programs' (Get-Hashes) $hashes
        Send-Key 0x1B
        Start-Sleep 1
    }
    Step 'a version that was downloaded waits, also without a server' {
        Search-Update '^Update to 99\.0\.0'
        Close-App
        Stop-Process $server; $server.WaitForExit()
        Start-App $program
        [void](Wait-Element '^Update to 99\.0\.0')
    }
    Step 'update with the administrator rights unlocked: they are locked, the app closes, and the new one opens' {
        Push-Button '^Standard\.'
        [void](Wait-Element '^Administrator\.' 30)
        $before = $script:app.Id
        Push-Button '^Update to 99\.0\.0'
        Find-NewApp $before
        [void](Wait-Element '^Updated to version 99\.0\.0$' 30)
        # It closes when the new one is in front, or some seconds after it has a window.
        Wait-For 'the app of before closes' { -not (Get-Process -Id $before -ErrorAction SilentlyContinue) } | Out-Null
        Assert 'the version' (Get-Version) '99.0.0'
        foreach ($name in 'rsvc-helper.exe', 'rsvc-launcher.exe') { Assert $name (Get-Item "$folder\$name").VersionInfo.ProductVersion.Trim() '99.0.0' }
    }
    Step 'it works: the settings say the version, and there is nothing newer' {
        [void](Wait-For 'the list is read' { Find-All '^Everything read at' } 240)
        Push-Button '^Settings$'
        [void](Wait-Element '^RustyServices 99\.0\.0$')
        if (Test-Offered) { throw 'an update is offered' }
        if (Test-Path $waiting) { throw 'the installer was kept' }
    }
    Step 'what is left is only for administrators, and is one entry among the installed apps' {
        Wait-For 'the helper ends' { -not (Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue) } 60
        $files = (Get-ChildItem $folder -File | Sort-Object Name).Name -join ' '
        Assert 'the files' $files 'LICENSE.txt rsvc-app.exe rsvc-helper.exe rsvc-launcher.exe THIRD-PARTY.txt unins000.dat unins000.exe'
        $left = @(Get-ChildItem "$folder\update" -Recurse -File -ErrorAction SilentlyContinue).Name -join ' '
        # The program that did the update cannot delete itself: Windows does it at the next start.
        if ($left -and $left -ne 'rsvc-helper.exe') { throw "left: $left" }
        $entries = @(Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' | Where-Object { $_.PSObject.Properties['DisplayName'] -and $_.DisplayName -like 'RustyServices*' })
        Assert 'the entries' "$($entries.Count) $($entries[0].DisplayVersion)" '1 99.0.0'
    }
    Step 'it is removed, with nothing left' {
        Close-App
        Assert 'the uninstaller' (Invoke-Setup "$folder\unins000.exe") 0
        try { Wait-For 'the folder is gone' { -not (Test-Path $folder) } 20 }
        catch { throw "$_ Left: $((Get-ChildItem $folder -Recurse -Force -ErrorAction SilentlyContinue).FullName -join ', ')" }
    }
} finally {
    if ($server -and -not $server.HasExited) { Stop-Process $server }
    Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Stop-Process -Force
}
if ($script:failed) { "`nTOTAL: $script:failed FAILED"; exit 1 }
"`nTOTAL: everything passed"
exit 0
