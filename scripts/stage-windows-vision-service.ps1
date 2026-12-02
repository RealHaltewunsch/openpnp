param([Parameter(Mandatory=$true)][string]$Staging)
$ErrorActionPreference = 'Stop'

# CPython embeddable x64, with wheels resolved at build time. The installed app never runs pip.
$repo = Split-Path -Parent $PSScriptRoot
$destination = Join-Path (Resolve-Path $Staging).Path 'vision-service'
$runtime = Join-Path $destination 'python'
$temporary = Join-Path ([IO.Path]::GetTempPath()) ('openpnp-python-' + [guid]::NewGuid())
New-Item -ItemType Directory -Force $runtime,$temporary | Out-Null

function Get-CheckedFile($url, $file, $sha256) {
  & curl.exe --fail --silent --show-error --location --connect-timeout 10 --max-time 60 --retry 2 --output $file $url
  if ($LASTEXITCODE -ne 0) { throw "Download failed: $url" }
  if ((Get-FileHash $file -Algorithm SHA256).Hash -ne $sha256) {
    throw "Checksum mismatch: $url"
  }
}

try {
  $archive = Join-Path $temporary 'python.zip'
  $pip = Join-Path $temporary 'pip.whl'
  Get-CheckedFile 'https://www.python.org/ftp/python/3.13.14/python-3.13.14-embed-amd64.zip' $archive '90b4e5b9898b72d744650524bff92377c367f44bd5fbd09e3148656c080ad907'
  Get-CheckedFile 'https://files.pythonhosted.org/packages/5d/95/6b5cb3461ea5673ba0995989746db58eb18b91b54dbf331e72f569540946/pip-26.1.2-py3-none-any.whl' $pip '382ff9f685ee3bc25864f820aa50505825f10f5458ffff07e30a6d96e5715cab'
  Expand-Archive $archive $runtime
  Set-Content -Encoding ascii (Join-Path $runtime 'python313._pth') @('python313.zip', '.', 'site-packages', '..')
  $python = Join-Path $runtime 'python.exe'
  # Temurin also ships this Microsoft runtime DLL with the app. Make it available to the Python process.
  Copy-Item (Join-Path $env:JAVA_HOME 'bin\msvcp140.dll') $runtime
  & $python -B -c "import runpy,sys; sys.path.insert(0,sys.argv.pop(1)); runpy.run_module('pip',run_name='__main__')" $pip `
    --isolated --disable-pip-version-check install --no-compile --only-binary=:all: --index-url https://pypi.org/simple `
    --target (Join-Path $runtime 'site-packages') 'onnxruntime==1.32.0' 'numpy==2.3.5' 'Pillow==12.1.1'
  if ($LASTEXITCODE -ne 0) { throw 'Vision Service wheel installation failed' }

  $module = Join-Path $destination 'vision_service'
  New-Item -ItemType Directory -Force $module | Out-Null
  Copy-Item "$repo\vision-service\vision_service\*.py" $module
  Copy-Item -Recurse "$repo\vision-service\models" $destination
}
finally {
  Remove-Item -Recurse -Force $temporary
}
