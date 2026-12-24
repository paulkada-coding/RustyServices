# Builds the folder to be copied into the virtual machine. It changes nothing on this PC. See docs/vm-tests.md.
#
#   powershell -ExecutionPolicy Bypass -File tools\vm\build-kit.ps1
#
# With -TestsOnly the app is left out: it is enough for the automatic tests, and much faster to build.
param([switch]$TestsOnly, [string]$Cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe")
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot\..\.."
$release = Join-Path $root 'target\release'
$kit = Join-Path $root 'target\vm-kit'

Push-Location $root
try {
    $app = if ($TestsOnly) { @() } else { '-p', 'rsvc-app', '--features', 'rsvc-app/changes' }
    & $Cargo build --release --locked -p rsvc-helper -p rsvc-probe @app
    if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
} finally { Pop-Location }

New-Item -ItemType Directory -Force $kit, "$kit\tests" | Out-Null
# This app can confirm changes: it stays only in the kit, not where the normal one is expected.
if (-not $TestsOnly) { Move-Item "$release\rsvc-app.exe" "$kit\rsvc-app.exe" -Force }
Copy-Item "$release\rsvc-helper.exe" $kit -Force
Copy-Item "$release\rsvc-probe.exe" $kit -Force
# The helper talks only to a program with the name of the app, in its own folder.
Copy-Item "$release\rsvc-helper.exe" "$kit\tests" -Force
Copy-Item "$release\rsvc-probe.exe" "$kit\tests\rsvc-app.exe" -Force
Copy-Item "$PSScriptRoot\run.ps1" $kit -Force
# A newly installed Windows may not have the library that every program made with Visual Studio needs.
foreach ($folder in $kit, "$kit\tests") { Copy-Item "$env:SystemRoot\System32\vcruntime140.dll" $folder -Force }
"Ready: $kit"
Get-ChildItem $kit -Recurse -File | ForEach-Object { '  {0,-32} {1,6:N1} MB' -f $_.FullName.Substring($kit.Length + 1), ($_.Length / 1MB) }
