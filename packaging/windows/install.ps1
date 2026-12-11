# Installs Spotlight for the current user (no administrator rights needed).
param([switch]$NoStartup, [switch]$NoLaunch)
$ErrorActionPreference = 'Stop'
$source = $PSScriptRoot
$target = Join-Path $env:LOCALAPPDATA 'Programs\Spotlight'
$exe = Join-Path $target 'bin\spotlight.exe'

# Stop a running copy so its files can be replaced.
if (Test-Path $exe) {
    Start-Process -FilePath $exe -ArgumentList '--quit' -Wait -WindowStyle Hidden -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 500
    Get-Process spotlight -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -eq $exe } | Stop-Process -Force
}
if ($source -ne $target) {
    if (Test-Path $target) { Remove-Item $target -Recurse -Force }
    New-Item -ItemType Directory -Path $target -Force | Out-Null
    Copy-Item -Path (Join-Path $source '*') -Destination $target -Recurse -Force
}

$shell = New-Object -ComObject WScript.Shell
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'Spotlight.lnk'
$link = $shell.CreateShortcut($menu)
$link.TargetPath = $exe
$link.WorkingDirectory = Split-Path $exe
$link.Description = 'Keyboard-first launcher (Alt+Space)'
$link.IconLocation = "$exe,0"
$link.Save()

if (-not $NoStartup) { & $exe --autostart | Out-Null }
if (-not $NoLaunch) { Start-Process -FilePath $exe -ArgumentList '--background' }

Write-Host "Spotlight installed to $target"
Write-Host 'Press Alt+Space to open it (Alt+Shift+Space if another app already uses Alt+Space).'
