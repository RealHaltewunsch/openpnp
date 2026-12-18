# Start the OpenPnP vision service on Windows x64.
# Requires python3 with onnxruntime + Pillow + numpy installed (CPU or DirectML).
param(
    [string]$ModelsDir = "models/synthetic",
    [int]$Port = 8010,
    [string]$Provider = "",
    [string]$Python = "python"
)

$ErrorActionPreference = "Stop"
Push-Location -LiteralPath $PSScriptRoot
try {
    $arguments = @("-m", "vision_service", "--models-dir", $ModelsDir, "--host", "127.0.0.1", "--port", "$Port")
    if ($Provider -ne "") {
        $arguments += @("--provider", $Provider)
    }

    & $Python @arguments
    if ($LASTEXITCODE -ne 0) { throw "Vision service exited with status $LASTEXITCODE." }
} finally {
    Pop-Location
}
