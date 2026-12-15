param(
    [Parameter(Mandatory)][string]$Shortcut,
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Config,
    [Parameter(Mandatory)][string]$Result
)

$ErrorActionPreference = 'Stop'
$env:OPENPNP_CONFIG_DIR = $Config
$app = $null
try {
    Start-Process -FilePath $Shortcut
    $deadline = (Get-Date).AddSeconds(30)
    do {
        $app = Get-Process -Name 'openpnp-desktop' -ErrorAction SilentlyContinue |
            Where-Object { $_.Path -eq $Executable } | Select-Object -First 1
        if ($app -and $app.MainWindowHandle -ne 0 -and $app.MainWindowTitle -eq 'OpenPnP') {
            Set-Content -LiteralPath $Result -Value 'PASS'
            return
        }
        Start-Sleep -Milliseconds 250
    } while ((Get-Date) -lt $deadline)
    throw 'The installed Start menu shortcut did not open the OpenPnP window.'
} catch {
    Set-Content -LiteralPath $Result -Value $_.Exception.Message
    exit 1
} finally {
    if ($app -and -not $app.HasExited) {
        if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(3000)) {
            Stop-Process -InputObject $app -Force -ErrorAction SilentlyContinue
        }
    }
}
