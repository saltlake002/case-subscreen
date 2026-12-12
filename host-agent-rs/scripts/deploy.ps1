<#
.SYNOPSIS
    一键测试、编译 Release、安全部署到 Program Files 并无缝热重启 CaseSubscreen Agent。
.EXAMPLE
    .\host-agent-rs\scripts\deploy.ps1
    .\host-agent-rs\scripts\deploy.ps1 -SkipTests
    .\host-agent-rs\scripts\deploy.ps1 -EnsureAutostart -OpenStudio
#>
[CmdletBinding()]
param(
    [switch]$SkipTests,
    [switch]$NoRestart,
    [switch]$EnsureAutostart,
    [switch]$OpenStudio
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$OutputEncoding = [System.Text.Encoding]::UTF8

$crateDir = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$releaseExe = Join-Path $crateDir 'target\release\case-subscreen-agent.exe'
$installScript = Join-Path $PSScriptRoot 'install_autostart.ps1'
$installedExe = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'CaseSubscreen\case-subscreen-agent.exe'

# 若当前有实例直接从 target\release 运行，先优雅关闭以释放链接器文件锁；
# 正常从 Program Files 运行的常驻实例不受影响，无需提前手动退出。
$lockingDev = Get-Process -Name 'case-subscreen-agent' -ErrorAction SilentlyContinue | Where-Object {
    try { $_.Path -and ([IO.Path]::GetFullPath($_.Path) -ieq [IO.Path]::GetFullPath($releaseExe)) } catch { $false }
}
if ($lockingDev) {
    Write-Host '[0/3] 检测到开发目录实例正在运行，先优雅关闭以解除文件占用...' -ForegroundColor Yellow
    if (-not ('CaseSubscreenDeployWin32V2' -as [type])) {
        Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public static class CaseSubscreenDeployWin32V2 { [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr p, IntPtr a, string c, IntPtr t); [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l); }'
    }
    $h = [IntPtr]::Zero
    do {
        $h = [CaseSubscreenDeployWin32V2]::FindWindowExW([IntPtr]::Zero, $h, 'CaseSubscreenTrayWnd', [IntPtr]::Zero)
        if ($h -ne [IntPtr]::Zero) { [void][CaseSubscreenDeployWin32V2]::PostMessageW($h, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero) }
    } while ($h -ne [IntPtr]::Zero)
    $deadline = (Get-Date).AddSeconds(6)
    while ((Get-Date) -lt $deadline -and (Get-Process -Id $lockingDev.Id -ErrorAction SilentlyContinue)) {
        Start-Sleep -Milliseconds 100
    }
}

Push-Location $crateDir
try {
    if (-not $SkipTests) {
        Write-Host '[1/3] 运行 Release 回归测试...' -ForegroundColor Cyan
        & cargo test --release --locked --offline
        if ($LASTEXITCODE -ne 0) { throw 'Release 测试未通过，已终止部署。' }
    } else {
        Write-Host '[1/3] 已按参数跳过测试' -ForegroundColor DarkGray
    }

    Write-Host '[2/3] 编译 Release 产物...' -ForegroundColor Cyan
    & cargo build --release --locked --offline
    if ($LASTEXITCODE -ne 0) { throw 'Release 编译失败。' }
} finally {
    Pop-Location
}

if (-not (Test-Path -LiteralPath $releaseExe)) {
    throw "未找到编译产物：$releaseExe"
}

$newHash = (Get-FileHash -LiteralPath $releaseExe -Algorithm SHA256).Hash
$oldHash = if (Test-Path -LiteralPath $installedExe) {
    (Get-FileHash -LiteralPath $installedExe -Algorithm SHA256).Hash
} else {
    $null
}

$mode = if ($EnsureAutostart -or -not $oldHash) { 'Install' } else { 'Update' }
$sizeKiB = [math]::Round((Get-Item -LiteralPath $releaseExe).Length / 1KB, 1)

Write-Host "[3/3] 原子部署到 $installedExe ($sizeKiB KiB, SHA256 $($newHash.Substring(0, 8)))..." -ForegroundColor Cyan
if ($oldHash -and $oldHash -eq $newHash) {
    Write-Host '      安装目录哈希已与最新构建一致。' -ForegroundColor DarkGray
} elseif ($oldHash) {
    Write-Host "      版本变更：$($oldHash.Substring(0, 8)) -> $($newHash.Substring(0, 8))" -ForegroundColor Green
}

$readyPidFile = $null
$params = @{
    Mode         = $mode
    ExePath      = $releaseExe
    ExpectedHash = $newHash
}
if (-not $NoRestart) {
    $readyPidFile = Join-Path ([IO.Path]::GetTempPath()) ("casesubscreen-deploy-" + [guid]::NewGuid().ToString('N') + '.pid')
    $params['Restart'] = $true
    $params['ReadyPidFile'] = $readyPidFile
}
if ($OpenStudio) { $params['OpenStudio'] = $true }

try {
    & $installScript @params

    $deployedHash = (Get-FileHash -LiteralPath $installedExe -Algorithm SHA256).Hash
    if ($deployedHash -ne $newHash) {
        throw "部署后校验失败：期望 $newHash，实际 $deployedHash"
    }

    $verifiedPid = $null
    if (-not $NoRestart) {
        if (-not $readyPidFile -or -not (Test-Path -LiteralPath $readyPidFile)) {
            throw '提权安装脚本未返回已就绪的新实例 PID。'
        }
        $pidText = (Get-Content -LiteralPath $readyPidFile -Raw).Trim()
        if (-not ($pidText -match '^\d+$')) {
            throw "无效的就绪 PID 返回值：$pidText"
        }
        $verifiedPid = [int]$pidText
        if (-not (Get-Process -Id $verifiedPid -ErrorAction SilentlyContinue)) {
            throw "新实例（PID $verifiedPid）在部署确认阶段已退出。"
        }
    }

    Write-Host "`n✅ 部署完成：$installedExe" -ForegroundColor Green
    Write-Host "   SHA-256 : $deployedHash"
    if ($verifiedPid) {
        Write-Host "   已接管  : PID $verifiedPid (托盘窗口已验证就绪)" -ForegroundColor Cyan
    }
} finally {
    if ($readyPidFile -and (Test-Path -LiteralPath $readyPidFile)) {
        Remove-Item -LiteralPath $readyPidFile -Force -ErrorAction SilentlyContinue
    }
}
