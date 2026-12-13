# -*- coding: utf-8 -*-
<#
.SYNOPSIS
    智能刷写 Monolith 固件：自动识别右侧 USB 口（高速免拔线 OTA）或左侧 UART 口（esptool 全量烧录）。
.EXAMPLE
    .\flash_monolith.ps1 -Port COM4
    .\flash_monolith.ps1 -Port COM3 -FullFlash
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^COM[0-9]+$')]
    [string]$Port,
    [switch]$FullFlash,
    [switch]$Interactive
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
$dev = @(Get-PnpDevice -Class Ports -Status OK -ErrorAction Stop |
    Where-Object { $_.FriendlyName -match "\($Port\)" })
if ($dev.Count -ne 1) { throw "无法唯一识别 $Port，已停止刷写" }
$id = $dev[0].InstanceId
$isUsbOtaPort = $id -match 'VID_303A&PID_40(01|21)\b'
if ($isUsbOtaPort) {
    if ($FullFlash) { throw "监控口仅支持 OTA" }
    if (-not (Test-Path -LiteralPath $otaPy -PathType Leaf)) { throw "未找到 OTA 工具" }
} elseif ($id -match 'VID_303A&PID_1001\b') {
    if ($Interactive -and -not $FullFlash) {
        $FullFlash = (Read-Host "检测到 UART 维护口。输入 FLASH 选择全量烧录，其他输入取消") -ceq "FLASH"
    }
    if (-not $FullFlash) { throw "UART 口仅允许显式全量刷写。确认目标板后使用 -FullFlash" }
    Write-Host "目标 $Port $id 。将写入引导程序、分区表、OTA 数据和应用。" -ForegroundColor Yellow
    if ((Read-Host "确认是目标板后输入端口号 $Port 继续") -ne $Port) { throw "已取消全量刷写" }
} else { throw "无法识别的设备 $id，已停止刷写" }
if (-not (Test-Path -LiteralPath $appBin -PathType Leaf)) { throw "未找到固件镜像 $appBin" }

Invoke-WithPortLease $Port {
    if ($isUsbOtaPort) {
        Write-Host "检测到右侧 USB 监控口 ($Port)，启动免拔线高速 USB-CDC OTA..." -ForegroundColor Cyan
        & $py $otaPy -p $Port -f $appBin
        switch ($LASTEXITCODE) {
            0 { }
            6 { throw "设备重启后运行槽位不符，请核对是否已回滚" }
            7 { throw "镜像已写入，但启动尚未确认。请在 Studio 核对设备状态和运行槽位" }
            default { throw "OTA 未通过校验或传输失败，已停止。请检查上方日志" }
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
