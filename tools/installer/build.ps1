# Builds the installer in target\installer. It needs Inno Setup 6 (https://jrsoftware.org/isinfo.php), and installs nothing.
#
#   powershell -ExecutionPolicy Bypass -File tools\installer\build.ps1
#
# -Features is only for build-update-kit.ps1.
param([string[]]$Features = @(), [string]$Cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe")
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
# For every user, or only for this one, as winget does.
$compiler = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $compiler) { throw 'Inno Setup 6 is missing.' }
$version = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?ms)^\[workspace\.package\].*?^version = "([\d.]+)"').Groups[1].Value
if (-not $version) { throw 'The version was not found in Cargo.toml.' }

$more = if ($Features) { '--features', ($Features -join ',') } else { @() }
Push-Location $root
try {
    & $Cargo build --release --locked -p rsvc-app -p rsvc-helper -p rsvc-launcher @more
    if ($LASTEXITCODE -ne 0) { throw 'The build failed.' }
} finally { Pop-Location }
New-Item -ItemType Directory -Force "$root\target\installer" | Out-Null
& "$PSScriptRoot\notices.ps1" -Out "$root\target\installer\THIRD-PARTY.txt" -Cargo $Cargo
& $compiler /Qp "/DAppVersion=$version" "/DSource=$root\target\release" "/DOutput=$root\target\installer" "$PSScriptRoot\rustywinadmin.iss"
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed.' }
Get-ChildItem "$root\target\installer\RustyWinAdmin-$version-setup.exe" | ForEach-Object { '{0} ({1:N1} MB)' -f $_.FullName, ($_.Length / 1MB) }
