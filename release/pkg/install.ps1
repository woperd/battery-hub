# Battery Hub - per-user installer (no administrator rights needed).
# Copies the app to %LOCALAPPDATA%\Programs\BatteryHub and creates shortcuts.
$ErrorActionPreference = "Continue"
$src = Join-Path $PSScriptRoot "BatteryHub.exe"
if (-not (Test-Path $src)) { Write-Output "BatteryHub.exe not found next to this script"; exit 1 }

$dir = Join-Path $env:LOCALAPPDATA "Programs\BatteryHub"
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$exe = Join-Path $dir "BatteryHub.exe"

$running = Get-Process -Name "BatteryHub" -ErrorAction SilentlyContinue
if ($running) { Write-Output "Please quit Battery Hub first (tray icon -> Exit) and run the installer again."; exit 1 }
Copy-Item $src $exe -Force

$ws = New-Object -ComObject WScript.Shell
function New-Link([string]$path) {
    $lnk = $ws.CreateShortcut($path)
    $lnk.TargetPath = $exe
    $lnk.WorkingDirectory = $dir
    $lnk.IconLocation = "$exe,0"
    $lnk.Description = "Battery Hub - battery monitor for wireless devices"
    $lnk.Save()
}
$desktop = [Environment]::GetFolderPath("Desktop")
New-Link (Join-Path $desktop "Battery Hub.lnk")
$startMenu = Join-Path ([Environment]::GetFolderPath("Programs")) "Battery Hub.lnk"
New-Link $startMenu

# Uninstall entry in "Apps & features" (current user).
$uninst = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BatteryHubRS"
New-Item -Path $uninst -Force | Out-Null
Set-ItemProperty -Path $uninst -Name "DisplayName" -Value "Battery Hub"
Set-ItemProperty -Path $uninst -Name "DisplayVersion" -Value "0.1.0"
Set-ItemProperty -Path $uninst -Name "Publisher" -Value "Battery Hub RS"
Set-ItemProperty -Path $uninst -Name "DisplayIcon" -Value $exe
Set-ItemProperty -Path $uninst -Name "InstallLocation" -Value $dir
Set-ItemProperty -Path $uninst -Name "UninstallString" -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$dir\uninstall.ps1`""
Set-ItemProperty -Path $uninst -Name "NoModify" -Value 1 -Type DWord
Set-ItemProperty -Path $uninst -Name "NoRepair" -Value 1 -Type DWord
Copy-Item (Join-Path $PSScriptRoot "uninstall.ps1") (Join-Path $dir "uninstall.ps1") -Force

Write-Output "Installed to $dir"
Write-Output "Shortcuts created on the Desktop and in the Start Menu."
Start-Process $exe
