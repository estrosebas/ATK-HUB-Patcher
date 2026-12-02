use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Command;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};
use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO: &str = env!("ATK_PATCHER_REPO");

pub fn default_manifest_url() -> String {
    if let Ok(custom) = std::env::var("ATK_MANIFEST_URL") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    format!(
        "https://github.com/{}/releases/latest/download/manifest.json",
        GITHUB_REPO
    )
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ReleaseManifest {
    pub version: String,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub target_atk_version: Option<String>,
    #[serde(default)]
    pub exe_name: Option<String>,
    pub download_url: String,
    pub sha256: String,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default)]
    pub notes: Option<String>,
}

pub fn parse_semver(ver: &str) -> Option<(u64, u64, u64)> {
    let clean = ver
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()?;
    let mut parts = clean.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(current: &str, remote: &str) -> bool {
    match (parse_semver(current), parse_semver(remote)) {
        (Some(c), Some(r)) => r > c,
        _ => false,
    }
}

struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_url(url: &str) -> Result<ParsedUrl, String> {
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("URL no soportada: {}", url));
    };

    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };

    if authority.is_empty() {
        return Err(format!("Host vacío en URL: {}", url));
    }

    let default_port = if https { 443 } else { 80 };
    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        match p.parse::<u16>() {
            Ok(port_num) => (h.to_string(), port_num),
            Err(_) => (authority.to_string(), default_port),
        }
    } else {
        (authority.to_string(), default_port)
    };

    Ok(ParsedUrl {
        https,
        host,
        port,
        path_and_query,
    })
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

struct WinHttpHandle(*mut core::ffi::c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn http_get_stream<W, F>(
    url: &str,
    connect_timeout_ms: i32,
    receive_timeout_ms: i32,
    expected_total_hint: Option<u64>,
    writer: &mut W,
    mut on_progress: F,
) -> Result<u64, String>
where
    W: Write,
    F: FnMut(u64, Option<u64>),
{
    let parsed = parse_url(url)?;
    let ua = to_wide(&format!("ATK-HUB-Patcher/{}", CURRENT_VERSION));
    let host_w = to_wide(&parsed.host);
    let method_w = to_wide("GET");
    let path_w = to_wide(&parsed.path_and_query);
    let headers_w = to_wide("Cache-Control: no-cache\r\nAccept: */*\r\n");

    unsafe {
        let h_session = WinHttpOpen(
            ua.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            std::ptr::null(),
            std::ptr::null(),
            0,
        );
        if h_session.is_null() {
            return Err(format!("WinHttpOpen falló (código {})", GetLastError()));
        }
        let _session = WinHttpHandle(h_session);

        WinHttpSetTimeouts(
            h_session,
            connect_timeout_ms,
            connect_timeout_ms,
            10_000,
            receive_timeout_ms,
        );

        let redirect_policy: u32 = WINHTTP_OPTION_REDIRECT_POLICY_ALWAYS;
        WinHttpSetOption(
            h_session,
            WINHTTP_OPTION_REDIRECT_POLICY,
            &redirect_policy as *const u32 as *const core::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );

        let h_connect = WinHttpConnect(h_session, host_w.as_ptr(), parsed.port, 0);
        if h_connect.is_null() {
            return Err(format!("WinHttpConnect falló (código {})", GetLastError()));
        }
        let _connect = WinHttpHandle(h_connect);

        let flags = if parsed.https { WINHTTP_FLAG_SECURE } else { 0 };
        let h_request = WinHttpOpenRequest(
            h_connect,
            method_w.as_ptr(),
            path_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null(),
            flags,
        );
        if h_request.is_null() {
            return Err(format!("WinHttpOpenRequest falló (código {})", GetLastError()));
        }
        let _request = WinHttpHandle(h_request);

        let sent = WinHttpSendRequest(
            h_request,
            headers_w.as_ptr(),
            (headers_w.len() - 1) as u32,
            std::ptr::null(),
            0,
            0,
            0,
        );
        if sent == 0 {
            return Err(format!("Error de red al conectar (código {})", GetLastError()));
        }

        if WinHttpReceiveResponse(h_request, std::ptr::null_mut()) == 0 {
            return Err(format!("Sin respuesta del servidor (código {})", GetLastError()));
        }

        let mut status_code: u32 = 0;
        let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            h_request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status_code as *mut u32 as *mut core::ffi::c_void,
            &mut status_size,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(format!("No se pudo leer código HTTP (código {})", GetLastError()));
        }

        if status_code != 200 {
            return Err(format!("HTTP {}", status_code));
        }

        // Read optional Content-Length header
        let mut len_buf = [0u16; 32];
        let mut len_bytes = (len_buf.len() * 2) as u32;
        let total_size = if WinHttpQueryHeaders(
            h_request,
            WINHTTP_QUERY_CONTENT_LENGTH,
            std::ptr::null(),
            len_buf.as_mut_ptr() as *mut core::ffi::c_void,
            &mut len_bytes,
            std::ptr::null_mut(),
        ) != 0
        {
            let chars = (len_bytes as usize) / 2;
            let s = String::from_utf16_lossy(&len_buf[..chars]);
            s.trim().parse::<u64>().ok().or(expected_total_hint)
        } else {
            expected_total_hint
        };

        let mut buf = vec![0u8; 64 * 1024];
        let mut downloaded: u64 = 0;
        loop {
            let mut bytes_read: u32 = 0;
            let ok = WinHttpReadData(
                h_request,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                buf.len() as u32,
                &mut bytes_read,
            );
            if ok == 0 {
                return Err(format!("Error descargando datos (código {})", GetLastError()));
            }
            if bytes_read == 0 {
                break;
            }
            writer
                .write_all(&buf[..bytes_read as usize])
                .map_err(|e| format!("Error escribiendo archivo temporal: {}", e))?;
            downloaded += bytes_read as u64;
            on_progress(downloaded, total_size);
        }

        writer
            .flush()
            .map_err(|e| format!("Error finalizando escritura: {}", e))?;
        Ok(downloaded)
    }
}

/// Check GitHub Releases manifest for a newer version.
/// Returns `Ok(Some(manifest))` if a newer version is available, `Ok(None)` if already up to date.
pub fn check_for_update(manifest_url: &str) -> Result<Option<ReleaseManifest>, String> {
    let mut bytes = Vec::new();
    http_get_stream(manifest_url, 4_500, 8_000, None, &mut bytes, |_, _| {})?;
    let manifest: ReleaseManifest = serde_json::from_slice(&bytes)
        .map_err(|e| format!("manifest.json inválido: {}", e))?;
    if is_newer_version(CURRENT_VERSION, &manifest.version) {
        Ok(Some(manifest))
    } else {
        Ok(None)
    }
}

fn sibling_with_suffix(exe_path: &PathBuf, suffix: &str) -> PathBuf {
    let mut os = exe_path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// Download the new executable, verify SHA-256 + PE header, atomically swap the running `.exe`
/// on Windows (`exe -> exe.old`, `exe.new -> exe`), and spawn the updated executable.
pub fn download_and_apply_update<F>(
    manifest: &ReleaseManifest,
    window_pos: Option<(f32, f32)>,
    initial_dir: Option<&str>,
    relaunch_extra_args: &[&str],
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(f32, String),
{
    let current_exe = std::env::current_exe()
        .map_err(|e| format!("No se pudo resolver la ruta actual del ejecutable: {}", e))?;
    let new_path = sibling_with_suffix(&current_exe, ".new");
    let old_path = sibling_with_suffix(&current_exe, ".old");

    let _ = fs::remove_file(&new_path);
    let _ = fs::remove_file(&old_path);

    on_progress(0.05, "Descargando nueva versión, espera por favor...".into());

    // 1. Download into <exe>.new while computing SHA-256 on the fly
    let file = File::create(&new_path).map_err(|e| {
        format!(
            "No se puede escribir en la carpeta del ejecutable ({}). Muévelo a una carpeta con permisos de escritura.",
            e
        )
    })?;

    struct HashingWriter {
        file: File,
        hasher: Sha256,
    }
    impl Write for HashingWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let n = self.file.write(buf)?;
            self.hasher.update(&buf[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.file.flush()
        }
    }

    let mut hw = HashingWriter {
        file: file.try_clone().map_err(|e| format!("Error clonando handle: {}", e))?,
        hasher: Sha256::new(),
    };
    drop(file);

    let dl_res = http_get_stream(
        &manifest.download_url,
        8_000,
        60_000,
        manifest.size_bytes,
        &mut hw,
        |done, total| {
            let mb_done = done as f64 / (1024.0 * 1024.0);
            if let Some(tot) = total.filter(|&t| t > 0) {
                let frac = (done as f32 / tot as f32).clamp(0.0, 1.0);
                let mb_tot = tot as f64 / (1024.0 * 1024.0);
                let pct = 0.05 + frac * 0.80;
                on_progress(
                    pct,
                    format!(
                        "Descargando v{} ({:.1} / {:.1} MB)...",
                        manifest.version, mb_done, mb_tot
                    ),
                );
            } else {
                on_progress(
                    0.45,
                    format!("Descargando v{} ({:.1} MB)...", manifest.version, mb_done),
                );
            }
        },
    );

    if let Err(e) = dl_res {
        drop(hw);
        let _ = fs::remove_file(&new_path);
        return Err(format!("Error al descargar la actualización: {}", e));
    }

    let downloaded_bytes = dl_res.unwrap();
    let actual_sha = hex::encode(hw.hasher.finalize());
    drop(hw.file);

    // 2. Verify size, PE magic ('MZ'), and SHA-256
    on_progress(0.88, "Verificando integridad SHA-256...".into());

    if downloaded_bytes < 64 * 1024 {
        let _ = fs::remove_file(&new_path);
        return Err("El archivo descargado es demasiado pequeño o está incompleto.".into());
    }

    let mut magic = [0u8; 2];
    let magic_ok = File::open(&new_path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && magic == *b"MZ";
    if !magic_ok {
        let _ = fs::remove_file(&new_path);
        return Err("El archivo descargado no es un ejecutable válido de Windows.".into());
    }

    let expected_sha = manifest.sha256.trim().to_ascii_lowercase();
    if !expected_sha.is_empty() && actual_sha != expected_sha {
        let _ = fs::remove_file(&new_path);
        return Err(format!(
            "Verificación SHA-256 fallida (esperado {}…, recibido {}…).",
            &expected_sha[..expected_sha.len().min(12)],
            &actual_sha[..actual_sha.len().min(12)]
        ));
    }

    // 3. Swap executables: running exe -> .old, .new -> exe
    on_progress(0.95, "Reemplazando ejecutable y reiniciando...".into());

    if let Err(e) = fs::rename(&current_exe, &old_path) {
        let _ = fs::remove_file(&new_path);
        return Err(format!("No se pudo mover el ejecutable actual: {}", e));
    }

    if let Err(e) = fs::rename(&new_path, &current_exe) {
        // Rollback immediately so user never loses their exe
        let _ = fs::rename(&old_path, &current_exe);
        let _ = fs::remove_file(&new_path);
        return Err(format!("No se pudo instalar la nueva versión: {}", e));
    }

    // 4. Relaunch the new executable at the exact same coordinates
    let mut cmd = Command::new(&current_exe);
    cmd.arg("--cleanup-old")
        .arg("--updated-from-pid")
        .arg(std::process::id().to_string())
        .arg("--no-update-check");

    if let Some((x, y)) = window_pos {
        cmd.arg("--pos-x")
            .arg(format!("{}", x.round() as i32))
            .arg("--pos-y")
            .arg(format!("{}", y.round() as i32));
    }
    if let Some(dir) = initial_dir.filter(|s| !s.trim().is_empty()) {
        cmd.arg("--dir").arg(dir.trim());
    }
    for extra in relaunch_extra_args {
        cmd.arg(extra);
    }

    if let Err(e) = cmd.spawn() {
        // The new binary IS installed on disk; report clearly so user can re-open it
        return Err(format!(
            "Actualizado correctamente, pero no se pudo relanzar automáticamente ({}). Ábrelo de nuevo manualmente.",
            e
        ));
    }

    on_progress(1.0, format!("¡Actualizado a v{}! Reiniciando...", manifest.version));
    Ok(())
}

/// Remove `<current_exe>.old` left behind by a previous self-update.
/// If `wait_pid` is given, wait briefly for the previous process to terminate first.
pub fn cleanup_previous_exe(wait_pid: Option<u32>) {
    if let Some(pid) = wait_pid {
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if !h.is_null() {
                WaitForSingleObject(h, 4_000);
                CloseHandle(h);
            }
        }
    }

    if let Ok(current_exe) = std::env::current_exe() {
        let old_path = sibling_with_suffix(&current_exe, ".old");
        if old_path.exists() {
            for _ in 0..8 {
                if fs::remove_file(&old_path).is_ok() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering() {
        assert!(is_newer_version("1.0.0", "1.0.1"));
        assert!(is_newer_version("1.0.9", "1.1.0"));
        assert!(is_newer_version("v1.1.0", "v2.0.0"));
        assert!(!is_newer_version("1.1.0", "1.1.0"));
        assert!(!is_newer_version("1.2.0", "1.1.9"));
        assert!(is_newer_version("1.1.0", "1.1.1-beta.1"));
    }

    #[test]
    fn url_parsing() {
        let u = parse_url("https://github.com/estrosebas/ATK-HUB-Patcher/releases/latest/download/manifest.json").unwrap();
        assert!(u.https);
        assert_eq!(u.host, "github.com");
        assert_eq!(u.port, 443);
        assert_eq!(u.path_and_query, "/estrosebas/ATK-HUB-Patcher/releases/latest/download/manifest.json");

        let local = parse_url("http://127.0.0.1:8787/manifest.json").unwrap();
        assert!(!local.https);
        assert_eq!(local.host, "127.0.0.1");
        assert_eq!(local.port, 8787);
        assert_eq!(local.path_and_query, "/manifest.json");
    }
}
