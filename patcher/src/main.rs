#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod asar;
mod js_lexer;
mod patcher;
mod ui;
mod updater;
mod win_utils;

use eframe::egui::{IconData, Pos2, Vec2, ViewportBuilder};
use patcher::{apply_patch, inspect_installation, restore_original, PatchOptions};
use std::path::PathBuf;
use ui::{AutoAction, LaunchConfig, PatcherApp};

static ICON_64_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

struct ParsedCli {
    cfg: LaunchConfig,
    cli_mode: Option<String>,
    explicit_pos: Option<(f32, f32)>,
    updated_from_pid: Option<u32>,
}

fn parse_args() -> ParsedCli {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut initial_dir: Option<PathBuf> = None;
    let mut opts = PatchOptions::default();
    let mut auto_action: Option<AutoAction> = None;
    let mut cli_mode: Option<String> = None;
    let mut pos_x: Option<f32> = None;
    let mut pos_y: Option<f32> = None;
    let mut manifest_url: Option<String> = None;
    let mut skip_update_check = false;
    let mut updated_from_pid: Option<u32> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" => {
                if let Some(v) = args.get(i + 1) {
                    initial_dir = Some(PathBuf::from(v));
                    i += 1;
                }
            }
            "--auto" => {
                if let Some(v) = args.get(i + 1) {
                    match v.as_str() {
                        "apply" => auto_action = Some(AutoAction::Apply),
                        "restore" => auto_action = Some(AutoAction::Restore),
                        _ => {}
                    }
                    i += 1;
                }
            }
            "--pos-x" => {
                if let Some(v) = args.get(i + 1) {
                    pos_x = v.parse::<f32>().ok();
                    i += 1;
                }
            }
            "--pos-y" => {
                if let Some(v) = args.get(i + 1) {
                    pos_y = v.parse::<f32>().ok();
                    i += 1;
                }
            }
            "--manifest-url" => {
                if let Some(v) = args.get(i + 1) {
                    manifest_url = Some(v.clone());
                    i += 1;
                }
            }
            "--updated-from-pid" => {
                if let Some(v) = args.get(i + 1) {
                    updated_from_pid = v.parse::<u32>().ok();
                    i += 1;
                }
            }
            "--cleanup-old" => {}
            "--no-update-check" => skip_update_check = true,
            "--cli-apply" => cli_mode = Some("apply".into()),
            "--cli-restore" => cli_mode = Some("restore".into()),
            "--cli-inspect" => cli_mode = Some("inspect".into()),
            "--cli-version" => cli_mode = Some("version".into()),
            "--cli-check-update" => cli_mode = Some("check-update".into()),
            "--cli-self-update" => cli_mode = Some("self-update".into()),
            "--no-spanish" => opts.patch_spanish = false,
            "--keep-offers" => opts.remove_offers = false,
            "--keep-baidu" => opts.remove_baidu = false,
            "--allow-hot-update" => opts.block_hot_update = false,
            _ => {}
        }
        i += 1;
    }

    let explicit_pos = match (pos_x, pos_y) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    };

    ParsedCli {
        cfg: LaunchConfig {
            initial_dir,
            options: opts,
            auto_action,
            manifest_url: manifest_url.unwrap_or_else(updater::default_manifest_url),
            skip_update_check,
        },
        cli_mode,
        explicit_pos,
        updated_from_pid,
    }
}

fn main() {
    let parsed = parse_args();

    // Always clean up any leftover `<exe>.old` from a previous self-update
    updater::cleanup_previous_exe(parsed.updated_from_pid);

    let cfg = parsed.cfg;

    // Headless CLI mode for automated testing & scripting
    if let Some(mode) = parsed.cli_mode {
        let dir = cfg
            .initial_dir
            .clone()
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\ATK HUB"));
        let exit_code = match mode.as_str() {
            "version" => {
                let text = format!(
                    "version={}\nrepo={}\nmanifest_url={}\n",
                    updater::CURRENT_VERSION,
                    updater::GITHUB_REPO,
                    cfg.manifest_url
                );
                let _ = std::fs::write(dir.join("cli_result.txt"), text);
                0
            }
            "check-update" => match updater::check_for_update(&cfg.manifest_url) {
                Ok(Some(m)) => {
                    let _ = std::fs::write(
                        dir.join("cli_result.txt"),
                        format!("UPDATE_AVAILABLE: {} -> {}\n{:#?}\n", updater::CURRENT_VERSION, m.version, m),
                    );
                    0
                }
                Ok(None) => {
                    let _ = std::fs::write(
                        dir.join("cli_result.txt"),
                        format!("UP_TO_DATE: {}\n", updater::CURRENT_VERSION),
                    );
                    10
                }
                Err(e) => {
                    let _ = std::fs::write(dir.join("cli_result.txt"), format!("ERROR: {}\n", e));
                    1
                }
            },
            "self-update" => {
                let mut lines = Vec::new();
                match updater::check_for_update(&cfg.manifest_url) {
                    Ok(Some(m)) => {
                        lines.push(format!("FOUND: v{}", m.version));
                        match updater::download_and_apply_update(
                            &m,
                            parsed.explicit_pos,
                            cfg.initial_dir.as_ref().and_then(|p| p.to_str()),
                            &["--cli-version"],
                            |p, msg| {
                                lines.push(format!("[{:3}%] {}", (p * 100.0).round() as u32, msg));
                            },
                        ) {
                            Ok(()) => {
                                lines.push("SUCCESS: UPDATED_AND_RELAUNCHED".into());
                                let _ = std::fs::write(dir.join("cli_result.txt"), lines.join("\n"));
                                0
                            }
                            Err(e) => {
                                lines.push(format!("ERROR: {}", e));
                                let _ = std::fs::write(dir.join("cli_result.txt"), lines.join("\n"));
                                1
                            }
                        }
                    }
                    Ok(None) => {
                        let _ = std::fs::write(
                            dir.join("cli_result.txt"),
                            format!("UP_TO_DATE: {}\n", updater::CURRENT_VERSION),
                        );
                        10
                    }
                    Err(e) => {
                        let _ = std::fs::write(dir.join("cli_result.txt"), format!("ERROR: {}\n", e));
                        1
                    }
                }
            }
            "inspect" => {
                let info = inspect_installation(&dir);
                let _ = std::fs::write(dir.join("cli_result.txt"), format!("{:#?}\n", info));
                if info.valid { 0 } else { 1 }
            }
            "apply" => {
                let mut lines = Vec::new();
                let res = apply_patch(&dir, &cfg.options, |p, msg| {
                    lines.push(format!("[{:3}%] {}", (p * 100.0).round() as u32, msg));
                });
                match res {
                    Ok(report) => {
                        lines.push(format!("SUCCESS: {:#?}", report));
                        let _ = std::fs::write(dir.join("cli_result.txt"), lines.join("\n"));
                        0
                    }
                    Err(e) => {
                        lines.push(format!("ERROR: {}", e));
                        let _ = std::fs::write(dir.join("cli_result.txt"), lines.join("\n"));
                        1
                    }
                }
            }
            "restore" => {
                let mut lines = Vec::new();
                let res = restore_original(&dir, |p, msg| {
                    lines.push(format!("[{:3}%] {}", (p * 100.0).round() as u32, msg));
                });
                match res {
                    Ok(msg) => {
                        lines.push(format!("SUCCESS: {}", msg));
                        let _ = std::fs::write(dir.join("cli_result.txt"), lines.join("\n"));
                        0
                    }
                    Err(e) => {
                        lines.push(format!("ERROR: {}", e));
                        let _ = std::fs::write(dir.join("cli_result.txt"), lines.join("\n"));
                        1
                    }
                }
            }
            _ => 2,
        };
        std::process::exit(exit_code);
    }

    let icon = IconData {
        rgba: ICON_64_RGBA.to_vec(),
        width: 64,
        height: 64,
    };

    let win_w = 490.0;
    let win_h = 616.0;
    let init_pos = if let Some((x, y)) = parsed.explicit_pos {
        Pos2::new(x, y)
    } else if let Some(saved) = win_utils::load_saved_window_pos() {
        Pos2::new(saved.x, saved.y)
    } else {
        let c = win_utils::centered_window_pos(win_w, win_h);
        Pos2::new(c.x, c.y)
    };

    let window_title = format!("ATK HUB Patcher v{}", updater::CURRENT_VERSION);
    let native_options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title(&window_title)
            .with_inner_size(Vec2::new(win_w, win_h))
            .with_position(init_pos)
            .with_resizable(false)
            .with_maximize_button(false)
            .with_icon(icon),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        &window_title,
        native_options,
        Box::new(move |cc| Ok(Box::new(PatcherApp::new(cc, cfg)))),
    ) {
        win_utils::show_error_dialog(
            "ATK HUB Patcher — Error gráfico",
            &format!(
                "No se pudo iniciar la ventana gráfica ({}).\n\nPuedes ejecutar el parcheador desde PowerShell con:\nATK-HUB-Patcher.exe --dir \"C:\\Program Files\\ATK HUB\" --cli-apply",
                err
            ),
        );
    }
}
