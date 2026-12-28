# Inside the virtual machine, at the end of the installation of Windows: prepares what hand.ps1 needs. Started by
# autounattend.xml, with administrator rights. ONLY FOR THE VIRTUAL MACHINE of start.sh.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\host.ps1"
try {
    if ((Get-CimInstance Win32_ComputerSystem | ForEach-Object { "$($_.Manufacturer) $($_.Model)" }) -notmatch '^QEMU |^Microsoft Corporation Virtual Machine$') { throw 'This is not the virtual machine: nothing was done.' }
    $me = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) { throw 'no administrator rights' }
    $kit = 'C:\vm-kit'
    Copy-Item (Split-Path $PSScriptRoot) $kit -Recurse
    attrib -r "$kit\*" /s

    # A new user finds the desktop, without questions and animations. The screen stays on.
    foreach ($value in @('SOFTWARE\Policies\Microsoft\Windows\OOBE', 'DisablePrivacyExperience', 1),
        @('SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System', 'EnableFirstLogonAnimation', 0)) {
        New-Item "HKLM:\$($value[0])" -Force:(-not (Test-Path "HKLM:\$($value[0])")) -ErrorAction SilentlyContinue | Out-Null
        Set-ItemProperty "HKLM:\$($value[0])" $value[1] $value[2] -Type DWord
    }
    powercfg /change monitor-timeout-ac 0; powercfg /change standby-timeout-ac 0
    Set-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' 'rsvc-signed-in' "powershell -w hidden -ep bypass -f $kit\windows\signed-in.ps1"

    # The same password for everyone: random, and thrown away with the machine.
    $password = ConvertTo-SecureString (Get-Content "$kit\password.txt" -Raw).Trim() -AsPlainText -Force
    foreach ($name in 'plain', 'rsvctestann') {
        New-LocalUser $name -Password $password | Out-Null
        Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $name
    }
    $code = (Start-Process "$kit\setup.exe" '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -PassThru -Wait).ExitCode
    if ($code) { throw "the installer ended with $code" }
    & "$kit\run.ps1" -Prepare | Out-Null
    Ask-Host "log $((Get-CimInstance Win32_OperatingSystem).Caption) $([Environment]::OSVersion.Version)"
    Ask-Host 'ready'
} catch { Ask-Host "log FAILED  the preparation: $_"; Ask-Host 'not-ready' }
