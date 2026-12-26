# The part of hand.ps1, which runs it, about the startup apps: from 33 to 41 of docs/vm-tests.md. By itself it does nothing. What
# is changed as "admin" is looked at as "again", after the PC was off and the user has signed in.
. "$PSScriptRoot\..\startup.ps1"

function Show-Startup { Open-Tab 'Startup apps' }
# The entry of a place with one of the names of Add-StartupEntries.
function Select-Startup([string]$Place, [string]$Name) { Select-Entry $Place (Get-StartupName $Place $Name) }
# $Allow: what to do if somebody has to give a permission.
function Switch-Startup([string]$Place, [string]$Name, [bool]$On, [scriptblock]$Allow) {
    $label, $expected = if ($On) { 'Turn on', '2' } else { 'Turn off', '3 and a time' }
    Select-Startup $Place $Name
    Push-Button "^$label$"
    Expect-Outcome 'done' { Confirm-Preview "^$label .*\?$" $label; if ($Allow) { & $Allow } }
    Assert "what Windows keeps of $Place" (Get-Switch $Place $Name) $expected
}
function Undo-Startup([string]$Place, [string]$Name, [string]$Button, [string]$Expected) {
    Expect-Outcome 'done' { Undo-Change (Get-StartupName $Place $Name); Confirm-Preview "^$Button .*\?$" $Button }
    Assert "what Windows keeps of $Place" (Get-Switch $Place $Name) $Expected
}
# Those of this user that started after a time.
function Get-Started([datetime]$After) {
    Get-ChildItem $signedIn -Filter "$env:USERNAME.*.txt" | Where-Object { $_.LastWriteTime -gt $After } |
        ForEach-Object { $_.BaseName.Substring($env:USERNAME.Length + 1) } | Sort-Object
}
# $Must and $MustNot, once Windows has started everything: it takes its time.
function Assert-Started([datetime]$After, [string[]]$Must, [string[]]$MustNot) {
    try { Wait-For 'they start' { $found = @(Get-Started $After); -not ($Must | Where-Object { $found -notcontains $_ }) } 240 | Out-Null } catch { }
    Start-Sleep 20 # for those that should not
    $found = @(Get-Started $After)
    Ask-Host "log         started: $($found -join ', ')"
    $missing, $extra = @($Must | Where-Object { $found -notcontains $_ }), @($MustNot | Where-Object { $found -contains $_ })
    if ($missing -or $extra) { throw "did not start: $($missing -join ', '); started: $($extra -join ', ')" }
}

$ofUser, $ofEveryone = @('myrun', 'myfolder'), @('pcrun', 'pc32', 'pcfolder')

if ($As -eq 'standard') {
    Step '38 those of everyone obey for another user too' {
        $begin = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
        Assert-Started $begin ($ofEveryone | ForEach-Object { "$_-stays" }) ($ofEveryone | ForEach-Object { "$_-silent" })
    }
    Step '39 a user without administrator rights: their own needs no prompt' {
        Close-App
        Add-Startup 'myrun' 'plain'
        Open-App; Show-Startup
        Switch-Startup 'myrun' 'plain' $false
        Undo-Startup 'myrun' 'plain' 'Turn on' '2'
        Test-Alone
    }
    Step '39 one of everyone, with the password of an administrator' {
        Show-Startup
        Switch-Startup 'pcrun' 'stays' $false { Answer-Prompt $true }
        Undo-Startup 'pcrun' 'stays' 'Turn on' '2'
    }
    return
}

if ($As -eq 'again') {
    Step '37 Windows obeyed: what was turned off did not start, the rest did' {
        $begin = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
        $places = $ofUser + $ofEveryone
        Assert-Started $begin ($places | ForEach-Object { "$_-comes"; "$_-stays" }) ($places | ForEach-Object { "$_-goes"; "$_-silent" })
    }
    Step '37 which forms Windows takes as off' {
        Assert-Started (Get-CimInstance Win32_OperatingSystem).LastBootUpTime (0, 4, 6 | ForEach-Object { "myrun-form$_" }) (1, 5, 7 | ForEach-Object { "myrun-form$_" })
    }
    Step '40 a packaged app that was turned off did not start' {
        Assert-Started (Get-CimInstance Win32_OperatingSystem).LastBootUpTime 'package-stays' 'package-goes'
    }
    Step '37 the app says the same after the sign-in' {
        Close-App; Open-App; Show-Startup
        foreach ($place in $ofUser + $ofEveryone) {
            Assert "what Windows keeps of $place" (Get-Switch $place 'goes') '3 and a time'
            Select-Startup $place 'goes'; [void](Wait-Element '^Turn on$')
            Select-Startup $place 'comes'; [void](Wait-Element '^Turn off$')
        }
    }
    return
}

Step '33 startup apps of the user, without any prompt' {
    Close-App; Open-App; Show-Startup
    foreach ($place in $ofUser) {
        Switch-Startup $place 'goes' $false
        Undo-Startup $place 'goes' 'Turn on' '2'
        Switch-Startup $place 'goes' $false
        Switch-Startup $place 'comes' $true
    }
    Test-Alone
}
Step '34 one of everyone: refuse the prompt' {
    Close-App; Open-App; Show-Startup
    Select-Startup 'pcrun' 'goes'
    Push-Button '^Turn off$'
    Expect-Outcome 'not_done' { Confirm-Preview '^Turn off .*\?$' 'Turn off'; Answer-Prompt $false }
    Assert 'what Windows keeps' (Get-Switch 'pcrun' 'goes') ''
}
Step '35 those of everyone, with one prompt' {
    Show-Startup
    foreach ($place in $ofEveryone) {
        Switch-Startup $place 'goes' $false { if ($place -eq 'pcrun') { Answer-Prompt $true 'prompt-for-a-startup-app' } }
        Undo-Startup $place 'goes' 'Turn on' '2'
        Switch-Startup $place 'goes' $false
        Switch-Startup $place 'comes' $true
    }
}
Step '40 a packaged app' {
    # Until it is opened once Windows may not have written its state.
    foreach ($name in $startupPackages) {
        $package = Get-AppxPackage $name
        if (-not $package) { throw "$name is not installed" }
        Start-Process 'explorer.exe' "shell:AppsFolder\$($package.PackageFamilyName)!App"
    }
    Wait-For 'they were opened' { @(Get-Started (Get-Date).AddMinutes(-5) | Where-Object { $_ -like 'package-*' }).Count -eq 2 } 60 | Out-Null
    $key = "HKCU:\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\$((Get-AppxPackage $startupPackages[0]).PackageFamilyName)\Start"
    Wait-For 'Windows writes its state' { Get-ItemProperty $key 'State' -ErrorAction SilentlyContinue } 60 | Out-Null
    Ask-Host "log         the state of the package was $((Get-ItemProperty $key).State)"
    Close-App; Open-App; Show-Startup
    Select-Entry 'package' $startupPackages[0]
    # What Windows chose for a new package is not ours to say.
    if (Find-All '^Turn on$') { Push-Button '^Turn on$'; Expect-Outcome 'done' { Confirm-Preview '^Turn on .*\?$' 'Turn on' } }
    Push-Button '^Turn off$'
    Expect-Outcome 'done' { Confirm-Preview '^Turn off .*\?$' 'Turn off' }
    Assert 'the state' (Get-ItemProperty $key).State 1
    Test-Alone
    Select-Entry 'package' $startupPackages[1]
    if (Find-All '^Turn on$') { Push-Button '^Turn on$'; Expect-Outcome 'done' { Confirm-Preview '^Turn on .*\?$' 'Turn on' } }
}
Step '41 open the folder of the file' {
    Close-App; Open-App; Show-Startup
    Select-Startup 'pcrun' 'stays'
    Push-Button '^Open the folder of the file$'
    $shell = New-Object -ComObject Shell.Application
    $folder = Wait-For 'the folder opens' { @($shell.Windows()) | Where-Object { $_.LocationURL -match 'ProgramData/rsvc-test$' } | Select-Object -First 1 } 30
    Wait-For 'the file is selected' { @($folder.Document.SelectedItems() | ForEach-Object { $_.Path }) -match 'rsvc-probe' } | Out-Null
    Ask-Host 'picture folder-of-the-file'
    $folder.Quit()
}
Step '36 how Settings and Task Manager show them, to be compared by a person' {
    # As a user would open them, so that they are in front.
    Ask-Host 'run taskmgr /7 /startup'
    Start-Sleep 12
    Ask-Host 'picture startup-in-task-manager'
    # It has more rights than this program, which cannot close it.
    Ask-Host 'keys alt f4'
    Start-Sleep 2
    Ask-Host 'run ms-settings:startupapps'
    Start-Sleep 12
    Ask-Host 'picture startup-in-settings'
    Get-Process 'SystemSettings' -ErrorAction SilentlyContinue | Stop-Process -Force
    # Settings must not have rewritten what the app wrote.
    foreach ($place in $ofUser + $ofEveryone) { Assert "what Windows keeps of $place" (Get-Switch $place 'goes') '3 and a time' }
}
