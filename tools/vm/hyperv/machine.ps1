# On the PC with Hyper-V: creates and removes the virtual machines of the tests. Sent and used by vm.py. It touches only the machines whose
# name begins with "rsvc-" and the folder where it is.
param([Parameter(Mandatory)][ValidateSet('Install', 'Keep', 'Copy', 'Builder', 'Remove')][string]$Do, [string]$Name = 'rsvc-install', [int]$Memory = 6)
$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
$root = $PSScriptRoot
$folder = "$root\$Name"
if ($Name -notmatch '^rsvc-[a-z0-9-]+$') { throw "Not a machine of the tests: $Name" }

function Remove-Machine {
    $vm = Get-VM $Name -ErrorAction SilentlyContinue
    if ($vm) {
        if ($vm.State -ne 'Off') { Stop-VM $vm -TurnOff -Force }
        Remove-VM $vm -Force
    }
    # The disk is free only after a moment.
    foreach ($attempt in 1..20) {
        if (-not (Test-Path $folder)) { return }
        try { Remove-Item $folder -Recurse -Force; return } catch { Start-Sleep 1 }
    }
    throw "The folder $folder is still in use"
}

# With the same objects of Windows that Explorer uses to write a CD.
function New-Iso([string]$From, [string]$To) {
    if (-not ('Rsvc.Iso' -as [type])) {
        Add-Type -TypeDefinition @'
using System; using System.IO; using System.Runtime.InteropServices; using System.Runtime.InteropServices.ComTypes;
namespace Rsvc { public static class Iso {
    public static void Save(object image, string path) {
        var stream = (IStream)image; var buffer = new byte[1 << 20]; var count = Marshal.AllocHGlobal(4);
        try { using (var file = File.Create(path)) while (true) {
            stream.Read(buffer, buffer.Length, count); int read = Marshal.ReadInt32(count);
            if (read == 0) break; file.Write(buffer, 0, read);
        } } finally { Marshal.FreeHGlobal(count); }
    }
} }
'@
    }
    $image = New-Object -ComObject IMAPI2FS.MsftFileSystemImage
    $image.FileSystemsToCreate = 3 # ISO 9660 and Joliet
    $image.VolumeName = 'ANSWERS'
    $image.FreeMediaBlocks = 0 # no limit of size
    $image.Root.AddTree($From, $false)
    [Rsvc.Iso]::Save($image.CreateResultImage().ImageStream, $To)
}

# Without a network card nothing of the tests can leave the machine.
function New-Machine([string[]]$Discs, [switch]$Network, [int]$Processors = 4) {
    $vm = New-VM -Name $Name -Generation 2 -MemoryStartupBytes ($Memory * 1GB) -VHDPath "$folder\disk.vhdx" -Path $folder
    if ($Network) { Get-VMNetworkAdapter $vm | Connect-VMNetworkAdapter -SwitchName 'Default Switch' } else { Get-VMNetworkAdapter $vm | Remove-VMNetworkAdapter }
    Set-VM $vm -ProcessorCount $Processors -StaticMemory -CheckpointType Disabled -AutomaticCheckpointsEnabled $false -AutomaticStartAction Nothing -AutomaticStopAction TurnOff
    Set-VMVideo $vm -ResolutionType Single -HorizontalResolution 1280 -VerticalResolution 800
    Set-VMComPort $vm -Number 1 -Path "\\.\pipe\$Name"
    foreach ($disc in $Discs) { Add-VMDvdDrive $vm -Path $disc }
    # The disk first: the CD of Windows is used only while the disk is empty.
    Set-VMFirmware $vm -BootOrder (@(Get-VMHardDiskDrive $vm) + @(Get-VMDvdDrive $vm))
    Start-VM $vm
}

switch ($Do) {
    'Remove' { Remove-Machine }
    'Install' {
        Remove-Machine
        New-Item -ItemType Directory $folder, "$folder\answers\kit\windows" | Out-Null
        Copy-Item "$root\source\hyperv\base.ps1" "$folder\answers\kit\windows\setup.ps1"
        Copy-Item "$root\source\hyperv\next-kit.ps1", "$root\source\windows\host.ps1" "$folder\answers\kit\windows"
        # Random, and only for machines that nobody can reach.
        $password = 'Aa1' + [guid]::NewGuid().ToString('N').Substring(0, 24)
        [IO.File]::WriteAllText("$folder\password.txt", $password)
        Copy-Item "$folder\password.txt" "$folder\answers\kit"
        $answers = [IO.File]::ReadAllText("$root\source\windows\autounattend.xml").Replace('@PASSWORD@', $password)
        [IO.File]::WriteAllText("$folder\answers\autounattend.xml", $answers)
        New-Iso "$folder\answers" "$folder\answers.iso"
        New-VHD "$folder\disk.vhdx" -Dynamic -SizeBytes 64GB | Out-Null
        New-Machine "$root\windows.iso", "$folder\answers.iso"
    }
    # The machine of Install, turned off, becomes the one that is copied.
    'Keep' {
        if ((Get-VM $Name).State -ne 'Off') { throw 'The machine is still on' }
        Remove-VM $Name -Force
        Remove-Item "$root\base" -Recurse -Force -ErrorAction SilentlyContinue
        New-Item -ItemType Directory "$root\base" | Out-Null
        Move-Item "$folder\disk.vhdx", "$folder\password.txt" "$root\base"
        Set-ItemProperty "$root\base\disk.vhdx" IsReadOnly $true
        Remove-Item $folder -Recurse -Force
        'The base is ready: {0:N1} GB' -f ((Get-Item "$root\base\disk.vhdx").Length / 1GB)
    }
    # For builder.ps1. A whole copy, so that the base can be made again without losing it.
    'Builder' {
        if (-not (Test-Path "$root\base\disk.vhdx")) { throw 'Windows is not installed yet: vm.py prepare' }
        Remove-Machine
        New-Item -ItemType Directory $folder | Out-Null
        Copy-Item "$root\base\disk.vhdx" "$folder\disk.vhdx"
        Set-ItemProperty "$folder\disk.vhdx" IsReadOnly $false
        Resize-VHD "$folder\disk.vhdx" -SizeBytes 128GB
        $Memory = 12
        # Some stay free for who is using the PC.
        New-Machine -Network -Processors ([Math]::Max(2, [Environment]::ProcessorCount - 4))
    }
    'Copy' {
        if (-not (Test-Path "$root\base\disk.vhdx")) { throw 'Windows is not installed yet: vm.py prepare' }
        Remove-Machine
        New-Item -ItemType Directory $folder, "$folder\answers\kit\windows" | Out-Null
        Copy-Item "$root\kit\*" "$folder\answers\kit" -Recurse -Force
        # The scripts are always those of the project, also when the programs were built elsewhere.
        Copy-Item "$root\source\*.ps1" "$folder\answers\kit" -Force
        Copy-Item "$root\source\windows\*.ps1" "$folder\answers\kit\windows" -Force
        Copy-Item "$root\base\password.txt" "$folder\answers\kit"
        New-Iso "$folder\answers" "$folder\answers.iso"
        # Only what changes is written here: the base is never touched.
        New-VHD "$folder\disk.vhdx" -ParentPath "$root\base\disk.vhdx" -Differencing | Out-Null
        New-Machine "$folder\answers.iso"
    }
}
