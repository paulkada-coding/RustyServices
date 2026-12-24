# Makes assets\rustyservices.ico and assets\rustyservices-256.png from the two SVG files. It uses the Edge that comes with
# Windows, without showing a window, and installs nothing.
#
#   powershell -ExecutionPolicy Bypass -File tools\logo\build.ps1
$ErrorActionPreference = 'Stop'
$assets = (Resolve-Path "$PSScriptRoot\..\..\assets").Path
$edge = Get-ChildItem "${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe",
    "${env:ProgramFiles(x86)}\Microsoft\EdgeCore\*\msedge.exe" -ErrorAction SilentlyContinue | Select-Object -Last 1
if (-not $edge) { throw 'Edge was not found.' }

function ConvertTo-Base64([string]$Name) { [Convert]::ToBase64String([IO.File]::ReadAllBytes("$assets\$Name")) }
$page = [IO.File]::ReadAllText("$PSScriptRoot\draw.html").Replace('{{LARGE}}', (ConvertTo-Base64 'rustyservices.svg')).Replace(
    '{{SMALL}}', (ConvertTo-Base64 'rustyservices-small.svg'))

# A folder for each run, with a new profile: Edge does not touch the one of the user. Edge draws in about two seconds but
# takes over ten more to end, so its folder is removed by the next run.
$logo = "$PSScriptRoot\..\..\target\logo"
New-Item -ItemType Directory -Force $logo | Out-Null
Get-ChildItem $logo -Directory | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
$work = (New-Item -ItemType Directory "$logo\$([guid]::NewGuid())").FullName
[IO.File]::WriteAllText("$work\draw.html", $page)
$options = '--headless', '--disable-gpu', '--no-first-run', '--disable-extensions', '--disable-breakpad',
    '--disable-background-networking', '--disable-component-update', "--user-data-dir=`"$work\profile`"",
    '--virtual-time-budget=10000', '--dump-dom', "`"$(([Uri]"$work\draw.html").AbsoluteUri)`""
Start-Process $edge.FullName $options -WindowStyle Hidden -RedirectStandardOutput "$work\out.html" -RedirectStandardError "$work\errors.txt"
# Wait for the whole page, not for the end of Edge.
$out = ''
$end = (Get-Date).AddSeconds(60)
while ($out -notmatch '</html>\s*$') {
    Start-Sleep -Milliseconds 100
    if ((Get-Date) -gt $end) { throw 'Edge did not answer.' }
    $reader = New-Object IO.StreamReader ([IO.File]::Open("$work\out.html", 'Open', 'Read', 'ReadWrite'))
    try { $out = $reader.ReadToEnd() } finally { $reader.Dispose() }
}
foreach ($file in @{ ico = 'rustyservices.ico'; png = 'rustyservices-256.png' }.GetEnumerator()) {
    $found = [regex]::Match($out, "<pre id=`"$($file.Key)`">([A-Za-z0-9+/=]+)</pre>")
    if (-not $found.Success) { throw "Edge did not draw $($file.Value)." }
    [IO.File]::WriteAllBytes("$assets\$($file.Value)", [Convert]::FromBase64String($found.Groups[1].Value))
    Get-Item "$assets\$($file.Value)" | ForEach-Object { '{0} ({1:N0} bytes)' -f $_.Name, $_.Length }
}
