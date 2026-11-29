param([Parameter(Mandatory)][string]$Editor, [Parameter(Mandatory)][string]$Dist, [Parameter(Mandatory)][string]$Version)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path "$PSScriptRoot/../..").Path
$stage = Join-Path $Dist 'webview2-payload'
$hostOut = Join-Path $stage 'browser-build'
New-Item -ItemType Directory -Force $stage | Out-Null
dotnet build "$PSScriptRoot/host/BrowserHost.csproj" -c Release -o $hostOut
if ($LASTEXITCODE) { throw 'Browser host build failed' }
foreach ($name in 'BrowserHost.exe','Microsoft.Web.WebView2.Core.dll','Microsoft.Web.WebView2.Wpf.dll') {
  Copy-Item -LiteralPath (Join-Path $hostOut $name) -Destination $stage
}
$hostConfig = Join-Path $hostOut 'BrowserHost.exe.config'
if (Test-Path -LiteralPath $hostConfig) { Copy-Item -LiteralPath $hostConfig -Destination $stage }
# Ship the matching x64 native loader beside the managed assemblies.
$nuget = (dotnet nuget locals global-packages --list) -replace '^global-packages:\s*',''
$project = [xml](Get-Content "$PSScriptRoot/host/BrowserHost.csproj" -Raw)
$versionSdk = ($project.Project.ItemGroup.PackageReference | Where-Object Include -eq 'Microsoft.Web.WebView2').Version
$sdk = Join-Path $nuget.Trim() "microsoft.web.webview2/$versionSdk"
Copy-Item "$sdk/build/native/x64/WebView2Loader.dll" $stage
Copy-Item "$sdk/LICENSE.txt" "$stage/WebView2-LICENSE.txt"
Copy-Item $Editor "$stage/PhotoCraft-WebView2.exe"
Copy-Item "$PSScriptRoot/START-RU.txt", "$PSScriptRoot/measure.ps1", "$root/NOTICE", "$root/ATTRIBUTION.md", "$root/LICENSE-MIT", "$root/LICENSE-APACHE" $stage
$licenses = Join-Path $stage 'notices'
New-Item -ItemType Directory -Force $licenses | Out-Null
Copy-Item "$root/NOTICE" $licenses
if ($env:CRAFT_FONTS_DIR) {
  Get-ChildItem "$env:CRAFT_FONTS_DIR/fonts/*/OFL.txt" | ForEach-Object { Copy-Item $_.FullName (Join-Path $licenses "OFL-$($_.Directory.Name).txt") }
}
Copy-Item "$PSScriptRoot/START-RU.txt" $Dist
$msi = Join-Path $Dist 'PhotoCraft-WebView2-PoC-x64.msi'
wix build "$PSScriptRoot/installer.wxs" -arch x64 -d "Stage=$stage" -d "Version=$Version" -o $msi
if ($LASTEXITCODE -or !(Test-Path $msi)) { throw 'PoC MSI build failed' }
(Get-FileHash -Algorithm SHA256 $msi).Hash + '  PhotoCraft-WebView2-PoC-x64.msi' | Set-Content (Join-Path $Dist 'SHA256.txt')
