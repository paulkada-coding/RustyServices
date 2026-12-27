# Part of hand.ps1: an update from one version to the next, with the permission prompt and as a user without administrator rights. The
# versions are those of tools\installer\build-update-kit.ps1, and come from this PC.
$kit = Split-Path $PSScriptRoot
function Get-AppVersion { (Get-Item $program).VersionInfo.ProductVersion.Trim() }
# Whether the program has full rights. A program of this user cannot look inside one that has them.
function Test-Raised([int]$Id) { try { -not (Get-Process -Id $Id).Handle } catch { $true } }

$script:server = $null
Step 'U the app that looks for new versions on this PC' {
    Close-App
    [IO.File]::WriteAllText("$env:LOCALAPPDATA\RustyServices\updates.json", '{"automatic":false}')
    $script:server = Start-Process powershell '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "$kit\update\serve.ps1", '-Folder', "$kit\update\releases\good" -PassThru -WindowStyle Hidden
    Ask-Host "run `"$kit\update\old.exe`" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART"
    Answer-Prompt $true
    Wait-For 'the installer ends' { -not (Get-Process 'old*' -ErrorAction SilentlyContinue) } 120 | Out-Null
    Open-App
    Push-Button '^Settings$'
    Push-Button '^Check for updates now$' 'Button'
    Send-Key 0x1B # the settings, which would cover the button of the status bar
    [void](Wait-Element '^Update to 99\.0\.0' 60)
}
Step 'U refuse the prompt: nothing is installed' {
    $before = Get-AppVersion
    Push-Button '^Update to 99\.0\.0'
    Answer-Prompt $false 'prompt-for-an-update'
    [void](Wait-Element '^Nothing was installed')
    Assert 'the version' (Get-AppVersion) $before
    Test-Front
    Ask-Host 'keys esc'; Start-Sleep 2
}
Step 'U accept it: the new app opens in front, without administrator rights' {
    $before = $script:app.Id
    Push-Button '^Update to 99\.0\.0'
    Answer-Prompt $true
    # Which windows were in front, one after the other: it explains a failure.
    $fronts = [Collections.Generic.List[string]]::new()
    Wait-For 'the app of before closes' {
        $front = Get-Front
        if (-not $fronts.Count -or $fronts[-1] -ne $front) { $fronts.Add($front) }
        -not (Get-Process -Id $before -ErrorAction SilentlyContinue)
    } 120 | Out-Null
    Find-App
    [void](Wait-Element '^Updated to version 99\.0\.0$' 30)
    Assert 'the version' (Get-AppVersion) '99.0.0'
    Assert 'the rights of the new app' (Test-Raised $script:app.Id) $false
    Wait-For 'the helper ends' { -not (Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue) } 60 | Out-Null
    try { Test-Front } catch { throw "$_ Before: $($fronts -join ', then ')" }
}
Step 'U a normal user cannot write where the update was prepared' {
    foreach ($place in "$env:ProgramFiles\RustyServices", "$env:ProgramFiles\RustyServices\update") {
        if (-not (Test-Path $place)) { continue }
        $written = try { [IO.File]::WriteAllText("$place\x.txt", 'x'); $true } catch { $false }
        Assert "writing in $place" $written $false
    }
}
if ($script:server) { Stop-Process $script:server -ErrorAction SilentlyContinue }
