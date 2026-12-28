# Builds what test-update.ps1 needs: the installer of this version, the one of an invented later version, and invented releases, good and bad.
# Both look for new versions on the same PC and trust a key made here, which is not kept: they must never be published. It changes the
# version in Cargo.toml, so it runs only on GitHub, or in the copy of the project that tools\vm\hyperv\builder.ps1 makes for this.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot\..\..").Path
if ($env:GITHUB_ACTIONS -ne 'true' -and -not (Test-Path "$root\target-only-for-tests")) { throw 'Only for GitHub Actions: nothing was done.' }
. "$root\tools\release\key.ps1"
New-Item -ItemType Directory -Force "$Out\releases" | Out-Null
$Out = (Resolve-Path $Out).Path
$new = '99.0.0'
$key = New-UpdateKey
$env:RSVC_TEST_UPDATE_KEY = Get-PublicHalf $key

function Build([string]$Name) {
    Remove-Item "$root\target\installer\*-setup.exe" -ErrorAction SilentlyContinue
    & "$PSScriptRoot\build.ps1" -Features 'rsvc-platform/update-test' | Out-Host
    Copy-Item "$root\target\installer\*-setup.exe" "$Out\$Name.exe"
}
Build 'old'
$old = [regex]::Match((Get-Content "$root\Cargo.toml" -Raw), '(?ms)^\[workspace\.package\].*?^version = "([\d.]+)"').Groups[1].Value
# The version of the workspace, and the same in the list of the libraries.
foreach ($file in 'Cargo.toml', 'Cargo.lock') {
    $text = [IO.File]::ReadAllText("$root\$file") -replace "\r\n", "`n"
    $text = if ($file -eq 'Cargo.toml') {
        ([regex]"(?m)^version = `"$([regex]::Escape($old))`"").Replace($text, "version = `"$new`"", 1)
    } else {
        $text -replace "(name = `"rsvc-[a-z]+`"\nversion = )`"$([regex]::Escape($old))`"", "`$1`"$new`""
    }
    [IO.File]::WriteAllText("$root\$file", $text)
}
Build 'new'

# The names are those used by test-update.ps1. Each one is a small copy of the page of the releases.
function Publish([string]$Name, [string]$Version, [string]$Setup, $Signer = $key) {
    $folder = "$Out\releases\$Name"
    Write-Release $Signer $Setup $Version "$folder\latest\download"
    New-Item -ItemType Directory "$folder\download\v$Version" | Out-Null
    Move-Item "$folder\latest\download\*-setup.exe" "$folder\download\v$Version"
    (Get-Item "$folder\download\v$Version\*-setup.exe").FullName
}
[void](Publish 'good' $new "$Out\new.exe")
[void](Publish 'older' '0.0.0' "$Out\new.exe")
[void](Publish 'same' $old "$Out\new.exe")
[void](Publish 'stranger' $new "$Out\new.exe" (New-UpdateKey))
# Signed, but it ends with an error and installs nothing.
[void](Publish 'fails' '98.0.0' "$root\target\release\rsvc-helper.exe")
$damaged = Publish 'damaged' $new "$Out\new.exe"
$bytes = [IO.File]::ReadAllBytes($damaged)
$bytes[$bytes.Length / 2] = $bytes[$bytes.Length / 2] -bxor 1
[IO.File]::WriteAllBytes($damaged, $bytes)
$cut = Publish 'interrupted' $new "$Out\new.exe"
[IO.File]::WriteAllBytes($cut, [IO.File]::ReadAllBytes($cut)[0..1000000])
Remove-Item "$Out\new.exe"
Copy-Item "$PSScriptRoot\serve.ps1" $Out
Get-ChildItem $Out -Recurse -File | ForEach-Object { '  {0,-75} {1,6:N1} MB' -f $_.FullName.Substring($Out.Length + 1), ($_.Length / 1MB) }
