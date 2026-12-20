# Creates a "Battery Hub" shortcut on the current user's desktop pointing at dist\BatteryHub.exe.
# (ASCII only on purpose: Windows PowerShell 5 reads BOM-less scripts in the system ANSI codepage.)
$ErrorActionPreference = "Continue"
$exe = Join-Path $PSScriptRoot "dist\BatteryHub.exe"
if (-not (Test-Path $exe)) {
    Write-Output "Not found: $exe - build first with .\build.ps1 -Release"
    exit 1
}
$desktop = [Environment]::GetFolderPath("Desktop")
$lnkPath = Join-Path $desktop "Battery Hub.lnk"
$ws = New-Object -ComObject WScript.Shell
$lnk = $ws.CreateShortcut($lnkPath)
$full = (Resolve-Path $exe).Path
$lnk.TargetPath = $full
$lnk.WorkingDirectory = Split-Path $full -Parent
$lnk.IconLocation = "$full,0"
$lnk.Description = "Battery Hub - battery monitor for wireless mice, keyboards, headsets and controllers"
$lnk.WindowStyle = 1
$lnk.Save()
Write-Output "Shortcut created: $lnkPath"
