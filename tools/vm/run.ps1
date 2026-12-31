# Tests every change and its undo with the real rsvc-helper. ONLY FOR A VIRTUAL MACHINE: it refuses to run elsewhere.
# To be started as administrator, from the folder made by build-kit.ps1. See docs/vm-tests.md.
#
#   powershell -ExecutionPolicy Bypass -File run.ps1            tests, then removes what it added
#   powershell -ExecutionPolicy Bypass -File run.ps1 -Prepare   only adds the test services, tasks and startup apps, for the
#                                                               tests by hand
#   powershell -ExecutionPolicy Bypass -File run.ps1 -Remove    only removes them
param([switch]$Prepare, [switch]$Remove)
$ErrorActionPreference = 'Stop'

$computer = Get-CimInstance Win32_ComputerSystem
if ("$($computer.Manufacturer) $($computer.Model)" -notmatch 'VirtualBox|VMware|Virtual Machine|QEMU') {
    throw "This is not a virtual machine ($($computer.Manufacturer) $($computer.Model)): nothing was done."
}
$principal = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'Start PowerShell as administrator.'
}

. "$PSScriptRoot\startup.ps1"
. "$PSScriptRoot\events.ps1"
. "$PSScriptRoot\task-events.ps1"
. "$PSScriptRoot\logs.ps1"
$names = 'rsvc-test-user', 'rsvc-test-base', 'rsvc-test-slow', 'rsvc-test-fails'

# Where every account can read it.
$folder = "$env:ProgramData\rsvc-test"
# The user without administrator rights.
$person = 'rsvctestbob'

# Everything whose name begins with "rsvc-test-", and the whole folder "rsvc-test". Nothing else.
function Remove-TestTasks {
    $scheduler = New-Object -ComObject Schedule.Service
    $scheduler.Connect()
    $root = $scheduler.GetFolder('\')
    $own = try { $root.GetFolder('rsvc-test') } catch { $null }
    foreach ($place in @($root, $own)) {
        if (-not $place) { continue }
        # 1: also the hidden ones.
        foreach ($task in @($place.GetTasks(1))) {
            if ($place.Path -eq '\' -and $task.Name -notlike 'rsvc-test-*') { continue }
            try { $task.Stop(0) } catch { } # it was not running
            $place.DeleteTask($task.Name, 0)
        }
    }
    if ($own) { $root.DeleteFolder('rsvc-test', 0) }
    # A user must not be able to leave it there: see "nor move it" in vm_tasks.rs.
    Remove-Item "$env:SystemRoot\System32\Tasks\rsvc-test-moved" -Force -ErrorAction SilentlyContinue
}

# The tests make it, and remove it unless they stop half-way.
function Remove-UserFiles {
    $files = "$env:USERPROFILE\rsvc-test"
    # First the link alone: what it points to must not be touched.
    if (Test-Path "$files\link") { [IO.Directory]::Delete("$files\link") }
    if (Test-Path $files) { Remove-Item $files -Recurse -Force }
}

function Remove-Person {
    $user = Get-LocalUser $person -ErrorAction SilentlyContinue
    if (-not $user) { return }
    $sid = $user.SID.Value
    Remove-LocalUser $person
    # Its folder is still in use for a moment after its last program ended.
    foreach ($attempt in 1..20) {
        $found = Get-CimInstance Win32_UserProfile -Filter "SID='$sid'"
        if (-not $found) { return }
        try { $found | Remove-CimInstance; return } catch { Start-Sleep -Milliseconds 500 }
    }
    "        (the folder of $person could not be removed)"
}

function Remove-TestEntries {
    Remove-TestTasks
    Remove-FailingEntries
    Remove-EventEntries
    Remove-LogEntries
    # Before the folder, where the packages are.
    Remove-StartupEntries
    Remove-UserFiles
    Remove-Person
    foreach ($name in $names) {
        if (-not (Get-Service $name -ErrorAction SilentlyContinue)) { continue }
        # The slow one takes more than a minute.
        sc.exe stop $name | Out-Null
        $end = (Get-Date).AddSeconds(100)
        while ((Get-Service $name).Status -ne 'Stopped' -and (Get-Date) -lt $end) { Start-Sleep 1 }
        sc.exe delete $name | Out-Null
    }
    # The process of a service that has just stopped may still hold the file.
    foreach ($attempt in 1..20) {
        if (-not (Test-Path $folder)) { break }
        Remove-Item $folder -Recurse -Force -ErrorAction SilentlyContinue
        if (Test-Path $folder) { Start-Sleep -Milliseconds 500 }
    }
}

# A task as another program could make it, with settings that the app does not know: they must survive every edit. The same
# names are in UNKNOWN, in tools/probe/src/vm_tasks.rs. It never starts by itself: the date is far away.
function Add-OtherTask([string]$Name, [string]$Account, [string]$Trigger) {
    $isPerson = $Account -ne 'S-1-5-18'
    $logon = if ($isPerson) { '<LogonType>InteractiveToken</LogonType>' }
    $permission = if ($isPerson) { "(A;;FA;;;$Account)" }
    $definition = @"
<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.4" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Date>2026-01-02T03:04:05</Date>
    <Author>RSVC tests</Author>
    <Version>1.2.3</Version>
    <Description>Made by another program</Description>
    <Documentation>Some words &amp; a sign</Documentation>
    <Source>RSVC</Source>
    <SecurityDescriptor>D:(A;;FA;;;BA)(A;;FA;;;SY)(A;;FRFX;;;AU)$permission</SecurityDescriptor>
  </RegistrationInfo>
  <Triggers>
    $Trigger
  </Triggers>
  <Principals>
    <Principal id="Somebody">
      <UserId>$Account</UserId>
      $logon
    </Principal>
  </Principals>
  <Settings>
    <Hidden>true</Hidden>
    <Priority>5</Priority>
    <WakeToRun>true</WakeToRun>
    <RunOnlyIfNetworkAvailable>true</RunOnlyIfNetworkAvailable>
    <MultipleInstancesPolicy>Queue</MultipleInstancesPolicy>
    <IdleSettings>
      <StopOnIdleEnd>true</StopOnIdleEnd>
      <RestartOnIdle>true</RestartOnIdle>
    </IdleSettings>
    <RestartOnFailure>
      <Interval>PT5M</Interval>
      <Count>3</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Somebody">
    <Exec>
      <Command>$env:SystemRoot\System32\PING.EXE</Command>
      <Arguments>-n 300 127.0.0.1</Arguments>
    </Exec>
  </Actions>
</Task>
"@
    Register-ScheduledTask -TaskPath '\rsvc-test\' -TaskName $Name -Xml $definition | Out-Null
}

function Add-TestEntries {
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item "$PSScriptRoot\rsvc-probe.exe" $folder
    $program = '"' + (Join-Path $folder 'rsvc-probe.exe') + '" --service'
    New-Service 'rsvc-test-base' "$program normal" -StartupType Manual -DisplayName 'RSVC test: base' | Out-Null
    New-Service 'rsvc-test-user' "$program normal" -StartupType Manual -DisplayName 'RSVC test: needs base' -DependsOn 'rsvc-test-base' | Out-Null
    New-Service 'rsvc-test-slow' "$program slow" -StartupType Manual -DisplayName 'RSVC test: slow to stop' | Out-Null
    New-Service 'rsvc-test-fails' "$program fails" -StartupType Manual -DisplayName 'RSVC test: fails to start' | Out-Null
    $action = New-ScheduledTaskAction -Execute "$env:SystemRoot\System32\PING.EXE" -Argument '-n 300 127.0.0.1'
    $task = @{ TaskPath = '\rsvc-test\'; TaskName = 'task'; Action = $action }
    # By hand it belongs to the user, who has to see it in the app. The automatic tests may run where nobody is signed in.
    if (-not $Prepare) { $task.Principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount }
    Register-ScheduledTask @task | Out-Null
    $daily = '<CalendarTrigger><StartBoundary>2035-03-01T09:30:00</StartBoundary><RandomDelay>PT10M</RandomDelay>' +
        '<ScheduleByDay><DaysInterval>2</DaysInterval></ScheduleByDay></CalendarTrigger>'
    Add-OtherTask 'other-mine' ([Security.Principal.WindowsIdentity]::GetCurrent().User.Value) $daily
    Add-OtherTask 'other-system' 'S-1-5-18' $daily
    # A start that the app does not offer.
    Add-OtherTask 'other-idle' 'S-1-5-18' '<IdleTrigger><StartBoundary>2035-03-01T09:30:00</StartBoundary></IdleTrigger>'
}

# The tasks of a user without administrator rights. On the computers of GitHub nobody asks for a permission, so this is the only
# way to know that Windows does not ask for it. Returns nothing: it adds to the failures.
function Test-AsPerson {
    # Made for these tests, on a computer that is thrown away.
    $password = ConvertTo-SecureString ('Aa1' + [guid]::NewGuid().ToString('N')) -AsPlainText -Force
    $user = New-LocalUser $person -Password $password
    # Without this group, which has another name in each language, nobody can sign in.
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $user
    & "$PSScriptRoot\rsvc-probe.exe" --vm-tasks-of $user.SID.Value make
    $script:failed += $LASTEXITCODE
    Start-AsPerson '--vm-tasks-as-user' $password
    "`nTasks that start when an event happens, as a user without administrator rights"
    Start-AsPerson '--vm-task-events-as-user' $password
    & "$PSScriptRoot\rsvc-probe.exe" --vm-tasks-of $user.SID.Value check
    $script:failed += $LASTEXITCODE

    "`nStartup apps, as a user without administrator rights"
    & "$PSScriptRoot\rsvc-probe.exe" --vm-startup-of-everyone make
    $script:failed += [int]($LASTEXITCODE -ne 0)
    Start-AsPerson '--vm-startup-as-user' $password
    & "$PSScriptRoot\rsvc-probe.exe" --vm-startup-of-everyone remove

    "`nWhat Windows recorded, as a user without administrator rights"
    Start-AsPerson "--records-as-in `"$(Get-RecordsFile)`"" $password
}

# Runs some of the tests as that user. It adds to the failures.
function Start-AsPerson([string]$Tests, [securestring]$Password) {
    $start = New-Object Diagnostics.ProcessStartInfo (Join-Path $folder 'rsvc-probe.exe'), $Tests
    $start.UserName = $person; $start.Domain = $env:COMPUTERNAME; $start.Password = $Password
    $start.LoadUserProfile = $true; $start.UseShellExecute = $false; $start.WorkingDirectory = $folder
    $start.RedirectStandardOutput = $true; $start.RedirectStandardError = $true
    $process = [Diagnostics.Process]::Start($start)
    $said, $errors = $process.StandardOutput.ReadToEndAsync(), $process.StandardError.ReadToEndAsync()
    if (-not $process.WaitForExit(600000)) {
        $process.Kill(); $process.WaitForExit()
        'FAILED  the tests as a user do not end'
    }
    $said.Result; $errors.Result
    # A program that ended badly has a negative number, which must not be taken from the others.
    $script:failed += [Math]::Abs($process.ExitCode)
}

Remove-TestEntries
if ($Remove) { 'Removed.'; return }
Add-TestEntries
if ($Prepare) {
    Add-StartupEntries
    'The test services, tasks and startup apps are ready: search "rsvc" in the app.'
    return
}
try {
    & "$PSScriptRoot\tests\rsvc-app.exe" --vm-test
    $failed = $LASTEXITCODE
    "`nTasks, as an administrator"
    & "$PSScriptRoot\tests\rsvc-app.exe" --vm-tasks
    $failed += $LASTEXITCODE
    "`nStartup apps, as an administrator"
    & "$PSScriptRoot\tests\rsvc-app.exe" --vm-startup
    $failed += $LASTEXITCODE
    "`nWhat Windows recorded about the services that fail"
    Test-FailingServices
    "`nWhat Windows recorded about the tasks that fail"
    Test-FailingTasks
    "`nTasks that start when an event happens, as an administrator"
    # While the history of the tasks is on: some of them wait for its events.
    Test-TasksOnEvents
    "`nTasks, as a user without administrator rights"
    Test-AsPerson
    "`nThe tab of the event logs"
    # While the history of the tasks is on, and has real runs.
    Test-Logs
    Test-ClearedHistory
    & "$PSScriptRoot\rsvc-probe.exe" --vm-impostor "$PSScriptRoot\tests\rsvc-helper.exe"
    $failed += $LASTEXITCODE
    Start-Sleep 2
    $left = @(Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue).Count
    if ($left) { $failed++; "FAILED  $left helpers are still running" } else { 'ok      the helper closes with the app' }
} finally { Remove-TestEntries }
if ($failed) { "`nTOTAL: $failed FAILED"; exit 1 }
"`nTOTAL: everything passed"
exit 0
