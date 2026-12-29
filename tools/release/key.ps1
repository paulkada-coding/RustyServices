# Functions for the key that signs the new versions: ECDSA on the curve P-256. By itself it does nothing. The app checks the signature in
# crates/rsvc-platform/src/seal.rs.
Add-Type -AssemblyName System.Core

function New-UpdateKey {
    $settings = New-Object Security.Cryptography.CngKeyCreationParameters
    $settings.ExportPolicy = [Security.Cryptography.CngExportPolicies]::AllowPlaintextExport
    # Without a name it is only in memory. With $null PowerShell would give an empty name, and Windows would keep the key.
    [Security.Cryptography.CngKey]::Create([Security.Cryptography.CngAlgorithm]::ECDsaP256, [NullString]::Value, $settings)
}
function Export-UpdateKey($Key) { [Convert]::ToBase64String($Key.Export([Security.Cryptography.CngKeyBlobFormat]::Pkcs8PrivateBlob)) }
function Import-UpdateKey([string]$Text) {
    [Security.Cryptography.CngKey]::Import([Convert]::FromBase64String($Text.Trim()), [Security.Cryptography.CngKeyBlobFormat]::Pkcs8PrivateBlob)
}
# The half that everybody can know: the two coordinates, as in crates/rsvc-platform/update-key.txt.
function Get-PublicHalf($Key) {
    $blob = $Key.Export([Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)
    -join ($blob[8..71] | ForEach-Object { $_.ToString('x2') })
}
# Writes in the folder $Out the three files of a release: the installer, the text that describes it, and its signature.
function Write-Release($Key, [string]$Setup, [string]$Version, [string]$Out) {
    New-Item -ItemType Directory -Force $Out | Out-Null
    $Out = (Resolve-Path $Out).Path
    $file = "$Out\RustyWinAdmin-$Version-setup.exe"
    Copy-Item $Setup $file
    $hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
    $text = '{"app":"RustyWinAdmin","version":"' + $Version + '","size":' + (Get-Item $file).Length + ',"sha256":"' + $hash + '"}'
    $bytes = [Text.Encoding]::ASCII.GetBytes($text)
    $signer = New-Object Security.Cryptography.ECDsaCng $Key
    $signature = $signer.SignData($bytes, [Security.Cryptography.HashAlgorithmName]::SHA256)
    [IO.File]::WriteAllBytes("$Out\update.json", $bytes)
    [IO.File]::WriteAllBytes("$Out\update.json.sig", $signature)
}
