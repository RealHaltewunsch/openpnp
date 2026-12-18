# OpenPnP Rust MSI for Windows

Build on Windows with Rust 1.85.0 or later, the MSVC Rust target and WiX
Toolset 3.14.1. Put `candle.exe` and `light.exe` on PATH or set `WIX_HOME`.

```powershell
powershell -NoProfile -ExecutionPolicy RemoteSigned -File packaging/windows/build.ps1 -OutputDirectory dist/windows
```

The MSI uses the version in `VERSION.txt`. It installs the desktop and CLI
for the current user under `%LOCALAPPDATA%\OpenPnP Rust`. Launch **OpenPnP
Rust** from the Start menu or invoke the CLI from PowerShell.

```powershell
& "$env:LOCALAPPDATA\OpenPnP Rust\openpnp.exe" --help
```

The MSI uses a dedicated Windows Installer upgrade identity while the legacy
OpenPnP package is still distributed. Install a newer MSI to upgrade the Rust
application and use Windows Settings to uninstall it. Both applications can
read the existing `%USERPROFILE%\.openpnp2` configuration. The MSI installs
no machine configuration or job data. The camera backend requires a separate
FFmpeg executable with DirectShow support. Put it on the Windows user PATH
or set `OPENPNP_FFMPEG` to its absolute path before starting the CLI or desktop.
For example, to check a portable copy from PowerShell:

```powershell
$env:OPENPNP_FFMPEG = 'C:\Tools\FFmpeg\bin\ffmpeg.exe'
& "$env:LOCALAPPDATA\OpenPnP Rust\openpnp.exe" camera-devices
```

## Verify the installer lifecycle

Build two MSI versions in ascending order, using the `-Version` override if
needed. Run the test in a Windows account without OpenPnP Rust installed.
The test uses an isolated install directory and copies an existing OpenPnP
job and configuration to verify that their contents survive installation,
upgrade and removal.

```powershell
powershell -NoProfile -ExecutionPolicy RemoteSigned -File packaging/windows/test.ps1 -PreviousMsi dist/windows/OpenPnP-Rust-2.6.10-windows-x64.msi -Msi dist/windows/OpenPnP-Rust-2.6.11-windows-x64.msi
```

Desktop launch needs an interactive Windows login. The test can be invoked
from SSH while the same Windows account is signed in to the desktop.
Use `-SkipDesktop` on a headless runner to verify the CLI and installer lifecycle.


On GitHub Actions, manually run **Windows Rust installer** to verify the
current MSVC MSI generated from `VERSION.txt`. The CI baseline is the
same source packaged as version `0.0.1`. The workflow uploads the current MSI
after the lifecycle check passes. To verify the desktop and an upgrade from
a previous release build, use the two release MSIs in an interactive Windows
account.
