<div align="center">

<img src="docs/screenshots/hero-banner.png" alt="ATK HUB Patcher" width="680" />

### Parche 100% en Español y libre de ofertas para **ATK HUB** (v3.2.x)

Instalador portable en **un solo archivo `.exe` (~3.5 MB)** escrito en **Rust**, sin dependencias externas y **sin modificar `ATK HUB.exe`** ni ningún driver nativo.

**Español** · [English](README.en.md)

[![Descargar última versión](https://img.shields.io/badge/Descargar-Última%20versión%20(.exe)-D1345B?style=flat-square&logo=github)](https://github.com/estrosebas/ATK-HUB-Patcher/releases/latest/download/ATK-HUB-Patcher.exe)
[![Platform: Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-141519?style=flat-square&logo=windows)](https://github.com/estrosebas/ATK-HUB-Patcher/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Rust-Single%20EXE-21232B?style=flat-square&logo=rust)](patcher/Cargo.toml)
[![Target: ATK HUB 3.2.x](https://img.shields.io/badge/ATK%20HUB-v3.2.34-21232B?style=flat-square)](#qué-cambia-el-parche)
[![License: MIT](https://img.shields.io/badge/License-MIT-21232B?style=flat-square)](LICENSE)

</div>

---

## Antes y Después

### Pantalla de inicio
Textos en chino (`新版本`, aviso inferior de Bluetooth) y banners promocionales de inicio sustituidos por una interfaz limpia 100% en español.

| Antes (Original) | Después (ATK HUB Patcher) |
| :---: | :---: |
| ![Inicio original en chino](docs/screenshots/before-home.jpg) | ![Inicio parcheado 100% en español](docs/screenshots/after-home.jpg) |

### Configuración de periféricos
Menú lateral completo en español sin textos recortados (*Gestión de perfiles*, reasignación, macros, DPI, rendimiento, parámetros), etiquetas de botones del ratón traducidas y **banner morado lateral de Discord eliminado**.

| Antes (Original) | Después (ATK HUB Patcher) |
| :---: | :---: |
| ![Configuración original](docs/screenshots/before-mouse.jpg) | ![Configuración parcheada en español sin banner de Discord](docs/screenshots/after-mouse.jpg) |

---

## Qué cambia el parche

- **Español nativo completo (`es-ES`):**
  - Añade **`Español`** como primera opción en **Ajustes → Idioma** y lo fija como idioma por defecto (con `fallbackLocale: en-us` para que cualquier clave nueva de versiones futuras nunca aparezca rota ni en chino).
  - **9,473 claves** de `vue-i18n` traducidas (cobertura 100% hasta v3.2.34, incluidas las claves que faltaban hasta en inglés).
  - **2,778 textos internos** en chino fuera de `vue-i18n` traducidos en la interfaz, nombres de switches, editor de curvas, notificaciones de batería, bandeja del sistema y overlays HTML.
  - Mapea `Accept-Language: es-ES → en-us` al consultar servidores cloud de ATK para evitar que descripciones remotas regresen en chino.
- **Sin ofertas ni banners promocionales:**
  - Elimina el carrusel de anuncios en inicio (**Black Friday** / ofertas `/v1/hub/home-ad/list`), las tarjetas de **Explorar** (`/v1/exploration-center`) y sus endpoints de tracking de clics.
  - Elimina el **banner morado de Discord / encuestas** en la barra lateral de configuración.
- **Privacidad y estabilidad:**
  - Elimina la carga del script analítico externo de Baidu (`hm.baidu.com`).
  - Bloquea los hot-updates silenciosos de `app.asar` para que una actualización automática en chino no sobrescriba el parche (**las actualizaciones de firmware de tus dispositivos siguen funcionando con normalidad**).
- **100% seguro, reversible y auto-actualizable:**
  - **No modifica `ATK HUB.exe`** ni ningún `.dll` / `.node` firmado.
  - Crea copias de seguridad automáticas `.orig.bak` antes del primer parcheo y permite volver al estado original byte a byte en 1 clic.
  - **Auto-updater integrado:** al abrir el lanzador consulta `manifest.json` en GitHub Releases; si hay una versión nueva, la descarga, verifica su **SHA-256**, reemplaza el ejecutable y se reinicia automáticamente en la misma posición de pantalla.

---

## Instalación rápida (para usuarios)

1. Descarga **`ATK-HUB-Patcher.exe`** desde la [última versión en GitHub Releases](https://github.com/estrosebas/ATK-HUB-Patcher/releases/latest) (un único archivo portable, ~3.5 MB).
2. Haz doble clic para abrir el lanzador.
3. Confirma tu carpeta de instalación (la detecta automáticamente desde rutas estándar y el registro de Windows, o usa **`Carpeta de ATK HUB` → `Examinar...`**).
4. *(Opcional)* Entra en **`Opciones del parche`** si quieres activar o desactivar algún módulo.
5. Pulsa **`Aplicar parche`**. Si ATK HUB está en `C:\Program Files`, aceptas el aviso de Administrador (UAC) una vez y en ~2 segundos queda listo.
6. Pulsa **`Abrir ATK HUB`**.

> Para revertir en cualquier momento al ATK HUB original, abre el mismo `.exe` y pulsa **`Restaurar original`**.

---

## Estructura del proyecto

```text
ATK-HUB-Patcher/
├── .github/workflows/               # CI/CD automático (build + Release + manifest.json)
├── patcher/                         # Código fuente del instalador en Rust (eframe/egui)
│   ├── src/
│   │   ├── main.rs                  # Entrada GUI / CLI y persistencia de ventana
│   │   ├── ui.rs                    # Interfaz estilo launcher simétrico
│   │   ├── updater.rs               # Auto-updater nativo WinHTTP + SHA-256
│   │   ├── patcher.rs               # Motor de parcheo quirúrgico + backup/restore
│   │   ├── asar.rs                  # Lector/reempaquetador Electron ASAR con SHA-256
│   │   ├── js_lexer.rs              # Lexer JS/JSON seguro para literales CJK
│   │   └── win_utils.rs             # Registro, elevación UAC y posición de ventana
│   └── assets/                      # Payload comprimido (231 KB) + banner + icono
├── i18n/                            # Diccionarios fuente y traducción completa es-ES
├── scripts/                         # Utilidades de compilación, pruebas E2E y release
└── docs/screenshots/                # Capturas antes / después
```

---

## Compilar y verificar desde código fuente

Requisitos: **Rust** (MSVC x64) y **Bun** (para regenerar el payload o correr la suite E2E).

```powershell
# 1. (Opcional) Regenerar payload comprimido tras editar traducciones
bun scripts/assemble_i18n.mjs
bun scripts/export_patcher_payload.mjs

# 2. Compilar ejecutable release optimizado
cargo build --release --manifest-path patcher/Cargo.toml
Copy-Item patcher\target\release\ATK-HUB-Patcher.exe release\ATK-HUB-Patcher.exe -Force

# 3. Ejecutar pruebas E2E aisladas (sintaxis V8, re-parcheo idempotente y restore SHA-256)
bun scripts/test_rust_patcher.mjs
```

### Publicar una nueva versión (CI/CD automático)

El workflow [`.github/workflows/release.yml`](.github/workflows/release.yml) compila el `.exe` en `windows-latest`, incrusta la versión en el manifiesto PE, genera `manifest.json` + `SHA256SUMS.txt` y publica el Release automáticamente al subir un tag `vX.Y.Z`:

```powershell
# 1. Subir versión en Cargo.toml y regenerar payload comprimido
bun scripts/bump_release.mjs 1.2.0 "Soporte ATK HUB v3.2.35"

# 2. Hacer commit, crear tag y subir para disparar GitHub Actions
git add patcher/Cargo.toml patcher/assets/payload.json.gz i18n/
git commit -m "release: v1.2.0"
git tag -a v1.2.0 -m "Soporte ATK HUB v3.2.35"
git push origin main --tags
```

Todos los usuarios que abran una versión anterior verán automáticamente el aviso de actualización, descargarán el nuevo `.exe` verificado por SHA-256 y se reiniciarán en la nueva versión.

---

## Licencia y Aviso

Distribuido bajo la [Licencia MIT](LICENSE). Proyecto comunitario sin afiliación oficial con ATK Gear / VXE. No redistribuye binarios ni recursos con derechos de autor de ATK HUB: el instalador únicamente aplica traducciones y parches locales sobre la instalación que ya tienes en tu equipo.
