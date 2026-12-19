#Requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ExePath,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$ExpectedSha256,
    [ValidateSet(1,3)][int]$Runs = 3
)
$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Windows required.' }
if ($ExePath -notmatch '^[A-Za-z]:[\\/]') { throw 'Supply an absolute path on a local drive.' }
$exe = [IO.Path]::GetFullPath($ExePath)
$drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($exe))
if ($drive.DriveType -notin 'Fixed','Removable','Ram') { throw 'Use a local drive.' }
if ([IO.Path]::GetFileName($exe) -ine 'easyzapret-shell-preview.exe' -or -not [IO.File]::Exists($exe)) {
    throw 'Standalone easyzapret-shell-preview.exe not found.'
}
if ((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash -ine $ExpectedSha256) {
    throw 'SHA256 mismatch: nothing was started.'
}
$rows = @()
for ($i = 1; $i -le $Runs; $i++) {
    $p = [Diagnostics.Process]::new()
    $p.StartInfo.FileName = $exe
    $p.StartInfo.WorkingDirectory = [IO.Path]::GetDirectoryName($exe)
    $p.StartInfo.UseShellExecute = $false
    $p.StartInfo.Arguments = "--ephemeral"
    $started = $false
    try {
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $started = $p.Start()
        if (-not $started) { throw 'Could not start preview.' }
        while ($true) {
            $p.Refresh()
            if ($p.HasExited) { throw "Run $i exited before its window (code $($p.ExitCode))." }
            if ($clock.ElapsedMilliseconds -gt 15000) { throw "Run $i timed out waiting for a window (15 s)." }
            if ($p.MainWindowHandle -ne [IntPtr]::Zero) { break }
            Start-Sleep -Milliseconds 25
        }
        $windowMs = $clock.ElapsedMilliseconds
        Start-Sleep -Seconds 2
        $p.Refresh()
        if ($p.HasExited) { throw "Run $i exited before memory sampling (code $($p.ExitCode))." }
        $rows += [pscustomobject]@{
            Run = $i
            WindowMs = $windowMs
            PrivateMiB = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)
        }
    } finally {
        try {
            if ($started -and -not $p.HasExited) {
                try {
                    [void]$p.CloseMainWindow()
                    if (-not $p.WaitForExit(3000)) {
                        $p.Kill()
                        if (-not $p.WaitForExit(3000)) { throw 'Preview did not stop; aborting further runs.' }
                    }
                } catch [InvalidOperationException] { if (-not $p.HasExited) { throw } }
            }
        } finally { $p.Dispose() }
    }
}
$rows | Format-Table -AutoSize
$mid = [int][math]::Floor($rows.Count / 2)
$times = @($rows.WindowMs | Sort-Object)
$memory = @($rows.PrivateMiB | Sort-Object)
'Median: window {0} ms; private bytes {1} MiB ({2} run(s)).' -f $times[$mid], $memory[$mid], $rows.Count
