# Makes changes from the window of the app, as a user would, and compares the result with what Windows says.
# ONLY FOR A VIRTUAL MACHINE: it refuses to run elsewhere. To be started as administrator, from the folder made by build-kit.ps1:
# an app started by an administrator gets no permission prompt, which has to be tested by hand. See docs/vm-tests.md.
param([string]$Pictures = "$PSScriptRoot\pictures")
$ErrorActionPreference = 'Stop'
$computer = Get-CimInstance Win32_ComputerSystem
if ("$($computer.Manufacturer) $($computer.Model)" -notmatch 'VirtualBox|VMware|Virtual Machine|QEMU') {
    throw "This is not a virtual machine ($($computer.Manufacturer) $($computer.Model)): nothing was done."
}
. "$PSScriptRoot\driver.ps1"
New-Item -ItemType Directory -Force $Pictures | Out-Null
$program = "$PSScriptRoot\rsvc-app.exe"
$historyFile = "$env:LOCALAPPDATA\RustyWinAdmin\history.jsonl"
$deletedFolder = "$env:LOCALAPPDATA\RustyWinAdmin\deleted"
$user, $base, $slow = 'RSVC test: needs base', 'RSVC test: base', 'RSVC test: slow to stop'
$script:failed = 0; $script:picture = 0

function Step([string]$What, [scriptblock]$Do) {
    try { & $Do | Out-Null; "ok      $What" }
    catch { $script:failed++; "FAILED  ${What}: $_" }
    $script:picture++
    if (-not $app.HasExited) { Save-Picture ('{0}\{1:00}.png' -f $Pictures, $script:picture) }
}
function Wait-Service([string]$Name, [string]$State, [int]$Seconds = 30) {
    Wait-For "$Name is $State" { (Get-Service $Name).Status -eq $State } $Seconds
}
function Get-StartType([string]$Name) { (Get-CimInstance Win32_Service -Filter "Name='$Name'").StartMode }
function Get-TaskState { [string](Get-ScheduledTask -TaskPath '\rsvc-test\' -TaskName 'task').State }
# Each change once, with its last outcome.
function Get-History {
    $records = [ordered]@{}
    Get-Content $historyFile -Encoding UTF8 | ForEach-Object { $record = $_ | ConvertFrom-Json; $records["$($record.id)"] = $record }
    @($records.Values)
}
function Wait-Result([string]$Name, [string]$Result) { Wait-Element "$([regex]::Escape($Name)).*$Result" 90 }
function Get-Account([string]$Name) { (Get-CimInstance Win32_Service -Filter "Name='$Name'").StartName }
# From the properties of the selected service to the preview. $User is written after choosing "A user".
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
if (Test-Path $historyFile) { throw "There is already a history in ${historyFile}: these tests need a new user." }
& "$PSScriptRoot\run.ps1" -Prepare
# Made for these tests, on a computer that is thrown away. Letters and digits, which the keyboard of the test can write.
$person = 'rsvctestann'
$password = 'Aa1' + [guid]::NewGuid().ToString('N')
New-LocalUser $person -Password (ConvertTo-SecureString $password -AsPlainText -Force) | Out-Null
try {
    try { Start-App $program }
    catch {
        # What was there instead of the list.
        $problem = $_
        try {
            "The app has ended: $($app.HasExited). In the window: $((Find-All '.' | ForEach-Object { $_.Current.Name } | Select-Object -First 60) -join ' | ')"
            Save-Screen "$Pictures\start-screen.png"; Save-Picture "$Pictures\start.png"
        } catch { "(nothing more is known: $_)" }
        throw $problem
    }
    Step 'start a service, with the one it needs' {
        Select-Entry 'rsvc' $user
        Push-Button '^Start$'
        Confirm-Preview '^Start .*needs base.*\?$' 'Start 2 services'
        Wait-Service 'rsvc-test-user' 'Running'; Wait-Service 'rsvc-test-base' 'Running'
        Wait-Result $user 'Done$'
    }
    Step 'undo it: only that service stops' {
        Undo-Change $user
        Confirm-Preview '^Stop .*needs base.*\?$' 'Stop'
        Wait-Service 'rsvc-test-user' 'Stopped'
        Wait-Result $user 'undo.*Done$'
        if ((Get-Service 'rsvc-test-base').Status -ne 'Running') { throw 'the other one stopped too' }
    }
    Step 'disable a service from the menu' {
        Select-Entry 'rsvc' $base
        Push-Button '^Start type$'
        Push-Button '^Disable$'
        Confirm-Preview '^Disable .*base.*\?$' 'Disable'
        Wait-Result $base 'Manual to Disabled.*Done$'
        if ((Get-StartType 'rsvc-test-base') -ne 'Disabled') { throw (Get-StartType 'rsvc-test-base') }
    }
    Step 'undo it' {
        Undo-Change $base
        Confirm-Preview '^Set .*base.* to manual\?$' 'Set to manual'
        Wait-Result $base 'undo.*Done$'
        if ((Get-StartType 'rsvc-test-base') -ne 'Manual') { throw (Get-StartType 'rsvc-test-base') }
    }
    Step 'choose what happens if a service fails, from its properties' {
        Push-Button '^Properties'
        [void](Wait-Element '^Properties of .*base')
        Start-Sleep -Milliseconds 700
        Open-Tab 'If it fails'
        Push-Button '^The first time: Nothing$'
        Push-Button '^Restart it$'
        [void](Wait-Element '^The first time: Restart it$')
        Push-Button '^Continue'
        Confirm-Preview '^Change what happens if .*base.* fails\?$' 'Change recovery'
        Wait-Result $base 'If it fails.*Done$'
        $says = (sc.exe qfailure 'rsvc-test-base') -join ' '
        if ($says -notmatch '60000') { throw $says }
    }
    Step 'undo it' {
        Undo-Change $base
        Confirm-Preview '^Change what happens if .*base.* fails\?$' 'Change recovery'
        Wait-Result $base 'undo.*Done$'
        $says = (sc.exe qfailure 'rsvc-test-base') -join ' '
        if ($says -match '60000') { throw $says }
    }
    Step 'another account, but answering no' {
        Choose-Account 'Local System' 'Local Service'
        Answer-Question $false "$Pictures\question.png"
        Wait-Result $base 'It was not confirmed'
        if ((Get-Account 'rsvc-test-base') -ne 'LocalSystem') { throw (Get-Account 'rsvc-test-base') }
    }
    Step 'another account' {
        Choose-Account 'Local System' 'Local Service'
        Answer-Question $true
        Wait-Result $base 'to Local Service.*Done$'
        if ((Get-Account 'rsvc-test-base') -notmatch 'Local ?Service$') { throw (Get-Account 'rsvc-test-base') }
    }
    Step 'undo it' {
        Undo-Change $base
        Confirm-Preview '^Change the account of ' 'Change account'
        Answer-Question $true
        Wait-Result $base 'undo.*Done$'
        if ((Get-Account 'rsvc-test-base') -ne 'LocalSystem') { throw (Get-Account 'rsvc-test-base') }
    }
    Step 'a user, without giving the password' {
        Choose-Account 'Local System' 'A user' $person
        Answer-Password '' "$Pictures\password.png"
        Wait-Result $base 'It was not confirmed'
        if ((Get-Account 'rsvc-test-base') -ne 'LocalSystem') { throw (Get-Account 'rsvc-test-base') }
    }
    Step 'a user, with a wrong password and then the right one' {
        Choose-Account 'Local System' 'A user' $person
        Answer-Password 'wrong1'
        Answer-Password $password "$Pictures\password-again.png"
        Wait-Result $base 'Done$'
        if ((Get-Account 'rsvc-test-base') -ne ".\$person") { throw (Get-Account 'rsvc-test-base') }
    }
    Step 'the service runs as that user, restarted with the right button' {
        Select-Entry 'rsvc' $base -Right
        Push-Button '^Restart$' 'MenuItem'
        Confirm-Preview '^Restart .*base.*\?$' 'Restart'
        Wait-Result $base 'Restart.*Done$'
        $process = Get-CimInstance Win32_Service -Filter "Name='rsvc-test-base'"
        $owner = (Get-CimInstance Win32_Process -Filter "ProcessId=$($process.ProcessId)" | Invoke-CimMethod -MethodName GetOwner).User
        if ($owner -ne $person) { throw $owner }
    }
    Step 'every request for the password came in front of the app' {
        if ($script:hiddenRequests) { throw "$script:hiddenRequests stayed behind" }
    }
    Step 'the password is not in the history' {
        if (Select-String -Path $historyFile -SimpleMatch $password -Quiet) { throw 'it is there' }
    }
    Step 'disable a task' {
        Open-Tab 'Scheduled tasks'
        Select-Entry 'rsvc' 'task'
        Push-Button '^Disable$'
        Confirm-Preview '^Disable .*task.*\?$' 'Disable'
        Wait-Result 'task' 'Disabled.*Done$'
        if ((Get-TaskState) -ne 'Disabled') { throw (Get-TaskState) }
    }
    Step 'undo it' {
        Undo-Change 'task'
        Confirm-Preview '^Enable .*task.*\?$' 'Enable'
        Wait-Result 'task' 'undo.*Done$'
        if ((Get-TaskState) -ne 'Ready') { throw (Get-TaskState) }
    }
    # Its arguments have a space, a point and a minus: what is written has to arrive as it is.
    $mine, $full = 'rsvc-test-mine', 'rsvc-test-full'
    Step 'a new task, which runs as the user' {
        New-Task $mine
        Wait-Result $mine 'Created.*Done$'
        $task = Get-Task $mine
        $found = $task.Actions[0].Execute, $task.Actions[0].Arguments, $task.Principal.LogonType, $task.Principal.RunLevel, $task.Triggers[0].StartBoundary -join '|'
        if ($found -notmatch '\\PING\.EXE\|-n 1 127\.0\.0\.1\|Interactive\|Limited\|2035-03-01T') { throw $found }
    }
    Step 'edit it' {
        Select-Entry 'rsvc' $mine
        $script:before = Export-ScheduledTask -TaskPath '\' -TaskName $mine
        Edit-Task $mine '-n 2 127.0.0.1'
        Confirm-Preview '^Save the changes to .*\?$' 'Save changes'
        Wait-Result $mine 'Edited.*Done$'
        $found = (Get-Task $mine).Actions[0].Arguments
        if ($found -ne '-n 2 127.0.0.1') { throw $found }
    }
    Step 'undo it' {
        Undo-Change $mine
        Confirm-Preview '^Save the changes to .*\?$' 'Save changes'
        Wait-Result $mine 'undo.*Done$'
        $found = Export-ScheduledTask -TaskPath '\' -TaskName $mine
        if ($found -ne $script:before) { throw $found }
    }
    Step 'delete it: a copy is kept' {
        Select-Entry 'rsvc' $mine
        Push-Button '^Delete$'
        Confirm-Preview '^Delete .*\?$' 'Delete'
        Wait-Result $mine 'Deleted.*Done$'
        if (Get-Task $mine) { throw 'it is still there' }
        $copy = @(Get-ChildItem $deletedFolder -Filter "*$mine*.xml")
        if ($copy.Count -ne 1) { throw "$($copy.Count) copies" }
        # As the console of Windows would read it.
        $kept = [xml](Get-Content $copy[0].FullName -Raw)
        if ($kept.Task.Actions.Exec.Arguments -ne '-n 1 127.0.0.1') { throw $kept.OuterXml }
    }
    Step 'undo it' {
        Undo-Change $mine
        Confirm-Preview '^Put back .*\?$' 'Put back'
        Wait-Result $mine 'undo.*Done$'
        $found = Export-ScheduledTask -TaskPath '\' -TaskName $mine
        if ($found -ne $script:before) { throw $found }
    }
    Step 'a new task with full rights, but answering no' {
        New-Task $full 'Local System'
        Answer-Question $false "$Pictures\question-task.png"
        Wait-Result $full 'It was not confirmed'
        if (Get-Task $full) { throw 'it was made' }
    }
    Step 'a new task with full rights' {
        New-Task $full 'Local System'
        Answer-Question $true
        Wait-Result $full 'Created.*Done$'
        $found = (Get-Task $full).Principal.UserId
        if ($found -notmatch 'SYSTEM|S-1-5-18') { throw $found }
    }
    Step 'delete it, without another question' {
        Select-Entry 'rsvc' $full
        Push-Button '^Delete$'
        Confirm-Preview '^Delete .*\?$' 'Delete'
        Wait-Result $full 'Deleted.*Done$'
        if (Get-Task $full) { throw 'it is still there' }
    }
    Step 'undo it, with a question' {
        Undo-Change $full
        Confirm-Preview '^Create .*\?$' 'Create'
        Answer-Question $true
        Wait-Result $full 'undo.*Done$'
        if (-not (Get-Task $full)) { throw 'it is not there' }
    }
    Step 'a change that is only previewed does nothing' {
        $before = (Get-History).Count
        Open-Tab 'Services'
        Select-Entry 'rsvc' $base
        Push-Button '^Stop$'
        [void](Wait-Element '^Stop .*base.*\?$')
        Start-Sleep -Milliseconds 700
        Send-Key 0x0D
        Send-Key 0x1B
        Start-Sleep 2
        if ((Get-Service 'rsvc-test-base').Status -ne 'Running' -or (Get-History).Count -ne $before) { throw 'something changed' }
    }
    # The names of the button go on with its hint. In these tests Windows shows no prompt: the app already has the rights.
    function Get-Helper { @(Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue) }
    Step 'lock what the last change had started' {
        if (-not (Find-All '^Administrator\. .*5 minutes')) {
            # More than 5 minutes ago: another one.
            Push-Button '^Standard\.'
        }
        Push-Button '^Administrator\.'
        [void](Wait-Element '^Standard\.')
        if (Get-Helper) { throw 'the helper is still there' }
    }
    Step 'unlock' {
        Push-Button '^Standard\.'
        [void](Wait-Element '^Administrator\. .*or close the app')
        if ((Get-Helper).Count -ne 1) { throw "$((Get-Helper).Count) helpers" }
        [void](Wait-Element '^Used by RustyWinAdmin itself: .*CPU of this PC\. Apart, .*CPU of this PC\.$')
    }
    Step 'lock while a service is stopping: only when the change ends' {
        $helper = (Get-Helper)[0].Id
        Select-Entry 'rsvc' $slow
        Push-Button '^Start$'
        Confirm-Preview '^Start .*slow.*\?$' 'Start'
        Wait-Service 'rsvc-test-slow' 'Running'
        Wait-Result $slow 'Done$'
        Push-Button '^Stop$'
        Confirm-Preview '^Stop .*slow.*\?$' 'Stop'
        Wait-Service 'rsvc-test-slow' 'StopPending'
        Push-Button '^Administrator\.'
        [void](Wait-Element '^Administrator\. .*as soon as the change')
        Start-Sleep 3
        if ((Get-Helper).Id -ne $helper) { throw 'the change was left half done' }
        Wait-Result $slow 'accepted it'
        [void](Wait-Element '^Standard\.')
        if (Get-Helper) { throw 'the helper is still there' }
        Wait-Service 'rsvc-test-slow' 'Stopped' 100
    }
    Step 'unlock again: the next test closes the app' {
        Push-Button '^Standard\.'
        [void](Wait-Element '^Administrator\. .*or close the app')
    }
    Step 'close the app while a service is stopping' {
        Select-Entry 'rsvc' $slow
        Push-Button '^Start$'
        Confirm-Preview '^Start .*slow.*\?$' 'Start'
        Wait-Service 'rsvc-test-slow' 'Running'
        Wait-Result $slow 'Done$'
        Push-Button '^Stop$'
        Confirm-Preview '^Stop .*slow.*\?$' 'Stop'
        Wait-Service 'rsvc-test-slow' 'StopPending'
        [void]$app.CloseMainWindow()
        if (-not $app.WaitForExit(10000)) { throw 'the app did not close' }
        $last = (Get-History)[-1]
        if ($last.outcome -ne 'pending') { throw "the history says $($last.outcome | ConvertTo-Json -Compress)" }
        Wait-Service 'rsvc-test-slow' 'Stopped' 100
        Wait-For 'the helper ends' { -not (Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue) } 30
    }
    if (-not $app.HasExited) { Stop-Process $app; $app.WaitForExit() }
    Start-App $program
    Step 'the next start says that the result is not known' {
        Wait-For 'the history is completed' { (Get-History)[-1].outcome -eq 'interrupted' }
        Push-Button '^History of changes$'
        Wait-Element 'The result is not known'
    }
    Step 'the history is complete' {
        # Those with a reason are not simple texts.
        $outcomes = (Get-History | ForEach-Object { if ($_.outcome -is [string]) { $_.outcome } else { $_.outcome.PSObject.Properties.Name } }) -join ' '
        $expected = @('done') * 6 + 'refused', 'done', 'done', 'refused' + @('done') * 9 + 'refused' + @('done') * 4 + 'unfinished', 'done', 'interrupted'
        if ($outcomes -ne ($expected -join ' ')) { throw $outcomes }
        if (@(Get-History | Where-Object { $_.PSObject.Properties['undoes'] }).Count -ne 8) { throw 'the undos are not eight' }
    }
    # After the check of the history, which counts what was done before.
    . "$PSScriptRoot\startup.ps1"
    # The history is still open, and the first press outside would only close it.
    Send-Key 0x1B
    Start-Sleep -Milliseconds 800
    foreach ($place in 'myrun', 'pcfolder') {
        Step "turn off a startup app and undo it: $place" {
            $name = Get-StartupName $place 'stays'
            Open-Tab 'Startup apps'
            Select-Entry $place $name
            Push-Button '^Turn off$'
            Confirm-Preview '^Turn off .*\?$' 'Turn off'
            Wait-Result $name 'Turned off.*Done$'
            if ((Get-Switch $place 'stays') -ne '3 and a time') { throw (Get-Switch $place 'stays') }
            Undo-Change $name
            Confirm-Preview '^Turn on .*\?$' 'Turn on'
            Wait-Result $name 'undo.*Done$'
            if ((Get-Switch $place 'stays') -ne '2') { throw (Get-Switch $place 'stays') }
        }
    }
    Step 'why a service failed, in its details' {
        Open-Tab 'Services'
        Select-Entry 'rsvc' 'RSVC test: fails to start'
        Push-Button '^Start$'
        Confirm-Preview '^Start .*fails to start.*\?$' 'Start'
        [void](Wait-Element '^Recorded by Windows$')
        [void](Wait-Element '^1 problem since ')
        Push-Button '^Show all that was recorded$'
        [void](Wait-Element '^(Did not start|Stopped with an error)')
    }
    # What comes first in the details: the last result, or what was recorded.
    function Get-FirstWhy {
        [void](Wait-Element '^Recorded by Windows$')
        Start-Sleep 2 # the answer of the log can move them
        (Find-All '^(Last result|Recorded by Windows)$' | Select-Object -First 1).Current.Name
    }
    foreach ($isOn in $false, $true) {
        Step "why a task failed, with its history $(if ($isOn) { 'on' } else { 'off' })" {
            $history = 'Microsoft-Windows-TaskScheduler/Operational'
            & wevtutil.exe sl $history "/e:$("$isOn".ToLower())" '/q:true'
            $action = New-ScheduledTaskAction -Execute "$env:SystemRoot\System32\cmd.exe" -Argument '/c exit 3'
            $principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount
            Register-ScheduledTask -TaskName 'rsvc-test-code' -Action $action -Principal $principal -Force | Out-Null
            Start-ScheduledTask -TaskName 'rsvc-test-code'
            Wait-For 'it ends' { (Get-ScheduledTaskInfo -TaskName 'rsvc-test-code').LastTaskResult -eq 3 } 30 | Out-Null
            Push-Button '^Refresh everything'
            Start-Sleep 5
            Open-Tab 'Scheduled tasks'
            Select-Entry 'rsvc' 'rsvc-test-code'
            # In the first box, above what was recorded: with the history off it is all that is known.
            $first = Get-FirstWhy
            if ($first -ne 'Last result') { throw "first there is '$first'" }
            if ($isOn) {
                # It stays open from one entry to the other, if the step before got that far.
                if (-not (Find-All '^Show only the summary$')) { Push-Button '^Show all that was recorded$' }
                [void](Wait-Element '^Ended with an error')
            }
        }
    }
    Step 'open the Event Viewer from the event logs' {
        Open-Tab 'Event logs'
        Push-Mouse (Wait-Element '^System(,|$)' 30)
        Push-Button '^Open Windows Event Viewer$'
        $viewer = Wait-For 'it opens' { Get-Process 'mmc' -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowTitle -match 'Event Viewer' } } 60
        $viewer | Stop-Process -Force
    }
    . "$PSScriptRoot\logs.ps1"
    Test-LogsWindow
} catch {
    $script:failed++; "FAILED  $_"
} finally {
    if (-not $app.HasExited) { Stop-Process $app }
    & "$PSScriptRoot\run.ps1" -Remove
    Remove-Item "$deletedFolder\*rsvc-test-*.xml" -ErrorAction SilentlyContinue
    Remove-LocalUser $person
}
if ($script:failed) {
    if (Test-Path $historyFile) { Get-Content $historyFile -Encoding UTF8 }
    "`nTOTAL: $script:failed FAILED"; exit 1
}
"`nTOTAL: everything passed"
exit 0
