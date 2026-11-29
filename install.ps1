param(
    [switch]$NoBuild,
    [switch]$ForceBuild,
    [switch]$ElevatedChild
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Host "Requesting Administrator privileges for COM & HKLM registration..."
    $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"", "-ElevatedChild")
    if ($NoBuild) { $argList += "-NoBuild" }
    if ($ForceBuild) { $argList += "-ForceBuild" }
    $proc = Start-Process -FilePath "powershell.exe" -ArgumentList $argList -WorkingDirectory $Root -Verb RunAs -PassThru -Wait
    if ($null -eq $proc) {
        throw "Failed to start elevated installer process."
    }
    exit $proc.ExitCode
}

try {
    $DistDir = Join-Path $Root "dist"
    $PluginDll = Join-Path $DistDir "JRiver.Lyrics.Plugin.dll"
    $CoreDll = Join-Path $DistDir "jriver_lyrics_core.dll"
    $Wv2Core = Join-Path $DistDir "Microsoft.Web.WebView2.Core.dll"
    $Wv2WinForms = Join-Path $DistDir "Microsoft.Web.WebView2.WinForms.dll"
    $Wv2Loader = Join-Path $DistDir "WebView2Loader.dll"
    $UiAppJs = Join-Path $DistDir "ui\app.js"
    $UiIndex = Join-Path $DistDir "ui\index.html"

    $distReady = (Test-Path $PluginDll) -and (Test-Path $CoreDll) -and (Test-Path $Wv2Core) -and (Test-Path $Wv2WinForms) -and (Test-Path $Wv2Loader) -and (Test-Path $UiAppJs) -and (Test-Path $UiIndex)
    $buildScript = Join-Path $Root "build.ps1"

    if ($ForceBuild -or ((-not $NoBuild) -and (-not $distReady) -and (Test-Path $buildScript))) {
        $runningJr = Get-Process -Name "Media Center *" -ErrorAction SilentlyContinue
        if ($runningJr) {
            throw "JRiver Media Center is currently running and locks dist DLLs. Please close JRiver completely first."
        }
        & $buildScript
    } elseif ($distReady -and (Test-Path $buildScript) -and (-not $NoBuild)) {
        Write-Host "Detected pre-built artifacts in dist\; skipping rebuild and updating COM registration directly."
        Write-Host "  (Run .\build.ps1 or pass -ForceBuild if you want to recompile from source.)"
    }

    Get-ChildItem -Path (Join-Path $Root "*") -Include *.ps1, *.dll -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
    if (Test-Path $DistDir) {
        Get-ChildItem -Path $DistDir -Recurse -Include *.ps1, *.dll -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
    }

    foreach ($f in @($PluginDll, $CoreDll, $Wv2Core, $Wv2WinForms, $Wv2Loader, $UiAppJs, $UiIndex)) {
        if (-not (Test-Path $f)) {
            throw "Missing required runtime artifact: $f"
        }
    }

    $regasm = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\RegAsm.exe"
    if (-not (Test-Path $regasm)) {
        throw "Missing 64-bit RegAsm.exe at $regasm"
    }

    Write-Host "Cleaning previous COM registration (if any)..."
    try {
        & $regasm /unregister $PluginDll 2>&1 | Out-Null
    } catch {
    }
    $clsidKey = "HKLM:\SOFTWARE\Classes\CLSID\{A8F3D92E-4C6B-4E12-9B47-6A1E7D8C5031}"
    if (Test-Path $clsidKey) {
        Remove-Item -Path $clsidKey -Recurse -Force -ErrorAction SilentlyContinue
    }
    $progIdKey = "HKLM:\SOFTWARE\Classes\JRiver.Lyrics.InterfacePlugin"
    if (Test-Path $progIdKey) {
        Remove-Item -Path $progIdKey -Recurse -Force -ErrorAction SilentlyContinue
    }

    Write-Host "Registering 64-bit COM assembly at: $PluginDll"
    & $regasm /codebase $PluginDll
    if ($LASTEXITCODE -ne 0) {
        throw "RegAsm /codebase failed with exit code $LASTEXITCODE"
    }

    $expectedCodeBase = ([Uri]::new($PluginDll)).AbsoluteUri
    $inprocKey = Join-Path $clsidKey "InprocServer32"
    $actualCodeBase = $null
    if (Test-Path $inprocKey) {
        $actualCodeBase = (Get-ItemProperty -Path $inprocKey -Name "CodeBase" -ErrorAction SilentlyContinue).CodeBase
    }
    if (-not $actualCodeBase -or ($actualCodeBase.TrimEnd('/') -ine $expectedCodeBase.TrimEnd('/'))) {
        throw "COM CodeBase verification failed! Expected '$expectedCodeBase', got '$actualCodeBase'"
    }
    Write-Host "Verified COM CodeBase: $actualCodeBase"

    $mcKeys = Get-ChildItem "HKLM:\SOFTWARE\J. River" -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match "^Media Center \d+$" }
    if (-not $mcKeys) {
        $wowKeys = Get-ChildItem "HKLM:\SOFTWARE\WOW6432Node\J. River" -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match "^Media Center \d+$" }
        if ($wowKeys) {
            throw "检测到系统安装的是 32 位版 JRiver Media Center，本插件仅支持 64 位 JRiver Media Center。"
        }
        throw "未在 HKLM:\SOFTWARE\J. River 下找到 64 位 JRiver Media Center 安装记录（请确认已安装 64 位版本）。"
    }

    $pluginName = "JRiver.Lyrics"
    foreach ($k in $mcKeys) {
        $regPath = Join-Path $k.PSPath "Plugins\Interface\$pluginName"
        New-Item -Path $regPath -Force | Out-Null
        Set-ItemProperty -Path $regPath -Name "IVersion" -Value 1 -Type DWord
        Set-ItemProperty -Path $regPath -Name "PluginMode" -Value 1 -Type DWord
        Set-ItemProperty -Path $regPath -Name "ProdID" -Value "JRiver.Lyrics.InterfacePlugin" -Type String
        Set-ItemProperty -Path $regPath -Name "Company" -Value "JRiver.Lyrics" -Type String
        Set-ItemProperty -Path $regPath -Name "Version" -Value "0.4.0" -Type String
        Set-ItemProperty -Path $regPath -Name "URL" -Value "https://github.com/Feyiyy/JRiver.Lyrics" -Type String
        Set-ItemProperty -Path $regPath -Name "Copyright" -Value "JRiver.Lyrics" -Type String
        Write-Host "Registered Interface Plugin for $($k.PSChildName)"
    }

    Write-Host ""
    $stillRunning = Get-Process -Name "Media Center *" -ErrorAction SilentlyContinue
    if ($stillRunning) {
        Write-Host "注意：检测到 JRiver Media Center 当前正在运行，请彻底退出 JRiver（含系统托盘）后重新打开以生效。" -ForegroundColor Yellow
    }
    Write-Host "安装完成！请重启 JRiver，并在左侧导航栏展开「服务与插件 -> JRiver.Lyrics」激活即可。"
} catch {
    Write-Host ""
    Write-Host "[ERROR] $($_.Exception.Message)" -ForegroundColor Red
    if ($ElevatedChild) {
        Write-Host ""
        Read-Host "安装失败，按回车键关闭窗口" | Out-Null
    }
    exit 1
}
