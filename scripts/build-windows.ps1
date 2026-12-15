# Compatibility entry point for the Rust MSI builder.
[CmdletBinding()]
param(
    [switch]$SkipPull,
    [string]$OutputDirectory,
    [string]$Version,
    [string]$Target,
    [string]$Cargo
)
$PSBoundParameters.Remove('SkipPull') | Out-Null
& (Join-Path $PSScriptRoot '../packaging/windows/build.ps1') @PSBoundParameters
