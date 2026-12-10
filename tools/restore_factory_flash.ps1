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

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Stop'

$py = "D:\Tool\Espressif\tools\python_env\idf6.1_py3.12_env\Scripts\python.exe"
if (-not (Test-Path -LiteralPath $py)) {
    throw "未找到 ESP-IDF 6.1 Python 环境：$py"
}

$binPath = (Resolve-Path -LiteralPath $BackupFile).Path
$shaPath = "${binPath}.sha256"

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
    Write-Warning "未找到对应的 .sha256 文件，跳过完整性校验。"
}

Write-Host "`n[2/2] 正在将原厂镜像写入 0x0（$Port @ $Baud）..." -ForegroundColor Yellow
& $py -m esptool --chip esp32p4 --port $Port --baud $Baud --before default-reset --after hard-reset write-flash --flash-mode keep --flash-size keep 0x0 $binPath
if ($LASTEXITCODE -ne 0) {
    throw "原厂镜像还原失败。请尝试按住 Boot 键重新插拔 USB 或将波特率降至 460800 后重试。"
}

Write-Host "`n✅ 原厂固件已完整还原并重启！" -ForegroundColor Green
