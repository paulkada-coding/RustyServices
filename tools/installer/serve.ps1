# Gives the files of a folder to the programs of this PC, in place of GitHub, for the test of an update. It ends when it is closed.
# It needs no rights, and nobody can reach it from outside.
param([Parameter(Mandatory)][string]$Folder, [int]$Port = 8765)
$ErrorActionPreference = 'Stop'
$listener = New-Object Net.Sockets.TcpListener ([Net.IPAddress]::Loopback), $Port
$listener.Start()
while ($true) {
    $client = $listener.AcceptTcpClient()
    try {
        $stream = $client.GetStream()
        $reader = New-Object IO.StreamReader $stream, ([Text.Encoding]::ASCII)
        $asked = $reader.ReadLine()
        while ($reader.ReadLine()) { }
        $name = ($asked -split ' ')[1].Trim('/') -replace '/', '\'
        $file = Join-Path $Folder $name
        $found = $name -notmatch '\.\.' -and (Test-Path $file -PathType Leaf)
        $body = if ($found) { [IO.File]::ReadAllBytes($file) } else { [byte[]]@() }
        $status = if ($found) { '200 OK' } else { '404 Not Found' }
        $head = [Text.Encoding]::ASCII.GetBytes("HTTP/1.1 $status`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n")
        $stream.Write($head, 0, $head.Length)
        $stream.Write($body, 0, $body.Length)
        $stream.Flush()
    } catch { } finally { $client.Close() }
}
