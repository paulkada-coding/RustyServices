# Inside the virtual machine: talks with hand.py, outside, through the serial port. By itself it does nothing.

# Whether this part of the tests was asked for: see hand.py. $Only is that of the script that uses this one.
function Test-Part([string[]]$Names) { -not $Only -or [bool]($Only -split ',' | Where-Object { $_ -in $Names }) }

# Waits until it is done. What can be asked is in remote.py.
function Ask-Host([string]$What) {
    foreach ($attempt in 1..60) {
        $port = New-Object IO.Ports.SerialPort 'COM1', 115200
        $port.NewLine = "`n"; $port.Encoding = [Text.Encoding]::UTF8; $port.ReadTimeout = 120000; $port.WriteTimeout = 10000
        # Only one program at a time can use it.
        try { $port.Open() } catch { $port.Dispose(); Start-Sleep -Milliseconds 500; continue }
        try {
            $port.WriteLine('RSVC ' + ($What -replace '\s+', ' '))
            while ($port.ReadLine().Trim() -ne 'ok') { }
            return
        } finally { $port.Dispose() }
    }
    throw 'The serial port is not free.'
}
