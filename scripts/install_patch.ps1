# ATK HUB Patcher — Instalador seguro con backup automático
# Ejecutar como Administrador (requerido para escribir en C:\Program Files\ATK HUB)

$ErrorActionPreference = "Stop"

$atkDir = "C:\Program Files\ATK HUB"
$resDir = Join-Path $atkDir "resources"
$distDir = Join-Path $PSScriptRoot "..\dist"

if (-not ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Host "[!] Se requieren permisos de Administrador para parchear '$resDir'." -ForegroundColor Yellow
    Write-Host "    Relanzando PowerShell con elevación..." -ForegroundColor Cyan
    Start-Process powershell.exe -Verb RunAs -ArgumentList "-NoProfile -ExecutionPolicy Bypass -File `"$PSCommandPath`""
    exit 0
}

Write-Host "=== ATK HUB Patcher — Instalación de Parche 100% Español + Sin Ofertas ===" -ForegroundColor Cyan

# 1. Verificar archivos construidos
$patchedRoot = Join-Path $distDir "app.asar"
$patchedMain = Join-Path $distDir "main\app.asar"
if (-not (Test-Path $patchedRoot) -or -not (Test-Path $patchedMain)) {
    throw "No se encontraron los archivos compilados en '$distDir'. Ejecuta primero: bun scripts/build_patch.mjs"
}

# 2. Cerrar ATK HUB si está en ejecución
$procs = Get-Process -Name "ATK HUB" -ErrorAction SilentlyContinue
if ($procs) {
    Write-Host "[*] Cerrando ATK HUB en ejecución..." -ForegroundColor Yellow
    $procs | Stop-Process -Force
    Start-Sleep -Seconds 2
}

# 3. Backup automático (NUNCA sobrescribe un .bak original existente)
$origRoot = Join-Path $resDir "app.asar"
$origMain = Join-Path $resDir "main\app.asar"
$bakRoot = "$origRoot.orig.bak"
$bakMain = "$origMain.orig.bak"

if (-not (Test-Path $bakRoot)) {
    Copy-Item -Path $origRoot -Destination $bakRoot -Force
    Write-Host "[+] Backup creado: $bakRoot" -ForegroundColor Green
} else {
    Write-Host "[=] Backup original ya existe: $bakRoot" -ForegroundColor DarkGray
}

if (-not (Test-Path $bakMain)) {
    Copy-Item -Path $origMain -Destination $bakMain -Force
    Write-Host "[+] Backup creado: $bakMain" -ForegroundColor Green
} else {
    Write-Host "[=] Backup original ya existe: $bakMain" -ForegroundColor DarkGray
}

# 4. Limpiar hot-updates previos en resources\apks si existieran
$apksDir = Join-Path $resDir "apks"
if (Test-Path $apksDir) {
    $apksBak = Join-Path $resDir "apks.orig.bak"
    if (-not (Test-Path $apksBak)) {
        Rename-Item -Path $apksDir -NewName "apks.orig.bak"
        Write-Host "[+] Carpeta hot-update movida a backup: $apksBak" -ForegroundColor Green
    } else {
        Remove-Item -Path $apksDir -Recurse -Force
    }
}

# 5. Aplicar archivos parcheados (NO se modifica ATK HUB.exe)
Copy-Item -Path $patchedRoot -Destination $origRoot -Force
Copy-Item -Path $patchedMain -Destination $origMain -Force

Write-Host "[OK] Parche aplicado correctamente (ATK HUB.exe intacto)." -ForegroundColor Green
Write-Host "     Puedes abrir ATK HUB ahora. Para revertir al original ejecuta: scripts\restore_backup.ps1" -ForegroundColor Cyan
