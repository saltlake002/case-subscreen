$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    exit 0
}

Unregister-ScheduledTask -TaskName "CaseSubscreenAgent" -Confirm:$false -ErrorAction SilentlyContinue
Write-Host "[OK] 已移除开机自启任务：CaseSubscreenAgent" -ForegroundColor Yellow
