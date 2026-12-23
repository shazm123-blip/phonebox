<#
.SYNOPSIS
  Installs (or updates) PhoneBox on this computer and, optionally, on the connected phone.

.DESCRIPTION
  1. Publishes the agent to a temporary staging folder.
  2. Stops a running agent and installs the staged build in %LOCALAPPDATA%\PhoneBox\app.
  3. Optionally adds a Start-with-Windows shortcut.
  4. Optionally installs the panel APK on the connected phone: the newest of dist\ and the last build, rebuilt
     first when the app's sources are newer (or with -BuildApk).
  5. Starts the agent (it lives in the system tray).

.EXAMPLE
  .\scripts\install.ps1            # agent only
  .\scripts\install.ps1 -Autostart # agent + start with Windows
#>
param(
    [switch]$Autostart  # start the agent with Windows
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$app = Join-Path $env:LOCALAPPDATA 'PhoneBox\app'
$exe = Join-Path $app 'PhoneBoxAgent.exe'

if (-not (Get-Command dotnet -ErrorAction SilentlyContinue)) { throw '.NET 10 SDK is required: winget install Microsoft.DotNet.SDK.10' }
$stage = Join-Path ([IO.Path]::GetTempPath()) ('phonebox-publish-' + [guid]::NewGuid().ToString('N'))
try {
    Write-Host '==> Publishing agent'
    dotnet publish (Join-Path $root 'agent\PhoneBox.Agent') -c Release -f net10.0-windows10.0.19041.0 -o $stage --nologo -v q --disable-build-servers
    if ($LASTEXITCODE) { throw "dotnet publish failed (exit code $LASTEXITCODE); the installed agent was not updated" }
    if (-not (Test-Path -LiteralPath (Join-Path $stage 'PhoneBoxAgent.exe') -PathType Leaf)) {
        throw 'publish failed: staged agent executable not found'
    }

    Write-Host '==> Stopping running agent'
    Get-Process PhoneBoxAgent, DeskAgent -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Milliseconds 500

    Write-Host "==> Installing to $app"
    New-Item -ItemType Directory -Path $app -Force | Out-Null
    foreach ($entry in (Get-ChildItem -LiteralPath $stage -Force)) {
        Copy-Item -LiteralPath $entry.FullName -Destination $app -Recurse -Force
    }
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}

# Leftover shortcut from the pre-PhoneBox "DeskAgent" prototype.
$startup = [Environment]::GetFolderPath('Startup')
Remove-Item (Join-Path $startup 'DeskAgent.lnk') -ErrorAction SilentlyContinue

$programs = [Environment]::GetFolderPath('Programs')
if ($programs -and (Test-Path $programs)) {
    Write-Host '==> Adding Start Menu shortcut'
    # a shortcut that cannot be written must not stop the script before the agent is started again
    try {
        $shell = New-Object -ComObject WScript.Shell
        $lnk = $shell.CreateShortcut((Join-Path $programs 'PhoneBox.lnk'))
        $lnk.TargetPath = $exe
        $lnk.WorkingDirectory = $app
        $lnk.Description = 'PhoneBox agent'
        $lnk.Save()
    } catch {
        Write-Warning "Could not create the Start Menu shortcut: $($_.Exception.Message)"
    }
}

if ($Autostart) {
    Write-Host '==> Adding Start-with-Windows shortcut'
    $shell = New-Object -ComObject WScript.Shell
    $lnk = $shell.CreateShortcut((Join-Path $startup 'PhoneBox.lnk'))
    $lnk.TargetPath = $exe
    $lnk.WorkingDirectory = $app
    $lnk.Description = 'PhoneBox agent'
    $lnk.Save()
}

# Its port: the one saved in its settings (#682), 8765 unless changed under Settings > System > Local port.
$settingsUrl = 'http://127.0.0.1:8765'
$portFile = Join-Path ([IO.Path]::GetTempPath()) ('phonebox-port-' + [guid]::NewGuid().ToString('N'))
try {
    # read to the end, so PowerShell waits for the agent (a Windows program) to exit; stderr lines are not errors here
    $null = & { $ErrorActionPreference = 'Continue'; & $exe --print-install-dir --write-port $portFile 2>&1 }
    $saved = @(Get-Content -LiteralPath $portFile -ErrorAction Stop) -match '^saved=\d+$'
    if ($saved) { $settingsUrl = 'http://127.0.0.1:' + ($saved[0] -replace '^saved=') }
} catch {
    Write-Warning "Could not read the agent's saved port, so 8765 is assumed: $($_.Exception.Message)"
} finally { Remove-Item -LiteralPath $portFile -ErrorAction SilentlyContinue }

Write-Host '==> Starting agent'
# A failed start must not skip the phone app below, but it is still a failure: it is raised once that step ran.
# A slow answer from a started agent is only a warning.
$launchError = $null
try { Start-Process $exe -WorkingDirectory $app } catch { $launchError = $_ }
if (-not $launchError) {
    Start-Sleep 2
    try { Invoke-RestMethod "$settingsUrl/api/info" -TimeoutSec 5 | Out-Null; Write-Host "PhoneBox is running. Settings: $settingsUrl  (or the tray icon)" }
    catch { Write-Warning "The agent did not respond; see $env:LOCALAPPDATA\PhoneBox\agent.log" }
}

# the agent could not be started (see above): fail now
if ($launchError) { throw $launchError }
