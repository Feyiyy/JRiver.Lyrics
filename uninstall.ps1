param(
    [switch]$ElevatedChild
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Host "Requesting Administrator privileges for COM & HKLM unregistration..."
    $proc = Start-Process -FilePath "powershell.exe" -ArgumentList @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"", "-ElevatedChild") -WorkingDirectory $Root -Verb RunAs -PassThru -Wait
    if ($null -eq $proc) {
        throw "Failed to start elevated uninstaller process."
    }
    exit $proc.ExitCode
}

try {
    $PluginDll = Join-Path $Root "dist\JRiver.Lyrics.Plugin.dll"
    $regasm = "C:\Windows\Microsoft.NET\Framework64\v4.0.30319\RegAsm.exe"
    if ((Test-Path $PluginDll) -and (Test-Path $regasm)) {
        try { & $regasm /unregister $PluginDll } catch { }
    }
    $clsidKey = "HKLM:\SOFTWARE\Classes\CLSID\{A8F3D92E-4C6B-4E12-9B47-6A1E7D8C5031}"
    if (Test-Path $clsidKey) {
        Remove-Item -Path $clsidKey -Recurse -Force -ErrorAction SilentlyContinue
    }
    $progIdKey = "HKLM:\SOFTWARE\Classes\JRiver.Lyrics.InterfacePlugin"
    if (Test-Path $progIdKey) {
        Remove-Item -Path $progIdKey -Recurse -Force -ErrorAction SilentlyContinue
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
} catch {
    Write-Host ""
    Write-Host "[ERROR] $($_.Exception.Message)" -ForegroundColor Red
    if ($ElevatedChild) {
        Read-Host "卸载失败，按回车键关闭窗口" | Out-Null
    }
    exit 1
}
