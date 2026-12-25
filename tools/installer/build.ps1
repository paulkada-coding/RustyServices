# Builds the installer in target\installer. It needs Inno Setup 6 (https://jrsoftware.org/isinfo.php), and installs nothing.
#
#   powershell -ExecutionPolicy Bypass -File tools\installer\build.ps1
#
# With -ForVm it packs the app of tools\vm\build-kit.ps1, which can confirm changes, in target\vm-kit\setup.exe: only for the tests in a
# virtual machine.
param([switch]$ForVm, [string]$Cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe")
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
$compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
if (-not (Test-Path $compiler)) { throw 'Inno Setup 6 is missing.' }
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?ms)^\[workspace\.package\].*?^version = "([\d.]+)"').Groups[1].Value
if (-not $version) { throw 'The version was not found in Cargo.toml.' }

Push-Location $root
try {
    $app = if ($ForVm) { @() } else { '-p', 'rsvc-app' }
    & $Cargo build --release --locked -p rsvc-helper -p rsvc-launcher @app
    if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
} finally { Pop-Location }
$source, $out = "$root\target\release", "$root\target\installer"
if ($ForVm) {
    $source, $out = "$root\target\vm-kit", "$root\target\vm-installer"
    Copy-Item "$root\target\release\rsvc-launcher.exe" $source -Force
}
New-Item -ItemType Directory -Force $out | Out-Null
& "$PSScriptRoot\notices.ps1" -Out "$out\THIRD-PARTY.txt" -Cargo $Cargo
& $compiler /Qp "/DAppVersion=$version" "/DSource=$source" "/DOutput=$out" "$PSScriptRoot\rustyservices.iss"
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed.' }
$setup = "$out\RustyServices-$version-setup.exe"
if ($ForVm) { Move-Item $setup "$source\setup.exe" -Force; $setup = "$source\setup.exe" }
Get-ChildItem $setup | ForEach-Object { '{0} ({1:N1} MB)' -f $_.FullName, ($_.Length / 1MB) }
