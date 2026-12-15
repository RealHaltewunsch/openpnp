@echo off
setlocal
set "TARGETDIR=%CARGO_TARGET_DIR%"
if not defined TARGETDIR set "TARGETDIR=%~dp0target"
if exist "%TARGETDIR%\release\openpnp-desktop.exe" (
  "%TARGETDIR%\release\openpnp-desktop.exe" %*
  goto :eof
)
if exist "%TARGETDIR%\debug\openpnp-desktop.exe" (
  "%TARGETDIR%\debug\openpnp-desktop.exe" %*
  goto :eof
)
for /f "tokens=2,*" %%A in ('reg query "HKCU\Software\OpenPnP\Rust\Installer" /v InstallDirectory /reg:64 2^>nul') do set "INSTALLDIR=%%B"
if defined INSTALLDIR if exist "%INSTALLDIR%\openpnp-desktop.exe" (
  "%INSTALLDIR%\openpnp-desktop.exe" %*
  goto :eof
)
>&2 echo Install an OpenPnP Rust package or build with cargo build --locked --release --all-features.
exit /b 1
