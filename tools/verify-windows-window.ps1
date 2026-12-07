param([Parameter(Mandatory=$true)][string]$Binary)
$ErrorActionPreference='Stop'
$destination=Join-Path $env:RUNNER_TEMP ('auto-monitor-window-'+[guid]::NewGuid().ToString('N'))
$process=Start-Process -FilePath $Binary -ArgumentList @('--data-dir', $destination) -PassThru
try {
    $deadline=(Get-Date).AddSeconds(40)
    do {
        Start-Sleep -Milliseconds 200
        $process.Refresh()
        if ($process.HasExited) { throw "Desktop exited before opening a window: $($process.ExitCode)" }
    } until (($process.MainWindowHandle -ne 0 -and $process.MainWindowTitle -eq 'Auto Monitor') -or (Get-Date) -ge $deadline)
    if ($process.MainWindowHandle -eq 0 -or $process.MainWindowTitle -ne 'Auto Monitor') { throw 'Installed desktop window did not appear' }
    New-Item -ItemType Directory -Force artifacts/native-desktop | Out-Null
    @{binary=$Binary;pid=$process.Id;title=$process.MainWindowTitle;window=$process.MainWindowHandle.ToInt64();at=(Get-Date).ToUniversalTime().ToString('o')} | ConvertTo-Json | Set-Content artifacts/native-desktop/windows-installed-window.json -Encoding utf8
} finally {
    if (!$process.HasExited) { Stop-Process -Id $process.Id -Force }
    # The directory is dedicated to this launch and contains no business task.
    Remove-Item $destination -Recurse -Force -ErrorAction SilentlyContinue
}
