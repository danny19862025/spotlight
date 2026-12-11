# Removes Spotlight for the current user. Your data in %APPDATA%\Spotlight is kept
# unless you pass -RemoveData.
param([switch]$RemoveData)
$ErrorActionPreference = 'Continue'
$target = Join-Path $env:LOCALAPPDATA 'Programs\Spotlight'
$exe = Join-Path $target 'bin\spotlight.exe'
if (Test-Path $exe) {
    Start-Process -FilePath $exe -ArgumentList '--quit' -Wait -WindowStyle Hidden
    & $exe --no-autostart | Out-Null
    Start-Sleep -Milliseconds 500
}
Get-Process spotlight -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $exe } | Stop-Process -Force
Remove-Item (Join-Path ([Environment]::GetFolderPath('Programs')) 'Spotlight.lnk') -ErrorAction SilentlyContinue
if ($RemoveData) { Remove-Item (Join-Path $env:APPDATA 'Spotlight') -Recurse -Force -ErrorAction SilentlyContinue }
# Delete the program folder after this script exits (it may live inside it).
Start-Process -WindowStyle Hidden cmd.exe -ArgumentList '/c', "timeout /t 2 >nul & rmdir /s /q `"$target`""
Write-Host 'Spotlight uninstalled.'
