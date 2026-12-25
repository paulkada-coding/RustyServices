# Inside the virtual machine, with administrator rights: the automatic tests of the commands, then signs in as a user without
# administrator rights. ONLY FOR THE VIRTUAL MACHINE of start.sh.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\host.ps1"
try {
    if ((Get-CimInstance Win32_ComputerSystem).Manufacturer -ne 'QEMU') { throw 'This is not the virtual machine: nothing was done.' }
    $kit = Split-Path $PSScriptRoot
    powershell -NoProfile -ExecutionPolicy Bypass -File "$kit\run.ps1" | Where-Object { $_ } | ForEach-Object { Ask-Host "log $_" }
    & "$kit\run.ps1" -Prepare | Out-Null
    $signIn = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
    Set-ItemProperty $signIn AutoAdminLogon '1'
    Set-ItemProperty $signIn DefaultUserName 'plain'
    Set-ItemProperty $signIn DefaultDomainName $env:COMPUTERNAME
    Set-ItemProperty $signIn DefaultPassword (Get-Content "$kit\password.txt" -Raw).Trim()
    Remove-ItemProperty $signIn AutoLogonCount -ErrorAction SilentlyContinue
    Ask-Host 'restarting'
    shutdown /r /t 0
} catch { Ask-Host "log FAILED  going on as another user: $_"; Ask-Host 'restarting' }
