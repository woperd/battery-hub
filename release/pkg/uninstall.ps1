# Battery Hub - per-user uninstaller.
$ErrorActionPreference = "Continue"
Get-Process -Name "BatteryHub" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 500

$dir = Join-Path $env:LOCALAPPDATA "Programs\BatteryHub"
$desktop = [Environment]::GetFolderPath("Desktop")
Remove-Item (Join-Path $desktop "Battery Hub.lnk") -Force -ErrorAction SilentlyContinue
Remove-Item (Join-Path ([Environment]::GetFolderPath("Programs")) "Battery Hub.lnk") -Force -ErrorAction SilentlyContinue
Remove-Item "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BatteryHubRS" -Recurse -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "BatteryHubRS" -ErrorAction SilentlyContinue

# Settings and history live in %APPDATA%\BatteryHubRS; remove them too unless settings were imported from elsewhere.
if (Test-Path (Join-Path $dir "keep-settings.flag")) {
    Write-Output "Settings in %APPDATA%\BatteryHubRS were kept."
} else {
    Remove-Item (Join-Path $env:APPDATA "BatteryHubRS") -Recurse -Force -ErrorAction SilentlyContinue
}

# Remove the program folder (the script itself is inside it).
$self = $MyInvocation.MyCommand.Path
Start-Process cmd.exe -WindowStyle Hidden -ArgumentList "/c ping 127.0.0.1 -n 2 >nul & rmdir /s /q `"$dir`"" -ErrorAction SilentlyContinue
Write-Output "Battery Hub has been removed."
Start-Sleep -Seconds 2
