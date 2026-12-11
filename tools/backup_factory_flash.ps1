# -*- coding: utf-8 -*-
<#
.SYNOPSIS
    完整备份 ESP32-P4X 原厂 Flash 镜像（含自动探测 16MB/32MB 容量 + SHA256 校验）。
.DESCRIPTION
    到货验证原厂固件正常后，刷入任何自研固件前请先运行本脚本备份原厂整片 Flash。
    USB 线请连接开发板丝印为 "UART" 的 Type-C 口。
.EXAMPLE
    .\backup_factory_flash.ps1 -Port COM5
    .\backup_factory_flash.ps1 -Port COM5 -Baud 921600
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Port,
    [int]$Baud = 921600,
    [string]$OutDir = ''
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

if (-not $OutDir) {
    $OutDir = Join-Path $PSScriptRoot '..\backups'
}
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

Write-Host "==========================================================" -ForegroundColor Cyan
Write-Host "  ESP32-P4X 原厂 Flash 完整备份工具（esptool v5.x）" -ForegroundColor Cyan
Write-Host "  串口: $Port  波特率: $Baud" -ForegroundColor Cyan
Write-Host "==========================================================" -ForegroundColor Cyan

# 1. 读取芯片与 Flash 信息，自动识别真实容量（16MB 或 32MB）
Write-Host "`n[1/3] 正在检测芯片与 Flash 容量..." -ForegroundColor Yellow
$infoText = (& $py -m esptool --chip esp32p4 --port $Port --baud 460800 flash-id 2>&1) | Out-String
if ($LASTEXITCODE -ne 0) {
    Write-Host $infoText
    throw "连接 ESP32-P4 失败。请确认：1) 插的是丝印 UART 口；2) 没有其他串口监视器占用 $Port；3) 如仍失败，按住 Boot 键重新插拔 USB 后再试。"
}
Write-Host $infoText

if ($infoText -notmatch 'Detected flash size:\s*(\d+)\s*MB') { throw '无法确认目标 Flash 容量' }
$sizeMB = [int]$Matches[1]
if ($infoText -notmatch '(?im)\bMAC:\s*([0-9a-f]{2}(?::[0-9a-f]{2}){5})') { throw '无法确认设备 MAC' }
$sizeHex = "0x{0:X}" -f ($sizeMB * 1024 * 1024)
$stamp = Get-Date -Format "yyyyMMdd_HHmmss_fff"
$binPath = Join-Path $OutDir "factory_esp32p4_${sizeMB}MB_${stamp}.bin"
$shaPath = "${binPath}.sha256"
$metaPath = "${binPath}.txt"

Write-Host "[2/3] 检测到 Flash 容量: ${sizeMB} MB (${sizeHex})" -ForegroundColor Green
Write-Host "      开始全量备份到: $binPath" -ForegroundColor Green
Write-Host "      （16MB 约需 3~4 分钟，期间请勿拔线或断电）`n" -ForegroundColor DarkGray

& $py -m esptool --chip esp32p4 --port $Port --baud $Baud read-flash 0x0 $sizeHex "$binPath.partial"
if ($LASTEXITCODE -ne 0) {
    throw "read-flash 失败，请降低波特率（例如 -Baud 460800）后重试。"
}

# 3. 校验文件大小与生成 SHA256
Write-Host "`n[3/3] 正在校验文件完整性与计算 SHA256..." -ForegroundColor Yellow
$expectedBytes = [int64]$sizeMB * 1024 * 1024
$actualBytes = (Get-Item -LiteralPath "$binPath.partial").Length
if ($actualBytes -ne $expectedBytes) {
    throw "备份文件大小不匹配：期望 $expectedBytes 字节，实际 $actualBytes 字节！"
}

$hash = (Get-FileHash -LiteralPath "$binPath.partial" -Algorithm SHA256).Hash
"$hash  $(Split-Path -Leaf $binPath)" | Set-Content -Encoding ASCII -LiteralPath $shaPath

@(
    "BackupTime: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss')"
    "Port: $Port"
    "FlashSizeMB: $sizeMB"
    "FlashSizeHex: $sizeHex"
    "SHA256: $hash"
    "--- esptool flash-id ---"
    $infoText
) | Set-Content -Encoding UTF8 -LiteralPath $metaPath

Move-Item -LiteralPath "$binPath.partial" -Destination $binPath -ErrorAction Stop

Write-Host "`n✅ 原厂 Flash 完整备份成功！" -ForegroundColor Green
Write-Host "   镜像文件 : $binPath"
Write-Host "   校验文件 : $shaPath"
Write-Host "   SHA256   : $hash"
Write-Host "   如需还原 : .\restore_factory_flash.ps1 -Port $Port -BackupFile `"$binPath`"" -ForegroundColor Cyan

}
