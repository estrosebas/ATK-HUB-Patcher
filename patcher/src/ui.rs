use crate::patcher::{
    apply_patch, inspect_installation, restore_original, InstallInfo, PatchOptions,
};
use crate::updater::{
    check_for_update, download_and_apply_update, ReleaseManifest, CURRENT_VERSION, GITHUB_REPO,
};
use crate::win_utils::{
    auto_detect_atk_hub, is_elevated, launch_atk_hub, relaunch_elevated, save_window_pos,
};
use eframe::egui::{
    self, Align, Color32, ColorImage, CornerRadius, FontData, FontDefinitions, FontFamily, Frame,
    Layout, Margin, RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Vec2,
};
use flate2::read::GzDecoder;
use std::io::Read;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::thread;

static BANNER_RGBA_GZ: &[u8] = include_bytes!("../assets/banner_980x450.rgba.gz");
const BANNER_TEX_W: usize = 980;
const BANNER_TEX_H: usize = 450;
const BANNER_DISPLAY_W: f32 = 490.0;
const BANNER_DISPLAY_H: f32 = 225.0;

// Launcher Palette — matched to flat matte dark launcher aesthetic + ATK crimson-rose accent
const BG_WINDOW: Color32 = Color32::from_rgb(20, 21, 25); // #141519
const BG_BTN: Color32 = Color32::from_rgb(33, 35, 43); // #21232B
const BG_BTN_HOVER: Color32 = Color32::from_rgb(43, 46, 57); // #2B2E39
const BG_BTN_DISABLED: Color32 = Color32::from_rgb(26, 28, 34);
const BG_INPUT: Color32 = Color32::from_rgb(16, 17, 21);
const BORDER_BTN: Color32 = Color32::from_rgb(54, 57, 71); // #363947
const BORDER_SUBTLE: Color32 = Color32::from_rgb(38, 40, 50);

const ACCENT: Color32 = Color32::from_rgb(209, 52, 91); // #D1345B (matches banner PATCHER & reference Play CTA)
const ACCENT_HOVER: Color32 = Color32::from_rgb(224, 67, 107);
const ACCENT_DISABLED: Color32 = Color32::from_rgb(94, 35, 51);

const TEXT_PRIMARY: Color32 = Color32::from_rgb(238, 240, 244);
const TEXT_SECONDARY: Color32 = Color32::from_rgb(154, 160, 174);
const TEXT_MUTED: Color32 = Color32::from_rgb(108, 114, 128);
const TEXT_OK: Color32 = Color32::from_rgb(74, 222, 128);
const TEXT_ERR: Color32 = Color32::from_rgb(248, 113, 113);
const TEXT_WARN: Color32 = Color32::from_rgb(251, 191, 36);

// Exact symmetrical launcher geometry (490px total width)
const SIDE_PAD: f32 = 24.0;
const COL_GAP: f32 = 18.0;
const BTN_W: f32 = 212.0; // 24 + 212 + 18 + 212 + 24 = 490.0 exact
const BTN_H: f32 = 42.0;
const CTA_H: f32 = 44.0;

#[derive(Debug, Clone)]
pub enum AutoAction {
    Apply,
    Restore,
}

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub initial_dir: Option<PathBuf>,
    pub options: PatchOptions,
    pub auto_action: Option<AutoAction>,
    pub manifest_url: String,
    pub skip_update_check: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Home,
    Folder,
    Options,
    Log,
    Progress,
    Updating,
}

enum WorkerEvent {
    Progress(f32, String),
    PatchDone(Result<String, String>),
    RestoreDone(Result<String, String>),
}

enum UpdateEvent {
    Available(ReleaseManifest),
    UpToDate,
    CheckFailed(String),
    DownloadProgress(f32, String),
    ApplyDone(Result<(), String>),
}

pub struct PatcherApp {
    banner_tex: TextureHandle,
    screen: Screen,
    dir_input: String,
    install_info: InstallInfo,
    options: PatchOptions,
    is_admin: bool,
    busy: bool,
    progress: f32,
    progress_title: String,
    status_line: String,
    logs: Vec<String>,
    last_success: bool,
    last_error: Option<String>,
    rx: Option<Receiver<WorkerEvent>>,
    pending_auto_action: Option<AutoAction>,
    last_window_pos: Option<(f32, f32)>,
    update_rx: Option<Receiver<UpdateEvent>>,
    update_manifest: Option<ReleaseManifest>,
    update_progress: f32,
    update_status: String,
    update_error: Option<String>,
    updating: bool,
}

impl PatcherApp {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: LaunchConfig) -> Self {
        configure_fonts_and_style(&cc.egui_ctx);
        let banner_tex = load_banner_texture(&cc.egui_ctx);

        let initial_path = cfg
            .initial_dir
            .or_else(auto_detect_atk_hub)
            .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\ATK HUB"));
        let dir_input = initial_path.to_string_lossy().to_string();
        let install_info = inspect_installation(&initial_path);
        let is_admin = is_elevated();

        let mut logs = Vec::new();
        logs.push(format!("[i] ATK HUB Patcher v{} ({})", CURRENT_VERSION, GITHUB_REPO));
        if install_info.valid {
            logs.push(format!("[OK] Detectado: {}", install_info.status_summary));
        } else {
            logs.push("[i] Carpeta de ATK HUB no detectada automáticamente.".into());
        }

        // Background non-blocking update check against GitHub Releases manifest.json
        let update_rx = if !cfg.skip_update_check && cfg.auto_action.is_none() {
            let (tx, rx) = mpsc::channel();
            let manifest_url = cfg.manifest_url.clone();
            let ctx_clone = cc.egui_ctx.clone();
            thread::spawn(move || {
                let ev = match check_for_update(&manifest_url) {
                    Ok(Some(m)) => UpdateEvent::Available(m),
                    Ok(None) => UpdateEvent::UpToDate,
                    Err(e) => UpdateEvent::CheckFailed(e),
                };
                let _ = tx.send(ev);
                ctx_clone.request_repaint();
            });
            Some(rx)
        } else {
            None
        };

        Self {
            banner_tex,
            screen: Screen::Home,
            dir_input,
            install_info,
            options: cfg.options,
            is_admin,
            busy: false,
            progress: 0.0,
            progress_title: String::new(),
            status_line: String::new(),
            logs,
            last_success: false,
            last_error: None,
            rx: None,
            pending_auto_action: cfg.auto_action,
            last_window_pos: None,
            update_rx,
            update_manifest: None,
            update_progress: 0.0,
            update_status: String::new(),
            update_error: None,
            updating: false,
        }
    }

    fn track_window_pos(&mut self, ctx: &egui::Context) {
        if let Some(rect) = ctx.input(|i| i.viewport().outer_rect) {
            let x = rect.min.x.round();
            let y = rect.min.y.round();
            if x.is_finite() && y.is_finite() {
                let changed = match self.last_window_pos {
                    Some((lx, ly)) => (lx - x).abs() >= 1.0 || (ly - y).abs() >= 1.0,
                    None => true,
                };
                if changed {
                    self.last_window_pos = Some((x, y));
                    save_window_pos(x, y);
                }
            }
        }
    }

    fn refresh_info(&mut self) {
        let p = PathBuf::from(self.dir_input.trim());
        self.install_info = inspect_installation(&p);
    }

    fn start_apply(&mut self, ctx: &egui::Context) {
        self.refresh_info();
        if !self.install_info.valid {
            self.last_error = Some("Selecciona primero la carpeta donde está ATK HUB.exe.".into());
            self.screen = Screen::Folder;
            return;
        }
        if self.install_info.needs_admin && !self.is_admin {
            let args = self.build_elevated_args("apply");
            match relaunch_elevated(&args) {
                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => {
                    self.last_error = Some(e.clone());
                    self.logs.push(format!("[!] {}", e));
                    self.progress_title = "Permisos cancelados".into();
                    self.screen = Screen::Progress;
                }
            }
            return;
        }

        self.screen = Screen::Progress;
        self.busy = true;
        self.progress = 0.02;
        self.progress_title = "Aplicando parche...".into();
        self.status_line = "Preparando archivos...".into();
        self.last_success = false;
        self.last_error = None;
        self.logs.clear();
        self.logs.push("[*] Iniciando parcheo de ATK HUB...".into());

        let dir = PathBuf::from(self.dir_input.trim());
        let opts = self.options.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let ctx_clone = ctx.clone();

        thread::spawn(move || {
            let res = apply_patch(&dir, &opts, |pct, msg| {
                let _ = tx.send(WorkerEvent::Progress(pct, msg));
                ctx_clone.request_repaint();
            });
            let mapped = res.map(|r| {
                format!(
                    "{} archivos de interfaz y {} del núcleo parcheados ({} textos traducidos).",
                    r.main_files_patched, r.root_files_patched, r.hardcoded_replacements
                )
            });
            let _ = tx.send(WorkerEvent::PatchDone(mapped));
            ctx_clone.request_repaint();
        });
    }

    fn start_restore(&mut self, ctx: &egui::Context) {
        self.refresh_info();
        if !self.install_info.has_backup {
            self.last_error = Some("No hay copia de seguridad (.orig.bak) en esta carpeta.".into());
            self.progress_title = "Sin copia de seguridad".into();
            self.screen = Screen::Progress;
            return;
        }
        if self.install_info.needs_admin && !self.is_admin {
            let args = self.build_elevated_args("restore");
            match relaunch_elevated(&args) {
                Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
                Err(e) => {
                    self.last_error = Some(e.clone());
                    self.logs.push(format!("[!] {}", e));
                    self.progress_title = "Permisos cancelados".into();
                    self.screen = Screen::Progress;
                }
            }
            return;
        }

        self.screen = Screen::Progress;
        self.busy = true;
        self.progress = 0.05;
        self.progress_title = "Restaurando original...".into();
        self.status_line = "Leyendo copias de seguridad...".into();
        self.last_success = false;
        self.last_error = None;
        self.logs.clear();
        self.logs.push("[*] Restaurando ATK HUB original...".into());

        let dir = PathBuf::from(self.dir_input.trim());
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        let ctx_clone = ctx.clone();

        thread::spawn(move || {
            let res = restore_original(&dir, |pct, msg| {
                let _ = tx.send(WorkerEvent::Progress(pct, msg));
                ctx_clone.request_repaint();
            });
            let _ = tx.send(WorkerEvent::RestoreDone(res));
            ctx_clone.request_repaint();
        });
    }

    fn build_elevated_args(&self, action: &str) -> Vec<String> {
        let mut args = vec![
            "--dir".into(),
            self.dir_input.trim().to_string(),
            "--auto".into(),
            action.into(),
            "--no-update-check".into(),
        ];
        if let Some((x, y)) = self.last_window_pos {
            save_window_pos(x, y);
            args.push("--pos-x".into());
            args.push(format!("{}", x.round() as i32));
            args.push("--pos-y".into());
            args.push(format!("{}", y.round() as i32));
        }
        if !self.options.patch_spanish {
            args.push("--no-spanish".into());
        }
        if !self.options.remove_offers {
            args.push("--keep-offers".into());
        }
        if !self.options.remove_baidu {
            args.push("--keep-baidu".into());
        }
        if !self.options.block_hot_update {
            args.push("--allow-hot-update".into());
        }
        args
    }

    fn poll_worker(&mut self) {
        let mut finished = false;
        if let Some(rx) = &self.rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    WorkerEvent::Progress(p, msg) => {
                        self.progress = p;
                        self.status_line = msg.clone();
                        self.logs.push(format!("[*] {}", msg));
                    }
                    WorkerEvent::PatchDone(res) => {
                        self.busy = false;
                        finished = true;
                        match res {
                            Ok(summary) => {
                                self.progress = 1.0;
                                self.last_success = true;
                                self.last_error = None;
                                self.progress_title = "Parche aplicado".into();
                                self.status_line = summary.clone();
                                self.logs.push(format!("[OK] {}", summary));
                            }
                            Err(err) => {
                                self.last_success = false;
                                self.last_error = Some(err.clone());
                                self.progress_title = "No se pudo aplicar el parche".into();
                                self.status_line = String::new();
                                self.logs.push(format!("[ERROR] {}", err));
                            }
                        }
                    }
                    WorkerEvent::RestoreDone(res) => {
                        self.busy = false;
                        finished = true;
                        match res {
                            Ok(summary) => {
                                self.progress = 1.0;
                                self.last_success = true;
                                self.last_error = None;
                                self.progress_title = "ATK HUB restaurado".into();
                                self.status_line = summary.clone();
                                self.logs.push(format!("[OK] {}", summary));
                            }
                            Err(err) => {
                                self.last_success = false;
                                self.last_error = Some(err.clone());
                                self.progress_title = "Error al restaurar".into();
                                self.status_line = String::new();
                                self.logs.push(format!("[ERROR] {}", err));
                            }
                        }
                    }
                }
            }
        }
        if finished {
            self.rx = None;
            self.refresh_info();
        }
    }

    fn start_self_update(&mut self, ctx: &egui::Context, manifest: ReleaseManifest) {
        self.update_manifest = Some(manifest.clone());
        self.screen = Screen::Updating;
        self.updating = true;
        self.update_progress = 0.03;
        self.update_error = None;
        self.update_status = format!(
            "Nueva actualización disponible (v{}), espera por favor...",
            manifest.version
        );
        self.logs.push(format!(
            "[*] Nueva actualización detectada: v{} -> v{}",
            CURRENT_VERSION, manifest.version
        ));

        let (tx, rx) = mpsc::channel();
        self.update_rx = Some(rx);
        let ctx_clone = ctx.clone();
        let win_pos = self.last_window_pos;
        let dir_opt = if self.dir_input.trim().is_empty() {
            None
        } else {
            Some(self.dir_input.trim().to_string())
        };

        thread::spawn(move || {
            let res = download_and_apply_update(
                &manifest,
                win_pos,
                dir_opt.as_deref(),
                &[],
                |pct, msg| {
                    let _ = tx.send(UpdateEvent::DownloadProgress(pct, msg));
                    ctx_clone.request_repaint();
                },
            );
            let _ = tx.send(UpdateEvent::ApplyDone(res));
            ctx_clone.request_repaint();
        });
    }

    fn poll_updater(&mut self, ctx: &egui::Context) {
        let mut found_manifest: Option<ReleaseManifest> = None;
        let mut close_now = false;
        let mut clear_rx = false;

        if let Some(rx) = &self.update_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    UpdateEvent::Available(manifest) => {
                        clear_rx = true;
                        if !self.busy {
                            found_manifest = Some(manifest);
                        } else {
                            self.logs.push(format!(
                                "[i] Actualización v{} disponible al finalizar.",
                                manifest.version
                            ));
                        }
                    }
                    UpdateEvent::UpToDate => {
                        clear_rx = true;
                        self.logs.push(format!(
                            "[OK] Estás en la última versión (v{}).",
                            CURRENT_VERSION
                        ));
                    }
                    UpdateEvent::CheckFailed(err) => {
                        clear_rx = true;
                        self.logs.push(format!("[i] Comprobación de actualizaciones omitida: {}", err));
                    }
                    UpdateEvent::DownloadProgress(p, msg) => {
                        self.update_progress = p;
                        self.update_status = msg;
                    }
                    UpdateEvent::ApplyDone(res) => {
                        self.updating = false;
                        clear_rx = true;
                        match res {
                            Ok(()) => {
                                self.update_progress = 1.0;
                                self.logs.push("[OK] Actualización instalada. Reiniciando...".into());
                                close_now = true;
                            }
                            Err(err) => {
                                self.update_error = Some(err.clone());
                                self.logs.push(format!("[ERROR] Auto-updater: {}", err));
                            }
                        }
                    }
                }
            }
        }

        if clear_rx {
            self.update_rx = None;
        }
        if let Some(manifest) = found_manifest {
            self.start_self_update(ctx, manifest);
        }
        if close_now {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn render_home(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(26.0);

        // Row 1: 2 equal launcher buttons
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = COL_GAP;
            if flat_button(ui, "Carpeta de ATK HUB", BTN_W, BTN_H, true).clicked() {
                self.screen = Screen::Folder;
            }
            if flat_button(ui, "Opciones del parche", BTN_W, BTN_H, true).clicked() {
                self.screen = Screen::Options;
            }
        });

        ui.add_space(16.0);

        // Row 2: 2 equal launcher buttons
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = COL_GAP;
            let can_restore = self.install_info.valid && self.install_info.has_backup;
            if flat_button(ui, "Restaurar original", BTN_W, BTN_H, can_restore).clicked() {
                self.start_restore(ctx);
            }
            if flat_button(ui, "Registro", BTN_W, BTN_H, true).clicked() {
                self.screen = Screen::Log;
            }
        });

        ui.add_space(20.0);

        // Row 3: Centered secondary launcher button
        centered_row(ui, BTN_W, |ui| {
            if flat_button(ui, "Abrir ATK HUB", BTN_W, BTN_H, self.install_info.valid).clicked() {
                let p = PathBuf::from(self.dir_input.trim());
                if let Err(e) = launch_atk_hub(&p) {
                    self.last_error = Some(e.clone());
                    self.logs.push(format!("[ERROR] {}", e));
                    self.progress_title = "No se pudo abrir ATK HUB".into();
                    self.screen = Screen::Progress;
                }
            }
        });

        ui.add_space(34.0);

        // Primary Accent CTA (centered, exact same width as grid buttons)
        let cta_label = if self.install_info.is_patched {
            "Re-aplicar parche"
        } else {
            "Aplicar parche"
        };
        let has_any_opt = self.options.patch_spanish
            || self.options.remove_offers
            || self.options.remove_baidu
            || self.options.block_hot_update;
        let can_apply = self.install_info.valid && has_any_opt;

        centered_row(ui, BTN_W, |ui| {
            if accent_button(ui, cta_label, BTN_W, CTA_H, can_apply).clicked() {
                self.start_apply(ctx);
            }
        });

        ui.add_space(14.0);

        // Quit button (centered, exact same width)
        centered_row(ui, BTN_W, |ui| {
            if flat_button(ui, "Salir", BTN_W, BTN_H, true).clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });

        ui.add_space(20.0);

        // Single quiet status line at bottom (includes embedded patcher version)
        ui.vertical_centered(|ui| {
            let (text, col) = if self.install_info.valid {
                (
                    format!("v{} · {}", CURRENT_VERSION, self.install_info.status_summary),
                    TEXT_SECONDARY,
                )
            } else {
                (
                    format!(
                        "v{} · Carpeta no encontrada — abre «Carpeta de ATK HUB»",
                        CURRENT_VERSION
                    ),
                    TEXT_WARN,
                )
            };
            ui.label(RichText::new(text).size(11.5).color(col));
        });
    }

    fn render_folder(&mut self, ui: &mut egui::Ui) {
        ui.add_space(22.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("Carpeta de instalación de ATK HUB")
                    .size(15.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
        });
        ui.add_space(18.0);

        let full_w = BTN_W * 2.0 + COL_GAP;
        let resp = ui.add(
            egui::TextEdit::singleline(&mut self.dir_input)
                .desired_width(full_w)
                .margin(Margin::symmetric(10, 9))
                .hint_text(r"C:\Program Files\ATK HUB"),
        );
        if resp.changed() {
            self.refresh_info();
        }

        ui.add_space(14.0);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = COL_GAP;
            if flat_button(ui, "Examinar...", BTN_W, BTN_H, true).clicked() {
                let mut dlg = rfd::FileDialog::new()
                    .set_title("Selecciona la carpeta de instalación de ATK HUB");
                let cur = PathBuf::from(self.dir_input.trim());
                if cur.is_dir() {
                    dlg = dlg.set_directory(&cur);
                }
                if let Some(picked) = dlg.pick_folder() {
                    self.dir_input = picked.to_string_lossy().to_string();
                    self.refresh_info();
                    self.last_error = None;
                }
            }
            if flat_button(ui, "Auto-detectar", BTN_W, BTN_H, true).clicked() {
                if let Some(found) = auto_detect_atk_hub() {
                    self.dir_input = found.to_string_lossy().to_string();
                    self.refresh_info();
                    self.logs
                        .push(format!("[OK] Auto-detectado: {}", self.dir_input));
                }
            }
        });

        ui.add_space(18.0);

        ui.vertical_centered(|ui| {
            let (msg, col) = if self.install_info.valid {
                (self.install_info.status_summary.clone(), TEXT_OK)
            } else {
                (
                    "No se encontró ATK HUB.exe y resources\\app.asar en esta ruta.".into(),
                    TEXT_ERR,
                )
            };
            ui.label(RichText::new(msg).size(12.5).color(col));

            if self.install_info.valid && self.install_info.needs_admin && !self.is_admin {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Carpeta protegida: Windows pedirá permisos de administrador al aplicar.",
                    )
                    .size(11.5)
                    .color(TEXT_WARN),
                );
            }
        });

        ui.add_space(96.0);

        centered_row(ui, BTN_W, |ui| {
            if flat_button(ui, "Volver", BTN_W, BTN_H, true).clicked() {
                self.screen = Screen::Home;
            }
        });
    }

    fn render_options(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("Opciones del parche")
                    .size(15.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
        });
        ui.add_space(14.0);

        option_item(
            ui,
            &mut self.options.patch_spanish,
            "Traducción 100% al Español (es-ES)",
            "9,450+ claves i18n, textos internos, switches, tray y notificaciones.",
        );
        divider(ui);
        option_item(
            ui,
            &mut self.options.remove_offers,
            "Eliminar ofertas, Black Friday y Discord",
            "Quita el carrusel de anuncios, Explorar y el banner de Discord lateral.",
        );
        divider(ui);
        option_item(
            ui,
            &mut self.options.remove_baidu,
            "Eliminar rastreador de Baidu",
            "Quita el script externo hm.baidu.com del arranque.",
        );
        divider(ui);
        option_item(
            ui,
            &mut self.options.block_hot_update,
            "Bloquear hot-updates en chino",
            "Evita sobrescribir el parche; el firmware de dispositivos sigue activo.",
        );

        ui.add_space(24.0);

        centered_row(ui, BTN_W, |ui| {
            if flat_button(ui, "Volver", BTN_W, BTN_H, true).clicked() {
                self.screen = Screen::Home;
            }
        });
    }

    fn render_log(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("Registro")
                    .size(15.0)
                    .strong()
                    .color(TEXT_PRIMARY),
            );
        });
        ui.add_space(14.0);

        Frame::NONE
            .fill(BG_INPUT)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(2))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_min_width(BTN_W * 2.0 + COL_GAP - 24.0);
                ScrollArea::vertical()
                    .max_height(215.0)
                    .min_scrolled_height(215.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        for line in &self.logs {
                            let col = if line.starts_with("[OK]") {
                                TEXT_OK
                            } else if line.starts_with("[ERROR]") || line.starts_with("[!]") {
                                TEXT_ERR
                            } else {
                                TEXT_SECONDARY
                            };
                            ui.label(RichText::new(line).size(11.5).color(col));
                        }
                    });
            });

        ui.add_space(20.0);

        centered_row(ui, BTN_W, |ui| {
            if flat_button(ui, "Volver", BTN_W, BTN_H, true).clicked() {
                self.screen = Screen::Home;
            }
        });
    }

    fn render_progress(&mut self, ui: &mut egui::Ui) {
        ui.add_space(44.0);

        ui.vertical_centered(|ui| {
            let title_col = if self.last_error.is_some() {
                TEXT_ERR
            } else if !self.busy && self.last_success {
                TEXT_OK
            } else {
                TEXT_PRIMARY
            };
            ui.label(
                RichText::new(&self.progress_title)
                    .size(17.0)
                    .strong()
                    .color(title_col),
            );
        });

        ui.add_space(22.0);

        let bar_fill = if self.last_error.is_some() {
            TEXT_ERR
        } else if !self.busy && self.last_success {
            TEXT_OK
        } else {
            ACCENT
        };

        let bar = egui::ProgressBar::new(self.progress)
            .desired_width(BTN_W * 2.0 + COL_GAP)
            .desired_height(8.0)
            .corner_radius(CornerRadius::same(2))
            .fill(bar_fill);
        ui.add(bar);

        ui.add_space(12.0);

        ui.vertical_centered(|ui| {
            if let Some(err) = &self.last_error {
                ui.label(RichText::new(err).size(12.5).color(TEXT_ERR));
            } else if !self.status_line.is_empty() {
                ui.label(
                    RichText::new(&self.status_line)
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
            }
        });

        ui.add_space(48.0);

        if !self.busy {
            if self.last_success && self.install_info.valid {
                centered_row(ui, BTN_W, |ui| {
                    if accent_button(ui, "Abrir ATK HUB", BTN_W, CTA_H, true).clicked() {
                        let p = PathBuf::from(self.dir_input.trim());
                        if let Err(e) = launch_atk_hub(&p) {
                            self.last_error = Some(e);
                        }
                    }
                });
                ui.add_space(14.0);
            }

            centered_row(ui, BTN_W, |ui| {
                if flat_button(ui, "Volver", BTN_W, BTN_H, true).clicked() {
                    self.screen = Screen::Home;
                }
            });
        }
    }

    fn render_updating(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(40.0);

        let target_ver = self
            .update_manifest
            .as_ref()
            .map(|m| m.version.as_str())
            .unwrap_or("nueva");

        ui.vertical_centered(|ui| {
            let (title, title_col) = if self.update_error.is_some() {
                ("No se pudo actualizar".to_string(), TEXT_ERR)
            } else {
                (format!("Nueva actualización (v{})", target_ver), TEXT_PRIMARY)
            };
            ui.label(RichText::new(title).size(17.0).strong().color(title_col));
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("v{}  →  v{}", CURRENT_VERSION, target_ver))
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
        });

        ui.add_space(22.0);

        let bar_fill = if self.update_error.is_some() {
            TEXT_ERR
        } else {
            ACCENT
        };
        let bar = egui::ProgressBar::new(self.update_progress)
            .desired_width(BTN_W * 2.0 + COL_GAP)
            .desired_height(8.0)
            .corner_radius(CornerRadius::same(2))
            .fill(bar_fill);
        ui.add(bar);

        ui.add_space(12.0);

        ui.vertical_centered(|ui| {
            if let Some(err) = &self.update_error {
                ui.label(RichText::new(err).size(12.5).color(TEXT_ERR));
            } else {
                ui.label(
                    RichText::new(&self.update_status)
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                );
            }

            if let Some(notes) = self
                .update_manifest
                .as_ref()
                .and_then(|m| m.notes.as_deref())
                .filter(|n| !n.trim().is_empty())
            {
                ui.add_space(14.0);
                ui.label(RichText::new(notes).size(11.5).color(TEXT_MUTED));
            }
        });

        ui.add_space(42.0);

        if !self.updating && self.update_error.is_some() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = COL_GAP;
                if accent_button(ui, "Reintentar", BTN_W, CTA_H, true).clicked() {
                    if let Some(m) = self.update_manifest.clone() {
                        self.start_self_update(ctx, m);
                    }
                }
                if flat_button(ui, "Continuar sin actualizar", BTN_W, CTA_H, true).clicked() {
                    self.update_error = None;
                    self.screen = Screen::Home;
                }
            });
        }
    }
}

impl eframe::App for PatcherApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.track_window_pos(ctx);
        self.poll_worker();
        self.poll_updater(ctx);

        if let Some(action) = self.pending_auto_action.take() {
            match action {
                AutoAction::Apply => self.start_apply(ctx),
                AutoAction::Restore => self.start_restore(ctx),
            }
        }

        let root_frame = Frame::NONE.fill(BG_WINDOW).inner_margin(Margin::ZERO);

        egui::CentralPanel::default().frame(root_frame).show(ctx, |ui| {
            // Full-bleed edge-to-edge hero banner at top
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let banner_img = egui::Image::new((
                self.banner_tex.id(),
                Vec2::new(BANNER_DISPLAY_W, BANNER_DISPLAY_H),
            ));
            ui.add(banner_img);

            // Flat matte launcher body with exact symmetrical margins
            Frame::NONE
                .fill(BG_WINDOW)
                .inner_margin(Margin {
                    left: SIDE_PAD as i8,
                    right: SIDE_PAD as i8,
                    top: 0,
                    bottom: 16,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 0.0);
                    match self.screen {
                        Screen::Home => self.render_home(ui, ctx),
                        Screen::Folder => self.render_folder(ui),
                        Screen::Options => self.render_options(ui),
                        Screen::Log => self.render_log(ui),
                        Screen::Progress => self.render_progress(ui),
                        Screen::Updating => self.render_updating(ui, ctx),
                    }
                });
        });

        if self.busy || self.updating {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
}

fn centered_row(ui: &mut egui::Ui, content_width: f32, add_contents: impl FnOnce(&mut egui::Ui)) {
    let total = BTN_W * 2.0 + COL_GAP;
    let pad = ((total - content_width) * 0.5).max(0.0);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        add_contents(ui);
    });
}

fn flat_button(ui: &mut egui::Ui, label: &str, w: f32, h: f32, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, h),
        if enabled { Sense::click() } else { Sense::hover() },
    );

    let bg = if !enabled {
        BG_BTN_DISABLED
    } else if resp.is_pointer_button_down_on() {
        Color32::from_rgb(26, 28, 35)
    } else if resp.hovered() {
        BG_BTN_HOVER
    } else {
        BG_BTN
    };

    let border = if !enabled {
        BORDER_SUBTLE
    } else if resp.hovered() {
        Color32::from_rgb(78, 82, 102)
    } else {
        BORDER_BTN
    };

    let text_col = if enabled { TEXT_PRIMARY } else { TEXT_MUTED };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(13.5),
        text_col,
    );

    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn accent_button(ui: &mut egui::Ui, label: &str, w: f32, h: f32, enabled: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, h),
        if enabled { Sense::click() } else { Sense::hover() },
    );

    let bg = if !enabled {
        ACCENT_DISABLED
    } else if resp.is_pointer_button_down_on() {
        Color32::from_rgb(185, 40, 76)
    } else if resp.hovered() {
        ACCENT_HOVER
    } else {
        ACCENT
    };

    let text_col = if enabled {
        Color32::WHITE
    } else {
        Color32::from_rgb(180, 150, 158)
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(2), bg);
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(14.0),
        text_col,
    );

    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn option_item(ui: &mut egui::Ui, checked: &mut bool, title: &str, desc: &str) {
    ui.allocate_ui_with_layout(
        Vec2::new(BTN_W * 2.0 + COL_GAP, 48.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.checkbox(checked, "");
            ui.add_space(10.0);
            ui.vertical(|ui| {
                let r = ui.add(
                    egui::Label::new(
                        RichText::new(title)
                            .size(13.0)
                            .strong()
                            .color(if *checked { TEXT_PRIMARY } else { TEXT_SECONDARY }),
                    )
                    .sense(Sense::click()),
                );
                if r.clicked() {
                    *checked = !*checked;
                }
                ui.add_space(2.0);
                ui.label(RichText::new(desc).size(11.5).color(TEXT_MUTED));
            });
        },
    );
}

fn divider(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(BTN_W * 2.0 + COL_GAP, 8.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
        Stroke::new(1.0_f32, BORDER_SUBTLE),
    );
}

fn load_banner_texture(ctx: &egui::Context) -> TextureHandle {
    let mut decoder = GzDecoder::new(BANNER_RGBA_GZ);
    let mut rgba = Vec::with_capacity(BANNER_TEX_W * BANNER_TEX_H * 4);
    let _ = decoder.read_to_end(&mut rgba);
    if rgba.len() != BANNER_TEX_W * BANNER_TEX_H * 4 {
        rgba.resize(BANNER_TEX_W * BANNER_TEX_H * 4, 20);
    }
    let img = ColorImage::from_rgba_unmultiplied([BANNER_TEX_W, BANNER_TEX_H], &rgba);
    ctx.load_texture("hero_banner", img, TextureOptions::LINEAR)
}

fn configure_fonts_and_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(segoe_bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe_ui".into(), FontData::from_owned(segoe_bytes).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe_ui".into());
    }
    ctx.set_fonts(fonts);

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = BG_WINDOW;
    visuals.panel_fill = BG_WINDOW;
    visuals.extreme_bg_color = BG_INPUT;
    visuals.widgets.inactive.bg_fill = BG_INPUT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_BTN);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(2);
    visuals.widgets.hovered.bg_fill = BG_BTN_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(78, 82, 102));
    visuals.widgets.hovered.corner_radius = CornerRadius::same(2);
    visuals.widgets.active.bg_fill = ACCENT;
    visuals.widgets.active.corner_radius = CornerRadius::same(2);
    visuals.selection.bg_fill = ACCENT;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    ctx.set_visuals(visuals);
}
