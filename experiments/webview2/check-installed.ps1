param([Parameter(Mandatory)][string]$Msi, [ValidateSet('Package','Dock')][string]$Mode)
$ErrorActionPreference = 'Stop'
$Msi = (Get-Item -LiteralPath $Msi).FullName
$result = Join-Path (Split-Path $Msi) 'runner-results.txt'
$dir = Join-Path $env:LOCALAPPDATA 'Programs/PhotoCraft-WebView2-PoC'

function Installer([string]$option) {
    $p = Start-Process msiexec.exe -ArgumentList "$option `"$Msi`" /qn /norestart" -PassThru
    if (!$p.WaitForExit(120000)) { $p.Kill(); throw "msiexec $option timed out" }
    if ($p.ExitCode -notin 0,3010) { throw "msiexec $option exit $($p.ExitCode)" }
}

if ($Mode -eq 'Package') {
    "Windows $([Environment]::OSVersion.Version) | commit $env:GITHUB_SHA" | Set-Content $result
    Installer '/i'
    try {
        if (!(Test-Path "$dir/PhotoCraft-WebView2.exe") -or !(Test-Path "$dir/BrowserHost.exe")) { throw 'Missing installed executable' }
        'Per-user isolated install OK' | Add-Content $result
        & "$PSScriptRoot/check-controllers.ps1" -HostPath "$dir/BrowserHost.exe" -Result $result
    } catch {
        Installer '/x'
        throw
    }
} else {
    try {
        python "$PSScriptRoot/check-dock.py" "$dir" "$result"
        if ($LASTEXITCODE) { throw 'Installed Dock check failed' }
    } finally {
        Installer '/x'
        if ((Test-Path "$dir/BrowserHost.exe") -or (Test-Path "$dir/PhotoCraft-WebView2.exe")) { throw 'Uninstall left binaries' }
        'Uninstall OK' | Add-Content $result
    }
}
