<div align="center">

<img src="docs/screenshots/hero-banner.png" alt="ATK HUB Patcher" width="680" />

### 100% Spanish Localization & Ad-Free Patcher for **ATK HUB** (v3.2.x)

Portable **single-file `.exe` (~3.7 MB)** written in **Rust** — zero external dependencies, **never modifies `ATK HUB.exe`** or any signed native driver.

[Español](README.md) · **English**

[![Download Latest](https://img.shields.io/badge/Download-Latest%20Release%20(.exe)-D1345B?style=flat-square&logo=github)](https://github.com/estrosebas/ATK-HUB-Patcher/releases/latest/download/ATK-HUB-Patcher.exe)
[![Platform: Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-141519?style=flat-square&logo=windows)](https://github.com/estrosebas/ATK-HUB-Patcher/releases/latest)
[![Built with Rust](https://img.shields.io/badge/Rust-Single%20EXE-21232B?style=flat-square&logo=rust)](patcher/Cargo.toml)
[![License: MIT](https://img.shields.io/badge/License-MIT-21232B?style=flat-square)](LICENSE)

</div>

---

## Overview

**ATK HUB Patcher** surgically patches your local `resources/app.asar` and `resources/main/app.asar` archives (creating automatic `.orig.bak` backups first) to deliver a clean, ad-free Spanish experience:

- **Full Native Spanish (`es-ES`):**
  - Registers **`Español`** as the first language option and default locale (with `fallbackLocale: en-us` so unseen keys from future ATK HUB versions never fall back to Chinese or raw keys).
  - **9,473 `vue-i18n` keys** + **2,778 hardcoded internal Chinese UI literals** translated (switch names, curve editor, battery notifications, system tray, overlays).
  - Maps `Accept-Language: es-ES → en-us` for ATK cloud APIs so remote descriptions stay readable.
- **No Ads or Promo Clutter:**
  - Removes the Home promotional carousel (**Black Friday** / `/v1/hub/home-ad/list`), **Explore** promo cards (`/v1/exploration-center`), and the purple **Discord / survey sidebar banner**.
- **Privacy & Stability:**
  - Strips the external Baidu analytics script (`hm.baidu.com`).
  - Blocks silent Chinese ASAR hot-updates while keeping **device firmware updates working normally**.
- **Safe, Reversible & Self-Updating:**
  - Never touches `ATK HUB.exe` or signed `.dll`/`.node` binaries.
  - 1-click byte-for-byte **Restore Original** from `.orig.bak`.
  - Built-in **WinHTTP + SHA-256 auto-updater** powered by GitHub Releases (`manifest.json`).

---

## Before & After

| Before (Stock ATK HUB) | After (ATK HUB Patcher) |
| :---: | :---: |
| ![Stock home screen](docs/screenshots/before-home.jpg) | ![Patched Spanish home screen](docs/screenshots/after-home.jpg) |
| ![Stock peripheral settings](docs/screenshots/before-mouse.jpg) | ![Patched settings without Discord banner](docs/screenshots/after-mouse.jpg) |

---

## Quick Start

1. Download **`ATK-HUB-Patcher.exe`** from [GitHub Releases](https://github.com/estrosebas/ATK-HUB-Patcher/releases/latest).
2. Double-click to launch (it auto-detects your ATK HUB folder automatically, or pick it manually).
3. Click **`Aplicar parche`** (accept the Windows UAC prompt once if ATK HUB is in `C:\Program Files`).
4. Click **`Abrir ATK HUB`**. To revert at any time, open the patcher and click **`Restaurar original`**.

---

## Build From Source

Requires **Rust** (MSVC x64) and **Bun**:

```powershell
bun scripts/export_patcher_payload.mjs
cargo build --release --manifest-path patcher/Cargo.toml
```

---

## License & Disclaimer

Licensed under the [MIT License](LICENSE). Community project with no official affiliation with ATK Gear / VXE — no proprietary ATK HUB binaries or assets are redistributed.
