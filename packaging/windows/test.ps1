[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PreviousMsi,
    [Parameter(Mandatory)][string]$Msi,
    [switch]$SkipDesktop
)

$ErrorActionPreference = 'Stop'
$previous = (Resolve-Path -LiteralPath $PreviousMsi).Path
$current = (Resolve-Path -LiteralPath $Msi).Path
$receipt = 'HKCU:\Software\OpenPnP\Rust\Installer'
$programs = [Environment]::GetFolderPath('Programs')
$shortcut = Join-Path $programs 'OpenPnP Rust.lnk'
if ((Get-ItemProperty -LiteralPath $receipt -Name Version -ErrorAction SilentlyContinue) -or (Test-Path -LiteralPath $shortcut)) {
    throw 'Run this test in a Windows user account without OpenPnP Rust installed.'
}
if ($previous -eq $current) { throw 'Supply two MSI files with increasing versions.' }

$work = Join-Path ([System.IO.Path]::GetTempPath()) "openpnp-msi-test-$([Guid]::NewGuid())"
$install = Join-Path $work 'Installed OpenPnP'
$config = Join-Path $work 'Existing User Data'
$fixture = Join-Path $PSScriptRoot '../../src/test/resources/config/JobProcessorTest'
New-Item -ItemType Directory -Path $work | Out-Null
Copy-Item -LiteralPath $fixture -Destination $config -Recurse
$job = Join-Path $config 'pnp-test-panelized.job.xml'
$desktop = Join-Path $install 'openpnp-desktop.exe'
$cli = Join-Path $install 'openpnp.exe'
$files = @(Get-ChildItem -LiteralPath $config -File | ForEach-Object { Get-FileHash -LiteralPath $_.FullName })
$savedConfig = $env:OPENPNP_CONFIG_DIR
$env:OPENPNP_CONFIG_DIR = $config

function Invoke-Installer([string]$Operation, [string]$Package, [string]$Label) {
    $log = Join-Path $work "$Label.log"
    $arguments = "$Operation `"$Package`" /qn /norestart /l*v `"$log`""
    if ($Label -eq 'install') { $arguments += " INSTALLFOLDER=`"$install`"" }
    (Start-Process -FilePath 'msiexec.exe' -ArgumentList $arguments -Wait -PassThru).ExitCode
}

function Assert-UserFiles {
    foreach ($original in $files) {
        if ((Get-FileHash -LiteralPath $original.Path).Hash -ne $original.Hash) {
            throw "Installer test changed $($original.Path)."
        }
    }
}

function Assert-Desktop([string]$Label) {
    if ($SkipDesktop) { return }
    $result = Join-Path $work "$Label-desktop.txt"
    $launch = Join-Path $PSScriptRoot 'test-launch.ps1'
    if ((Get-Process -Id $PID).SessionId -ne 0) {
        & $launch -Shortcut $shortcut -Executable $desktop -Config $config -Result $result
    } else {
        $name = "OpenPnP-Rust-Smoke-$([Guid]::NewGuid())"
        $arguments = "-NoProfile -ExecutionPolicy RemoteSigned -File `"$launch`" -Shortcut `"$shortcut`" -Executable `"$desktop`" -Config `"$config`" -Result `"$result`""
        $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument $arguments
        $principal = New-ScheduledTaskPrincipal -UserId ([Security.Principal.WindowsIdentity]::GetCurrent().Name) -LogonType Interactive
        Register-ScheduledTask -TaskName $name -Action $action -Principal $principal | Out-Null
        try {
            Start-ScheduledTask -TaskName $name
            $deadline = (Get-Date).AddSeconds(45)
            do {
                Start-Sleep -Milliseconds 250
                $state = (Get-ScheduledTask -TaskName $name).State
            } while ((($state -eq 'Running') -or -not (Test-Path -LiteralPath $result)) -and
                     (Get-Date) -lt $deadline)
        } finally {
            Unregister-ScheduledTask -TaskName $name -Confirm:$false
        }
    }
    if (-not (Test-Path -LiteralPath $result)) {
        throw 'Desktop launch produced no result. Sign in to an interactive Windows session as the test user.'
    }
    $status = (Get-Content -LiteralPath $result -Raw).Trim()
    if ($status -ne 'PASS') { throw $status }
    Write-Host "Desktop launch passed after $Label."
}

function Assert-Installed([string]$Label) {
    if (-not (Test-Path -LiteralPath $desktop -PathType Leaf) -or
        -not (Test-Path -LiteralPath $cli -PathType Leaf) -or
        -not (Test-Path -LiteralPath $shortcut -PathType Leaf)) {
        throw "The desktop, CLI or Start menu shortcut is missing after $Label."
    }
    $shell = New-Object -ComObject WScript.Shell
    if ($shell.CreateShortcut($shortcut).TargetPath -ne $desktop) {
        throw 'The Start menu shortcut does not target the installed Rust desktop.'
    }
    $simulation = & $cli simulate $job --config $config
    if ($LASTEXITCODE -ne 0 -or ($simulation | ConvertFrom-Json).placements -le 0) {
        throw "The installed Rust CLI could not simulate the existing job after $Label."
    }
    Assert-UserFiles
    Assert-Desktop $Label
}

try {
    $code = Invoke-Installer '/i' $previous 'install'
    if ($code -ne 0) { throw "Initial install failed with MSI status $code." }
    $oldVersion = [version](Get-ItemPropertyValue $receipt 'Version')
    Assert-Installed 'install'

    $code = Invoke-Installer '/i' $current 'upgrade'
    if ($code -ne 0) { throw "Upgrade failed with MSI status $code." }
    $newVersion = [version](Get-ItemPropertyValue $receipt 'Version')
    if ($newVersion -le $oldVersion) { throw "MSI version did not increase from $oldVersion." }
    # Uninstalling via the old package must report that its product is gone.
    $code = Invoke-Installer '/x' $previous 'old-product'
    if ($code -ne 1605) { throw "Previous MSI product was not removed by the upgrade (status $code)." }
    Assert-Installed 'upgrade'

    $code = Invoke-Installer '/x' $current 'uninstall'
    if ($code -ne 0) { throw "Uninstall failed with MSI status $code." }
    if ((Test-Path -LiteralPath $install) -or (Get-ItemProperty -LiteralPath $receipt -Name Version -ErrorAction SilentlyContinue) -or (Test-Path -LiteralPath $shortcut)) {
        throw 'Uninstall left the installation folder, receipt, or shortcut.'
    }
    Assert-UserFiles
    Write-Host "MSI install, upgrade $oldVersion to $newVersion, and uninstall passed."
    Write-Host "Installed CLI simulated the existing job. User configuration and jobs retained their hashes."
    Remove-Item -LiteralPath $work -Recurse -Force
} catch {
    if (Get-ItemProperty -LiteralPath $receipt -Name Version -ErrorAction SilentlyContinue) {
        $null = Invoke-Installer '/x' $current 'cleanup-current'
        $null = Invoke-Installer '/x' $previous 'cleanup-previous'
    }
    Write-Host "Test logs and fixture remain at $work"
    throw
} finally {
    $env:OPENPNP_CONFIG_DIR = $savedConfig
}
