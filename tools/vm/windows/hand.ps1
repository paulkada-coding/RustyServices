# Inside the virtual machine: the tests by hand of docs/vm-tests.md, without hands. It runs as a normal program, as the app does.
# What needs a person in front of the PC, such as answering the permission prompt, is asked to hand.py through host.ps1.
param([ValidateSet('admin', 'standard')][string]$As)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\host.ps1"
if ((Get-CimInstance Win32_ComputerSystem).Manufacturer -ne 'QEMU') { throw 'This is not the virtual machine: nothing was done.' }
. "$PSScriptRoot\..\driver.ps1"

$program = "$env:ProgramFiles\RustyServices\rsvc-app.exe"
$historyFile = "$env:LOCALAPPDATA\RustyServices\history.jsonl"
$user, $base, $slow = 'RSVC test: needs base', 'RSVC test: base', 'RSVC test: slow to stop'
$person = 'rsvctestann'

# ---- The app

function Close-App {
    if ($script:app -and -not $script:app.HasExited) {
        [void]$script:app.CloseMainWindow()
        if (-not $script:app.WaitForExit(10000)) { throw 'the app did not close' }
    }
    Wait-For 'the helper ends' { -not (Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue) } 100 | Out-Null
}
# Whatever has just been opened.
function Find-App {
    $script:app = Wait-For 'the app opens' { Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1 } 60
    $script:window = $script:app.MainWindowHandle
    Start-Sleep 5 # see Start-App in driver.ps1
    $script:root = [Windows.Automation.AutomationElement]::FromHandle($script:window)
    Wait-For 'something is in the window' { Find-All '.' } 20 | Out-Null
}
# With Win+R, so that Windows opens it as for a user, in front of the others.
function Open-App {
    foreach ($attempt in 1..3) {
        Ask-Host "run `"$program`""
        try { Find-App; break } catch { if ($attempt -eq 3) { throw }; Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2 }
    }
    Wait-For 'the list is read' { Find-All '^Everything read at' } 240 | Out-Null
    Test-Front
}
function Test-Front { Wait-For 'the app is in front' { [Rsvc.Window]::GetForegroundWindow() -eq $script:window } 10 | Out-Null }
function Get-Tab {
    foreach ($tab in (Find-All '^(Services|Scheduled tasks),')) {
        $state = $null
        if ($tab.TryGetCurrentPattern([Windows.Automation.SelectionItemPattern]::Pattern, [ref]$state) -and $state.Current.IsSelected) { return $tab.Current.Name -replace ',.*' }
    }
}

# ---- What only a person can do

function Test-Prompt { [bool](Get-Process 'consent' -ErrorAction SilentlyContinue) }
function Answer-Prompt([bool]$Yes, [string]$Picture) {
    Wait-For 'Windows asks for permission' { Test-Prompt } 60 | Out-Null
    foreach ($attempt in 1..5) {
        Start-Sleep 5
        if (-not (Test-Prompt)) { return }
        if ($Picture -and $attempt -eq 1) { Ask-Host "picture $Picture" }
        if ($Yes -and $As -eq 'standard') { Ask-Host 'password'; Ask-Host 'keys ret' }
        else { Ask-Host "keys alt $(if ($Yes) { 'y' } else { 'n' })" }
        try { Wait-For 'the prompt closes' { -not (Test-Prompt) } 10 | Out-Null; return } catch { }
    }
    throw 'the permission prompt does not close'
}
# The keys go to whatever is in front: if it is not this window, a user would not see it either.
function Wait-InFront([string]$What, [scriptblock]$Find, [string]$Picture) {
    $found = Wait-For "$What opens" $Find 60
    Start-Sleep 2
    if ($Picture) { Ask-Host "picture $Picture" }
    if ([Rsvc.Window]::GetForegroundWindow() -ne $found) { throw "$What is not in front" }
}
$question = { $found = [Rsvc.Window]::FindWindow('#32770', 'RustyServices'); if ($found -ne 0) { $found } }
$request = { $found = [Rsvc.Window]::FindWindow('Credential Dialog Xaml Host', $any); if ($found -ne 0) { $found } }
function Accept-Question([string]$Picture) {
    Wait-InFront 'the question' $question $Picture
    Ask-Host 'keys alt y'
    Wait-For 'the question closes' { -not (& $question) } | Out-Null
}
function Give-Password([string]$Picture) {
    Wait-InFront 'the request for the password' $request $Picture
    Ask-Host 'password'; Ask-Host 'keys ret'
    Wait-For 'the request closes' { -not (& $request) } | Out-Null
}

# ---- What happened

function Wait-Service([string]$Name, [string]$State, [int]$Seconds = 30) {
    Wait-For "$Name is $State" { (Get-Service $Name).Status -eq $State } $Seconds | Out-Null
}
function Get-Setup([string]$Name) { Get-CimInstance Win32_Service -Filter "Name='$Name'" }
# Each change once, with its last outcome.
function Get-History {
    if (-not (Test-Path $historyFile)) { return }
    $records = [ordered]@{}
    Get-Content $historyFile -Encoding UTF8 | ForEach-Object { $record = $_ | ConvertFrom-Json; $records["$($record.id)"] = $record }
    $records.Values
}
function Get-LastOutcome {
    $outcome = @(Get-History)[-1].outcome
    if ($outcome -is [string]) { $outcome } else { "$($outcome.PSObject.Properties.Name) $($outcome | ConvertTo-Json -Compress -Depth 5)" }
}
# Does something that makes one change, and says if it does not end in this way.
function Expect-Outcome([string]$Outcome, [scriptblock]$Do) {
    $before = @(Get-History).Count
    & $Do | Out-Null
    Wait-For 'the change ends' { @(Get-History).Count -gt $before -and (Get-LastOutcome) -ne 'pending' } 120 | Out-Null
    if ((Get-LastOutcome) -ne $Outcome) { throw "the history says $(Get-LastOutcome)" }
}
function Assert([string]$What, $Found, $Expected) { if ("$Found" -ne "$Expected") { throw "${What}: '$Found' and not '$Expected'" } }
function Confirm-Preview([string]$Title, [string]$Button) {
    [void](Wait-Element $Title)
    Start-Sleep -Milliseconds 700 # it slides in
    Push-Button "^$Button$"
}
function Undo-Change([string]$Name) { Push-Button "^Undo the change to $([regex]::Escape($Name))$" }
function Choose-Account([string]$From, [string]$To, [string]$User) {
    Push-Button '^Properties'
    [void](Wait-Element '^Properties of ')
    Start-Sleep -Milliseconds 700
    Push-Button "^Runs as: $From"
    Push-Button "^$To"
    [void](Wait-Element "^Runs as: $To")
    if ($User) {
        Push-Mouse (Wait-For 'the name of the user can be written' { Find-All '^Name of the user$' | Where-Object { $_.Current.ControlType.ProgrammaticName -match 'Edit' } | Select-Object -First 1 })
        Start-Sleep -Milliseconds 300
        foreach ($letter in $User.ToUpper().ToCharArray()) { Send-Key ([int]$letter) }
        Start-Sleep -Milliseconds 500
    }
    Push-Button '^Continue'
    Confirm-Preview '^Change the account of ' 'Change account'
}
function Get-Association {
    $key = [Microsoft.Win32.RegistryKey]::OpenBaseKey('LocalMachine', 'Registry64').OpenSubKey('SOFTWARE\Classes\MSCFile\shell\open\command')
    [string]$key.GetValue('', $null, 'DoNotExpandEnvironmentNames')
}
function Switch-Console([string]$Name) {
    Push-Button '^More$'
    Push-Button "^Open in place of Windows $Name$" 'MenuItem'
}

# After a failure the next step starts from an app without open windows.
function Step([string]$Name, [scriptblock]$Do) {
    $picture = $Name -replace '[^A-Za-z0-9]+', '-'
    try { & $Do | Out-Null; Ask-Host "log ok      $Name"; Ask-Host "picture $picture" }
    catch {
        Ask-Host "log FAILED  ${Name}: $_ (line $($_.InvocationInfo.ScriptLineNumber))"
        Ask-Host "picture FAILED-$picture"
        try {
            Ask-Host "log         in the window: $((Find-All '.' | ForEach-Object { $_.Current.Name } | Select-Object -Last 25) -join ' | ')"
        } catch { }
        try {
            foreach ($attempt in 1..3) { if (Test-Prompt) { Ask-Host 'keys alt n'; Start-Sleep 3 } }
            foreach ($open in $question, $request) { if (& $open) { Ask-Host 'keys esc'; Start-Sleep 2 } }
            Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Stop-Process -Force
            Start-Sleep 3
            Open-App
        } catch { Ask-Host "log FAILED  starting again after that: $_" }
    }
}

# ---- The tests, with the numbers of docs/vm-tests.md

try {
    Ask-Host "log ---- As $env:USERNAME"
    Step '0 the installed app opens' { Open-App }
    if ($As -eq 'standard') {
        Step '8 start two services, with the password of an administrator' {
            Select-Entry 'rsvc' $user
            Push-Button '^Start$'
            Expect-Outcome 'done' { Confirm-Preview '^Start .*needs base.*\?$' 'Start 2 services'; Answer-Prompt $true 'prompt-for-a-standard-user' }
            Wait-Service 'rsvc-test-user' 'Running'; Wait-Service 'rsvc-test-base' 'Running'
        }
        Step '8 undo it, without another prompt' {
            Expect-Outcome 'done' { Undo-Change $user; Confirm-Preview '^Stop .*needs base.*\?$' 'Stop' }
            Wait-Service 'rsvc-test-user' 'Stopped'
        }
        Step '8 refuse the prompt' {
            Close-App; Open-App
            Select-Entry 'rsvc' $base
            Push-Button '^Stop$'
            Expect-Outcome 'not_done' { Confirm-Preview '^Stop .*base.*\?$' 'Stop'; Answer-Prompt $false }
            Assert 'the service' (Get-Service 'rsvc-test-base').Status 'Running'
        }
        . "$PSScriptRoot\hand-unlock.ps1"
        return
    }
    Step '1 start two services and accept the prompt' {
        Select-Entry 'rsvc' $user
        Push-Button '^Start$'
        Expect-Outcome 'done' { Confirm-Preview '^Start .*needs base.*\?$' 'Start 2 services'; Answer-Prompt $true 'prompt' }
        Wait-Service 'rsvc-test-user' 'Running'; Wait-Service 'rsvc-test-base' 'Running'
        [void](Wait-Element 'needs base.*Done$')
    }
    Step '2 stop both, without another prompt' {
        Select-Entry 'rsvc' $base
        Push-Button '^Stop$'
        Expect-Outcome 'done' { Confirm-Preview '^Stop .*base.*\?$' 'Stop 2 services' }
        Wait-Service 'rsvc-test-user' 'Stopped'; Wait-Service 'rsvc-test-base' 'Stopped'
    }
    Step '3 undo it' {
        Expect-Outcome 'done' { Undo-Change $base; Confirm-Preview '^Start .*base.*\?$' 'Start.*' }
        Wait-Service 'rsvc-test-user' 'Running'; Wait-Service 'rsvc-test-base' 'Running'
        Push-Button '^History of changes$'
        [void](Wait-Element 'Undone')
    }
    Step '4 refuse the prompt' {
        Close-App; Open-App
        Select-Entry 'rsvc' $base
        Push-Button '^Stop$'
        Expect-Outcome 'not_done' { Confirm-Preview '^Stop .*base.*\?$' 'Stop 2 services'; Answer-Prompt $false }
        [void](Wait-Element 'Nothing was changed')
        Assert 'the service' (Get-Service 'rsvc-test-base').Status 'Running'
    }
    Step '5 close the app while a service is stopping' {
        Select-Entry 'rsvc' $slow
        Push-Button '^Start$'
        Expect-Outcome 'done' { Confirm-Preview '^Start .*slow.*\?$' 'Start'; Answer-Prompt $true }
        Wait-Service 'rsvc-test-slow' 'Running'
        Push-Button '^Stop$'
        Confirm-Preview '^Stop .*slow.*\?$' 'Stop'
        Wait-Service 'rsvc-test-slow' 'StopPending'
        Close-App
        Wait-Service 'rsvc-test-slow' 'Stopped' 100
        Open-App
        Wait-For 'the history is completed' { (Get-LastOutcome) -eq 'interrupted' } | Out-Null
        Push-Button '^History of changes$'
        [void](Wait-Element 'The result is not known')
    }
    Step '6 end the app while the prompt is open' {
        Close-App; Open-App
        Select-Entry 'rsvc' $base
        Push-Button '^Start type$'
        Push-Button '^Disable$'
        Confirm-Preview '^Disable .*base.*\?$' 'Disable'
        Wait-For 'Windows asks for permission' { Test-Prompt } 60 | Out-Null
        Start-Sleep 4
        Stop-Process $script:app -Force
        Start-Sleep 2
        if (Test-Prompt) { Answer-Prompt $false }
        Open-App
        Wait-For 'the history is completed' { (Get-LastOutcome) -eq 'not_done' } | Out-Null
        Assert 'the start type' (Get-Setup 'rsvc-test-base').StartMode 'Manual'
    }
    Step '9 stop a sensitive service and undo it' {
        Select-Entry 'wuauserv' 'Windows Update'
        if ((Get-Service 'wuauserv').Status -ne 'Running') {
            Push-Button '^Start$'
            Expect-Outcome 'done' { Confirm-Preview '^Start .*Windows Update.*\?$' 'Start.*'; Answer-Prompt $true }
            Wait-Service 'wuauserv' 'Running'
        }
        Push-Button '^Stop$'
        [void](Wait-Element 'Windows can stop receiving updates')
        $isHelped = [bool](Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue)
        Ask-Host 'picture warning'
        Expect-Outcome 'done' { Confirm-Preview '^Stop .*Windows Update.*\?$' 'Stop.*'; if (-not $isHelped) { Answer-Prompt $true } }
        Wait-Service 'wuauserv' 'Stopped'
        Expect-Outcome 'done' { Undo-Change 'Windows Update'; Confirm-Preview '^Start .*Windows Update.*\?$' 'Start.*' }
        Wait-Service 'wuauserv' 'Running'
    }
    Step '10 another account: the question comes in front after the prompt' {
        Close-App; Open-App
        Select-Entry 'rsvc' $base
        Expect-Outcome 'done' { Choose-Account 'Local System' 'Local Service'; Answer-Prompt $true; Accept-Question 'question' }
        if ((Get-Setup 'rsvc-test-base').StartName -notmatch 'Local ?Service$') { throw (Get-Setup 'rsvc-test-base').StartName }
    }
    Step '10 undo it: the question comes in front without the prompt' {
        Expect-Outcome 'done' { Undo-Change $base; Confirm-Preview '^Change the account of ' 'Change account'; Accept-Question }
        Assert 'the account' (Get-Setup 'rsvc-test-base').StartName 'LocalSystem'
    }
    Step '10 a user: the request for the password comes in front after the prompt' {
        Close-App; Open-App
        Select-Entry 'rsvc' $base
        Expect-Outcome 'done' { Choose-Account 'Local System' 'A user' $person; Answer-Prompt $true; Give-Password 'password' }
        Assert 'the account' (Get-Setup 'rsvc-test-base').StartName ".\$person"
    }
    Step '10 undo it' {
        Expect-Outcome 'done' { Undo-Change $base; Confirm-Preview '^Change the account of ' 'Change account'; Accept-Question }
        Assert 'the account' (Get-Setup 'rsvc-test-base').StartName 'LocalSystem'
    }
    Step '7 the helper closes by itself, and the next change asks again' {
        $begin = Get-Date
        if (-not (Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue)) { throw 'it is not running at the beginning' }
        Wait-For 'the helper ends' { -not (Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue) } 380 | Out-Null
        if ($script:app.HasExited) { throw 'the app ended too' }
        Ask-Host "log         it closed after $([int]((Get-Date) - $begin).TotalSeconds) s"
        [void](Wait-Element '^Standard\.')
        Select-Entry 'rsvc' $base
        Push-Button '^Start type$'
        Push-Button '^Disable$'
        Expect-Outcome 'done' { Confirm-Preview '^Disable .*base.*\?$' 'Disable'; Answer-Prompt $true }
        Assert 'the start type' (Get-Setup 'rsvc-test-base').StartMode 'Disabled'
        Expect-Outcome 'done' { Undo-Change $base; Confirm-Preview '^Set .*base.* to manual\?$' 'Set to manual' }
        Assert 'the start type' (Get-Setup 'rsvc-test-base').StartMode 'Manual'
    }

    . "$PSScriptRoot\hand-unlock.ps1"

    # ---- In place of the Windows consoles

    $windows = Get-Association
    Step 'C refuse to open in place of Windows Services' {
        Switch-Console 'Services'
        Answer-Prompt $false
        Start-Sleep 2
        Assert 'the association' (Get-Association) $windows
    }
    Step 'C accept, first for one console and then for the other' {
        Switch-Console 'Services'
        Answer-Prompt $true
        Wait-For 'the services are replaced' { (Get-Association) -match '--consoles=services ' } | Out-Null
        Start-Sleep 2
        Switch-Console 'Task Scheduler'
        Answer-Prompt $true
        Wait-For 'both are replaced' { (Get-Association) -match '--consoles=both ' } | Out-Null
    }
    Step 'C services.msc with Win+R opens the app' {
        Close-App
        Ask-Host 'run services.msc'
        Find-App; Test-Front
        Assert 'the tab' (Get-Tab) 'Services'
    }
    Step 'C taskschd.msc with Win+R shows the tasks in the same window' {
        $before = $script:app.Id
        Ask-Host 'run taskschd.msc'
        Wait-For 'the tasks are shown' { (Get-Tab) -eq 'Scheduled tasks' } 20 | Out-Null
        Test-Front
        Assert 'the open apps' ((Get-Process 'rsvc-app').Id -join ' ') $before
    }
    Step 'C Services from the Start menu opens the app' {
        Close-App
        Ask-Host 'keys meta_l'; Start-Sleep 3
        Ask-Host 'write services'; Start-Sleep 6
        Ask-Host 'picture start-menu'
        Ask-Host 'keys ret'
        Find-App; Test-Front
        Assert 'the tab' (Get-Tab) 'Services'
    }
    Step 'C Task Scheduler from the Start menu shows the tasks' {
        Ask-Host 'keys meta_l'; Start-Sleep 3
        Ask-Host 'write task scheduler'; Start-Sleep 6
        Ask-Host 'keys ret'
        Wait-For 'the tasks are shown' { (Get-Tab) -eq 'Scheduled tasks' } 20 | Out-Null
        Test-Front
    }
    Step 'C turned off, the console of Windows opens again' {
        Switch-Console 'Services'
        Answer-Prompt $true
        Wait-For 'only the tasks are replaced' { (Get-Association) -match '--consoles=tasks ' } | Out-Null
        Start-Sleep 2
        Switch-Console 'Task Scheduler'
        Answer-Prompt $true
        Wait-For 'the association is as before' { (Get-Association) -eq $windows } | Out-Null
        Close-App
        Ask-Host 'run services.msc'
        Wait-For 'the console of Windows opens' { Get-Process 'mmc' -ErrorAction SilentlyContinue } 30 | Out-Null
        Start-Sleep 5
        if (Get-Process 'rsvc-app' -ErrorAction SilentlyContinue) { throw 'the app opened too' }
    }
    Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Stop-Process -Force
    # Whoever asks for permission waits for the answer, so it cannot be this script.
    Ask-Host "run powershell -w hidden -c `"Start-Process powershell '-w hidden -ep bypass -f $PSScriptRoot\next.ps1' -Verb RunAs`""
    Answer-Prompt $true
} catch { Ask-Host "log FAILED  the tests stopped: $_ (line $($_.InvocationInfo.ScriptLineNumber))"; Ask-Host 'picture stopped' }
finally { Ask-Host "end $As" }
