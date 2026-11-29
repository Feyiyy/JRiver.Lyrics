$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Host "Requesting Administrator privileges for COM & HKLM unregistration..."
    Start-Process -FilePath "powershell.exe" -ArgumentList @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"") -Verb RunAs -Wait
    exit $LASTEXITCODE
}

$PluginDll = Join-Path $Root "dist\JRiver.Lyrics.Plugin.dll"
$regasm = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\RegAsm.exe"
if ((Test-Path $PluginDll) -and (Test-Path $regasm)) {
    & $regasm /unregister $PluginDll
}

$mcKeys = Get-ChildItem "HKLM:\SOFTWARE\J. River" -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -match "^Media Center \d+$" }
foreach ($k in $mcKeys) {
    $regPath = Join-Path $k.PSPath "Plugins\Interface\JRiver.Lyrics"
    if (Test-Path $regPath) {
        Remove-Item -Path $regPath -Recurse -Force
        Write-Host "Removed Interface Plugin from $($k.PSChildName)"
    }
}

Write-Host "Uninstall complete."
