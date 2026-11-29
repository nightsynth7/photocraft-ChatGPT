param([Parameter(Mandatory)][string]$HostPath, [Parameter(Mandatory)][string]$Result)
$ErrorActionPreference = 'Stop'
$failed = @()
foreach ($mode in 'A','B','downloads') {
    $trace = Join-Path ([IO.Path]::GetTempPath()) 'photocraft-controller-test.txt'
    Remove-Item -LiteralPath $trace -ErrorAction SilentlyContinue
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process $HostPath -ArgumentList "--smoke $mode" -PassThru
    if (!$p.WaitForExit(65000)) {
        $p.Kill()
        $status = 'timeout'
    } else {
        $status = "exit=$($p.ExitCode)"
    }
    $events = if (Test-Path $trace) { (Get-Content $trace) -join ', ' } else { 'no milestones' }
    $line = "WebView2 $mode $status total_ms=$($timer.ElapsedMilliseconds) [$events]"
    Add-Content -LiteralPath $Result -Value $line
    Write-Output $line
    if ($status -ne 'exit=0') {
        if ($mode -eq 'B') {
            Write-Output "::warning title=Composition controller unavailable::$line"
        } else {
            $failed += $mode
        }
    }
}
if ($failed.Count) { throw "Required WebView2 checks failed: $failed" }
