# Inside the virtual machine, with administrator rights: the automatic tests of the commands, then signs in as a user without
# administrator rights. ONLY FOR THE VIRTUAL MACHINE of start.sh.
param([string]$Only)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\host.ps1"
try {
    if ((Get-CimInstance Win32_ComputerSystem | ForEach-Object { "$($_.Manufacturer) $($_.Model)" }) -notmatch '^QEMU |^Microsoft Corporation Virtual Machine$') { throw 'This is not the virtual machine: nothing was done.' }
    $kit = Split-Path $PSScriptRoot

    # The end of test 20: Windows takes the copy that the app kept of a task it could not put back.
    if (Test-Part 'tasks') { try {
        $copy = @(Get-ChildItem "$env:LOCALAPPDATA\RustyWinAdmin\deleted" -Filter '*other-system*.xml')
        Register-ScheduledTask -TaskPath '\rsvc-test\' -TaskName 'other-system' -Xml (Get-Content $copy[0].FullName -Raw) | Out-Null
        # Windows writes the permissions again in its own way.
        $texts = (Get-Content "$env:LOCALAPPDATA\rsvc-other-system.xml" -Raw), (Export-ScheduledTask -TaskPath '\rsvc-test\' -TaskName 'other-system') |
            ForEach-Object { ($_ -replace '<SecurityDescriptor>.*?</SecurityDescriptor>').Trim() }
        if ($texts[0] -ne $texts[1]) { throw "it is different: $($texts[1])" }
        Ask-Host 'log ok      20 Windows imports the copy of the deleted task'
    } catch { Ask-Host "log FAILED  20 Windows imports the copy of the deleted task: $_" } }

    if (Test-Part 'commands') {
        # Thousands of checks: only what is not usual is said one by one.
        $script:passed = 0
        powershell -NoProfile -ExecutionPolicy Bypass -File "$kit\run.ps1" | Where-Object { $_ } | ForEach-Object {
            if ($_ -match '^ok ') { $script:passed++ }
            # Also when tests ended before saying what failed.
            elseif ($_ -match '^TOTAL: .*FAILED') { Ask-Host "log FAILED  the automatic tests: $_" }
            else { Ask-Host "log $_" }
        }
        Ask-Host "log         $script:passed automatic checks passed"
    }
    if (Test-Part 'standard') {
        & "$kit\run.ps1" -Prepare | Out-Null
        $signIn = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
        Set-ItemProperty $signIn AutoAdminLogon '1'
        Set-ItemProperty $signIn DefaultUserName 'plain'
        Set-ItemProperty $signIn DefaultDomainName $env:COMPUTERNAME
        Set-ItemProperty $signIn DefaultPassword (Get-Content "$kit\password.txt" -Raw).Trim()
        Remove-ItemProperty $signIn AutoLogonCount -ErrorAction SilentlyContinue
    }
    Ask-Host 'restarting'
    if (Test-Part 'standard') { shutdown /r /t 0 }
} catch { Ask-Host "log FAILED  going on as another user: $_"; Ask-Host 'restarting' }
