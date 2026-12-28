# On the PC with Hyper-V: the keyboard, the screen, the serial port and the power button of one machine, for remote_hyperv.py, which is on
# another PC and talks through the standard input and output. Each request is a line, and has one answer: "= ..." or "! error". What the
# machine writes to its serial port comes by itself: "S <base64>".
param([Parameter(Mandatory)][string]$Name)
$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
if ($Name -notmatch '^rsvc-[a-z0-9-]+$') { throw "Not a machine of the tests: $Name" }
Add-Type -TypeDefinition @'
using System; using System.IO; using System.IO.Compression; using System.IO.Pipes; using System.Runtime.InteropServices; using System.Threading;
namespace Rsvc {
    public static class Link {
        static readonly object Turn = new object();
        static volatile NamedPipeClientStream pipe;
        [DllImport("kernel32.dll")] static extern uint SetThreadExecutionState(uint flags);
        // Until this program ends: with the machine on and nobody at the PC, Windows would go to sleep.
        public static void StayAwake() { SetThreadExecutionState(0x80000001); }
        public static void Say(string line) { lock (Turn) { Console.Out.WriteLine(line); Console.Out.Flush(); } }
        // The pipe is there only while the machine is on.
        public static void Listen(string name) {
            var thread = new Thread(() => { var buffer = new byte[65536]; while (true) {
                try { using (var next = new NamedPipeClientStream(".", name, PipeDirection.InOut, PipeOptions.Asynchronous)) {
                    next.Connect(1000); pipe = next; int read;
                    while ((read = next.Read(buffer, 0, buffer.Length)) > 0) Say("S " + Convert.ToBase64String(buffer, 0, read));
                } } catch (Exception) { }
                pipe = null; Thread.Sleep(300);
            } });
            thread.IsBackground = true; thread.Start();
        }
        public static void Write(byte[] bytes) {
            var now = pipe; if (now == null) throw new IOException("the serial port is not there");
            now.Write(bytes, 0, bytes.Length); now.Flush();
        }
        public static string Pack(byte[] bytes) {
            var memory = new MemoryStream();
            using (var zip = new DeflateStream(memory, CompressionLevel.Fastest)) zip.Write(bytes, 0, bytes.Length);
            return Convert.ToBase64String(memory.ToArray());
        }
    }
}
'@
$space = 'root\virtualization\v2'
$machine = Get-WmiObject -Namespace $space Msvm_ComputerSystem -Filter "ElementName='$Name'"
if (-not $machine) { throw "There is no machine $Name" }
$keyboard = @($machine.GetRelated('Msvm_Keyboard'))[0]
$settings = @($machine.GetRelated('Msvm_VirtualSystemSettingData', 'Msvm_SettingsDefineState', $null, $null, $null, $null, $false, $null))[0]
$service = Get-WmiObject -Namespace $space Msvm_VirtualSystemManagementService
$width, $height = 1280, 800

[Rsvc.Link]::StayAwake()
[Rsvc.Link]::Listen($Name)
while ($null -ne ($line = [Console]::In.ReadLine())) {
    $what, $rest = $line -split ' ', 2
    try {
        $answer = switch ($what) {
            # What is pressed, a moment, and what is released: numbers of an old keyboard, in hexadecimal.
            'keys' {
                foreach ($part in $rest -split ',') {
                    $codes = [byte[]]($part.Trim() -split ' ' | ForEach-Object { [Convert]::ToByte($_, 16) })
                    # 32775: nobody listens to the keyboard yet, such as while the machine is starting.
                    foreach ($attempt in 1..20) {
                        $result = $keyboard.TypeScancodes($codes).ReturnValue
                        if ($result -ne 32775) { break }
                        Start-Sleep -Milliseconds 250
                    }
                    if ($result) { throw "the keyboard answered $result" }
                    Start-Sleep -Milliseconds 50
                }
            }
            'screen' {
                $image = $service.GetVirtualSystemThumbnailImage($settings.Path.Path, $width, $height)
                if ($image.ReturnValue -or -not $image.ImageData) { throw "no picture ($($image.ReturnValue))" }
                "$width $height $([Rsvc.Link]::Pack($image.ImageData))"
            }
            'write' { [Rsvc.Link]::Write([Convert]::FromBase64String($rest)) }
            'state' { (Get-VM $Name).State }
            'busy' { (Get-VM $Name).CPUUsage }
            'start' { Start-VM $Name }
            'off' { Stop-VM $Name -TurnOff -Force }
            'password' { [IO.File]::ReadAllText($(if (Test-Path "$PSScriptRoot\$Name\password.txt") { "$PSScriptRoot\$Name\password.txt" } else { "$PSScriptRoot\base\password.txt" })) }
            default { throw "unknown: $what" }
        }
        [Rsvc.Link]::Say("= $answer")
    } catch { [Rsvc.Link]::Say('! ' + ("$_" -replace '\s+', ' ')) }
}
