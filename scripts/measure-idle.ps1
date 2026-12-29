param(
    [int]$ShellPid = 0,
    [int]$DurationSeconds = 30,
    [string]$Ctl = "",
    [string]$OutDir = "",
    [switch]$ParkPointer
)

# Measure a running mako-shell Dock at rest. This is the method recorded in
# docs/evidence/idle-measurement.md. It does not start or stop the shell.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Ctl) { $Ctl = Join-Path $root 'target\debug\mako-ctl.exe' }
if (-not $OutDir) { $OutDir = Join-Path $root 'docs\evidence\idle' }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

if ($ShellPid -eq 0) {
    $ShellPid = (Get-Process mako-shell -ErrorAction Stop | Sort-Object StartTime -Descending | Select-Object -First 1).Id
}

$pointerOriginal = $null
if ($ParkPointer) {
    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class MeasurePointer {
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X; public int Y; }
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
}
'@
    $p = New-Object MeasurePointer+POINT
    [MeasurePointer]::GetCursorPos([ref]$p) | Out-Null
    $pointerOriginal = "$($p.X),$($p.Y)"
    [MeasurePointer]::SetCursorPos(30, 30) | Out-Null
    Start-Sleep -Milliseconds 500
}

$statusBefore = (& $Ctl status | ConvertFrom-Json).status
if ($statusBefore.pid -ne $ShellPid) {
    throw "mako-ctl reports pid $($statusBefore.pid), expected $ShellPid"
}
$processBefore = Get-Process -Id $ShellPid
$cpuBefore = $processBefore.TotalProcessorTime.TotalSeconds
$workingSetBefore = $processBefore.WorkingSet64
$privateBefore = $processBefore.PrivateMemorySize64
$started = Get-Date
$counter = Get-Counter -Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval 1 -MaxSamples $DurationSeconds
$elapsed = (Get-Date) - $started
$statusAfter = (& $Ctl status | ConvertFrom-Json).status
$processAfter = Get-Process -Id $ShellPid
$cpuAfter = $processAfter.TotalProcessorTime.TotalSeconds

$rows = foreach ($sample in $counter) {
    foreach ($cs in $sample.CounterSamples) {
        [pscustomobject]@{
            Timestamp = $sample.Timestamp.ToString('o')
            Instance = $cs.InstanceName
            Path = $cs.Path
            Value = [double]$cs.CookedValue
        }
    }
}
$csvPath = Join-Path $OutDir 'gpu-engine-samples.csv'
$ours = @($rows | Where-Object { $_.Instance -like "pid_${ShellPid}_*" })
$invariant = [System.Globalization.CultureInfo]::InvariantCulture
$ours | Select-Object Timestamp, Instance, Path,
    @{Name = 'Value'; Expression = { ([double]$_.Value).ToString('R', $invariant) } } |
    Export-Csv -Path $csvPath -NoTypeInformation -Encoding UTF8
$ourSamples = @($ours | Group-Object Timestamp | ForEach-Object {
    $values = @($_.Group | ForEach-Object { $_.Value })
    [pscustomobject]@{
        Timestamp = $_.Name
        Instances = $values.Count
        Sum = ($values | Measure-Object -Sum).Sum
        Max = ($values | Measure-Object -Maximum).Maximum
    }
})
$allSamples = @($rows | Group-Object Timestamp | ForEach-Object {
    $values = @($_.Group | ForEach-Object { $_.Value })
    [pscustomobject]@{
        Timestamp = $_.Name
        Instances = $values.Count
        Sum = ($values | Measure-Object -Sum).Sum
    }
})
$systemCsvPath = Join-Path $OutDir 'gpu-system-summary.csv'
$allSamples | Select-Object Timestamp, Instances,
    @{Name = 'Sum'; Expression = { ([double]$_.Sum).ToString('R', $invariant) } } |
    Export-Csv -Path $systemCsvPath -NoTypeInformation -Encoding UTF8
$ourSum = if ($ourSamples.Count -gt 0) { ($ourSamples | Measure-Object Sum -Sum).Sum } else { 0 }
$ourMax = if ($ourSamples.Count -gt 0) { ($ourSamples | Measure-Object Max -Maximum).Maximum } else { 0 }
$gpuSamples = @($counter).Count
$logicalCpu = [Environment]::ProcessorCount
$elapsedSeconds = [math]::Round($elapsed.TotalSeconds, 3)
$cpuSeconds = [math]::Round($cpuAfter - $cpuBefore, 4)
$cpuPercent = if ($elapsedSeconds -gt 0) {
    [math]::Round($cpuSeconds / $elapsedSeconds / $logicalCpu * 100, 4)
} else { 0 }

$os = Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber
$gpus = @(Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion)
$summary = [pscustomobject]@{
    MeasuredAt = (Get-Date).ToString('o')
    Method = 'Windows GPU Engine performance counter (per-process instances), Get-Process CPU/memory, mako-ctl present/capture counters'
    Host = [pscustomobject]@{
        OS = $os
        LogicalProcessors = $logicalCpu
        Gpus = $gpus
    }
    Dock = $statusBefore | Select-Object pid, version, tier, requested_tier, capture_detail, theme, dark, renderer, adapter, canvas, surface, dpi, capture_count, present_count, idle, wda
    Settle = 'ready was observed before measurement; pointer parked away when -ParkPointer was given; no ctl calls between the two status reads except this script'
    DurationSeconds = $elapsedSeconds
    GpuCounterSamples = $gpuSamples
    GpuCounterIntervalSeconds = 1
    GpuOurProcessSamplesObserved = @($ourSamples).Count
    GpuOurProcessInstanceRows = @($ours).Count
    GpuOurProcessAveragePercent = if ($gpuSamples -gt 0) { [math]::Round($ourSum / $gpuSamples, 4) } else { 0 }
    GpuOurProcessMaxPercent = [math]::Round($ourMax, 4)
    GpuAllEngineSumAverage = if (@($allSamples).Count -gt 0) {
        [math]::Round((($allSamples | Measure-Object Sum -Sum).Sum) / @($allSamples).Count, 4)
    } else { 0 }
    GpuNote = 'Sum over all GPU engine instances is for context only and is not a normalized overall GPU percentage.'
    CpuSeconds = $cpuSeconds
    CpuPercentOfAllLogicalProcessors = $cpuPercent
    WorkingSetBeforeBytes = $workingSetBefore
    WorkingSetAfterBytes = $processAfter.WorkingSet64
    PrivateBytesBefore = $privateBefore
    PrivateBytesAfter = $processAfter.PrivateMemorySize64
    HandlesAfter = $processAfter.HandleCount
    ThreadsAfter = $processAfter.Threads.Count
    PresentCountBefore = $statusBefore.present_count
    PresentCountAfter = $statusAfter.present_count
    PresentDelta = $statusAfter.present_count - $statusBefore.present_count
    CaptureCountBefore = $statusBefore.capture_count
    CaptureCountAfter = $statusAfter.capture_count
    CaptureDelta = $statusAfter.capture_count - $statusBefore.capture_count
    IdleAfter = $statusAfter.idle
    WdaAfter = $statusAfter.wda
    PointerParked = [bool]$ParkPointer
    PointerOriginal = $pointerOriginal
    RawGpuCsv = $csvPath
    RawSystemCsv = $systemCsvPath
}
$summaryPath = Join-Path $OutDir 'idle-summary.json'
$summary | ConvertTo-Json -Depth 8 | Set-Content -Path $summaryPath -Encoding UTF8
$summary | ConvertTo-Json -Depth 8

if ($ParkPointer -and $pointerOriginal) {
    $parts = $pointerOriginal.Split(',')
    [MeasurePointer]::SetCursorPos([int]$parts[0], [int]$parts[1]) | Out-Null
}
