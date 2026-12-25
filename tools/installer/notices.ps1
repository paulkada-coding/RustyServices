# Writes the licenses of the libraries that are inside the programs: most of them ask for it. It reads what cargo has already
# downloaded.
param([Parameter(Mandatory)][string]$Out, [string]$Cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe")
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$target = 'x86_64-pc-windows-msvc'
Push-Location "$PSScriptRoot\..\.."
try {
    $used = & $Cargo tree --locked -p rsvc-app -p rsvc-helper -p rsvc-launcher -e normal --prefix none --target $target -f '{p}'
    if ($LASTEXITCODE -ne 0) { throw 'cargo tree failed.' }
    $all = (& $Cargo metadata --locked --format-version 1 --filter-platform $target | Out-String)
    if ($LASTEXITCODE -ne 0) { throw 'cargo metadata failed.' }
} finally { Pop-Location }
# Windows PowerShell refuses such a long text in ConvertFrom-Json.
Add-Type -AssemblyName System.Web.Extensions
$reader = New-Object Web.Script.Serialization.JavaScriptSerializer -Property @{ MaxJsonLength = [int]::MaxValue; RecursionLimit = 200 }
$packages = @{}
foreach ($package in $reader.DeserializeObject($all)['packages']) { $packages["$($package['name']) v$($package['version'])"] = $package }

$texts = [ordered]@{}; $list = @(); $without = @()
foreach ($name in $used | ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Where-Object { $_ -match ' v' } | Sort-Object -Unique) {
    $package = $packages[$name]
    if (-not $package) { throw "$name is missing in the metadata." }
    if (-not $package['source']) { continue } # ours
    $list += "$name - $($package['license']) - $($package['repository'])"
    $folder = Split-Path $package['manifest_path']
    $files = @(Get-ChildItem $folder -File | Where-Object { $_.Name -match '^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)' })
    if (-not $files) { $without += $name }
    foreach ($file in $files) {
        $text = [IO.File]::ReadAllText($file.FullName).Replace("`r", '').Trim()
        if (-not $texts.Contains($text)) { $texts[$text] = @() }
        $texts[$text] += $name
    }
}
$parts = @("RustyServices contains these libraries.`n`n" + ($list -join "`n"))
foreach ($text in $texts.Keys) { $parts += (($texts[$text] | Sort-Object -Unique) -join ', ') + "`n`n" + $text }
# Not a library: a few parts of another project are in our own code.
$parts += [IO.File]::ReadAllText("$PSScriptRoot\..\..\docs\third-party.md").Replace("`r", '').Trim()
[IO.File]::WriteAllText($Out, ($parts -join ("`n`n" + '=' * 80 + "`n`n")).Replace("`n", "`r`n"), (New-Object Text.UTF8Encoding $true))
"Licenses: $($list.Count) libraries, $($texts.Count) texts; $($without.Count) libraries come without a text of their own"
