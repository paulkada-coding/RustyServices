# Inside the virtual machine, at the end of the installation of Windows: leaves it ready to be copied, and turns it off.
# machine.ps1 puts it in place of ..\windows\setup.ps1, which each copy then runs by itself. ONLY FOR THAT VIRTUAL MACHINE.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\host.ps1"
try {
    if ((Get-CimInstance Win32_ComputerSystem | ForEach-Object { "$($_.Manufacturer) $($_.Model)" }) -notmatch '^QEMU |^Microsoft Corporation Virtual Machine$') { throw 'This is not the virtual machine: nothing was done.' }
    Copy-Item "$PSScriptRoot\next-kit.ps1" 'C:\next-kit.ps1'
    attrib -r 'C:\next-kit.ps1'
    # With the same rights as autounattend.xml gives to setup.ps1.
    $action = New-ScheduledTaskAction 'powershell.exe' '-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File C:\next-kit.ps1'
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
    Register-ScheduledTask 'rsvc-next-kit' -Action $action -Trigger (New-ScheduledTaskTrigger -AtLogOn) -Settings $settings `
        -Principal (New-ScheduledTaskPrincipal -UserId $env:USERNAME -RunLevel Highest) | Out-Null
    Ask-Host "log $((Get-CimInstance Win32_OperatingSystem).Caption) $([Environment]::OSVersion.Version)"
    Ask-Host 'ready'
    shutdown /s /t 0
} catch { Ask-Host "log FAILED  the preparation: $_"; Ask-Host 'not-ready' }
