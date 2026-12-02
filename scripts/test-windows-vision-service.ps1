param([Parameter(Mandatory=$true)][string]$AppDirectory)
$ErrorActionPreference = 'Stop'

$service = Join-Path (Resolve-Path $AppDirectory).Path 'app\vision-service'
$check = @'
from pathlib import Path
from vision_service.service import VisionService
import sys

models = Path(sys.argv[1])
service = VisionService(models, provider="CPUExecutionProvider")
assert service.health()["heads"]["bottom-vision"]["status"] == "ok"
result = service.infer("bottom-vision", (models / "fixture.png").read_bytes())
assert result["status"] == "DETECTED", result
print("Bundled Vision Service passed the Bottom Vision smoke test")
'@
$checkFile = Join-Path ([IO.Path]::GetTempPath()) ('openpnp-vision-smoke-' + [guid]::NewGuid() + '.py')
try {
  Set-Content -Encoding ascii $checkFile $check
  & (Join-Path $service 'python\python.exe') -B $checkFile (Join-Path $service 'models\synthetic')
  if ($LASTEXITCODE -ne 0) { throw 'Bundled Vision Service smoke test failed' }
}
finally {
  Remove-Item -Force $checkFile
}
