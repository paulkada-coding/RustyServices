# Done once, by the owner of the repository, on their PC: makes the key that signs the new versions. The secret half goes to GitHub, where
# only the workflow "Release" can use it, after an approval, and in a file to be kept in a safe place. It needs GitHub CLI (gh).
#
#   powershell -ExecutionPolicy Bypass -File tools\release\prepare.ps1
param([string]$Backup = "$([Environment]::GetFolderPath('MyDocuments'))\RustyServices-update-key.txt")
$ErrorActionPreference = 'Stop'
# Nothing before the text that goes to gh, or GitHub would keep a key that cannot be read.
$OutputEncoding = New-Object Text.ASCIIEncoding
. "$PSScriptRoot\key.ps1"
$public = "$PSScriptRoot\..\..\crates\rsvc-platform\update-key.txt"
if ((Get-Content $public -Raw)) { throw 'There is already a key. With another one, the installed apps could not be updated any more.' }
if (Test-Path $Backup) { throw "There is already a file $Backup." }
$repository = 'paulkada-coding/RustyServices'

$me = gh api user --jq .id
if ($LASTEXITCODE) { throw 'GitHub CLI is not signed in: gh auth login.' }
# A person approves each release, and only the branch main can ask.
$rules = @{
    reviewers = @(@{ type = 'User'; id = [long]$me })
    deployment_branch_policy = @{ protected_branches = $false; custom_branch_policies = $true }
} | ConvertTo-Json -Depth 5
$rules | gh api -X PUT "repos/$repository/environments/release" --input - | Out-Null
if ($LASTEXITCODE) { throw 'The environment "release" was not made.' }
$branches = gh api "repos/$repository/environments/release/deployment-branch-policies" --jq '.branch_policies[].name'
if ($LASTEXITCODE) { throw 'The branches that can publish are not known.' }
if ($branches -notcontains 'main') {
    gh api -X POST "repos/$repository/environments/release/deployment-branch-policies" -f name=main | Out-Null
    if ($LASTEXITCODE) { throw 'The branch main was not allowed.' }
}

$key = New-UpdateKey
$secret = Export-UpdateKey $key
# The copy first: a key that is only on GitHub cannot be read back.
[IO.File]::WriteAllText($Backup, $secret)
$secret | gh secret set RSVC_UPDATE_KEY --env release --repo $repository
if ($LASTEXITCODE) { Remove-Item $Backup; throw 'GitHub did not take the key. Nothing was kept: try again.' }
[IO.File]::WriteAllText((Resolve-Path $public).Path, (Get-PublicHalf $key) + "`n")
"Done. The copy of the key is in ${Backup}:"
'move it to a safe place, such as a password manager, and delete the file. Whoever has it can sign versions that the app accepts.'
