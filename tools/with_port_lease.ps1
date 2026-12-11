function Invoke-WithPortLease {
    param([ValidatePattern('^COM[0-9]+$')][string]$Port, [scriptblock]$Action)
    $mutex = [Threading.Mutex]::new($false, "Global\CaseSubscreen.Port.$($Port.ToUpperInvariant())")
    $owned = $false
    try {
        try { $owned = $mutex.WaitOne(0) } catch [Threading.AbandonedMutexException] { $owned = $true }
        if (!$owned) { throw "串口 $Port 正在被监控或维护" }
        & $Action
    } finally {
        if ($owned) { $mutex.ReleaseMutex() }
        $mutex.Dispose()
    }
}
