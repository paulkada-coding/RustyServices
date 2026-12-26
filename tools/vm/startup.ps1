# The startup apps that run.ps1 makes for the tests. Loaded by it and by windows\hand-startup.ps1; by itself it does nothing.
# At the sign-in each of them writes a line in "$signedIn\<user>.<name>.txt": see signed_in in tools/probe/src/vm_startup.rs.

$signedIn = "$env:ProgramData\rsvc-test\signed-in"
$version = 'SOFTWARE\Microsoft\Windows\CurrentVersion'
$common, $own = [Environment]::GetFolderPath('CommonStartup'), [Environment]::GetFolderPath('Startup')

# The entries, and the list of those that are off. The names have no "-", so that they can be searched from the keyboard.
$startupPlaces = [ordered]@{
    myrun = @{ Key = "HKCU:\$version\Run"; List = "HKCU:\$version\Explorer\StartupApproved\Run" }
    myfolder = @{ Folder = $own; List = "HKCU:\$version\Explorer\StartupApproved\StartupFolder" }
    pcrun = @{ Key = "HKLM:\$version\Run"; List = "HKLM:\$version\Explorer\StartupApproved\Run" }
    pc32 = @{ Key = 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Run'; List = "HKLM:\$version\Explorer\StartupApproved\Run32" }
    pcfolder = @{ Folder = $common; List = "HKLM:\$version\Explorer\StartupApproved\StartupFolder" }
}
# Declared by packages of ours, not signed: Windows takes them only in the mode for developers.
$startupPackages = 'rsvc-test-package-goes', 'rsvc-test-package-stays'

function Get-StartupName([string]$Place, [string]$Name) { "rsvc-test-$Place-$Name$(if ($startupPlaces[$Place].Folder) { '.lnk' })" }

# $Number: the first byte of what is written about it. Nothing is written without one.
function Add-Startup([string]$Place, [string]$Name, $Number) {
    $where = $startupPlaces[$Place]
    $full = Get-StartupName $Place $Name
    $program, $argument = "$env:ProgramData\rsvc-test\rsvc-probe.exe", "--signed-in $Place-$Name"
    if ($where.Folder) {
        New-Item -ItemType Directory -Force $where.Folder | Out-Null
        $link = (New-Object -ComObject WScript.Shell).CreateShortcut("$($where.Folder)\$full")
        $link.TargetPath = $program; $link.Arguments = $argument
        $link.Save()
    } else {
        if (-not (Test-Path $where.Key)) { New-Item $where.Key -Force | Out-Null }
        Set-ItemProperty $where.Key $full "$program $argument"
    }
    if ($null -eq $Number) { return }
    if (-not (Test-Path $where.List)) { New-Item $where.List -Force | Out-Null }
    $time = if ($Number % 2) { [BitConverter]::GetBytes([DateTime]::UtcNow.ToFileTimeUtc()) } else { New-Object byte[] 8 }
    Set-ItemProperty $where.List $full ([byte[]]([byte[]]($Number, 0, 0, 0) + $time)) -Type Binary
}

# What Windows remembers about it, as "3 and a time". Empty: nothing.
function Get-Switch([string]$Place, [string]$Name) {
    $list = Get-Item $startupPlaces[$Place].List -ErrorAction SilentlyContinue
    if (-not $list) { return '' }
    $bytes = $list.GetValue((Get-StartupName $Place $Name))
    if ($bytes) { "$($bytes[0])$(if (($bytes[4..11] | Measure-Object -Sum).Sum) { ' and a time' })" } else { '' }
}

# In each place: one that the tests turn off, one that they turn on, and one that they leave alone.
function Add-StartupEntries {
    New-Item -ItemType Directory -Force $signedIn | Out-Null
    foreach ($place in $startupPlaces.Keys) {
        Add-Startup $place 'goes'
        Add-Startup $place 'comes' 3
        Add-Startup $place 'stays'
        # Off, and nobody turns it on.
        Add-Startup $place 'silent' 3
    }
    # Written by us, to know which of them Windows takes as "off".
    foreach ($number in 0, 1, 4, 5, 6, 7) { Add-Startup 'myrun' "form$number" $number }
    try { $startupPackages | ForEach-Object { Add-StartupPackage $_ } } catch { "        (the packages were not made: $_)" }
}

function Add-StartupPackage([string]$Name) {
    $mode = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock'
    if (-not (Test-Path $mode)) { New-Item $mode -Force | Out-Null }
    Set-ItemProperty $mode 'AllowDevelopmentWithoutDevLicense' 1 -Type DWord
    $folder = "$env:ProgramData\rsvc-test\$Name"
    New-Item -ItemType Directory -Force $folder | Out-Null
    # It cannot have arguments: the name of the file says what to write.
    $program = "rsvc-signed-in-$($Name -replace '^rsvc-test-').exe"
    Copy-Item "$env:ProgramData\rsvc-test\rsvc-probe.exe" "$folder\$program"
    Add-Type -AssemblyName System.Drawing
    $logo = New-Object Drawing.Bitmap 150, 150
    $logo.Save("$folder\logo.png"); $logo.Dispose()
    $schema = 'http://schemas.microsoft.com/appx/manifest'
    @"
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="$schema/foundation/windows10" xmlns:uap="$schema/uap/windows10" xmlns:desktop="$schema/desktop/windows10"
    xmlns:rescap="$schema/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap desktop rescap">
  <Identity Name="$Name" Publisher="CN=rsvc-test" Version="1.0.0.0" ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>$Name</DisplayName>
    <PublisherDisplayName>rsvc-test</PublisherDisplayName>
    <Logo>logo.png</Logo>
  </Properties>
  <Resources><Resource Language="en-us" /></Resources>
  <Dependencies><TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" /></Dependencies>
  <Capabilities><rescap:Capability Name="runFullTrust" /></Capabilities>
  <Applications>
    <Application Id="App" Executable="$program" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="$Name" Description="$Name" BackgroundColor="transparent"
          Square150x150Logo="logo.png" Square44x44Logo="logo.png" />
      <Extensions>
        <desktop:Extension Category="windows.startupTask" Executable="$program" EntryPoint="Windows.FullTrustApplication">
          <desktop:StartupTask TaskId="Start" Enabled="true" DisplayName="$Name" />
        </desktop:Extension>
      </Extensions>
    </Application>
  </Applications>
</Package>
"@ | Out-File "$folder\AppxManifest.xml" -Encoding UTF8
    Add-AppxPackage -Register "$folder\AppxManifest.xml"
}

# Everything whose name begins with "rsvc-test-", of this user and of everyone. Nothing else.
function Remove-StartupEntries {
    foreach ($place in $startupPlaces.Values) {
        foreach ($path in @($place.Key, $place.List) | Where-Object { $_ -and (Test-Path $_) }) {
            (Get-Item $path).GetValueNames() | Where-Object { $_ -like 'rsvc-test-*' } | ForEach-Object { Remove-ItemProperty $path $_ }
        }
        if ($place.Folder -and (Test-Path $place.Folder)) { Get-ChildItem $place.Folder -Filter 'rsvc-test-*' | Remove-Item -Force }
    }
    # Not on the versions of Windows without packages.
    if (Get-Command 'Get-AppxPackage' -ErrorAction SilentlyContinue) {
        Get-AppxPackage 'rsvc-test-package-*' -ErrorAction SilentlyContinue | Remove-AppxPackage -ErrorAction SilentlyContinue
    }
}
