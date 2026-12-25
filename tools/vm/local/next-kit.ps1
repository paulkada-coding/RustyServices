# Inside a copy of the virtual machine, the first time that it starts: runs setup.ps1 from the CD with the programs to be tested.
# It leaves nothing behind, because the app shows the tasks. ONLY FOR THE VIRTUAL MACHINE of machine.sh.
if ((Get-CimInstance Win32_ComputerSystem).Manufacturer -ne 'QEMU') { exit }
Unregister-ScheduledTask 'rsvc-next-kit' -Confirm:$false
Remove-Item $PSCommandPath
$setup = 'D', 'E', 'F', 'G' | ForEach-Object { "${_}:\kit\windows\setup.ps1" } | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($setup) { powershell -NoProfile -ExecutionPolicy Bypass -File $setup }
