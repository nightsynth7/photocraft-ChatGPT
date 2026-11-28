param([Parameter(Mandatory)][string]$Msi)
$ErrorActionPreference='Stop'
$result = Join-Path (Split-Path $Msi) 'runner-results.txt'
$dir = Join-Path $env:LOCALAPPDATA 'Programs/PhotoCraft-WebView2-PoC'
function Installer([string]$option) {
    $p=Start-Process msiexec.exe -ArgumentList "$option `"$Msi`" /qn /norestart" -Wait -PassThru
    if ($p.ExitCode -notin 0,3010) { throw "msiexec $option exit $($p.ExitCode)" }
}
"Windows $([Environment]::OSVersion.Version); commit $env:GITHUB_SHA" | Set-Content $result
Installer '/i'
try {
    if (!(Test-Path "$dir/PhotoCraft-WebView2.exe") -or !(Test-Path "$dir/BrowserHost.exe")) { throw 'Missing installed executable' }
    'Per-user isolated install OK' | Add-Content $result
    $failed = @()
    foreach ($mode in 'A','B','downloads') {
        $sw=[Diagnostics.Stopwatch]::StartNew()
        $p=Start-Process "$dir/BrowserHost.exe" -ArgumentList "--smoke $mode" -PassThru
        if (!$p.WaitForExit(65000)) {
            $p.Kill()
            "Controller $mode timeout" | Add-Content $result
            $failed += $mode
        } else {
            "Local WebView2 smoke $mode exit=$($p.ExitCode); total_ms=$($sw.ElapsedMilliseconds)" | Add-Content $result
            if ($p.ExitCode -ne 0) { $failed += $mode }
        }
    }
    if ($failed.Count) { throw "Controller smoke failed: $failed" }
    python "$PSScriptRoot/check-dock.py" "$dir" "$result"
    if ($LASTEXITCODE) { throw 'Installed Dock check failed' }
} finally {
    Installer '/x'
    if ((Test-Path "$dir/BrowserHost.exe") -or (Test-Path "$dir/PhotoCraft-WebView2.exe")) { throw 'Uninstall left binaries' }
    'Uninstall OK' | Add-Content $result
}
