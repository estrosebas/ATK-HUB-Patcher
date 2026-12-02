use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_SZ,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, MessageBoxW, MB_ICONERROR, MB_OK, SM_CXSCREEN, SM_CYSCREEN, SW_SHOWNORMAL,
};

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct WindowPos {
    pub x: f32,
    pub y: f32,
}

fn window_pos_file() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("ATK-HUB-Patcher").join("window_pos.json"))
}

pub fn load_saved_window_pos() -> Option<WindowPos> {
    let path = window_pos_file()?;
    let content = fs::read_to_string(path).ok()?;
    let pos: WindowPos = serde_json::from_str(&content).ok()?;
    if pos.x.is_finite()
        && pos.y.is_finite()
        && (-4000.0..=8000.0).contains(&pos.x)
        && (-2000.0..=4000.0).contains(&pos.y)
    {
        Some(pos)
    } else {
        None
    }
}

pub fn save_window_pos(x: f32, y: f32) {
    if !x.is_finite() || !y.is_finite() {
        return;
    }
    if let Some(path) = window_pos_file() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(&WindowPos { x, y }) {
            let _ = fs::write(path, json);
        }
    }
}

/// Compute a centered fallback position on the primary screen (in logical pixels).
pub fn centered_window_pos(win_w: f32, win_h: f32) -> WindowPos {
    let (sw, sh) = unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN) as f32,
            GetSystemMetrics(SM_CYSCREEN) as f32,
        )
    };
    let x = ((sw - win_w) * 0.5).max(20.0);
    let y = ((sh - win_h) * 0.5).max(20.0);
    WindowPos { x, y }
}

pub fn show_error_dialog(title: &str, message: &str) {
    let t = to_wide(OsStr::new(title));
    let m = to_wide(OsStr::new(message));
    unsafe {
        MessageBoxW(std::ptr::null_mut(), m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn to_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret_len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// Test whether we currently have write permission inside `<atk_dir>\resources`.
pub fn can_write_resources(atk_dir: &Path) -> bool {
    let res = atk_dir.join("resources");
    if !res.is_dir() {
        return false;
    }
    let probe = res.join(".atk_patcher_write_test.tmp");
    match fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Relaunch this executable with UAC elevation (`runas`), forwarding command-line arguments.
pub fn relaunch_elevated(args: &[String]) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("No se pudo obtener la ruta del ejecutable: {}", e))?;
    let params = args
        .iter()
        .map(|a| {
            if a.contains(' ') || a.contains('"') {
                format!("\"{}\"", a.replace('"', "\\\""))
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");

    let verb = to_wide(OsStr::new("runas"));
    let file = to_wide(exe.as_os_str());
    let param_w = to_wide(OsStr::new(&params));

    let ret = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            if params.is_empty() {
                std::ptr::null()
            } else {
                param_w.as_ptr()
            },
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };

    if (ret as isize) <= 32 {
        return Err(
            "Permisos de administrador cancelados o denegados por el usuario (UAC).".into(),
        );
    }
    Ok(())
}

pub fn kill_atk_hub_process() {
    let _ = Command::new("taskkill")
        .args(["/F", "/IM", "ATK HUB.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    std::thread::sleep(std::time::Duration::from_millis(800));
}

pub fn launch_atk_hub(atk_dir: &Path) -> Result<(), String> {
    let exe = atk_dir.join("ATK HUB.exe");
    if !exe.exists() {
        return Err(format!("No se encontró '{}'", exe.display()));
    }
    Command::new(&exe)
        .current_dir(atk_dir)
        .spawn()
        .map_err(|e| format!("No se pudo iniciar ATK HUB: {}", e))?;
    Ok(())
}

pub fn is_valid_atk_hub_dir(dir: &Path) -> bool {
    dir.join("ATK HUB.exe").is_file()
        && dir.join("resources").join("app.asar").is_file()
        && dir.join("resources").join("main").join("app.asar").is_file()
}

/// Auto-detect ATK HUB installation directory from standard locations and Windows Uninstall registry.
pub fn auto_detect_atk_hub() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = vec![
        PathBuf::from(r"C:\Program Files\ATK HUB"),
        PathBuf::from(r"C:\Program Files (x86)\ATK HUB"),
        PathBuf::from(r"D:\Program Files\ATK HUB"),
        PathBuf::from(r"D:\ATK HUB"),
        PathBuf::from(r"E:\ATK HUB"),
    ];

    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        candidates.push(PathBuf::from(&local_app).join("Programs").join("ATK HUB"));
        candidates.push(PathBuf::from(&local_app).join("ATK HUB"));
    }

    for c in &candidates {
        if is_valid_atk_hub_dir(c) {
            return Some(c.clone());
        }
    }

    // Fallback: search Windows Uninstall Registry keys
    let roots = [
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, KEY_READ),
    ];
    for (root, access) in roots {
        if let Some(found) = search_uninstall_registry(root, access) {
            if is_valid_atk_hub_dir(&found) {
                return Some(found);
            }
        }
    }
    None
}

fn search_uninstall_registry(root: HKEY, access: u32) -> Option<PathBuf> {
    let subkey = to_wide(OsStr::new(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ));
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(root, subkey.as_ptr(), 0, access, &mut hkey) != 0 {
            return None;
        }
        let mut idx = 0u32;
        let mut name_buf = [0u16; 256];
        loop {
            let mut name_len = name_buf.len() as u32;
            let status = RegEnumKeyExW(
                hkey,
                idx,
                name_buf.as_mut_ptr(),
                &mut name_len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if status != 0 {
                break;
            }
            idx += 1;

            let mut child: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(hkey, name_buf.as_ptr(), 0, access, &mut child) == 0 {
                let display_name = read_reg_sz(child, "DisplayName").unwrap_or_default();
                if display_name.to_ascii_uppercase().contains("ATK HUB") {
                    if let Some(loc) = read_reg_sz(child, "InstallLocation") {
                        let p = PathBuf::from(loc.trim_matches('"').trim());
                        RegCloseKey(child);
                        RegCloseKey(hkey);
                        return Some(p);
                    }
                    if let Some(icon) = read_reg_sz(child, "DisplayIcon") {
                        let clean = icon.split(',').next().unwrap_or("").trim_matches('"').trim();
                        if let Some(parent) = Path::new(clean).parent() {
                            let p = parent.to_path_buf();
                            RegCloseKey(child);
                            RegCloseKey(hkey);
                            return Some(p);
                        }
                    }
                }
                RegCloseKey(child);
            }
        }
        RegCloseKey(hkey);
    }
    None
}

unsafe fn read_reg_sz(hkey: HKEY, value_name: &str) -> Option<String> {
    let val_w = to_wide(OsStr::new(value_name));
    let mut reg_type: u32 = 0;
    let mut byte_len: u32 = 0;
    if unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            std::ptr::null_mut(),
            &mut byte_len,
        )
    } != 0
        || reg_type != REG_SZ
        || byte_len < 2
    {
        return None;
    }
    let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
    if unsafe {
        RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        )
    } != 0
    {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}
