[CmdletBinding()]
param(
    [string]$ExePath,
    [ValidateSet('Install','Remove','Check')][string]$Mode = 'Install',
    [ValidatePattern('^(|[A-Fa-f0-9]{64})$')][string]$ExpectedHash
)
$ErrorActionPreference = 'Stop'
$name = 'CaseSubscreenAgent'
$programs = [Environment]::GetFolderPath('ProgramFiles')
$dir = Join-Path $programs 'CaseSubscreen'
$destination = Join-Path $dir 'case-subscreen-agent.exe'
$user = [Security.Principal.WindowsIdentity]::GetCurrent()
if ($Mode -eq 'Check') {
    $task = Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue
    function Matches-User($id) {
        if (!$id) {return $false}
        try {
            if ($id -match '^S-1-') {return $id -eq $user.User.Value}
            return ([Security.Principal.NTAccount]$id).Translate([Security.Principal.SecurityIdentifier]).Value -eq $user.User.Value
        } catch {return $false}
    }
    if ($task -and $task.Settings.Enabled -and $task.Actions.Count -eq 1 -and
        $task.Actions[0].Execute -eq $destination -and $task.Principal.RunLevel -eq 'Highest' -and
        $task.Actions[0].WorkingDirectory -eq $dir -and !$task.Actions[0].Arguments -and
        (Matches-User $task.Principal.UserId) -and
        @($task.Triggers | Where-Object { $_.CimClass.CimClassName -eq 'MSFT_TaskLogonTrigger' -and $_.Enabled -and (Matches-User $_.UserId) }).Count -ge 1 -and
        $task.Settings.RestartCount -ge 3 -and (Test-Path -LiteralPath $destination -PathType Leaf)) { 'enabled' }
    return
}
if ($Mode -eq 'Install') {
    if (!$ExePath) { $ExePath = Join-Path $PSScriptRoot '..\target\release\case-subscreen-agent.exe' }
    $ExePath = (Resolve-Path -LiteralPath $ExePath).Path
    if (!$ExpectedHash) { $ExpectedHash = (Get-FileHash -LiteralPath $ExePath -Algorithm SHA256).Hash }
}
if (!(New-Object Security.Principal.WindowsPrincipal($user)).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    $source = [IO.File]::ReadAllText($PSCommandPath)
    $cmd = "& { $source } -Mode '$Mode' -ExePath '$(([string]$ExePath).Replace("'","''"))' -ExpectedHash '$ExpectedHash'"
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($cmd))
    $process = Start-Process -FilePath "$PSHOME\powershell.exe" -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList "-NoProfile -EncodedCommand $encoded"
    if ($process.ExitCode) { throw "计划任务修改失败 ($($process.ExitCode))" }
    return
}
if ($Mode -eq 'Remove') {
    if (Get-ScheduledTask -TaskName $name -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName $name -Confirm:$false
    }
    return
}
function Assert-Protected([string]$Path) {
    $item = Get-Item -LiteralPath $Path -Force
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "安装路径包含重解析点：$Path" }
    $acl = Get-Acl -LiteralPath $Path
    $trusted = @('S-1-5-18','S-1-5-32-544','S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464')
    if ($acl.GetOwner([Security.Principal.SecurityIdentifier]).Value -notin $trusted) { throw "安装路径所有者不受信任：$Path" }
    $writes = [Security.AccessControl.FileSystemRights]'WriteData,AppendData,WriteAttributes,WriteExtendedAttributes,Delete,DeleteSubdirectoriesAndFiles,ChangePermissions,TakeOwnership'
    foreach ($rule in $acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])) {
        if ($rule.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly) { continue }
        if ($rule.AccessControlType -eq 'Allow' -and ($rule.FileSystemRights -band $writes) -and $rule.IdentityReference.Value -notin $trusted) {
            throw "安装路径允许非管理员写入：$Path"
        }
    }
}
Assert-Protected $programs
if (!(Test-Path -LiteralPath $dir)) { [void][IO.Directory]::CreateDirectory($dir) }
Assert-Protected $dir
if (Test-Path -LiteralPath $destination) { Assert-Protected $destination }
if (!(Test-Path -LiteralPath $destination) -or (Get-FileHash -LiteralPath $destination).Hash -ne $ExpectedHash) {
    $temp = Join-Path $dir ([guid]::NewGuid().ToString() + '.tmp')
    try {
        [IO.File]::Copy($ExePath,$temp,$false)
        if ((Get-FileHash -LiteralPath $temp).Hash -ne $ExpectedHash) { throw '复制期间源文件发生变动' }
        Assert-Protected $temp
        if ([IO.File]::Exists($destination)) { [IO.File]::Replace($temp,$destination,"$temp.previous"); try { [IO.File]::Delete("$temp.previous") } catch [IO.IOException] { Write-Verbose "旧进程退出后可清理旧映像" } catch [UnauthorizedAccessException] { Write-Verbose "旧映像仍在使用" } }
        else { [IO.File]::Move($temp,$destination) }
    } finally { if ([IO.File]::Exists($temp)) { [IO.File]::Delete($temp) } }
}
Assert-Protected $destination
$action = New-ScheduledTaskAction -Execute $destination -WorkingDirectory $dir
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $user.Name
$principal = New-ScheduledTaskPrincipal -UserId $user.Name -LogonType Interactive -RunLevel Highest
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Days 0) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName $name -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Write-Host "已注册：$destination"
