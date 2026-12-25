# Inside the virtual machine, each time that somebody signs in.
. "$PSScriptRoot\host.ps1"
Ask-Host "signed-in $env:USERNAME"
