# Inside the virtual machine: the tests by hand of docs/vm-tests.md, without hands. It runs as a normal program, as the app does.
# What needs a person in front of the PC, such as answering the permission prompt, is asked to hand.py through host.ps1.
param([ValidateSet('admin', 'again', 'standard')][string]$As, [string]$Only)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\host.ps1"
if ((Get-CimInstance Win32_ComputerSystem | ForEach-Object { "$($_.Manufacturer) $($_.Model)" }) -notmatch '^QEMU |^Microsoft Corporation Virtual Machine$') { throw 'This is not the virtual machine: nothing was done.' }
. "$PSScriptRoot\..\driver.ps1"

Add-Type -Namespace Rsvc -Name Keys -MemberDefinition '[DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, System.IntPtr extra);'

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
function Test-Front {
    try { Wait-For 'the app is in front' { [Rsvc.Window]::GetForegroundWindow() -eq $script:window } 10 | Out-Null }
    catch { throw "$_ In front there is $(Get-Front)" }
}
function Get-Tab {
    foreach ($tab in (Find-All '^(Services|Scheduled tasks|Startup apps),')) {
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
    if ([Rsvc.Window]::GetForegroundWindow() -ne $found) { throw "$What is not in front, but $(Get-Front)" }
}
function Get-Front {
    try {
        $front = [Windows.Automation.AutomationElement]::FromHandle([Rsvc.Window]::GetForegroundWindow()).Current
        "'$($front.Name)' of $((Get-Process -Id $front.ProcessId).ProcessName)"
    } catch { "something unknown ($_)" }
}
# A long question is in several windows, one after the other.
$question = {
    foreach ($title in 'RustyServices', 'RustyServices - part 1 of 2', 'RustyServices - part 2 of 2') {
        $found = [Rsvc.Window]::FindWindow('#32770', $title)
        if ($found -ne 0) { return $found }
    }
}
$request = { $found = [Rsvc.Window]::FindWindow('Credential Dialog Xaml Host', $any); if ($found -ne 0) { $found } }
function Accept-Question([string]$Picture) {
    Wait-InFront 'the question' $question $Picture
    Ask-Host 'keys alt y'
    Wait-For 'the question closes' { -not (& $question) } | Out-Null
}
# The permission is asked only if the helper is not there any more.
function Allow-Helper {
    Wait-For 'something is asked' { (Test-Prompt) -or (& $question) } 60 | Out-Null
    if (Test-Prompt) { Answer-Prompt $true }
}
function Refuse-Question([string]$Keys) {
    Wait-InFront 'the question' $question
    Ask-Host "keys $Keys"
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
    # Those with a reason have more than one word.
    if ((Get-LastOutcome) -notmatch "^$Outcome\b") { throw "the history says $(Get-LastOutcome)" }
}
function Assert([string]$What, $Found, $Expected) { if ("$Found" -ne "$Expected") { throw "${What}: '$Found' and not '$Expected'" } }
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
    Push-Button '^Settings$'
    Push-Button "^Open in place of Windows $Name$" 'Button|CheckBox'
}
# The settings stay open, to show the new state.
function Close-Settings { Send-Key 0x1B; Start-Sleep 1 }

# ---- Tasks

function Show-Tasks { if ((Get-Tab) -ne 'Scheduled tasks') { Open-Tab 'Scheduled tasks' } }
function Export-Task([string]$Name, [string]$Folder = '\') { Export-ScheduledTask -TaskPath $Folder -TaskName $Name }
# What the app writes by itself needs neither the helper nor a permission.
function Test-Alone { if ((Test-Prompt) -or (Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue)) { throw 'it asked for administrator rights' } }
function Wait-Run([string]$Name, [datetime]$After, [int]$Seconds) {
    # The time is kept in whole seconds.
    $run = Wait-For "$Name runs" { $found = Get-ScheduledTaskInfo -TaskPath '\' -TaskName $Name; if ($found.LastRunTime -ge $After.AddSeconds(-1)) { $found } } $Seconds
    Wait-For "$Name ends" { (Get-Task $Name).State -eq 'Ready' } 30 | Out-Null
    Assert "the result of $Name" (Get-ScheduledTaskInfo -TaskPath '\' -TaskName $Name).LastTaskResult 0
    Ask-Host "log         it ran at $($run.LastRunTime.ToString('HH:mm:ss'))"
}
# At the beginning of a minute, because the form has no seconds.
function Get-NextMinute([int]$Seconds) { $time = (Get-Date).AddSeconds($Seconds + 59); $time.AddSeconds(-$time.Second) }
function Set-Once([datetime]$When) {
    Set-Choice 'When' 'At a set time'
    Write-In 'Day' $When.ToString('yyyy-MM-dd'); Write-In 'Time' $When.ToString('HH:mm')
}
# What the keys of the user go to.
function Get-Focus {
    $found = [Windows.Automation.AutomationElement]::FocusedElement
    if ($found -and $found.Current.ProcessId -eq $script:app.Id) { $found.Current }
}
# Presses Tab until it is there. Everything on the way must have a name, or who does not see the screen would be lost.
function Move-To([string]$Pattern) {
    $way = @()
    foreach ($attempt in 1..40) {
        $focus = Get-Focus
        if ($focus -and $focus.Name -match $Pattern) { return }
        $way += "$($focus.Name) [$($focus.ControlType.ProgrammaticName -replace 'ControlType.')]"
        if ($attempt -gt 1 -and -not $focus.Name) { break }
        Ask-Host 'keys tab'
        Start-Sleep -Milliseconds 200
    }
    throw "Tab does not reach '$Pattern': $($way -join ' > ')"
}

# The part of a step, from its number in docs/vm-tests.md.
function Get-Part([string]$Name) {
    if ($As -eq 'standard') { return 'standard' }
    $number = $Name -replace ' .*'
    if ($number -eq 'C') { 'consoles' } elseif ([int]$number -ge 33) { 'startup' } elseif ($As -eq 'again') { 'restart' } elseif ([int]$number -ge 24) { 'unlocking' } elseif ([int]$number -ge 11) { 'tasks' } else { 'services' }
}
# The end of test 20, the automatic tests, then another user: with administrator rights. Whoever asks for permission waits for the answer, so it cannot be this script.
function Start-Next {
    $parts = if ($Only) { " -Only $Only" }
    Ask-Host "run powershell -w hidden -c `"Start-Process powershell '-w hidden -ep bypass -f $PSScriptRoot\next.ps1$parts' -Verb RunAs`""
    Answer-Prompt $true
}

# After a failure the next step starts from an app without open windows.
function Step([string]$Name, [scriptblock]$Do, [string]$Part = (Get-Part $Name)) {
    if ($Name -notlike '0 *' -and -not (Test-Part $Part)) { return }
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
            # Something of Windows can be in front of it, such as the Start menu.
            if ((& $question) -and [Rsvc.Window]::GetForegroundWindow() -ne (& $question)) { Ask-Host 'keys esc'; Start-Sleep 2 }
            if (& $question) { Ask-Host 'keys alt n'; Start-Sleep 2 }
            if (& $request) { Ask-Host 'keys esc'; Start-Sleep 2 }
            Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Stop-Process -Force
            Start-Sleep 3
            # A question left open would be taken for the one of the next step. Without the app it is the next in front.
            foreach ($attempt in 1..3) { if (& $question) { Ask-Host 'keys alt n'; Start-Sleep 3 } }
            if (& $question) { Ask-Host "log         a question is still open, and in front there is $(Get-Front)" }
            Open-App
        } catch { Ask-Host "log FAILED  starting again after that: $_" }
    }
}

# ---- The tests, with the numbers of docs/vm-tests.md

# hand.py starts it again if it hears nothing. Only one can go on.
$isOnly = $false
$alone = New-Object Threading.Mutex $true, 'Local\rsvc-hand', ([ref]$isOnly)
if (-not $isOnly) { return }
try {
    Ask-Host "begin $As"
    Ask-Host "log ---- As $env:USERNAME"
    # At the first sign-in of a user Windows opens the Start menu, and once more after the first permission prompt, whoever asks for it.
    # A question of the app would be behind it.
    Step '0 a permission prompt that is not of the app' {
        Ask-Host 'run powershell -w hidden -c "Start-Process cmd ''/c exit'' -Verb RunAs"'
        Answer-Prompt $true
        Start-Sleep 4
        Ask-Host "log         in front after it: $(Get-Front)"
        foreach ($attempt in 1..6) { if ((Get-Front) -match 'of (StartMenuExperienceHost|SearchHost)$') { Ask-Host 'keys esc'; Start-Sleep 3 } }
        if ((Get-Front) -match 'of (StartMenuExperienceHost|SearchHost)$') {
            # Windows can still say so when the menu is closed and nothing is seen. Each step looks at what is in front of its own question.
            Ask-Host "log         Windows says that it is still in front: $(Get-Front)"
        }
    }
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
        Step '11 a user without administrator rights: a new task, without any prompt' {
            Close-App; Open-App
            Show-Tasks
            Expect-Outcome 'done' { New-Task 'rsvc-test-plain' }
            Test-Alone
        }
        Step '14 a task with full rights, with the password of an administrator' {
            Show-Tasks
            Expect-Outcome 'done' {
                New-Task 'rsvc-test-plain-full' 'You, with administrator rights'
                Answer-Prompt $true
                Accept-Question 'question-about-a-task-of-a-standard-user'
            }
            $found = (Get-Task 'rsvc-test-plain-full').Principal
            Assert 'the account' "$($found.UserId -replace '.*\\') $($found.RunLevel)" "$env:USERNAME Highest"
        }
        . "$PSScriptRoot\hand-unlock.ps1"
        . "$PSScriptRoot\hand-startup.ps1"
        # The last one: from here on the app is another version.
        . "$PSScriptRoot\hand-update.ps1"
        return
    }

    # ---- Tasks

    $mine, $full, $soon, $signIn, $startup, $missed = 'mine', 'full', 'soon', 'sign-in', 'startup', 'missed' | ForEach-Object { "rsvc-test-$_" }
    # Written while the PC was on, and looked at after it was off.
    $kept = "$env:LOCALAPPDATA\rsvc-other-system.xml"
    if ($As -eq 'again') {
        $begin = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
        Step '16 a task of Local System ran at the startup' {
            Wait-Run $startup $begin.AddSeconds(50) 180
        }
        Step '15 a task ran at the sign-in' { Wait-Run $signIn $begin 120 }
        Step '18 a task whose time came while the PC was off runs later' {
            $due = [datetime](Get-Task $missed).Triggers[0].StartBoundary
            if ($due -ge $begin) { throw "the PC was on at $due" }
            # Windows can wait for ten minutes.
            Wait-Run $missed $begin 960
        }
        Step '15 the app says when they ran' {
            Show-Tasks
            Push-Button '^Refresh everything'
            Start-Sleep 3
            Select-Entry 'rsvc' $signIn
        }
        . "$PSScriptRoot\hand-startup.ps1"
        Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Stop-Process -Force
        if (Test-Part 'tasks', 'commands', 'standard') { Start-Next }
        return
    }

    if (Test-Part 'reading') { . "$PSScriptRoot\hand-reading.ps1" }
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
    . "$PSScriptRoot\hand-startup.ps1"

    # ---- In place of the Windows consoles

    $windows = Get-Association
    Step 'C refuse to open in place of Windows Services' {
        Switch-Console 'Services'
        Answer-Prompt $false
        Start-Sleep 2
        Assert 'the association' (Get-Association) $windows
        Close-Settings
    }
    Step 'C accept, first for one console and then for the other' {
        Switch-Console 'Services'
        Answer-Prompt $true
        Wait-For 'the services are replaced' { (Get-Association) -match '--consoles=services ' } | Out-Null
        Start-Sleep 2
        Close-Settings
        Switch-Console 'Task Scheduler'
        Answer-Prompt $true
        Wait-For 'both are replaced' { (Get-Association) -match '--consoles=both ' } | Out-Null
        Close-Settings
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
    # Now and then the menu does not open at the first press of the key: then nothing was asked, and it is tried again.
    function Open-FromStart([string]$Name, [scriptblock]$IsOpen) {
        foreach ($attempt in 1..3) {
            Ask-Host 'keys meta_l'; Start-Sleep 3
            Ask-Host "write $Name"; Start-Sleep 6
            Ask-Host 'picture start-menu'
            Ask-Host 'keys ret'
            foreach ($second in 1..20) { if (& $IsOpen) { return }; Start-Sleep 1 }
            Ask-Host "log         nothing opened from the Start menu, attempt $attempt; in front: $(Get-Front)"
            Ask-Host 'keys esc'; Start-Sleep 3
        }
    }
    Step 'C Services from the Start menu opens the app' {
        Close-App
        Open-FromStart 'services' { Get-Process 'rsvc-app', 'mmc' -ErrorAction SilentlyContinue }
        Find-App; Test-Front
        Assert 'the tab' (Get-Tab) 'Services'
    }
    Step 'C Task Scheduler from the Start menu shows the tasks' {
        Open-FromStart 'task scheduler' { (Get-Tab) -eq 'Scheduled tasks' -or (Get-Process 'mmc' -ErrorAction SilentlyContinue) }
        Wait-For 'the tasks are shown' { (Get-Tab) -eq 'Scheduled tasks' } 20 | Out-Null
        Test-Front
    }
    Step 'C turned off, the console of Windows opens again' {
        Switch-Console 'Services'
        Answer-Prompt $true
        Wait-For 'only the tasks are replaced' { (Get-Association) -match '--consoles=tasks ' } | Out-Null
        Start-Sleep 2
        Close-Settings
        Switch-Console 'Task Scheduler'
        Answer-Prompt $true
        Wait-For 'the association is as before' { (Get-Association) -eq $windows } | Out-Null
        Close-App
        Ask-Host 'run services.msc'
        Wait-For 'the console of Windows opens' { Get-Process 'mmc' -ErrorAction SilentlyContinue } 30 | Out-Null
        Start-Sleep 5
        if (Get-Process 'rsvc-app' -ErrorAction SilentlyContinue) { throw 'the app opened too' }
        Ask-Host 'keys alt f4'
    }
    Step '11 a new task, without any prompt' {
        Close-App; Open-App
        Show-Tasks
        Expect-Outcome 'done' { New-Task $mine }
        Test-Alone
        $script:before = Export-Task $mine
    }
    Step '11 edit it and undo' {
        Show-Tasks
        Select-Entry 'rsvc' $mine
        Expect-Outcome 'done' { Edit-Task $mine '-n 2 127.0.0.1'; Confirm-Preview '^Save the changes to .*\?$' 'Save changes' }
        Assert 'the arguments' (Get-Task $mine).Actions[0].Arguments '-n 2 127.0.0.1'
        Expect-Outcome 'done' { Undo-Change $mine; Confirm-Preview '^Save the changes to .*\?$' 'Save changes' }
        Assert 'the task' (Export-Task $mine) $script:before
        Test-Alone
    }
    Step '21 delete it, close the app, open it and undo' {
        Show-Tasks
        Select-Entry 'rsvc' $mine
        Expect-Outcome 'done' { Push-Button '^Delete$'; Confirm-Preview '^Delete .*\?$' 'Delete' }
        if (Get-Task $mine) { throw 'it is still there' }
        Close-App; Open-App
        Show-Tasks
        # The line about the last change is not there any more, but the history is.
        Test-Front
        Expect-Outcome 'done' { Ask-Host 'keys ctrl z'; Confirm-Preview '^Put back .*\?$' 'Put back' }
        Assert 'the task' (Export-Task $mine) $script:before
        Test-Alone
    }
    Step '21 the same with the mouse, from the history' {
        Show-Tasks
        Select-Entry 'rsvc' $mine
        Expect-Outcome 'done' { Push-Button '^Delete$'; Confirm-Preview '^Delete .*\?$' 'Delete' }
        Close-App; Open-App
        Push-Button '^History of changes$'
        Start-Sleep -Milliseconds 700
        # The newest change comes first.
        Push-Mouse (Wait-For 'the undo in the history' { Find-All "^Undo the change to $mine$" | Select-Object -First 1 })
        Expect-Outcome 'done' { Confirm-Preview '^Put back .*\?$' 'Put back' }
        Assert 'the task' (Export-Task $mine) $script:before
        Test-Alone
        # The history stays open.
        Close-App; Open-App
    }
    Step '22 edit a task of another program: only that is different' {
        Show-Tasks
        $before = Export-Task 'other-mine' '\rsvc-test\'
        Select-Entry 'rsvc' 'other-mine'
        Expect-Outcome 'done' { Edit-Task 'other-mine' '-n 301 127.0.0.1'; Confirm-Preview '^Save the changes to .*\?$' 'Save changes' }
        $after = Export-Task 'other-mine' '\rsvc-test\'
        if ($after -eq $before) { throw 'nothing changed' }
        Assert 'the rest' ($after -replace '-n 301 ', '-n 300 ') $before
        Test-Alone
    }
    Step '15 a task that starts in two minutes' {
        Show-Tasks
        $when = Get-NextMinute 100
        Expect-Outcome 'done' { New-Task $soon -Start { Set-Once $when } }
        Wait-Run $soon $when 200
        Push-Button '^Refresh everything'
        Start-Sleep 3
        Select-Entry 'rsvc' $soon
    }
    Step '23 a task from the keyboard, and each thing has a name' {
        Test-Front
        Ask-Host 'keys ctrl 2'; Ask-Host 'keys ctrl n'
        [void](Wait-Element '^New task$')
        Start-Sleep 1
        Assert 'where the keys go' (Get-Focus).Name 'Name'
        Ask-Host 'write rsvc-test-keys'
        # The pages are one stop, and the arrows go from one to the other.
        Move-To '^General$'
        foreach ($page in 'Starts', 'Program') { Ask-Host 'keys right'; Start-Sleep -Milliseconds 500; Assert 'the page' (Get-Focus).Name $page }
        Ask-Host 'keys ret'; Start-Sleep 1
        Ask-Host 'keys tab'; Start-Sleep -Milliseconds 300
        Assert 'the kind of box' (Get-Focus).ControlType.ProgrammaticName 'ControlType.Edit'
        Assert 'the box' (Get-Focus).Name 'Program'
        Ask-Host 'write C:\Windows\System32\PING.EXE'
        Move-To '^Continue'; Ask-Host 'keys ret'
        [void](Wait-Element '^Create .*rsvc-test-keys.*\?$')
        Start-Sleep 1
        Expect-Outcome 'done' { Move-To '^Create$'; Ask-Host 'keys ret' }
        if (-not (Get-Task 'rsvc-test-keys')) { throw 'it is not there' }
    }
    Step '12 a task as Local System: Enter alone creates nothing' {
        Close-App; Open-App
        Show-Tasks
        Expect-Outcome 'refused' { New-Task $full 'Local System'; Answer-Prompt $true 'prompt-for-a-task'; Refuse-Question 'ret' }
        if (Get-Task $full) { throw 'it was made' }
    }
    Step '19 another program cannot press Yes' {
        Show-Tasks
        Expect-Outcome 'refused' {
            New-Task $full 'Local System'
            Allow-Helper
            Wait-InFront 'the question' $question 'question-about-a-task'
            $open = & $question
            # WM_COMMAND with IDYES, then the keys Alt+Y, as a program can send them.
            if ([Rsvc.Window]::PostMessage($open, 0x111, [IntPtr]6, [IntPtr]0)) { Ask-Host 'log         Windows accepted the message' }
            foreach ($key in @(0x12, 0), @(0x59, 0), @(0x59, 2), @(0x12, 2)) { [Rsvc.Keys]::keybd_event($key[0], 0, $key[1], [IntPtr]0) }
            Start-Sleep 3
            if ((& $question) -ne $open -or (Get-Task $full)) { throw 'the question was answered' }
            Refuse-Question 'alt n'
        }
        if (Get-Task $full) { throw 'it was made' }
    }
    Step '12 a task as Local System' {
        Show-Tasks
        Expect-Outcome 'done' { New-Task $full 'Local System'; Allow-Helper; Accept-Question }
        Assert 'the account' ((Get-Task $full).Principal.UserId -match 'SYSTEM|S-1-5-18') $true
    }
    Step '13 all of a long text can be read' {
        Show-Tasks
        $long = (((1..80) | ForEach-Object { "word$_" }) -join ' ').Substring(0, 490).Trim()
        Expect-Outcome 'done' {
            New-Task 'rsvc-test-long' 'Local System' $long
            Allow-Helper
            $part = 0
            do { $part++; Wait-InFront 'the question' $question "long-question-$part"; Ask-Host 'keys alt y'; Start-Sleep 3 } while ((& $question) -and $part -lt 5)
            Ask-Host "log         in $part windows"
        }
        Assert 'the arguments' (Get-Task 'rsvc-test-long').Actions[0].Arguments $long
    }
    Step '20 delete what cannot be put back: it is said first, and asked again' {
        Show-Tasks
        Export-Task 'other-system' '\rsvc-test\' | Out-File $kept -Encoding Unicode
        Select-Entry 'rsvc' 'other-system'
        Push-Button '^Delete$'
        [void](Wait-Element 'It cannot be undone from here')
        Ask-Host 'picture cannot-be-undone'
        Expect-Outcome 'done' { Confirm-Preview '^Delete .*\?$' 'Delete'; Allow-Helper; Accept-Question 'question-about-a-deletion' }
        if (Get-Task 'other-system' '\rsvc-test\') { throw 'it is still there' }
        if (Find-All '^Undo the change to other-system$') { throw 'an undo is offered' }
        Assert 'the copies' @(Get-ChildItem "$env:LOCALAPPDATA\RustyServices\deleted" -Filter '*other-system*.xml').Count 1
    }
    Step '16 a task at the startup, one minute later' {
        Show-Tasks
        Expect-Outcome 'done' { New-Task $startup 'Local System' -Start { Set-Choice 'When' 'At startup'; Set-Choice 'Wait' '1 min' }; Allow-Helper; Accept-Question }
    } 'restart'
    Step '15 a task at the sign-in' {
        Show-Tasks
        Expect-Outcome 'done' { New-Task $signIn -Start { Set-Choice 'When' 'At sign-in' } }
    } 'restart'
    # The last one: the PC has to be off when its time comes. See hand.py.
    Step '18 a task for when the PC will be off' {
        Show-Tasks
        $when = Get-NextMinute 150
        Expect-Outcome 'done' { New-Task $missed -Start { Set-Once $when } }
        Ask-Host "log         for $($when.ToString('HH:mm:ss')), and it is $((Get-Date).ToString('HH:mm:ss'))"
    } 'restart'
    Get-Process 'rsvc-app' -ErrorAction SilentlyContinue | Stop-Process -Force
    if (-not (Test-Part 'restart', 'startup') -and (Test-Part 'tasks', 'commands', 'standard')) { Start-Next }
} catch { Ask-Host "log FAILED  the tests stopped: $_ (line $($_.InvocationInfo.ScriptLineNumber))"; Ask-Host 'picture stopped' }
finally { Ask-Host "end $As" }
if ($As -eq 'admin' -and (Test-Part 'restart', 'startup')) { shutdown /s /t 0 }
