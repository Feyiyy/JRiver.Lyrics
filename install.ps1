param(
    [switch]$NoBuild
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Host "Requesting Administrator privileges for COM & HKLM registration..."
    $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"")
    if ($NoBuild) { $argList += "-NoBuild" }
    Start-Process -FilePath "powershell.exe" -ArgumentList $argList -Verb RunAs -Wait
    exit $LASTEXITCODE
}

$buildScript = Join-Path $Root "build.ps1"
if (-not $NoBuild -and (Test-Path $buildScript)) {
    $runningJr = Get-Process -Name "Media Center *" -ErrorAction SilentlyContinue
    if ($runningJr) {
        throw "JRiver Media Center is currently running and locks dist DLLs. Please close JRiver first."
    }
    & $buildScript
}

$DistDir = Join-Path $Root "dist"
$PluginDll = Join-Path $DistDir "JRiver.Lyrics.Plugin.dll"
$CoreDll = Join-Path $DistDir "jriver_lyrics_core.dll"

Get-ChildItem -Path (Join-Path $Root "*") -Include *.ps1, *.dll -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
if (Test-Path $DistDir) {
    Get-ChildItem -Path $DistDir -Recurse -Include *.ps1, *.dll -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
}

foreach ($f in @($PluginDll, $CoreDll)) {
    if (-not (Test-Path $f)) {
        throw "Missing build artifact: $f"
    }
}

$regasm = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\RegAsm.exe"
if (-not (Test-Path $regasm)) {
    throw "Missing 64-bit RegAsm.exe at $regasm"
}

Write-Host "Registering COM assembly..."
& $regasm /codebase $PluginDll
if ($LASTEXITCODE -ne 0) {
    throw "RegAsm failed with exit code $LASTEXITCODE"
}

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
    Set-ItemProperty -Path $regPath -Name "Version" -Value "0.1.0" -Type String
    Set-ItemProperty -Path $regPath -Name "URL" -Value "https://github.com" -Type String
    Set-ItemProperty -Path $regPath -Name "Copyright" -Value "JRiver.Lyrics" -Type String
    Write-Host "Registered Interface Plugin for $($k.PSChildName)"
}

Write-Host ""
Write-Host "安装完成！请重启 JRiver，并在左侧导航栏展开「服务与插件 -> JRiver.Lyrics」激活一次即可。"
