# Signs an installer that has passed its tests. Only for .github/workflows/release.yml, which has the key in RSVC_UPDATE_KEY.
param([Parameter(Mandatory)][string]$Setup, [Parameter(Mandatory)][string]$Version, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\key.ps1"
if (-not $env:RSVC_UPDATE_KEY) { throw 'There is no key: see tools\release\prepare.ps1.' }
$key = Import-UpdateKey $env:RSVC_UPDATE_KEY
$expected = (Get-Content "$PSScriptRoot\..\..\crates\rsvc-platform\update-key.txt" -Raw).Trim()
if ((Get-PublicHalf $key) -ne $expected) { throw 'The key is not the one that the app knows: nobody could install this version.' }
$found = (Get-Item $Setup).VersionInfo.ProductVersion.Trim()
# Windows can write it with a fourth number.
if ($found -notin $Version, "$Version.0") { throw "The installer is of the version $found, not $Version." }
Write-Release $key $Setup $Version $Out
Get-Content "$Out\update.json"
