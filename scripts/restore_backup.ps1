# ATK HUB Patcher — Restaurador 1-clic al ATK HUB original
$ErrorActionPreference = "Stop"

$resDir = "C:\Program Files\ATK HUB\resources"

if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    exit 0
}

$procs = Get-Process -Name "ATK HUB" -ErrorAction SilentlyContinue
if ($procs) {
    Write-Host "[*] Cerrando ATK HUB..." -ForegroundColor Yellow
    $procs | Stop-Process -Force
    Start-Sleep -Seconds 2
}

$origRoot = Join-Path $resDir "app.asar"
$origMain = Join-Path $resDir "main\app.asar"
$bakRoot = "$origRoot.orig.bak"
$bakMain = "$origMain.orig.bak"

if (Test-Path $bakRoot) {
    Copy-Item -Path $bakRoot -Destination $origRoot -Force
    Write-Host "[+] Restaurado: $origRoot" -ForegroundColor Green
} else {
    Write-Host "[!] No se encontró backup: $bakRoot" -ForegroundColor Yellow
}

if (Test-Path $bakMain) {
    Copy-Item -Path $bakMain -Destination $origMain -Force
    Write-Host "[+] Restaurado: $origMain" -ForegroundColor Green
} else {
    Write-Host "[!] No se encontró backup: $bakMain" -ForegroundColor Yellow
}

$apksBak = Join-Path $resDir "apks.orig.bak"
$apksDir = Join-Path $resDir "apks"
if ((Test-Path $apksBak) -and -not (Test-Path $apksDir)) {
    Rename-Item -Path $apksBak -NewName "apks"
    Write-Host "[+] Restaurada carpeta apks" -ForegroundColor Green
}

Write-Host "[OK] ATK HUB restaurado a su estado original." -ForegroundColor Green
