param(
    [switch]$DebugBuild,
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
$CoreDir = Join-Path $Root "core"
$UiDir = Join-Path $Root "ui"
$VendorDir = Join-Path $Root "vendor\webview2"
$PluginCs = Join-Path $Root "plugin\LyricsInterfacePlugin.cs"
$DistDir = Join-Path $Root "dist"
$DistUiDir = Join-Path $DistDir "ui"

New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
New-Item -ItemType Directory -Force -Path $DistUiDir | Out-Null

# [1/4] Ensure Microsoft.Web.WebView2 SDK DLLs (no Visual Studio needed)
Write-Host "[1/4] Preparing Microsoft.Web.WebView2 SDK binaries..."
$wv2Core = Join-Path $VendorDir "Microsoft.Web.WebView2.Core.dll"
$wv2WinForms = Join-Path $VendorDir "Microsoft.Web.WebView2.WinForms.dll"
$wv2Loader = Join-Path $VendorDir "WebView2Loader.dll"

if (-not ((Test-Path $wv2Core) -and (Test-Path $wv2WinForms) -and (Test-Path $wv2Loader))) {
    New-Item -ItemType Directory -Force -Path $VendorDir | Out-Null
    $nupkgZip = Join-Path $VendorDir "webview2.zip"
    $extractDir = Join-Path $VendorDir "_extract"
    if (Test-Path $extractDir) { Remove-Item -Recurse -Force $extractDir }

    $wv2Version = "1.0.2903.40"
    $url = "https://www.nuget.org/api/v2/package/Microsoft.Web.WebView2/$wv2Version"
    Write-Host "  Downloading Microsoft.Web.WebView2 $wv2Version from NuGet..."
    Invoke-WebRequest -Uri $url -OutFile $nupkgZip -UseBasicParsing
    Expand-Archive -Path $nupkgZip -DestinationPath $extractDir -Force

    $coreCand = @(
        (Join-Path $extractDir "lib\net462\Microsoft.Web.WebView2.Core.dll"),
        (Join-Path $extractDir "lib\net45\Microsoft.Web.WebView2.Core.dll")
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1

    $wfCand = @(
        (Join-Path $extractDir "lib\net462\Microsoft.Web.WebView2.WinForms.dll"),
        (Join-Path $extractDir "lib\net45\Microsoft.Web.WebView2.WinForms.dll")
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1

    $loaderCand = @(
        (Join-Path $extractDir "runtimes\win-x64\native\WebView2Loader.dll"),
        (Join-Path $extractDir "build\native\x64\WebView2Loader.dll")
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1

    if (-not ($coreCand -and $wfCand -and $loaderCand)) {
        throw "Could not extract required WebView2 DLLs from NuGet package."
    }
    Copy-Item -Force $coreCand $wv2Core
    Copy-Item -Force $wfCand $wv2WinForms
    Copy-Item -Force $loaderCand $wv2Loader
    Remove-Item -Recurse -Force $extractDir
    Remove-Item -Force $nupkgZip
}

Copy-Item -Force $wv2Core (Join-Path $DistDir "Microsoft.Web.WebView2.Core.dll")
Copy-Item -Force $wv2WinForms (Join-Path $DistDir "Microsoft.Web.WebView2.WinForms.dll")
Copy-Item -Force $wv2Loader (Join-Path $DistDir "WebView2Loader.dll")

$staleInterop = Join-Path $DistDir "Interop.MediaCenter.dll"
if (Test-Path $staleInterop) {
    Remove-Item -Force $staleInterop -ErrorAction SilentlyContinue
}

# [2/4] Build immersive lyrics web UI (esbuild)
Write-Host "[2/4] Building immersive lyrics web UI..."
Push-Location $UiDir
try {
    if (-not (Test-Path (Join-Path $UiDir "node_modules"))) {
        & npm.cmd install --legacy-peer-deps --no-audit --no-fund
        if ($LASTEXITCODE -ne 0) { throw "npm install failed with exit code $LASTEXITCODE" }
    }
    & npm.cmd run build
    if ($LASTEXITCODE -ne 0) { throw "UI esbuild failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}
Copy-Item -Force (Join-Path $UiDir "index.html") (Join-Path $DistUiDir "index.html")
Copy-Item -Force (Join-Path $UiDir "src\styles.css") (Join-Path $DistUiDir "styles.css")
if (-not (Test-Path (Join-Path $DistUiDir "app.css"))) {
    Set-Content -Path (Join-Path $DistUiDir "app.css") -Value "" -Encoding UTF8
}

# [3/4] Test & build Rust native core
Write-Host "[3/4] Building Rust native DirectComposition & lyric core..."
Push-Location $CoreDir
try {
    if (-not $SkipTests) {
        & cargo test --manifest-path (Join-Path $CoreDir "Cargo.toml")
        if ($LASTEXITCODE -ne 0) { throw "Cargo test failed with exit code $LASTEXITCODE" }
    }

    $cargoArgs = @("build", "--manifest-path", (Join-Path $CoreDir "Cargo.toml"))
    if (-not $DebugBuild) {
        $cargoArgs += "--release"
    }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

$profileDir = if ($DebugBuild) { "debug" } else { "release" }
$coreDll = Join-Path $CoreDir "target\x86_64-pc-windows-gnullvm\$profileDir\jriver_lyrics_core.dll"
if (-not (Test-Path $coreDll)) {
    $coreDll = Join-Path $CoreDir "target\$profileDir\jriver_lyrics_core.dll"
}
if (-not (Test-Path $coreDll)) {
    throw "Cannot locate compiled jriver_lyrics_core.dll"
}
Copy-Item -Force $coreDll (Join-Path $DistDir "jriver_lyrics_core.dll")

# [4/4] Compile zero-TLB late-bound C# WebView2 ActiveX host plugin
Write-Host "[4/4] Compiling C# WebView2 ActiveX host plugin (pure IDispatch)..."
$csc = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
if (-not (Test-Path $csc)) {
    throw "Cannot find 64-bit csc.exe at $csc"
}

$pluginDll = Join-Path $DistDir "JRiver.Lyrics.Plugin.dll"
$cscArgs = @(
    "/nologo",
    "/platform:x64",
    "/target:library",
    "/optimize+",
    "/out:$pluginDll",
    "/reference:$wv2Core",
    "/reference:$wv2WinForms",
    "/reference:System.dll",
    "/reference:System.Core.dll",
    "/reference:System.Drawing.dll",
    "/reference:System.Windows.Forms.dll",
    "/reference:System.Xml.dll",
    "/reference:System.Web.Extensions.dll",
    $PluginCs
)
& $csc @cscArgs
if ($LASTEXITCODE -ne 0) {
    throw "csc.exe failed with exit code $LASTEXITCODE"
}

Write-Host ""
Write-Host "Build succeeded! All artifacts ready in: $DistDir"