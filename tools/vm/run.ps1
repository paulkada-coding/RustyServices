# Tests every change and its undo with the real rsvc-helper. ONLY FOR A VIRTUAL MACHINE: it refuses to run elsewhere.
# To be started as administrator, from the folder made by build-kit.ps1. See docs/vm-tests.md.
#
#   powershell -ExecutionPolicy Bypass -File run.ps1            tests, then removes what it added
#   powershell -ExecutionPolicy Bypass -File run.ps1 -Prepare   only adds the test services and task, for the tests by hand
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

$names = 'rsvc-test-user', 'rsvc-test-base', 'rsvc-test-slow', 'rsvc-test-fails'

function Remove-TestEntries {
    Unregister-ScheduledTask -TaskPath '\rsvc-test\' -TaskName 'task' -Confirm:$false -ErrorAction SilentlyContinue
    foreach ($name in $names) {
        if (-not (Get-Service $name -ErrorAction SilentlyContinue)) { continue }
        # The slow one takes more than a minute.
        sc.exe stop $name | Out-Null
        $end = (Get-Date).AddSeconds(100)
        while ((Get-Service $name).Status -ne 'Stopped' -and (Get-Date) -lt $end) { Start-Sleep 1 }
        sc.exe delete $name | Out-Null
    }
}

function Add-TestEntries {
    $program = '"' + (Join-Path $PSScriptRoot 'rsvc-probe.exe') + '" --service'
    New-Service 'rsvc-test-base' "$program normal" -StartupType Manual -DisplayName 'RSVC test: base' | Out-Null
    New-Service 'rsvc-test-user' "$program normal" -StartupType Manual -DisplayName 'RSVC test: needs base' -DependsOn 'rsvc-test-base' | Out-Null
    New-Service 'rsvc-test-slow' "$program slow" -StartupType Manual -DisplayName 'RSVC test: slow to stop' | Out-Null
    New-Service 'rsvc-test-fails' "$program fails" -StartupType Manual -DisplayName 'RSVC test: fails to start' | Out-Null
    $action = New-ScheduledTaskAction -Execute "$env:SystemRoot\System32\PING.EXE" -Argument '-n 300 127.0.0.1'
    $task = @{ TaskPath = '\rsvc-test\'; TaskName = 'task'; Action = $action }
    # By hand it belongs to the user, who has to see it in the app. The automatic tests may run where nobody is signed in.
    if (-not $Prepare) { $task.Principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount }
    Register-ScheduledTask @task | Out-Null
}

Remove-TestEntries
if ($Remove) { 'Removed.'; return }
Add-TestEntries
if ($Prepare) { 'The test services and task are ready: search "rsvc" in the app.'; return }
try {
    & "$PSScriptRoot\tests\rsvc-app.exe" --vm-test
    $failed = $LASTEXITCODE
    & "$PSScriptRoot\rsvc-probe.exe" --vm-impostor "$PSScriptRoot\tests\rsvc-helper.exe"
    $failed += $LASTEXITCODE
    Start-Sleep 2
    $left = @(Get-Process 'rsvc-helper' -ErrorAction SilentlyContinue).Count
    if ($left) { $failed++; "FAILED  $left helpers are still running" } else { 'ok      the helper closes with the app' }
} finally { Remove-TestEntries }
if ($failed) { "`nTOTAL: $failed FAILED"; exit 1 }
"`nTOTAL: everything passed"
exit 0
