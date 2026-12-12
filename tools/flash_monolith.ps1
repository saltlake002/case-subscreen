# -*- coding: utf-8 -*-
<#
.SYNOPSIS
    智能刷写 Monolith 固件：自动识别右侧 USB 口（高速免拔线 OTA）或左侧 UART 口（esptool 全量烧录）。
.EXAMPLE
    .\flash_monolith.ps1 -Port COM4
    .\flash_monolith.ps1 -Port COM3
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Port
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'with_port_lease.ps1')

$projectRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$buildDir = Join-Path $projectRoot 'firmware\build'
$appBin = Join-Path $buildDir 'case_subscreen_monitor.bin'
$otaPy = Join-Path $PSScriptRoot 'ota_usb_flash.py'

$py = 'D:\Tool\Espressif\tools\python_env\idf6.1_py3.12_env\Scripts\python.exe'
if (-not (Test-Path -LiteralPath $py)) {
    $cmdPy = Get-Command python -ErrorAction SilentlyContinue
    if ($cmdPy) { $py = $cmdPy.Source } else { throw "未找到 Python / esptool 环境" }
}

# 通过 PnP InstanceId 判断端口是右侧 USB (TinyUSB PID_4001) 还是左侧 UART (USB-Serial-JTAG PID_1001)
$isUsbOtaPort = $false
try {
    $dev = Get-PnpDevice -Class Ports -Status OK -ErrorAction SilentlyContinue |
        Where-Object { $_.FriendlyName -match "\($Port\)" } |
        Select-Object -First 1
    if ($dev -and $dev.InstanceId -match 'VID_303A&PID_40(01|21)') {
        $isUsbOtaPort = $true
    }
} catch {}

Invoke-WithPortLease $Port {
    if ($isUsbOtaPort -and (Test-Path -LiteralPath $otaPy) -and (Test-Path -LiteralPath $appBin)) {
        Write-Host "检测到右侧 USB 监控口 ($Port)，启动免拔线高速 USB-CDC OTA..." -ForegroundColor Cyan
        & $py $otaPy -p $Port -f $appBin
        if ($LASTEXITCODE -ne 0) {
            throw "USB OTA 升级失败（若首次升级到 v3.0 双 OTA 分区，请先用左侧 UART 口执行一次全量烧录）"
        }
    } else {
        $flashArgs = Join-Path $buildDir 'flash_args'
        if (-not (Test-Path -LiteralPath $flashArgs)) {
            throw "未找到 flash_args：$flashArgs"
        }
        Write-Host "检测到 UART 烧录口 ($Port)，执行 esptool 全量烧录（含双 OTA 分区表）..." -ForegroundColor Cyan
        Push-Location $buildDir
        try {
            & $py -m esptool --chip esp32p4 -p $Port -b 460800 --before default-reset --after hard-reset write-flash '@flash_args'
            if ($LASTEXITCODE -ne 0) {
                throw "esptool 刷写失败"
            }
        } finally {
            Pop-Location
        }
        Write-Host "`n✅ 全量烧录完成！之后插在右侧 USB 口即可免拔线 2 秒高速 OTA。" -ForegroundColor Green
    }
}
