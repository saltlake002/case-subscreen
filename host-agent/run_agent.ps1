# 一键启动机箱副屏轻量监控推送程序
param(
    [switch]$Demo,
    [switch]$DryRun,
    [string]$Port = '',
    [double]$Hz = 1.0
)
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$py = Join-Path $PSScriptRoot ".venv\Scripts\python.exe"
if (-not (Test-Path -LiteralPath $py)) { $py = "python" }
$argsList = @((Join-Path $PSScriptRoot "agent.py"), "--hz", "$Hz")
if ($Demo) { $argsList += "--demo" }
if ($DryRun) { $argsList += "--dry-run" }
if ($Port) { $argsList += @("--port", $Port) }
& $py @argsList
