# Read-only, 64-bit Windows. CPU counters in 100 ns units, memory in bytes.
[CmdletBinding()]
param(
    [ValidateRange(5,3600)][int]$Seconds = 120,
    [ValidateRange(1,60)][int]$Step = 5,
    [string]$OutputPath = (Join-Path $env:TEMP ("monolith-" + (Get-Date -Format yyyyMMdd-HHmmss) + ".csv"))
)
$ErrorActionPreference = 'Stop'
if (-not ('MonolithWindows' -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class MonolithWindows {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindow(string cls,string name);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr w);
    [DllImport("user32.dll")] static extern bool IsIconic(IntPtr w);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr w,out uint pid);
    public static bool Visible(string cls, uint parent) {
        IntPtr w=FindWindow("CaseSubscreen"+cls,null);
        uint pid;
        return w!=IntPtr.Zero && GetWindowThreadProcessId(w,out pid)!=0 && pid==parent && IsWindowVisible(w) && !IsIconic(w);
    }
}
"@
}
$processes = @(Get-CimInstance Win32_Process -Filter "Name='case-subscreen-agent.exe'")
$child = @($processes | Where-Object { $_.ParentProcessId -in $processes.ProcessId })
if ($processes.Count -ne 2 -or $child.Count -ne 1) { throw 'Expected exactly one Agent with one worker.' }
$parentId = $child[0].ParentProcessId
$workerId = $child[0].ProcessId
$filter = "IDProcess=$parentId OR IDProcess=$workerId"
$prior = @{}
$clock = [Diagnostics.Stopwatch]::new()
$started = @{}
$rows = for ($tick = 0; ; $tick = [Math]::Min($Seconds,$tick+$Step)) {
    $delay = $tick*1000 - $clock.ElapsedMilliseconds
    if ($delay -gt 0) { Start-Sleep -Milliseconds $delay }
    $ps = @(Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter $filter)
    # CIM provider startup may take seconds. Start the interval at the first snapshot.
    if ($tick -eq 0) { $clock.Start() }
    $ts = @(Get-CimInstance Win32_PerfRawData_PerfProc_Thread -Filter $filter)
    if ($ps.Count -ne 2) { throw 'Agent or worker changed during observation.' }
    foreach ($p in $ps) {
        $id = $p.IDProcess
        if ($tick -eq 0) { $started[$id] = $p.ElapsedTime }
        if ($started[$id] -ne $p.ElapsedTime) { throw "PID $id was reused." }
        $current = @{}
        $delta = 0L
        $threads = @($ts | Where-Object IDProcess -eq $id)
        if (!$threads.Count) { throw "Missing thread counters for $id" }
        foreach ($thread in $threads) {
            $key = "$($thread.IDThread)-$($thread.ElapsedTime)"
            $value = [long]$thread.ContextSwitchesPersec
            $current[$key] = $value
            if ($prior[$id] -and $prior[$id].ContainsKey($key)) {
                $delta += [Math]::Max(0L,($value - $prior[$id][$key]))
            }
        }
        [pscustomobject]@{
            Time = (Get-Date -Format o)
            Role = if ($id -eq $parentId) { 'agent' } else { 'worker' }
            PID = $id
            Timestamp = $p.Timestamp_Sys100NS
            ThreadTimestamp = $threads[0].Timestamp_Sys100NS
            CpuTime = $p.PercentProcessorTime
            WorkingSet = $p.WorkingSet
            PrivateWS = $p.WorkingSetPrivate
            PrivateBytes = $p.PrivateBytes
            Handles = $p.HandleCount
            Threads = $p.ThreadCount
            SwitchDelta = $delta
            ChangedThreads = if ($prior[$id]) { @($prior[$id].Keys | Where-Object { !$current.ContainsKey($_) }).Count } else { 0 }
            Pixel = [MonolithWindows]::Visible("TaskbarPixel",$parentId)
            Widget = [MonolithWindows]::Visible("MonolithWidget",$parentId)
            Studio = [MonolithWindows]::Visible("MonolithStudio",$parentId)
        }
        $prior[$id] = $current
    }
    if ($tick -eq $Seconds) {break}
}
$rows | Export-Csv -LiteralPath $OutputPath -NoTypeInformation -Encoding UTF8 -NoClobber
Write-Host $OutputPath
foreach ($role in 'agent','worker') {
    $r = @($rows | Where-Object Role -eq $role)
    $span = [long]$r[-1].Timestamp - [long]$r[0].Timestamp
    $threadSpan = [long]$r[-1].ThreadTimestamp - [long]$r[0].ThreadTimestamp
    if ($span -le 0 -or $threadSpan -le 0 -or $r[-1].CpuTime -lt $r[0].CpuTime) { throw 'Invalid counter interval.' }
    [pscustomobject]@{
        Role = $role
        Seconds = $span/1e7
        CpuMs = ($r[-1].CpuTime-$r[0].CpuTime)/1e4
        CpuPercent = ($r[-1].CpuTime-$r[0].CpuTime)*100.0/$span/[Environment]::ProcessorCount
        SwitchesPerSec = ($r.SwitchDelta | Measure-Object -Sum).Sum*1e7/$threadSpan
        DroppedThreads = ($r.ChangedThreads | Measure-Object -Sum).Sum
        AvgWorkingSetMiB = ($r.WorkingSet | Measure-Object -Average).Average/1MB
        AvgPrivateWSMiB = ($r.PrivateWS | Measure-Object -Average).Average/1MB
        AvgPrivateMiB = ($r.PrivateBytes | Measure-Object -Average).Average/1MB
    }
}
