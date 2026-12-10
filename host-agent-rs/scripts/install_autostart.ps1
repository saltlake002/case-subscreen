# 一键注册 Windows 开机最高权限静默自启（无 UAC 弹窗、无黑框窗口）
param(
    [string]$ExePath = (Join-Path $PSScriptRoot "..\target\release\case-subscreen-agent.exe")
)

$resolved = (Resolve-Path $ExePath -ErrorAction Stop).Path
$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`" -ExePath `"$resolved`""
    exit 0
}

$action = New-ScheduledTaskAction -Execute $resolved
$trigger = New-ScheduledTaskTrigger -AtLogOn
$principal = New-ScheduledTaskPrincipal -UserId $env:USERNAME -LogonType Interactive -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Days 0) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)

Register-ScheduledTask -TaskName "CaseSubscreenAgent" -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Write-Host "[OK] 已注册开机最高权限静默自启任务：CaseSubscreenAgent -> $resolved" -ForegroundColor Green
