[CmdletBinding()]
param(
    [string]$OutputDirectory = 'dist/windows',
    [string]$Version,
    [ValidateSet('x86_64-pc-windows-msvc', 'x86_64-pc-windows-gnu')]
    [string]$Target = 'x86_64-pc-windows-msvc',
    [string]$Cargo = 'cargo.exe'
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'Build the Windows installer on Windows.' }
$repo = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$output = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)

function Find-WixTool([string]$Name) {
    $programFiles = [Environment]::GetFolderPath('ProgramFilesX86')
    $defaultWix = Join-Path $programFiles 'WiX Toolset v3.14'
    foreach ($directory in @($env:WIX_HOME, $env:WIX, $defaultWix)) {
        if (-not $directory) { continue }
        foreach ($candidate in @((Join-Path $directory $Name), (Join-Path $directory "bin/$Name"))) {
            if (Test-Path -LiteralPath $candidate -PathType Leaf) { return $candidate }
        }
    }
    $program = Get-Command $Name -ErrorAction SilentlyContinue
    if ($program) { return $program.Source }
    throw "WiX 3 executable $Name is missing. Set WIX_HOME or put WiX 3 on PATH."
}

$candle = Find-WixTool 'candle.exe'
$light = Find-WixTool 'light.exe'
$stage = Join-Path ([System.IO.Path]::GetTempPath()) "openpnp-wix-$([Guid]::NewGuid())"
New-Item -ItemType Directory -Path $stage | Out-Null
Push-Location $repo
try {
    $metadata = & $Cargo metadata --locked --no-deps --format-version 1
    if ($LASTEXITCODE -ne 0) { throw 'Cargo metadata failed.' }
    $metadata = $metadata | ConvertFrom-Json
    if (-not $Version) {
        $Version = (Get-Content -LiteralPath (Join-Path $repo 'VERSION.txt') -Raw).Trim()
    }
    if ($Version -notmatch '^(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,2})\.(0|[1-9][0-9]{0,4})$' -or
        [int]$Matches[1] -gt 255 -or [int]$Matches[2] -gt 255 -or [int]$Matches[3] -gt 65535) {
        throw 'Use an MSI version in the range 0.0.0 to 255.255.65535.'
    }

    & $Cargo build --locked --release --all-features --target $Target
    if ($LASTEXITCODE -ne 0) { throw 'Rust release build failed.' }
    $binaries = Join-Path $metadata.target_directory "$Target/release"

    $object = Join-Path $stage 'OpenPnP.wixobj'
    & $candle -nologo -wx -arch x64 "-dVersion=$Version" "-dSourceRoot=$repo" "-dBinaries=$binaries" `
        -out $object (Join-Path $PSScriptRoot 'OpenPnP.wxs')
    if ($LASTEXITCODE -ne 0) { throw 'WiX compilation failed.' }

    $name = "OpenPnP-Rust-$Version-windows-x64.msi"
    $msi = Join-Path $stage $name
    # ICE91 applies to a per-machine installation. This MSI is per-user only.
    & $light -nologo -wx -spdb -sice:ICE91 -out $msi $object
    if ($LASTEXITCODE -ne 0) { throw 'WiX linking or MSI validation failed.' }

    New-Item -ItemType Directory -Path $output -Force | Out-Null
    $artifact = Join-Path $output $name
    Move-Item -LiteralPath $msi -Destination $artifact -Force
    Get-Item -LiteralPath $artifact
} finally {
    Pop-Location
    Remove-Item -LiteralPath $stage -Recurse -Force
}
