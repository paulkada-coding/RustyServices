# On the PC with Hyper-V: the virtual machine that builds the programs. Sent and used by vm.py. Unlike those of the tests it has the network,
# and is kept from one time to the next, turned off. The commands go in without the network, through Hyper-V (PowerShell Direct).
param([Parameter(Mandatory)][ValidateSet('Create', 'Tools', 'Build', 'Off')][string]$Do, [switch]$Quick)
$ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
$root = $PSScriptRoot
$name = 'rsvc-build'

function Connect-Builder {
    if ((Get-VM $name).State -ne 'Running') { Start-VM $name }
    $password = ConvertTo-SecureString ([IO.File]::ReadAllText("$root\base\password.txt")) -AsPlainText -Force
    # The disk is a copy of the one of the base at that time: if Windows was installed again, so must this one.
    $who = New-Object Management.Automation.PSCredential 'tester', $password
    $end = (Get-Date).AddMinutes(5)
    while ($true) {
        try { return New-PSSession -VMName $name -Credential $who } catch { if ((Get-Date) -gt $end) { throw }; Start-Sleep 3 }
    }
}

switch ($Do) {
    'Create' {
        & "$root\machine.ps1" -Do Builder -Name $name
        $session = Connect-Builder
        Invoke-Command $session {
            Unregister-ScheduledTask 'rsvc-next-kit' -Confirm:$false -ErrorAction SilentlyContinue
            powercfg /change standby-timeout-ac 0
            $size = (Get-PartitionSupportedSize -DriveLetter C).SizeMax
            if ($size - (Get-Partition -DriveLetter C).Size -gt 1GB) { Resize-Partition -DriveLetter C -Size $size }
            New-Item -ItemType Directory -Force C:\work | Out-Null
            Add-MpPreference -ExclusionPath C:\work, "$env:USERPROFILE\.cargo", "$env:USERPROFILE\.rustup"
        }
        Remove-PSSession $session
        'The machine that builds is there'
    }
    # From the sites of who makes them. Installing the Build Tools means accepting their license.
    'Tools' {
        $session = Connect-Builder
        Invoke-Command $session {
            $ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
            Set-Location C:\work
            function Get-File([string]$Url, [string]$To) { curl.exe -fsSL --retry 5 -o $To $Url; if ($LASTEXITCODE) { throw "not downloaded: $Url" } }
            function Start-Setup([string]$File, [string[]]$Options) {
                $code = (Start-Process $File $Options -PassThru -Wait).ExitCode
                if ($code -notin 0, 3010) { throw "$File ended with $code" }
            }
            Get-File 'https://aka.ms/vs/17/release/vs_BuildTools.exe' 'C:\work\vs.exe'
            $signature = Get-AuthenticodeSignature C:\work\vs.exe
            if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') { throw 'the Build Tools are not from Microsoft' }
            Start-Setup C:\work\vs.exe '--quiet', '--wait', '--norestart', '--nocache', '--add', 'Microsoft.VisualStudio.Component.VC.Tools.x86.x64', '--add', 'Microsoft.VisualStudio.Component.Windows11SDK.26100'
            'Build Tools: ok'
            Get-File 'https://github.com/jrsoftware/issrc/releases/download/is-6_7_4/innosetup-6.7.4.exe' 'C:\work\inno.exe'
            if ((Get-FileHash C:\work\inno.exe).Hash -ne 'a549929319f9120716677c685535ca4671e4b937b5fdc87e2585f32d8eb30e8c') { throw 'Inno Setup is not the expected one' }
            Start-Setup C:\work\inno.exe '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/ALLUSERS'
            'Inno Setup: ok'
            Get-File 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' 'C:\work\rustup-init.exe'
            Start-Setup C:\work\rustup-init.exe '-y', '--default-toolchain', 'none', '--profile', 'minimal'
            'Rust: ok'
            Remove-Item C:\work\*.exe
        }
        Remove-PSSession $session
    }
    'Build' {
        $session = Connect-Builder
        Copy-Item "$root\project.tgz" C:\work\project.tgz -ToSession $session
        Invoke-Command $session -ArgumentList ([bool]$Quick) {
            param($quick)
            $ErrorActionPreference = 'Stop'; $ProgressPreference = 'SilentlyContinue'
            # Only what is different is written, with the time of now: cargo looks at the times, and those of another branch can be older.
            function Update-Copy([string]$To) {
                New-Item -ItemType Directory -Force $To | Out-Null
                $new = @{}
                foreach ($file in Get-ChildItem C:\work\new -Recurse -File -Force) {
                    $path = $file.FullName.Substring('C:\work\new\'.Length); $new[$path] = $true
                    $old = Join-Path $To $path
                    if ((Test-Path -LiteralPath $old) -and (Get-FileHash -LiteralPath $old).Hash -eq (Get-FileHash -LiteralPath $file.FullName).Hash) { continue }
                    New-Item -ItemType Directory -Force (Split-Path $old) | Out-Null
                    [IO.File]::WriteAllBytes($old, [IO.File]::ReadAllBytes($file.FullName))
                }
                Get-ChildItem $To -Force | Where-Object Name -ne 'target' | ForEach-Object { if ($_.PSIsContainer) { Get-ChildItem $_.FullName -Recurse -File -Force } else { $_ } } |
                    Where-Object { -not $new[$_.FullName.Substring($To.Length + 1)] } | Remove-Item -Force
            }
            Remove-Item C:\work\new -Recurse -Force -ErrorAction SilentlyContinue; New-Item -ItemType Directory C:\work\new | Out-Null
            tar.exe -xf C:\work\project.tgz -C C:\work\new; if ($LASTEXITCODE) { throw 'tar' }
            $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
            function Invoke-Step([string]$What, [string]$Folder, [string]$Command) {
                $begin = Get-Date
                # What cargo says is an error for PowerShell: it is written to a file, and shown only if the step fails.
                cmd /c "cd /d $Folder && powershell -NoProfile -ExecutionPolicy Bypass -Command `"$Command`" > C:\work\step.log 2>&1"
                $code = $LASTEXITCODE
                if ($code) { Get-Content C:\work\step.log -Tail 60; throw "$What failed ($code)" }
                '{0,4:N0} s  {1}' -f ((Get-Date) - $begin).TotalSeconds, $What
            }
            Update-Copy C:\work\project
            Invoke-Step 'the version of Rust' C:\work\project 'rustup toolchain install; exit $LASTEXITCODE'
            Remove-Item C:\work\project\target\vm-kit, C:\work\project\target\installer -Recurse -Force -ErrorAction SilentlyContinue
            Invoke-Step 'the app and the tests' C:\work\project '.\tools\vm\build-kit.ps1'
            Invoke-Step 'the installer' C:\work\project '.\tools\installer\build.ps1; Copy-Item target\installer\*-setup.exe target\vm-kit\setup.exe'
            if (-not $quick) {
                # In another copy: it changes the version, and leaves programs that must not be published.
                Update-Copy C:\work\update
                [IO.File]::WriteAllText('C:\work\update\target-only-for-tests', '')
                Invoke-Step 'two versions to test an update' C:\work\update '.\tools\installer\build-update-kit.ps1 -Out C:\work\project\target\vm-kit\update'
            }
            tar.exe -cf C:\work\kit.tar -C C:\work\project\target\vm-kit .; if ($LASTEXITCODE) { throw 'tar' }
        }
        Copy-Item C:\work\kit.tar "$root\kit.tar" -FromSession $session
        Remove-PSSession $session
        Remove-Item "$root\kit" -Recurse -Force -ErrorAction SilentlyContinue
        New-Item -ItemType Directory "$root\kit" | Out-Null
        tar.exe -xf "$root\kit.tar" -C "$root\kit"; if ($LASTEXITCODE) { throw 'tar' }
        Remove-Item "$root\kit.tar", "$root\project.tgz"
        'The kit is ready: {0:N0} MB' -f ((Get-ChildItem "$root\kit" -Recurse -File | Measure-Object Length -Sum).Sum / 1MB)
    }
    # The memory goes to the machines of the tests.
    'Off' { if ((Get-VM $name -ErrorAction SilentlyContinue).State -eq 'Running') { Stop-VM $name -Force } }
}
