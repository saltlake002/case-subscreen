# -*- coding: utf-8 -*-
<#
.SYNOPSIS
    一键无损还原已备份的 ESP32-P4X 原厂完整 Flash 镜像（烧录前自动校验 SHA256）。
.EXAMPLE
    .\restore_factory_flash.ps1 -Port COM5 -BackupFile "..\backups\factory_esp32p4_16MB_xxxx.bin"
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Port,
    [Parameter(Mandatory = $true)]
    [string]$BackupFile,
    [int]$Baud = 921600
)

. (Join-Path $PSScriptRoot 'with_port_lease.ps1')
Invoke-WithPortLease $Port {
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Stop'

$py = "D:\Tool\Espressif\tools\python_env\idf6.1_py3.12_env\Scripts\python.exe"
if (-not (Test-Path -LiteralPath $py)) {
    throw "未找到 ESP-IDF 6.1 Python 环境：$py"
}

$binPath = (Resolve-Path -LiteralPath $BackupFile).Path
$shaPath = "${binPath}.sha256"
$imageLock = [IO.File]::Open($binPath, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
try {

if (Test-Path -LiteralPath $shaPath) {
    Write-Host "[1/2] 正在校验备份文件 SHA256..." -ForegroundColor Yellow
    $firstLine = (Get-Content -Encoding UTF8 -LiteralPath $shaPath -First 1).Trim().TrimStart([char]0xFEFF)
    $expected = ($firstLine -split '\s+')[0].ToUpper()
    $actual = (Get-FileHash -LiteralPath $binPath -Algorithm SHA256).Hash.ToUpper()
    if ($expected -ne $actual) {
        throw "SHA256 校验失败！备份文件可能已损坏。期望=$expected 实际=$actual"
    }
    Write-Host "      SHA256 校验通过: $actual" -ForegroundColor Green
} else {
    throw "缺少备份摘要，取消恢复。"
}

$meta = Get-Content -Encoding UTF8 -LiteralPath "$binPath.txt" -Raw
if ($meta -notmatch '(?im)\bMAC:\s*([0-9a-f]{2}(?::[0-9a-f]{2}){5})') { throw '备份缺少设备标识' }
$backupMac = $Matches[1]
$info = (& $py -m esptool --chip esp32p4 --port $Port flash-id 2>&1) | Out-String
if ($LASTEXITCODE -ne 0 -or $info -notmatch '(?im)\bMAC:\s*([0-9a-f]{2}(?::[0-9a-f]{2}){5})' -or $Matches[1] -ne $backupMac) { throw '设备标识与备份不匹配' }
if ($info -notmatch 'Detected flash size:\s*(\d+)\s*MB') { throw '无法确认目标容量' }
$capacity = [int64]$Matches[1] * 1MB
if ((Get-Item -LiteralPath $binPath).Length -ne $capacity) { throw '备份大小与目标容量不匹配' }
Write-Host "目标 $Port / $backupMac / $capacity 字节；镜像 $binPath；SHA256 $actual"
if ((Read-Host "请输入目标设备 MAC 以确认完整覆盖，直接回车取消") -ne $backupMac) { throw '已取消恢复' }

Write-Host "`n[2/2] 正在将原厂镜像写入 0x0（$Port @ $Baud）..." -ForegroundColor Yellow
& $py -m esptool --chip esp32p4 --port $Port --baud $Baud --before default-reset --after hard-reset write-flash --flash-mode keep --flash-size keep 0x0 $binPath
if ($LASTEXITCODE -ne 0) {
    throw "原厂镜像还原失败。请尝试按住 Boot 键重新插拔 USB 或将波特率降至 460800 后重试。"
}

Write-Host "`n✅ 原厂固件已完整还原并重启！" -ForegroundColor Green
} finally { $imageLock.Dispose() }

}
