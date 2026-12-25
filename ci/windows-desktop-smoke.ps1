# Acceptance for the EXTRACTED desktop executable, on a disposable interactive
# Windows cloud worker with WebView2. Never run against an existing app profile.
param([Parameter(Mandatory=$true)][string]$Bundle)
$ErrorActionPreference = 'Stop'
$folder = Join-Path ([Environment]::GetFolderPath("LocalApplicationData")) 'com.winkterm.rustdesktop'
if (Test-Path -LiteralPath $folder) {
    throw 'Desktop acceptance needs a new disposable user profile; an existing app folder was left untouched.'
}
$exe = (Resolve-Path -LiteralPath (Join-Path $Bundle 'winkterm-desktop.exe')).Path
$sidecarExe = (Resolve-Path -LiteralPath (Join-Path $Bundle 'winkterm-rust.exe')).Path
$proc = Start-Process -FilePath $exe -WorkingDirectory $Bundle -PassThru
$child = $null
try {
    $deadline=(Get-Date).AddSeconds(90)
    do {
        $proc.Refresh()
        if ($proc.HasExited) { throw "Extracted desktop exited before opening its window (exit $($proc.ExitCode))." }
        if ($proc.MainWindowHandle -ne [IntPtr]::Zero -and $proc.MainWindowTitle -eq 'WinkTerm Rust Desktop') { break }
        Start-Sleep -Milliseconds 250
    } while ((Get-Date) -lt $deadline)
    if ($proc.MainWindowHandle -eq [IntPtr]::Zero -or $proc.MainWindowTitle -ne 'WinkTerm Rust Desktop') {
        throw 'Extracted desktop did not create the expected native window. The worker requires WebView2 and an interactive window station.'
    }
    $children=@(Get-CimInstance Win32_Process -Filter "ParentProcessId=$($proc.Id)" | Where-Object { $_.ExecutablePath -eq $sidecarExe })
    if ($children.Count -ne 1) { throw 'Expected the single adjacent packaged Rust sidecar owned by the desktop.' }
    $child=Get-Process -Id $children[0].ProcessId
    $null=$child.Handle # retain a handle to read exit status after graceful EOF
    if (-not (Test-Path -LiteralPath (Join-Path $folder 'runtime-v1/winkterm.sqlite3') -PathType Leaf)) {
        throw 'Native entry point did not initialize the expected private database.'
    }
    if (-not $proc.CloseMainWindow() -or -not $proc.WaitForExit(25000) -or $proc.ExitCode -ne 0) {
        throw 'Native main window did not close cleanly.'
    }
    if (-not $child.WaitForExit(15000) -or $child.ExitCode -ne 0) {
        throw 'Actual adjacent sidecar did not exit cleanly with its window.'
    }
    Write-Host 'PASS: packaged desktop opened a native window, used its actual adjacent sidecar and fresh private DB, and closed gracefully.'
} finally {
    if (-not $proc.HasExited) { $proc.Kill(); $null=$proc.WaitForExit(10000) }
    if ($null -ne $child -and -not $child.HasExited) { $child.Kill(); $null=$child.WaitForExit(10000) }
    # Fresh state is kept for inspection and discarded with the worker;
    # do not remove user data in this script.
}
