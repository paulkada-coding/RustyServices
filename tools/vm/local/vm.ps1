# The tests on Windows 11 in a virtual machine on this PC, inside Docker. Nothing is installed or changed in the Windows of the PC.
# See docs/vm-tests.md.
#
#   powershell -ExecutionPolicy Bypass -File tools\vm\local\vm.ps1 -Do Prepare   once: downloads Windows (8 GB) and installs it
#   powershell -ExecutionPolicy Bypass -File tools\vm\local\vm.ps1               the tests, on a new copy of that Windows
#   ... -Do Open     only installs the app in a new copy, to be used by hand from http://127.0.0.1:6080/vnc.html
#   ... -Do Stop     turns the machine off
#   ... -Do Remove   deletes Windows and the image from Docker
#
# -Source: another folder with the project, such as a worktree. -Kit: programs already built, with setup.exe. -Keep: after the tests
# the machine stays on. Preparing means accepting the license of the evaluation version of Windows 11 Enterprise.
param(
    [ValidateSet('Prepare', 'Test', 'Open', 'Stop', 'Remove')][string]$Do = 'Test',
    [string]$Source = "$PSScriptRoot\..\..\..", [string]$Kit, [string]$Pictures, [string]$Memory = '4G', [switch]$Keep, [switch]$Force)
$ErrorActionPreference = 'Stop'
$image, $volume, $name = 'rsvc-vm', 'rsvc-vm', 'rsvc-vm'
$Source = (Resolve-Path $Source).Path

function Invoke-Docker { & docker @args; if ($LASTEXITCODE) { throw "docker $($args[0]) ended with $LASTEXITCODE" } }

if ($Do -eq 'Stop') { Invoke-Docker stop -t 1 $name; return }
if ($Do -eq 'Remove') { Invoke-Docker volume rm $volume; Invoke-Docker image rm $image; return }

Invoke-Docker info --format 'Docker {{.ServerVersion}}'
if (docker ps -q --filter "name=^$name$") { throw 'The machine is already on: vm.ps1 -Do Stop' }

# Not there after each start of Docker.
wsl -d docker-desktop -- sh -c '[ -c /dev/kvm ] || modprobe kvm_intel 2>/dev/null || modprobe kvm_amd 2>/dev/null; [ -c /dev/kvm ]'
if ($LASTEXITCODE) { throw 'Docker cannot start virtual machines here (/dev/kvm is missing).' }

if ($Do -ne 'Prepare') {
    if (-not $Kit) {
        & "$Source\tools\vm\build-kit.ps1"
        & "$Source\tools\installer\build.ps1"
        $Kit = "$Source\target\vm-kit"
        # The last one: an older version may still be there.
        Copy-Item (Get-ChildItem "$Source\target\installer\*-setup.exe" | Sort-Object LastWriteTime)[-1].FullName "$Kit\setup.exe" -Force
    }
    $Kit = (Resolve-Path $Kit).Path
    if (-not (Test-Path "$Kit\setup.exe")) { throw "There is no setup.exe in $Kit" }
}

# The memory with which Linux remembers files, such as a Windows just downloaded, goes back to the PC.
wsl -d docker-desktop -- sh -c 'sync; echo 3 > /proc/sys/vm/drop_caches'
foreach ($attempt in 1..12) {
    # It takes up to a minute.
    Start-Sleep 5
    $free = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1MB
    if ($free -ge 5) { break }
}
if ($free -lt 3 -and -not $Force) { throw ('Only {0:N1} GB of memory are free, and at least 3 are needed. Close some programs, or use -Force.' -f $free) }

Invoke-Docker build -q -t $image $PSScriptRoot | Out-Null
if (-not $Pictures) { $Pictures = "$Source\target\vm-pictures\$(Get-Date -Format 'yyyy-MM-dd-HHmmss')" }
New-Item -ItemType Directory -Force $Pictures | Out-Null
$options = '--rm', '-v', "${volume}:/vm", '-v', "$Source\tools\vm:/source:ro"
if ($Do -eq 'Prepare') { Invoke-Docker run @options $image bash /local/download.sh }
else { $options += '-v', "${Kit}:/kit:ro" }
"The screen: http://127.0.0.1:6080/vnc.html    The pictures: $Pictures"
$step = @{ Prepare = 'install'; Test = 'test'; Open = 'open' }[$Do]
# Not all the processors: one or more stay free for who is using the PC.
Invoke-Docker run @options --name $name --init --cpus $([Math]::Max(1, [Math]::Min(5, [Environment]::ProcessorCount - 1))) --device /dev/kvm -p 127.0.0.1:6080:6080 -v "${Pictures}:/pictures" `
    -e "MEMORY=$Memory" -e "KEEP=$([int][bool]$Keep)" $image bash /local/machine.sh $step
