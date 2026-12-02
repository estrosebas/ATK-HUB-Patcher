use crate::asar::AsarArchive;
use crate::js_lexer::patch_hardcoded_strings;
use crate::win_utils::{can_write_resources, is_valid_atk_hub_dir, kill_atk_hub_process};
use flate2::read::GzDecoder;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::Path;

static PAYLOAD_GZ: &[u8] = include_bytes!("../assets/payload.json.gz");

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct PatchPayload {
    pub version: String,
    #[serde(rename = "targetAppVersion")]
    pub target_app_version: String,
    #[serde(rename = "esLocale")]
    pub es_locale: Value,
    #[serde(rename = "hardcodedMap")]
    pub hardcoded_map: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct PatchOptions {
    pub patch_spanish: bool,
    pub remove_offers: bool,
    pub remove_baidu: bool,
    pub block_hot_update: bool,
}

impl Default for PatchOptions {
    fn default() -> Self {
        Self {
            patch_spanish: true,
            remove_offers: true,
            remove_baidu: true,
            block_hot_update: true,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct InstallInfo {
    pub valid: bool,
    pub app_version: Option<String>,
    pub asar_version: Option<u64>,
    pub has_backup: bool,
    pub is_patched: bool,
    pub needs_admin: bool,
    pub status_summary: String,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PatchReport {
    pub main_files_patched: usize,
    pub root_files_patched: usize,
    pub hardcoded_replacements: usize,
    pub offers_removed: bool,
    pub baidu_removed: bool,
    pub hot_update_blocked: bool,
}

pub fn load_payload() -> Result<PatchPayload, String> {
    let mut decoder = GzDecoder::new(PAYLOAD_GZ);
    let mut json_str = String::new();
    decoder
        .read_to_string(&mut json_str)
        .map_err(|e| format!("Error descomprimiendo payload embebido: {}", e))?;
    serde_json::from_str(&json_str)
        .map_err(|e| format!("Error parseando payload embebido: {}", e))
}

pub fn inspect_installation(atk_dir: &Path) -> InstallInfo {
    if !is_valid_atk_hub_dir(atk_dir) {
        return InstallInfo {
            valid: false,
            app_version: None,
            asar_version: None,
            has_backup: false,
            is_patched: false,
            needs_admin: false,
            status_summary: "Selecciona la carpeta donde está instalado ATK HUB.exe".into(),
        };
    }

    let res = atk_dir.join("resources");
    let bak_root = res.join("app.asar.orig.bak");
    let bak_main = res.join("main").join("app.asar.orig.bak");
    let has_backup = bak_root.is_file() && bak_main.is_file();
    let needs_admin = !can_write_resources(atk_dir);

    // Read app-env.json if available
    let mut asar_version = None;
    if let Ok(env_str) = fs::read_to_string(res.join("app-env.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&env_str) {
            asar_version = v.get("CUR_ASAR_VERSION").and_then(|x| x.as_u64());
        }
    }

    // Read package.json version from root app.asar (fast header-only seek, <2ms)
    let mut app_version = None;
    let mut is_patched = false;
    if let Ok(Some(pkg_bytes)) = AsarArchive::read_single_fast(&res.join("app.asar"), "package.json")
    {
        if let Ok(v) = serde_json::from_slice::<Value>(&pkg_bytes) {
            app_version = v
                .get("version")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
        }
    }
    if res.join(".atk_hub_patcher_patched").is_file() {
        is_patched = true;
    } else if let Ok(Some(bytes)) = AsarArchive::read_first_matching_fast(
        &res.join("main").join("app.asar"),
        "static/system-utils-",
        ".js",
    ) {
        if let Ok(s) = std::str::from_utf8(&bytes) {
            if s.contains("__atk_patcher_es_v1") {
                is_patched = true;
            }
        }
    }

    let ver_label = app_version.as_deref().unwrap_or("desconocida");
    let asar_label = asar_version
        .map(|v| format!(" (ASAR v{})", v))
        .unwrap_or_default();
    let state_label = if is_patched {
        "Parcheado en Español"
    } else {
        "Original sin parchear"
    };

    let status_summary = format!("ATK HUB v{}{} · {}", ver_label, asar_label, state_label);

    InstallInfo {
        valid: true,
        app_version,
        asar_version,
        has_backup,
        is_patched,
        needs_admin,
        status_summary,
    }
}

fn replace_once(src: &str, target: &str, replacement: &str, label: &str) -> Result<String, String> {
    if !src.contains(target) {
        return Err(format!(
            "No se encontró el patrón esperado [{}] (es posible que tu versión de ATK HUB haya cambiado este archivo)",
            label
        ));
    }
    Ok(src.replacen(target, replacement, 1))
}

/// Replace an async arrow function `async <arg>=><body containing marker>` with `replacement_fn`,
/// balancing parentheses/braces so minified variable names never matter across ATK HUB versions.
fn replace_async_arrow(src: &str, marker: &str, replacement_fn: &str) -> Option<String> {
    let m_pos = src.find(marker)?;
    // Walk back within 120 bytes to find `async `
    let look_start = m_pos.saturating_sub(120);
    let mut safe_start = look_start;
    while safe_start < m_pos && !src.is_char_boundary(safe_start) {
        safe_start += 1;
    }
    let rel_async = src[safe_start..m_pos].rfind("async ")?;
    let fn_start = safe_start + rel_async;

    // Walk forward from m_pos balancing (), {}, [] until `,` or `)` or `;` at depth 0
    let bytes = src.as_bytes();
    let mut i = fn_start;
    let mut paren = 0i32;
    let mut brace = 0i32;
    let mut bracket = 0i32;
    let mut seen_arrow = false;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'"' || c == b'\'' || c == b'`' {
            let q = c;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == q {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if !seen_arrow && i + 1 < bytes.len() && bytes[i] == b'=' && bytes[i + 1] == b'>' {
            seen_arrow = true;
            i += 2;
            continue;
        }
        match c {
            b'(' => paren += 1,
            b')' => {
                if seen_arrow && paren == 0 && brace == 0 && bracket == 0 {
                    break;
                }
                paren -= 1;
            }
            b'{' => brace += 1,
            b'}' => {
                if seen_arrow && paren == 0 && brace == 0 && bracket == 0 {
                    break;
                }
                brace -= 1;
            }
            b'[' => bracket += 1,
            b']' => bracket -= 1,
            b',' | b';' if seen_arrow && paren == 0 && brace == 0 && bracket == 0 => break,
            _ => {}
        }
        i += 1;
    }
    let fn_end = i;
    Some(format!("{}{}{}", &src[..fn_start], replacement_fn, &src[fn_end..]))
}

/// Replace `(null===(...questionnaireConfig))?(` right before `class:"survey-entry"` with `!1?(`.
fn remove_survey_discord_banner(src: &str) -> Option<String> {
    let entry_pos = src.find(r#"class:"survey-entry""#)?;
    let look_start = entry_pos.saturating_sub(260);
    let mut safe_start = look_start;
    while safe_start < entry_pos && !src.is_char_boundary(safe_start) {
        safe_start += 1;
    }
    let slice = &src[safe_start..entry_pos];
    let q_rel = slice.rfind("questionnaireConfig)?(")?;
    let q_end_abs = safe_start + q_rel + "questionnaireConfig)".len();

    // Walk backward from `q_end_abs - 1` (the closing `)`) to find matching opening `(`
    let bytes = src.as_bytes();
    let mut depth = 0i32;
    let mut open_pos = None;
    let mut i = q_end_abs;
    while i > 0 {
        i -= 1;
        match bytes[i] {
            b')' => depth += 1,
            b'(' => {
                depth -= 1;
                if depth == 0 {
                    open_pos = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let cond_start = open_pos?;
    Some(format!("{}!1{}", &src[..cond_start], &src[q_end_abs..]))
}

/// Version-agnostic Spanish i18n injection supporting both eager (v3.2.31) and lazy (v3.2.34+) bundles.
fn patch_system_utils_version_agnostic(mut su: String, es_json: &str) -> Result<String, String> {
    // 1. Inject __atkPatcherEsES right before the `var <id>={"zh-CN":"zh-CN",` declaration + add es-* entries
    let map_anchor = r#"{"zh-CN":"zh-CN","#;
    let map_pos = su
        .find(map_anchor)
        .ok_or("No se encontró el mapa de idiomas {\"zh-CN\":\"zh-CN\" en system-utils")?;
    let var_rel = su[..map_pos]
        .rfind("var ")
        .ok_or("No se encontró declaración `var` antes del mapa de idiomas")?;
    let es_entries = r#""es-ES":"es-ES",es:"es-ES","es-MX":"es-ES","es-AR":"es-ES","es-CO":"es-ES","es-CL":"es-ES","es-PE":"es-ES","es-VE":"es-ES","es-UY":"es-ES","es-EC":"es-ES","es-419":"es-ES","#;
    // First insert es_entries inside map, then prepend var __atkPatcherEsES=...; before `var `
    su.insert_str(map_pos + 1, es_entries);
    su.insert_str(var_rel, &format!("var __atkPatcherEsES={};", es_json));

    // 2. Change default fallback locale variable right after `"tr-TR",tr:"tr-TR"},<id>="zh-CN";`
    if let Some(tr_pos) = su.find(r#""tr-TR",tr:"tr-TR"},"#) {
        let mut win_end = (tr_pos + 60).min(su.len());
        while win_end < su.len() && !su.is_char_boundary(win_end) {
            win_end += 1;
        }
        if let Some(zh_rel) = su[tr_pos..win_end].find(r#"="zh-CN";"#) {
            let abs = tr_pos + zh_rel;
            su.replace_range(abs..abs + r#"="zh-CN";"#.len(), r#"="es-ES";"#);
        }
    }

    // 3. Add "Español" as first option in language dropdown
    su = replace_once(
        &su,
        r#"[{label:"简体中文",value:"zh-CN"}"#,
        r#"[{label:"Español",value:"es-ES"},{label:"简体中文",value:"zh-CN"}"#,
        "system-utils language dropdown",
    )?;

    // 4. Register es-ES module (supports both lazy `()=>` in v3.2.34+ and eager objects in v3.2.31)
    let ru_anchor = r#"{"../../packages/atk-i18n/locales/RU.json":"#;
    let ru_pos = su
        .find(ru_anchor)
        .ok_or("No se encontró el registro de módulos atk-i18n/locales/RU.json")?;
    let after_ru = &su[ru_pos + ru_anchor.len()..];
    let es_mod_entry = if after_ru.starts_with("()=>") {
        r#""../../packages/atk-i18n/locales/es-ES.json":()=>Promise.resolve({default:__atkPatcherEsES}),"#
    } else {
        r#""../../packages/atk-i18n/locales/es-ES.json":__atkPatcherEsES,"#
    };
    su.insert_str(ru_pos + 1, es_mod_entry);

    // 5. Set fallbackLocale to en-us (active locale remains es-ES via step 2 & 6),
    // so if a future ATK HUB update adds brand-new i18n keys before our dictionary
    // updates, vue-i18n gracefully falls back to English instead of raw dotted keys.
    su = su.replace(r#"fallbackLocale??"zh-CN""#, r#"fallbackLocale??"en-us""#);
    su = su.replace(r#"fallbackLocale:"zh-CN""#, r#"fallbackLocale:"en-us""#);
    su = su.replace(r#"var Qwe="zh-CN";"#, r#"var Qwe="es-ES";"#);

    // 6. One-time first-run migration to es-ES (works regardless of minified variable names)
    let ls_anchor = r#"="undefined"==typeof localStorage?"":localStorage.getItem("#;
    let ls_pos = su
        .find(ls_anchor)
        .ok_or("No se encontró getInitialLocale en system-utils")?;
    let const_rel = su[..ls_pos]
        .rfind("const ")
        .ok_or("No se encontró `const` en getInitialLocale")?;
    let init_snippet = r#"if("undefined"!=typeof localStorage&&!localStorage.getItem("__atk_patcher_es_v1")){localStorage.setItem("__atk_patcher_es_v1","1");localStorage.setItem("__locale","es-ES");return"es-ES"}"#;
    su.insert_str(const_rel, init_snippet);

    Ok(su)
}

pub fn apply_patch<F>(
    atk_dir: &Path,
    opts: &PatchOptions,
    mut on_progress: F,
) -> Result<PatchReport, String>
where
    F: FnMut(f32, String),
{
    if !opts.patch_spanish && !opts.remove_offers && !opts.remove_baidu && !opts.block_hot_update {
        return Err("Selecciona al menos una opción antes de aplicar el parche.".into());
    }

    if !is_valid_atk_hub_dir(atk_dir) {
        return Err("La carpeta seleccionada no contiene una instalación válida de ATK HUB.".into());
    }

    on_progress(0.05, "Cargando diccionario y definiciones del parche...".into());
    let payload = load_payload()?;

    on_progress(0.10, "Cerrando ATK HUB si está en ejecución...".into());
    kill_atk_hub_process();

    let res_dir = atk_dir.join("resources");
    let orig_root = res_dir.join("app.asar");
    let orig_main = res_dir.join("main").join("app.asar");
    let bak_root = res_dir.join("app.asar.orig.bak");
    let bak_main = res_dir.join("main").join("app.asar.orig.bak");

    // Create original backups once (NEVER overwrite an existing original backup!)
    on_progress(0.15, "Verificando copias de seguridad (.orig.bak)...".into());
    if !bak_root.exists() {
        fs::copy(&orig_root, &bak_root)
            .map_err(|e| format!("Error creando backup de app.asar: {}", e))?;
        on_progress(0.17, "Backup original creado: resources\\app.asar.orig.bak".into());
    }
    if !bak_main.exists() {
        fs::copy(&orig_main, &bak_main)
            .map_err(|e| format!("Error creando backup de main\\app.asar: {}", e))?;
        on_progress(0.19, "Backup original creado: resources\\main\\app.asar.orig.bak".into());
    }

    // Move away hot-update folder if present so it doesn't shadow our patched main/app.asar
    let apks_dir = res_dir.join("apks");
    if apks_dir.is_dir() {
        let apks_bak = res_dir.join("apks.orig.bak");
        if !apks_bak.exists() {
            let _ = fs::rename(&apks_dir, &apks_bak);
            on_progress(0.20, "Carpeta de hot-updates movida a apks.orig.bak".into());
        } else {
            let _ = fs::remove_dir_all(&apks_dir);
        }
    }

    // Always read from pristine backups so re-patching with different options is 100% clean!
    on_progress(0.24, "Leyendo resources\\main\\app.asar original...".into());
    let main_asar = AsarArchive::open(&bak_main)?;
    let main_files = main_asar.list_packed_files();

    // Dynamically discover key Vite chunks by content (works across v3.2.31, v3.2.34+ and future builds)
    let mut system_utils_path: Option<String> = None;
    let mut promo_chunk_paths: Vec<String> = Vec::new();
    let mut bootstrap_chunk_paths: Vec<String> = Vec::new();

    for p in &main_files {
        if !p.starts_with("static/") || !p.ends_with(".js") {
            continue;
        }
        let Some(bytes) = main_asar.read_file(p) else {
            continue;
        };
        let Ok(s) = std::str::from_utf8(bytes) else {
            continue;
        };
        if s.contains("packages/atk-i18n/locales/RU.json") {
            system_utils_path = Some(p.clone());
        }
        if s.contains("/v1/hub/home-ad/list")
            || s.contains("/v1/exploration-center/external")
            || s.contains(r#"class:"survey-entry""#)
        {
            promo_chunk_paths.push(p.clone());
        }
        if s.contains(".global.locale") && s.contains(r#".value)||"zh-CN""#) {
            bootstrap_chunk_paths.push(p.clone());
        }
    }

    let mut main_replacements: HashMap<String, Vec<u8>> = HashMap::new();
    let mut total_hardcoded_replacements: usize = 0;

    // 1. Patch hardcoded CJK UI strings across main/app.asar
    if opts.patch_spanish {
        on_progress(0.32, "Traduciendo textos internos de la interfaz (main/app.asar)...".into());
        let skip_files = [
            "page-site.min.js",
            "gif.js",
            "gif.worker.js",
            "gifToCanvas.js",
        ];
        for p in &main_files {
            if Some(p) == system_utils_path.as_ref() {
                continue;
            }
            if skip_files.contains(&p.as_str())
                || p.contains("image-utils")
                || p.starts_with("static/zh-CN-")
                || p.starts_with("static/zh-TW-")
                || p.starts_with("static/ja-jp-")
                || p.starts_with("static/ko-KR-")
            {
                continue;
            }
            let is_js = p.ends_with(".js");
            let is_json = p.ends_with(".json");
            if !is_js && !is_json {
                continue;
            }
            let Some(bytes) = main_asar.read_file(p) else {
                continue;
            };
            let Ok(text) = std::str::from_utf8(bytes) else {
                continue;
            };
            let (patched, count) = patch_hardcoded_strings(text, is_json, &payload.hardcoded_map);
            if count > 0 {
                total_hardcoded_replacements += count;
                main_replacements.insert(p.clone(), patched.into_bytes());
            }
        }
        on_progress(
            0.46,
            format!(
                "Traducidos {} literales en {} archivos de la interfaz.",
                total_hardcoded_replacements,
                main_replacements.len()
            ),
        );
    }

    // 2. Inject full 9,473-key Spanish es-ES locale into system-utils-*.js (eager or lazy!)
    if opts.patch_spanish {
        let su_path = system_utils_path.ok_or("No se encontró el módulo de idiomas (atk-i18n)")?;
        on_progress(0.52, format!("Inyectando idioma Español (9,473 claves) en {}...", su_path));
        let su_bytes = main_asar
            .read_file(&su_path)
            .ok_or("No se pudo leer system-utils")?;
        let su = std::str::from_utf8(su_bytes)
            .map_err(|_| "system-utils no es UTF-8 válido")?
            .to_string();

        let es_json = serde_json::to_string(&payload.es_locale)
            .map_err(|e| format!("Error serializando esLocale: {}", e))?;

        let patched_su = patch_system_utils_version_agnostic(su, &es_json)?;
        main_replacements.insert(su_path, patched_su.into_bytes());
    }

    // 3. Remove Black Friday / Home Ads / Exploration promos / Discord sidebar banner + locale fixes
    let mut offers_removed = false;
    for dm_path in promo_chunk_paths {
        let mut dm = if let Some(existing) = main_replacements.get(&dm_path) {
            String::from_utf8(existing.clone()).map_err(|_| "Chunk UTF-8 inválido")?
        } else {
            let b = main_asar.read_file(&dm_path).ok_or("No se pudo leer chunk promocional")?;
            std::str::from_utf8(b)
                .map_err(|_| "Chunk UTF-8 inválido")?
                .to_string()
        };

        let mut modified = false;

        if opts.remove_offers {
            on_progress(
                0.58,
                "Eliminando ofertas, Black Friday, Explorar y banner de Discord...".into(),
            );
            if let Some(next) = replace_async_arrow(
                &dm,
                "/v1/exploration-center/external",
                "async()=>({statusCode:200,data:null})",
            ) {
                dm = next;
                offers_removed = true;
                modified = true;
            }
            if let Some(next) = replace_async_arrow(
                &dm,
                "/v1/exploration-center/${",
                "async()=>({statusCode:200,data:null})",
            ) {
                dm = next;
                modified = true;
            }
            if let Some(next) = replace_async_arrow(
                &dm,
                "/v1/hub/home-ad/list",
                "async()=>({statusCode:200,data:[]})",
            ) {
                dm = next;
                offers_removed = true;
                modified = true;
            }
            if let Some(next) = replace_async_arrow(
                &dm,
                r#"/v1/exploration-center""#,
                "async()=>({statusCode:200,data:[]})",
            ) {
                dm = next;
                modified = true;
            }
            if dm.contains(r#"return"always"===localStorage.getItem("exploration")"#) {
                dm = dm.replace(
                    r#"return"always"===localStorage.getItem("exploration")"#,
                    "return!0",
                );
                modified = true;
            }
            if let Some(ad_pos) = dm.find("hub_home_ad_dismissed") {
                let mut win_end = (ad_pos + 120).min(dm.len());
                while win_end < dm.len() && !dm.is_char_boundary(win_end) {
                    win_end += 1;
                }
                if let Some(ret_rel) = dm[ad_pos..win_end].find(r#"return"1"===sessionStorage.getItem("#) {
                    let abs_start = ad_pos + ret_rel;
                    if let Some(close_rel) = dm[abs_start..win_end].find(')') {
                        dm.replace_range(abs_start..abs_start + close_rel + 1, "return!0");
                        modified = true;
                    }
                }
            }
            if let Some(next) = remove_survey_discord_banner(&dm) {
                dm = next;
                offers_removed = true;
                modified = true;
            }
        }

        if opts.patch_spanish {
            dm = dm.replace(r#".toLocaleDateString("zh-CN""#, r#".toLocaleDateString("es-ES""#);
            dm = dm.replace(r#".toLocaleString("zh-CN""#, r#".toLocaleString("es-ES""#);
            dm = dm.replace(
                r#"headers:{"Accept-Language":e}"#,
                r#"headers:{"Accept-Language":"es-ES"===e?"en-us":e}"#,
            );
            modified = true;
        }

        if modified {
            main_replacements.insert(dm_path, dm.into_bytes());
        }
    }

    // 4. Patch bootstrap-*.js default html lang & Accept-Language
    if opts.patch_spanish {
        for bs_path in bootstrap_chunk_paths {
            let mut bs = if let Some(existing) = main_replacements.get(&bs_path) {
                String::from_utf8(existing.clone()).map_err(|_| "bootstrap UTF-8 inválido")?
            } else {
                let b = main_asar.read_file(&bs_path).ok_or("No se pudo leer bootstrap")?;
                std::str::from_utf8(b)
                    .map_err(|_| "bootstrap UTF-8 inválido")?
                    .to_string()
            };
            bs = bs.replace(r#".value)||"zh-CN""#, r#".value)||"es-ES""#);
            bs = bs.replace(
                r#"headers:{"Accept-Language":e}"#,
                r#"headers:{"Accept-Language":"es-ES"===e?"en-us":e}"#,
            );
            main_replacements.insert(bs_path, bs.into_bytes());
        }
    }

    // 5. Patch index.html (lang="es" and optional Baidu tracker removal)
    let mut baidu_removed = false;
    if opts.patch_spanish || opts.remove_baidu {
        if let Some(html_bytes) = main_asar.read_file("index.html") {
            if let Ok(mut html) = std::str::from_utf8(html_bytes).map(|s| s.to_string()) {
                if opts.patch_spanish {
                    html = html.replace(r#"<html lang="en">"#, r#"<html lang="es">"#);
                }
                if opts.remove_baidu {
                    if let Some(s_idx) = html.find("<script>") {
                        if let Some(b_idx) = html[s_idx..].find("hm.baidu.com") {
                            let abs_b = s_idx + b_idx;
                            if let Some(end_rel) = html[abs_b..].find("</script>") {
                                let end_abs = abs_b + end_rel + "</script>".len();
                                html = format!(
                                    "{}<script>var _hmt = _hmt || [];</script>{}",
                                    &html[..s_idx],
                                    &html[end_abs..]
                                );
                                baidu_removed = true;
                            }
                        }
                    }
                }
                main_replacements.insert("index.html".into(), html.into_bytes());
            }
        }
    }

    // 6. Repack & self-verify main/app.asar
    let main_files_patched = main_replacements.len();
    if main_files_patched > 0 {
        on_progress(
            0.66,
            format!(
                "Reempaquetando y verificando resources\\main\\app.asar ({} archivos)...",
                main_files_patched
            ),
        );
        let stats = main_asar.repack_to(&orig_main, &main_replacements)?;
        on_progress(
            0.74,
            format!(
                "main\\app.asar verificado ({} modificados, {} intactos, {:.1} MB).",
                stats.replaced_count,
                stats.preserved_count,
                stats.total_bytes as f64 / (1024.0 * 1024.0)
            ),
        );
    }

    // 7. Patch root resources/app.asar (main process, tray, notifications, overlays, hot-update block)
    on_progress(0.78, "Leyendo resources\\app.asar original...".into());
    let root_asar = AsarArchive::open(&bak_root)?;
    let mut root_replacements: HashMap<String, Vec<u8>> = HashMap::new();
    let mut hot_update_blocked = false;

    let root_js_targets = [
        "dist-electron/main/index.js",
        "dist-electron/main/floating-toolbar-overlay-minimal/overlay.js",
        "dist/notification/assets/Home-Cw9oKySU.js",
        "dist/notification/assets/index-DmUEvfDV.js",
    ];

    if opts.patch_spanish {
        on_progress(0.82, "Traduciendo proceso principal, notificaciones y overlays...".into());
        // Scan all dist-electron/ and dist/ JS files dynamically so filename hash updates still work
        for p in root_asar.list_packed_files() {
            let in_scope = p == "dist-electron/main/index.js"
                || p == "dist-electron/main/floating-toolbar-overlay-minimal/overlay.js"
                || (p.starts_with("dist/notification/assets/") && p.ends_with(".js"))
                || root_js_targets.contains(&p.as_str());
            if !in_scope {
                continue;
            }
            let Some(bytes) = root_asar.read_file(&p) else {
                continue;
            };
            let Ok(text) = std::str::from_utf8(bytes) else {
                continue;
            };
            let (patched, count) = patch_hardcoded_strings(text, false, &payload.hardcoded_map);
            if count > 0 {
                total_hardcoded_replacements += count;
                root_replacements.insert(p, patched.into_bytes());
            }
        }

        // Patch floating-toolbar HTML overlay
        if root_asar
            .read_file("dist-electron/main/floating-toolbar-overlay-minimal/index.html")
            .is_some()
        {
            let floating_html = r#"<!DOCTYPE html>
<html lang="es">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>Selección rápida · Ventana flotante</title>
    <link rel="stylesheet" href="./overlay.css" />
  </head>
  <body>
    <div class="hdr">
      <span>Selección rápida · Ventana flotante</span><span class="badge" id="cnt">0 car.</span>
    </div>
    <div class="body">
      <pre id="x"></pre>
      <div class="row">
        <button type="button" class="btn btn-p" id="copy">Copiar todo</button>
        <button type="button" class="btn btn-s" id="hub">Ajustes de barra flotante</button>
        <button type="button" class="btn btn-g" id="close">Cerrar</button>
      </div>
      <p class="hint">Ventana cargada localmente junto a la selección o posición del cursor.</p>
    </div>
    <script src="./overlay.js"></script>
  </body>
</html>
"#;
            root_replacements.insert(
                "dist-electron/main/floating-toolbar-overlay-minimal/index.html".into(),
                floating_html.as_bytes().to_vec(),
            );
        }

        // Patch wallpaper HTML overlay
        if let Some(wp_bytes) = root_asar.read_file("dist/wallpaper/image/index.html") {
            if let Ok(wp) = std::str::from_utf8(wp_bytes) {
                let wp_es = wp
                    .replace(r#"<html lang="en">"#, r#"<html lang="es">"#)
                    .replace("<title>Wallpaper Player</title>", "<title>Reproductor de fondo</title>")
                    .replace("'视频加载失败: '", "'Error al cargar el video: '")
                    .replace("'视频播放失败:'", "'Error al reproducir el video:'")
                    .replace("'图片加载失败: '", "'Error al cargar la imagen: '")
                    .replace("'未指定媒体源'", "'No se especificó ninguna fuente multimedia'");
                root_replacements.insert("dist/wallpaper/image/index.html".into(), wp_es.into_bytes());
            }
        }
    }

    // Patch main/index.js default locale + optional hot-update block
    if opts.patch_spanish || opts.block_hot_update {
        let key = "dist-electron/main/index.js".to_string();
        let mut mj = if let Some(existing) = root_replacements.get(&key) {
            String::from_utf8(existing.clone()).map_err(|_| "main/index.js UTF-8 inválido")?
        } else {
            let b = root_asar
                .read_file(&key)
                .ok_or("No se pudo leer dist-electron/main/index.js")?;
            std::str::from_utf8(b)
                .map_err(|_| "main/index.js UTF-8 inválido")?
                .to_string()
        };

        if opts.block_hot_update {
            mj = replace_once(
                &mj,
                "async updateAsar(e){",
                "async updateAsar(e){return;",
                "main/index.js block updateAsar",
            )?;
            hot_update_blocked = true;
        }
        if opts.patch_spanish {
            mj = mj.replace(r#"<html lang="zh-CN">"#, r#"<html lang="es">"#);
            mj = mj.replace(r#"locale:"zh-CN""#, r#"locale:"es-ES""#);
            mj = mj.replace("locale||'zh-CN'", "locale||'es-ES'");
        }
        root_replacements.insert(key, mj.into_bytes());
    }

    let root_files_patched = root_replacements.len();
    if root_files_patched > 0 {
        on_progress(
            0.90,
            format!(
                "Reempaquetando y verificando resources\\app.asar ({} archivos)...",
                root_files_patched
            ),
        );
        let stats = root_asar.repack_to(&orig_root, &root_replacements)?;
        on_progress(
            0.96,
            format!(
                "app.asar verificado ({} modificados, {} intactos, {} nativos preservados).",
                stats.replaced_count, stats.preserved_count, stats.unpacked_count
            ),
        );
    }

    // Write lightweight marker file so the UI recognizes patched state instantly
    let _ = fs::write(
        res_dir.join(".atk_hub_patcher_patched"),
        format!(
            "version={}\nspanish={}\noffers_removed={}\nbaidu_removed={}\nhot_update_blocked={}\n",
            payload.version,
            opts.patch_spanish,
            offers_removed,
            baidu_removed,
            hot_update_blocked
        ),
    );

    on_progress(1.0, "¡Parche aplicado y verificado correctamente! (ATK HUB.exe intacto)".into());

    Ok(PatchReport {
        main_files_patched,
        root_files_patched,
        hardcoded_replacements: total_hardcoded_replacements,
        offers_removed,
        baidu_removed,
        hot_update_blocked,
    })
}

pub fn restore_original<F>(atk_dir: &Path, mut on_progress: F) -> Result<String, String>
where
    F: FnMut(f32, String),
{
    let res_dir = atk_dir.join("resources");
    let orig_root = res_dir.join("app.asar");
    let orig_main = res_dir.join("main").join("app.asar");
    let bak_root = res_dir.join("app.asar.orig.bak");
    let bak_main = res_dir.join("main").join("app.asar.orig.bak");

    if !bak_root.is_file() && !bak_main.is_file() {
        return Err("No se encontraron copias de seguridad (.orig.bak) en esta carpeta.".into());
    }

    on_progress(0.15, "Cerrando ATK HUB si está en ejecución...".into());
    kill_atk_hub_process();

    if bak_root.is_file() {
        on_progress(0.45, "Restaurando resources\\app.asar original...".into());
        fs::copy(&bak_root, &orig_root)
            .map_err(|e| format!("Error restaurando app.asar: {}", e))?;
    }
    if bak_main.is_file() {
        on_progress(0.75, "Restaurando resources\\main\\app.asar original...".into());
        fs::copy(&bak_main, &orig_main)
            .map_err(|e| format!("Error restaurando main\\app.asar: {}", e))?;
    }

    let apks_bak = res_dir.join("apks.orig.bak");
    let apks_dir = res_dir.join("apks");
    if apks_bak.is_dir() && !apks_dir.exists() {
        let _ = fs::rename(&apks_bak, &apks_dir);
    }

    let _ = fs::remove_file(res_dir.join(".atk_hub_patcher_patched"));
    on_progress(1.0, "ATK HUB restaurado a su estado original.".into());
    Ok("ATK HUB restaurado a su estado original correctamente.".into())
}
