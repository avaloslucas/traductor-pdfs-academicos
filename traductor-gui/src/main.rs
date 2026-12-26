mod config;
mod detect;
mod llm;
mod pipeline;
mod runtime;
mod ui_kit;
mod updater;

use crate::config::{AppConfig, CoverMode, ImageCompression, ProviderKind, THEMES};
use crate::detect::{detect_installed_ai, quick_detect_summary, DetectedBackend, DetectionReport};
use crate::llm::{CancelSignal, LlmClient};
use crate::pipeline::{
    inspect_pdf, run_pipeline, JobRequest, PdfInspectInfo, PhaseId, PhaseStatus, PipelineEvent,
    PipelineResult, UnitProgressInfo, UnitStatus,
};
use crate::runtime::RuntimePaths;
use crate::updater::{
    check_github_release, current_appimage_path, download_and_install_release,
    install_appimage_file, ReleaseInfo,
};
use eframe::egui::{self, Color32, ColorImage, CornerRadius, Margin, RichText, Stroke, TextureHandle, Vec2};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_AUTHOR: &str = "Avalos Lucas Serafín";
const APP_EMAIL: &str = "avaloslucas@gmail.com";
const MAX_LOGS: usize = 2000;

enum AsyncUiMsg {
    Inspected {
        seq: u64,
        apply_metadata: bool,
        res: Result<PdfInspectInfo, String>,
    },
    ConnectionTested(Result<String, String>),
    OllamaModels(Result<Vec<String>, String>),
    LmStudioModels(Result<Vec<String>, String>),
    AiDetected(DetectionReport),
    UpdateChecked(Result<ReleaseInfo, String>),
    AppImageActionDone(Result<String, String>),
}

struct TraductorApp {
    rt: tokio::runtime::Runtime,
    paths: Result<RuntimePaths, String>,
    cfg: AppConfig,
    cfg_dirty_since: Option<Instant>,
    scroll_zoom_accum: f32,

    // PDF & book metadata
    pdf_path: Option<PathBuf>,
    pdf_info: Option<PdfInspectInfo>,
    inspecting: bool,
    inspect_seq: u64,
    inspect_error: Option<String>,
    book_title: String,
    book_subtitle: String,
    book_kicker: String,

    // Cover options
    cover_page: u32,
    last_inspected_cover_page: u32,
    custom_cover_path: Option<PathBuf>,
    cover_error: Option<String>,
    cover_texture: Option<TextureHandle>,
    cover_texture_source: Option<PathBuf>,

    // Guidelines & advanced
    custom_guidelines_path: Option<PathBuf>,
    chapter_range_expr: String,
    show_api_key: bool,
    ollama_models: Vec<String>,
    lmstudio_models: Vec<String>,
    detection: DetectionReport,
    selected_auto_idx: usize,
    detecting_ai: bool,
    connection_status: Option<(bool, String)>,
    testing_connection: bool,

    // Running pipeline state & progress window
    running: bool,
    cancelling: bool,
    show_progress_window: bool,
    has_progress_session: bool,
    cancel_signal: CancelSignal,
    progress: f32,
    stage_title: String,
    started_at: Option<Instant>,
    finished_elapsed: Option<Duration>,
    translate_started_at: Option<Instant>,
    phase_states: [PhaseStatus; 6],
    unit_progress: Vec<UnitProgressInfo>,
    error_message: Option<String>,
    logs: VecDeque<String>,
    pipeline_rx: Option<mpsc::UnboundedReceiver<PipelineEvent>>,
    ui_rx: mpsc::UnboundedReceiver<AsyncUiMsg>,
    ui_tx: mpsc::UnboundedSender<AsyncUiMsg>,

    // Result & saved path
    ready_result: Option<PipelineResult>,
    saved_html_path: Option<PathBuf>,
    save_feedback: Option<(bool, String)>,

    // About & AppImage updater
    show_about_window: bool,
    checking_update: bool,
    updating_app: bool,
    latest_release: Option<ReleaseInfo>,
    updater_status: Option<(bool, String)>,
}

impl TraductorApp {
    fn new(cc: &eframe::CreationContext<'_>, initial_pdf: Option<PathBuf>) -> Self {
        ui_kit::apply_modern_theme(&cc.egui_ctx);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("No se pudo iniciar Tokio");
        let mut cfg = AppConfig::load();
        cfg.ui_zoom = cfg.ui_zoom.clamp(0.7, 2.0);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        cc.egui_ctx.set_zoom_factor(cfg.ui_zoom);
        let paths = RuntimePaths::discover();
        let (ui_tx, ui_rx) = mpsc::unbounded_channel();

        let mut app = Self {
            rt,
            paths,
            cfg,
            cfg_dirty_since: None,
            scroll_zoom_accum: 0.0,
            pdf_path: None,
            pdf_info: None,
            inspecting: false,
            inspect_seq: 0,
            inspect_error: None,
            book_title: String::new(),
            book_subtitle: String::new(),
            book_kicker: "Edición Académica en Español".to_string(),
            cover_page: 1,
            last_inspected_cover_page: 1,
            custom_cover_path: None,
            cover_error: None,
            cover_texture: None,
            cover_texture_source: None,
            custom_guidelines_path: None,
            chapter_range_expr: String::new(),
            show_api_key: false,
            ollama_models: Vec::new(),
            lmstudio_models: Vec::new(),
            detection: DetectionReport::default(),
            selected_auto_idx: 0,
            detecting_ai: false,
            connection_status: None,
            testing_connection: false,
            running: false,
            cancelling: false,
            show_progress_window: false,
            has_progress_session: false,
            cancel_signal: CancelSignal::new(),
            progress: 0.0,
            stage_title: String::new(),
            started_at: None,
            finished_elapsed: None,
            translate_started_at: None,
            phase_states: [PhaseStatus::Pending; 6],
            unit_progress: Vec::new(),
            error_message: None,
            logs: VecDeque::new(),
            pipeline_rx: None,
            ui_rx,
            ui_tx,
            ready_result: None,
            saved_html_path: None,
            save_feedback: None,
            show_about_window: false,
            checking_update: false,
            updating_app: false,
            latest_release: None,
            updater_status: None,
        };
        if let Some(p) = initial_pdf {
            if p.is_file() {
                app.select_pdf(p);
            }
        }
        app.trigger_ai_detection();
        app
    }

    fn push_log(&mut self, line: String) {
        if self.logs.len() >= MAX_LOGS {
            self.logs.pop_front();
        }
        self.logs.push_back(line);
    }

    fn mark_cfg_dirty(&mut self) {
        self.cfg_dirty_since = Some(Instant::now());
    }

    fn flush_cfg_if_due(&mut self) {
        if let Some(since) = self.cfg_dirty_since {
            if since.elapsed() >= Duration::from_millis(600) {
                self.cfg.save();
                self.cfg_dirty_since = None;
            }
        }
    }

    fn trigger_ai_detection(&mut self) {
        self.detecting_ai = true;
        let ollama_url = self.cfg.ollama_base_url.clone();
        let lm_url = self.cfg.lmstudio_base_url.clone();
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            let report = detect_installed_ai(&ollama_url, &lm_url).await;
            let _ = tx.send(AsyncUiMsg::AiDetected(report));
        });
    }

    fn resolved_detected_backend(&self) -> Option<DetectedBackend> {
        if self.cfg.provider == ProviderKind::Auto {
            self.detection
                .backends
                .get(self.selected_auto_idx)
                .or_else(|| self.detection.best())
                .cloned()
        } else {
            self.detection.find_kind(self.cfg.provider).cloned()
        }
    }

    fn select_pdf(&mut self, path: PathBuf) {
        self.pdf_path = Some(path.clone());
        self.pdf_info = None;
        self.inspect_error = None;
        self.cover_error = None;
        self.ready_result = None;
        self.saved_html_path = None;
        self.save_feedback = None;
        self.cover_page = 1;
        self.last_inspected_cover_page = 1;
        self.custom_cover_path = None;
        self.cover_texture = None;
        self.cover_texture_source = None;
        self.book_subtitle.clear();

        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            self.book_title = stem.replace('_', " ");
        }
        self.trigger_inspect(true);
    }

    fn trigger_inspect(&mut self, apply_metadata: bool) {
        let Some(pdf) = self.pdf_path.clone() else {
            return;
        };
        let Ok(paths) = self.paths.clone() else {
            return;
        };
        let page = self.cover_page.max(1);
        self.last_inspected_cover_page = page;
        self.inspect_seq = self.inspect_seq.wrapping_add(1);
        let seq = self.inspect_seq;
        let tx = self.ui_tx.clone();
        self.inspecting = true;
        self.inspect_error = None;
        self.rt.spawn(async move {
            let res = inspect_pdf(&paths, &pdf, page).await;
            let _ = tx.send(AsyncUiMsg::Inspected {
                seq,
                apply_metadata,
                res,
            });
        });
    }

    fn load_preview_texture(&mut self, ctx: &egui::Context, img_path: &Path, force: bool) -> Result<(), String> {
        if !force
            && self.cover_texture_source.as_deref() == Some(img_path)
            && self.cover_texture.is_some()
        {
            return Ok(());
        }
        let dyn_img = image::open(img_path)
            .map_err(|e| format!("Imagen de portada inválida: {e}"))?;
        let thumb = dyn_img.thumbnail(240, 320).to_rgba8();
        let size = [thumb.width() as usize, thumb.height() as usize];
        let color_image = ColorImage::from_rgba_unmultiplied(size, &thumb.into_raw());
        let tex = ctx.load_texture("cover_preview", color_image, egui::TextureOptions::LINEAR);
        self.cover_texture = Some(tex);
        self.cover_texture_source = Some(img_path.to_path_buf());
        Ok(())
    }

    fn prompt_save_html(&mut self) {
        let Some(res) = self.ready_result.clone() else {
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .set_title("Guardar HTML en tu colección")
            .set_file_name(&res.suggested_filename)
            .add_filter("Libro HTML", &["html", "htm"]);
        if let Some(dir) = &self.cfg.last_save_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }
        if let Some(mut dest) = dialog.save_file() {
            // Preserve dots in book titles (e.g. "3.ª ed.") while guaranteeing .html suffix
            let has_html_ext = dest
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
                .unwrap_or(false);
            if !has_html_ext {
                let mut os = dest.into_os_string();
                os.push(".html");
                dest = PathBuf::from(os);
            }
            match std::fs::copy(&res.temp_html_path, &dest) {
                Ok(_) => {
                    if let Some(parent) = dest.parent() {
                        self.cfg.last_save_dir = Some(parent.to_path_buf());
                        self.cfg.save();
                    }
                    self.saved_html_path = Some(dest.clone());
                    self.save_feedback = Some((true, format!("Guardado en {}", dest.display())));
                    self.push_log(format!("HTML guardado en: {}", dest.display()));
                }
                Err(e) => {
                    self.save_feedback = Some((false, format!("Error al guardar: {e}")));
                }
            }
        } else {
            self.save_feedback = Some((
                false,
                "Guardado cancelado. Usa «Guardar HTML...» cuando quieras.".to_string(),
            ));
        }
    }

    fn start_translation(&mut self) {
        let Some(pdf_path) = self.pdf_path.clone() else {
            return;
        };
        let Ok(paths) = self.paths.clone() else {
            return;
        };
        self.cfg.save();
        self.cfg_dirty_since = None;

        let (tx, rx) = mpsc::unbounded_channel();
        let cancel = CancelSignal::new();
        self.cancel_signal = cancel.clone();
        self.pipeline_rx = Some(rx);
        self.running = true;
        self.cancelling = false;
        self.show_progress_window = true;
        self.has_progress_session = true;
        self.progress = 0.02;
        self.stage_title = "Iniciando...".to_string();
        self.started_at = Some(Instant::now());
        self.finished_elapsed = None;
        self.translate_started_at = None;
        self.phase_states = [PhaseStatus::Pending; 6];
        self.unit_progress.clear();
        self.error_message = None;
        self.logs.clear();
        self.ready_result = None;
        self.saved_html_path = None;
        self.save_feedback = None;

        let title = if self.book_title.trim().is_empty() {
            pdf_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Libro traducido")
                .to_string()
        } else {
            self.book_title.trim().to_string()
        };

        let req = JobRequest {
            pdf_path,
            book_title: title,
            book_subtitle: self.book_subtitle.trim().to_string(),
            book_kicker: self.book_kicker.trim().to_string(),
            cover_mode: self.cfg.cover_mode,
            cover_page: self.cover_page.max(1),
            custom_cover_path: self.custom_cover_path.clone(),
            show_ecg_line: self.cfg.show_ecg_line,
            default_theme: self.cfg.default_theme.clone(),
            include_guidelines: self.cfg.include_guidelines,
            custom_guidelines_path: self.custom_guidelines_path.clone(),
            chapter_range_expr: self.chapter_range_expr.clone(),
            dpi: self.cfg.dpi,
            compression: self.cfg.compression,
            concurrency: self.cfg.concurrency,
            resume_existing: self.cfg.resume_existing,
            config: self.cfg.clone(),
            detected_backend: self.resolved_detected_backend(),
        };

        self.rt.spawn(async move {
            run_pipeline(paths, req, cancel, tx).await;
        });
    }

    fn request_cancel(&mut self) {
        if self.running && !self.cancelling {
            self.cancelling = true;
            self.stage_title = "Cancelando...".to_string();
            self.cancel_signal.cancel();
        }
    }

    fn poll_async(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.ui_rx.try_recv() {
            match msg {
                AsyncUiMsg::Inspected {
                    seq,
                    apply_metadata,
                    res,
                } => {
                    if seq != self.inspect_seq {
                        continue;
                    }
                    self.inspecting = false;
                    match res {
                        Ok(info) => {
                            if apply_metadata {
                                if !info.title.trim().is_empty() {
                                    self.book_title = info.title.clone();
                                }
                                if !info.author.trim().is_empty() {
                                    self.book_subtitle = info.author.clone();
                                }
                            }
                            if self.custom_cover_path.is_none() {
                                if let Some(cp) = &info.cover_preview {
                                    let _ = self.load_preview_texture(ctx, Path::new(&cp.file), true);
                                }
                            }
                            self.pdf_info = Some(info);
                        }
                        Err(e) => {
                            self.inspect_error = Some(e);
                        }
                    }
                }
                AsyncUiMsg::ConnectionTested(res) => {
                    self.testing_connection = false;
                    self.connection_status = Some(match res {
                        Ok(s) => (true, s),
                        Err(e) => (false, e),
                    });
                }
                AsyncUiMsg::OllamaModels(res) => match res {
                    Ok(models) => {
                        if let Some(first) = models.first() {
                            if self.cfg.ollama_model.trim().is_empty() {
                                self.cfg.ollama_model = first.clone();
                                self.mark_cfg_dirty();
                            }
                        }
                        self.ollama_models = models;
                        self.connection_status = Some((
                            true,
                            format!("{} modelos en Ollama", self.ollama_models.len()),
                        ));
                    }
                    Err(e) => {
                        self.connection_status = Some((false, e));
                    }
                },
                AsyncUiMsg::LmStudioModels(res) => match res {
                    Ok(models) => {
                        if let Some(first) = models.first() {
                            if self.cfg.lmstudio_model.trim().is_empty() {
                                self.cfg.lmstudio_model = first.clone();
                                self.mark_cfg_dirty();
                            }
                        }
                        self.lmstudio_models = models;
                        self.connection_status = Some((
                            true,
                            format!("{} modelos en LM Studio", self.lmstudio_models.len()),
                        ));
                    }
                    Err(e) => {
                        self.connection_status = Some((false, e));
                    }
                },
                AsyncUiMsg::AiDetected(report) => {
                    self.detecting_ai = false;
                    self.selected_auto_idx = 0;
                    self.detection = report;
                }
                AsyncUiMsg::UpdateChecked(res) => {
                    self.checking_update = false;
                    match res {
                        Ok(info) => {
                            let msg = if info.is_newer {
                                format!("Nueva versión disponible: {} ({})", info.tag, info.asset_name)
                            } else {
                                format!("Ya tienes la última versión (v{APP_VERSION}).")
                            };
                            self.updater_status = Some((true, msg));
                            self.latest_release = Some(info);
                        }
                        Err(e) => {
                            self.latest_release = None;
                            self.updater_status = Some((false, e));
                        }
                    }
                }
                AsyncUiMsg::AppImageActionDone(res) => {
                    self.updating_app = false;
                    self.updater_status = Some(match res {
                        Ok(s) => (true, s),
                        Err(e) => (false, e),
                    });
                }
            }
        }

        let mut finished = false;
        let mut should_prompt_save = false;
        if let Some(rx) = &mut self.pipeline_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    PipelineEvent::Log(line) => {
                        if self.logs.len() >= MAX_LOGS {
                            self.logs.pop_front();
                        }
                        self.logs.push_back(line);
                    }
                    PipelineEvent::Stage { title, progress } => {
                        if !self.cancelling {
                            self.stage_title = title;
                        }
                        self.progress = progress;
                    }
                    PipelineEvent::PhaseUpdate { phase, status } => {
                        self.phase_states[phase.index()] = status;
                        if phase == PhaseId::Translate && status == PhaseStatus::Active {
                            self.translate_started_at = Some(Instant::now());
                        }
                    }
                    PipelineEvent::UnitsPlan(plan) => {
                        self.unit_progress = plan;
                    }
                    PipelineEvent::UnitUpdate {
                        index,
                        status,
                        detail,
                    } => {
                        if let Some(u) = self.unit_progress.get_mut(index) {
                            u.status = status;
                            u.detail = detail;
                        }
                    }
                    PipelineEvent::ReadyToSave(result) => {
                        self.running = false;
                        self.cancelling = false;
                        self.progress = 1.0;
                        if let Some(st) = self.started_at {
                            self.finished_elapsed = Some(st.elapsed());
                        }
                        self.stage_title = format!(
                            "Listo · {:.1} MB · {} caps",
                            result.size_mb, result.chapters_done
                        );
                        self.ready_result = Some(result);
                        finished = true;
                        should_prompt_save = true;
                    }
                    PipelineEvent::Failed(err) => {
                        self.running = false;
                        self.cancelling = false;
                        if let Some(st) = self.started_at {
                            self.finished_elapsed = Some(st.elapsed());
                        }
                        for st in &mut self.phase_states {
                            if *st == PhaseStatus::Active {
                                *st = PhaseStatus::Error;
                            }
                        }
                        self.error_message = Some(err.clone());
                        self.stage_title = "Error en la traducción".to_string();
                        if self.logs.len() >= MAX_LOGS {
                            self.logs.pop_front();
                        }
                        self.logs.push_back(format!("ERROR: {err}"));
                        finished = true;
                    }
                    PipelineEvent::Cancelled => {
                        self.running = false;
                        self.cancelling = false;
                        if let Some(st) = self.started_at {
                            self.finished_elapsed = Some(st.elapsed());
                        }
                        self.stage_title = "Cancelado (puedes reanudar)".to_string();
                        if self.logs.len() >= MAX_LOGS {
                            self.logs.pop_front();
                        }
                        self.logs.push_back("Proceso cancelado.".to_string());
                        finished = true;
                    }
                }
            }
        }
        if finished {
            self.pipeline_rx = None;
        }
        if should_prompt_save {
            self.prompt_save_html();
        }
    }

    fn apply_zoom_delta(&mut self, ctx: &egui::Context, delta: f32) {
        let next = ((self.cfg.ui_zoom + delta) * 10.0).round() / 10.0;
        let clamped = next.clamp(0.7, 2.0);
        if (clamped - self.cfg.ui_zoom).abs() > 0.001 {
            self.cfg.ui_zoom = clamped;
            ctx.set_zoom_factor(self.cfg.ui_zoom);
            self.mark_cfg_dirty();
        }
    }

    fn reset_zoom(&mut self, ctx: &egui::Context) {
        if (self.cfg.ui_zoom - 1.0).abs() > 0.001 {
            self.cfg.ui_zoom = 1.0;
            ctx.set_zoom_factor(1.0);
            self.mark_cfg_dirty();
        }
    }

    fn handle_zoom_shortcuts(&mut self, ctx: &egui::Context) {
        let mut step: i32 = 0;
        let mut do_reset = false;
        let mut scroll_y: f32 = 0.0;

        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            if !ctrl {
                return;
            }
            let plus_key = i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals);
            let minus_key = i.key_pressed(egui::Key::Minus);
            if plus_key {
                step = 1;
            } else if minus_key {
                step = -1;
            } else if i.key_pressed(egui::Key::Num0) {
                do_reset = true;
            } else {
                // Fallback for layouts where Ctrl+'+' emits Text event instead of Key::Plus
                for ev in &i.events {
                    if let egui::Event::Text(t) = ev {
                        if t == "+" {
                            step = 1;
                        } else if t == "-" {
                            step = -1;
                        }
                    }
                }
            }
            scroll_y = i.raw_scroll_delta.y;
        });

        if scroll_y.abs() > 0.1 {
            self.scroll_zoom_accum += scroll_y;
            if self.scroll_zoom_accum >= 40.0 {
                step = 1;
                self.scroll_zoom_accum = 0.0;
            } else if self.scroll_zoom_accum <= -40.0 {
                step = -1;
                self.scroll_zoom_accum = 0.0;
            }
        } else {
            self.scroll_zoom_accum *= 0.85;
        }

        if do_reset {
            self.reset_zoom(ctx);
        } else if step > 0 {
            self.apply_zoom_delta(ctx, 0.1);
        } else if step < 0 {
            self.apply_zoom_delta(ctx, -0.1);
        }
    }

    fn format_duration(d: Duration) -> String {
        let secs = d.as_secs();
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        if h > 0 {
            format!("{h:02}:{m:02}:{s:02}")
        } else {
            format!("{m:02}:{s:02}")
        }
    }

    fn current_theme_name(&self) -> &'static str {
        THEMES
            .iter()
            .find(|t| t.id == self.cfg.default_theme)
            .map(|t| t.name)
            .unwrap_or("Claro clínico")
    }

    fn render_theme_grid(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui_kit::section_title(ui, "Tema de lectura");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(self.current_theme_name()).small().color(ui_kit::TEXT_SECONDARY))
                    .on_hover_text("El HTML final incluye un selector para cambiar entre los 12 temas");
            });
        });
        ui.add_space(6.0);

        let cols = 4;
        let spacing = 7.0;
        let cell_w = ((ui.available_width() - spacing * (cols as f32 - 1.0)) / cols as f32).max(84.0);
        egui::Grid::new("theme_grid_4x2")
            .num_columns(cols)
            .spacing([spacing, spacing])
            .show(ui, |ui| {
                for (i, t) in THEMES.iter().enumerate() {
                    let selected = self.cfg.default_theme == t.id;
                    let resp = ui_kit::theme_swatch_card(ui, t, selected, !self.running, cell_w);
                    if resp.clicked() && !self.running {
                        self.cfg.default_theme = t.id.to_string();
                        self.mark_cfg_dirty();
                    }
                    if i % cols == cols - 1 {
                        ui.end_row();
                    }
                }
            });
    }

    fn render_progress_window(&mut self, ctx: &egui::Context) {
        if !self.show_progress_window {
            return;
        }
        let mut open = self.show_progress_window;
        let mut hide_clicked = false;
        let mut trigger_save = false;
        let mut trigger_cancel = false;

        egui::Window::new("Progreso")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(Vec2::new(700.0, 520.0))
            .min_size(Vec2::new(500.0, 380.0))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                // Header: Title + Elapsed + ETA
                ui.horizontal(|ui| {
                    let title = if self.book_title.trim().is_empty() {
                        "Documento PDF".to_string()
                    } else {
                        self.book_title.clone()
                    };
                    ui.label(RichText::new(title).strong().size(15.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let elapsed = self
                            .finished_elapsed
                            .or_else(|| self.started_at.map(|s| s.elapsed()))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(Self::format_duration(elapsed))
                                .monospace()
                                .small()
                                .color(ui_kit::TEXT_SECONDARY),
                        );

                        if self.running && !self.unit_progress.is_empty() {
                            let fresh_done = self
                                .unit_progress
                                .iter()
                                .filter(|u| u.status == UnitStatus::Done)
                                .count();
                            let remaining = self
                                .unit_progress
                                .iter()
                                .filter(|u| matches!(u.status, UnitStatus::Pending | UnitStatus::Running))
                                .count();
                            if fresh_done > 0 && remaining > 0 {
                                if let Some(t_start) = self.translate_started_at {
                                    let per_unit = t_start.elapsed().as_secs_f64() / fresh_done as f64;
                                    let eta = Duration::from_secs_f64((per_unit * remaining as f64).max(1.0));
                                    ui.label(
                                        RichText::new(format!("~{} rest. ·", Self::format_duration(eta)))
                                            .monospace()
                                            .small()
                                            .color(ui_kit::ACCENT),
                                    );
                                }
                            }
                        }
                    });
                });

                ui.add_space(6.0);

                // Stage label + percentage + slim bar
                let pct = (self.progress * 100.0).clamp(0.0, 100.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&self.stage_title).small().color(ui_kit::TEXT_SECONDARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{pct:.0}%")).monospace().strong());
                    });
                });
                ui.add_space(3.0);
                let bar_color = if self.error_message.is_some() {
                    ui_kit::ERR
                } else if self.ready_result.is_some() {
                    ui_kit::OK
                } else {
                    ui_kit::ACCENT
                };
                ui_kit::slim_progress_bar(ui, self.progress, bar_color, ui.available_width(), 7.0);

                ui.add_space(10.0);

                // 6-phase pill stepper (3x2)
                egui::Frame::NONE
                    .fill(ui_kit::BG_INPUT)
                    .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        let col_w = ((ui.available_width() - 16.0) / 3.0).max(120.0);
                        egui::Grid::new("phases_grid")
                            .num_columns(3)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                for (idx, phase) in PhaseId::ALL.iter().enumerate() {
                                    let st = self.phase_states[phase.index()];
                                    let (bg, border) = if st == PhaseStatus::Active {
                                        (ui_kit::ACCENT_SOFT.gamma_multiply(0.55), Stroke::new(1.0, ui_kit::ACCENT))
                                    } else {
                                        (Color32::TRANSPARENT, Stroke::NONE)
                                    };
                                    egui::Frame::NONE
                                        .fill(bg)
                                        .stroke(border)
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(6, 3))
                                        .show(ui, |ui| {
                                            ui.set_min_width(col_w - 12.0);
                                            ui.horizontal(|ui| {
                                                match st {
                                                    PhaseStatus::Pending => {
                                                        ui_kit::icon_pending_ring(ui);
                                                        ui.label(RichText::new(phase.label()).small().color(ui_kit::TEXT_MUTED));
                                                    }
                                                    PhaseStatus::Active => {
                                                        ui.spinner();
                                                        ui.label(RichText::new(phase.label()).small().strong().color(Color32::WHITE));
                                                    }
                                                    PhaseStatus::Done => {
                                                        ui_kit::icon_check(ui, ui_kit::OK);
                                                        ui.label(RichText::new(phase.label()).small().color(ui_kit::OK));
                                                    }
                                                    PhaseStatus::Skipped => {
                                                        ui_kit::icon_dash(ui, ui_kit::TEXT_MUTED);
                                                        ui.label(RichText::new(phase.label()).small().color(ui_kit::TEXT_MUTED));
                                                    }
                                                    PhaseStatus::Error => {
                                                        ui_kit::icon_cross(ui, ui_kit::ERR);
                                                        ui.label(RichText::new(phase.label()).small().color(ui_kit::ERR));
                                                    }
                                                }
                                            });
                                        });
                                    if idx % 3 == 2 {
                                        ui.end_row();
                                    }
                                }
                            });
                    });

                ui.add_space(8.0);

                // Calm Error / Ready banner
                if let Some(err) = &self.error_message {
                    egui::Frame::NONE
                        .fill(ui_kit::ERR_BG)
                        .stroke(Stroke::new(1.0, ui_kit::ERR_BORDER))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(9))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui_kit::icon_cross(ui, ui_kit::ERR);
                                ui.label(RichText::new(err).small().color(ui_kit::TEXT_PRIMARY));
                            });
                        });
                    ui.add_space(8.0);
                }

                if let Some(res) = &self.ready_result {
                    egui::Frame::NONE
                        .fill(ui_kit::OK_BG)
                        .stroke(Stroke::new(1.0, ui_kit::OK_BORDER))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::same(9))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui_kit::icon_check(ui, ui_kit::OK);
                                ui.label(
                                    RichText::new(format!(
                                        "HTML generado · {:.1} MB · {} capítulos",
                                        res.size_mb, res.chapters_done
                                    ))
                                    .strong()
                                    .small()
                                    .color(ui_kit::TEXT_PRIMARY),
                                );
                            });
                            if let Some((ok, msg)) = &self.save_feedback {
                                ui.label(
                                    RichText::new(msg)
                                        .small()
                                        .color(if *ok { ui_kit::OK } else { ui_kit::WARN }),
                                );
                            }
                        });
                    ui.add_space(8.0);
                }

                // Scannable chapter list
                let total_u = self.unit_progress.len();
                let done_u = self
                    .unit_progress
                    .iter()
                    .filter(|u| matches!(u.status, UnitStatus::Done | UnitStatus::Resumed))
                    .count();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Capítulos").strong().small().color(ui_kit::TEXT_SECONDARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if total_u > 0 {
                            ui.label(
                                RichText::new(format!("{done_u} / {total_u}"))
                                    .monospace()
                                    .small()
                                    .color(ui_kit::TEXT_MUTED),
                            );
                        }
                    });
                });
                ui.add_space(4.0);

                egui::Frame::NONE
                    .fill(ui_kit::BG_INPUT)
                    .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("progress_units_scroll")
                            .max_height(185.0)
                            .show(ui, |ui| {
                                if self.unit_progress.is_empty() {
                                    ui.label(
                                        RichText::new("Extrayendo estructura del PDF...")
                                            .small()
                                            .color(ui_kit::TEXT_MUTED),
                                    );
                                } else {
                                    egui::Grid::new("units_table")
                                        .num_columns(4)
                                        .striped(true)
                                        .spacing([10.0, 5.0])
                                        .show(ui, |ui| {
                                            for u in &self.unit_progress {
                                                let cap_lbl = if u.total_parts > 1 {
                                                    format!("{:02}·{}/{}", u.cap, u.part, u.total_parts)
                                                } else {
                                                    format!("{:02}", u.cap)
                                                };
                                                ui.label(
                                                    RichText::new(cap_lbl)
                                                        .monospace()
                                                        .small()
                                                        .color(ui_kit::TEXT_MUTED),
                                                );
                                                let short_t: String = u.title_en.chars().take(40).collect();
                                                ui.label(RichText::new(short_t).small())
                                                    .on_hover_text(&u.title_en);
                                                ui.horizontal(|ui| match u.status {
                                                    UnitStatus::Pending => {
                                                        ui_kit::icon_pending_ring(ui);
                                                        ui.label(RichText::new("Pendiente").small().color(ui_kit::TEXT_MUTED));
                                                    }
                                                    UnitStatus::Running => {
                                                        ui.spinner();
                                                        ui.label(RichText::new("Traduciendo").small().strong().color(ui_kit::ACCENT));
                                                    }
                                                    UnitStatus::Done => {
                                                        ui_kit::icon_check(ui, ui_kit::OK);
                                                        ui.label(RichText::new("Listo").small().color(ui_kit::OK));
                                                    }
                                                    UnitStatus::Resumed => {
                                                        ui_kit::icon_resumed(ui, ui_kit::TEAL);
                                                        ui.label(RichText::new("Reanudado").small().color(ui_kit::TEAL));
                                                    }
                                                    UnitStatus::Error => {
                                                        ui_kit::icon_cross(ui, ui_kit::ERR);
                                                        ui.label(RichText::new("Error").small().color(ui_kit::ERR));
                                                    }
                                                });
                                                ui.label(
                                                    RichText::new(&u.detail)
                                                        .small()
                                                        .color(ui_kit::TEXT_MUTED),
                                                );
                                                ui.end_row();
                                            }
                                        });
                                }
                            });
                    });

                ui.add_space(6.0);

                // Collapsible virtualized technical log
                let log_header = format!("Registro técnico ({})", self.logs.len());
                egui::CollapsingHeader::new(RichText::new(log_header).small().color(ui_kit::TEXT_SECONDARY))
                    .id_salt("progress_log_collapse")
                    .default_open(false)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui_kit::ghost_button(ui, !self.logs.is_empty(), "Copiar").clicked() {
                                    let joined: String = self
                                        .logs
                                        .iter()
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join("\n");
                                    ctx.copy_text(joined);
                                }
                            });
                        });
                        egui::Frame::NONE
                            .fill(ui_kit::BG_INPUT)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(6))
                            .show(ui, |ui| {
                                let total_rows = self.logs.len();
                                egui::ScrollArea::vertical()
                                    .id_salt("progress_win_log")
                                    .max_height(120.0)
                                    .stick_to_bottom(true)
                                    .show_rows(ui, 15.0, total_rows, |ui, range| {
                                        for idx in range {
                                            if let Some(line) = self.logs.get(idx) {
                                                ui.label(
                                                    RichText::new(line)
                                                        .monospace()
                                                        .size(10.5)
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                            }
                                        }
                                    });
                            });
                    });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);

                // Window footer
                ui.horizontal(|ui| {
                    if self.running {
                        let lbl = if self.cancelling { "Cancelando..." } else { "Cancelar" };
                        if ui_kit::danger_button(ui, !self.cancelling, lbl).clicked() {
                            trigger_cancel = true;
                        }
                    } else if self.ready_result.is_some() {
                        if ui_kit::primary_button(ui, true, "Guardar HTML...", Vec2::new(135.0, 28.0)).clicked() {
                            trigger_save = true;
                        }
                        if let Some(saved) = &self.saved_html_path {
                            if ui_kit::secondary_button(ui, true, "Abrir HTML").clicked() {
                                let _ = open::that(saved);
                            }
                            if let Some(dir) = saved.parent() {
                                if ui_kit::secondary_button(ui, true, "Carpeta").clicked() {
                                    let _ = open::that(dir);
                                }
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::ghost_button(ui, true, "Ocultar").clicked() {
                            hide_clicked = true;
                        }
                    });
                });
            });

        self.show_progress_window = open && !hide_clicked;
        if trigger_cancel {
            self.request_cancel();
        }
        if trigger_save {
            self.prompt_save_html();
        }
    }

    fn render_about_window(&mut self, ctx: &egui::Context) {
        if !self.show_about_window {
            return;
        }
        let mut open = self.show_about_window;
        let mut close_clicked = false;
        let mut trigger_check = false;
        let mut trigger_install_local = false;
        let mut trigger_download_update = false;

        egui::Window::new("Acerca de")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(470.0)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Traductor PDF a HTML")
                            .strong()
                            .size(16.0)
                            .color(ui_kit::TEXT_PRIMARY),
                    );
                    egui::Frame::NONE
                        .fill(ui_kit::ACCENT_SOFT)
                        .stroke(Stroke::new(1.0, ui_kit::ACCENT))
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("v{APP_VERSION}"))
                                    .monospace()
                                    .size(11.0)
                                    .color(Color32::WHITE),
                            );
                        });
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Convierte libros y documentos PDF en ediciones HTML autocontenidas con figuras, tablas, 12 temas editoriales y guías clínicas.")
                        .small()
                        .color(ui_kit::TEXT_SECONDARY),
                );

                ui.add_space(10.0);

                // Author card
                egui::Frame::NONE
                    .fill(ui_kit::BG_INPUT)
                    .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(11))
                    .show(ui, |ui| {
                        egui::Grid::new("about_author_grid")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Autor").small().color(ui_kit::TEXT_MUTED));
                                ui.label(RichText::new(APP_AUTHOR).strong().color(ui_kit::TEXT_PRIMARY));
                                ui.end_row();

                                ui.label(RichText::new("Correo").small().color(ui_kit::TEXT_MUTED));
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(APP_EMAIL).monospace().small().color(ui_kit::ACCENT));
                                    if ui_kit::ghost_button(ui, true, "Copiar").clicked() {
                                        ctx.copy_text(APP_EMAIL.to_string());
                                        self.updater_status = Some((true, "Correo copiado al portapapeles.".to_string()));
                                    }
                                    if ui_kit::ghost_button(ui, true, "Escribir").clicked() {
                                        let _ = open::that(format!("mailto:{APP_EMAIL}"));
                                    }
                                });
                                ui.end_row();
                            });
                    });

                ui.add_space(10.0);

                // AppImage installation & GitHub updates card
                egui::Frame::NONE
                    .fill(ui_kit::BG_INPUT)
                    .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(11))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("Instalación y actualizaciones (appimage-setup)")
                                .strong()
                                .small()
                                .color(ui_kit::TEXT_PRIMARY),
                        );
                        ui.add_space(6.0);

                        ui.horizontal(|ui| {
                            ui.label(RichText::new("GitHub").small().color(ui_kit::TEXT_SECONDARY));
                            if ui
                                .add_enabled(
                                    !self.checking_update && !self.updating_app,
                                    egui::TextEdit::singleline(&mut self.cfg.github_repo)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("usuario/repositorio"),
                                )
                                .changed()
                            {
                                self.mark_cfg_dirty();
                            }
                        });

                        ui.add_space(7.0);
                        let busy = self.checking_update || self.updating_app;
                        ui.horizontal_wrapped(|ui| {
                            if ui_kit::secondary_button(ui, !busy, "Instalar en el menú")
                                .on_hover_text("Instala la .AppImage en ~/AppImages y crea el acceso en el menú del sistema")
                                .clicked()
                            {
                                trigger_install_local = true;
                            }
                            if ui_kit::secondary_button(ui, !busy, "Buscar actualización")
                                .on_hover_text("Consulta el último release en GitHub Releases")
                                .clicked()
                            {
                                trigger_check = true;
                            }
                            if let Some(rel) = &self.latest_release {
                                if rel.is_newer {
                                    let btn_lbl = format!("Actualizar a {}", rel.tag);
                                    if ui_kit::primary_button(ui, !busy, &btn_lbl, Vec2::new(140.0, 26.0)).clicked() {
                                        trigger_download_update = true;
                                    }
                                }
                                if !rel.html_url.is_empty()
                                    && ui_kit::ghost_button(ui, true, "Ver release").clicked()
                                {
                                    let _ = open::that(&rel.html_url);
                                }
                            }
                        });

                        if self.checking_update {
                            ui.add_space(5.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new("Consultando GitHub Releases...").small().color(ui_kit::TEXT_SECONDARY));
                            });
                        } else if self.updating_app {
                            ui.add_space(5.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new("Instalando / actualizando AppImage...").small().color(ui_kit::TEXT_SECONDARY));
                            });
                        } else if let Some((ok, msg)) = &self.updater_status {
                            ui.add_space(5.0);
                            ui.horizontal(|ui| {
                                if *ok {
                                    ui_kit::icon_check(ui, ui_kit::OK);
                                } else {
                                    ui_kit::icon_cross(ui, ui_kit::ERR);
                                }
                                ui.label(
                                    RichText::new(msg)
                                        .small()
                                        .color(if *ok { ui_kit::OK } else { ui_kit::ERR }),
                                );
                            });
                        }
                    });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::ghost_button(ui, true, "Cerrar").clicked() {
                            close_clicked = true;
                        }
                    });
                });
            });

        self.show_about_window = open && !close_clicked;

        if trigger_check {
            self.cfg.save();
            self.checking_update = true;
            self.updater_status = None;
            let repo = self.cfg.github_repo.clone();
            let tx = self.ui_tx.clone();
            self.rt.spawn(async move {
                let res = check_github_release(&repo, APP_VERSION).await;
                let _ = tx.send(AsyncUiMsg::UpdateChecked(res));
            });
        }

        if trigger_install_local {
            let target = current_appimage_path().or_else(|| {
                rfd::FileDialog::new()
                    .set_title("Seleccionar archivo .AppImage para instalar")
                    .add_filter("AppImage", &["AppImage", "appimage"])
                    .pick_file()
            });
            if let Some(app_path) = target {
                self.updating_app = true;
                self.updater_status = None;
                let tx = self.ui_tx.clone();
                self.rt.spawn(async move {
                    let res = install_appimage_file(&app_path, false).await;
                    let _ = tx.send(AsyncUiMsg::AppImageActionDone(res));
                });
            } else {
                self.updater_status = Some((
                    false,
                    "No se seleccionó ninguna .AppImage para instalar.".to_string(),
                ));
            }
        }

        if trigger_download_update {
            if let Some(rel) = self.latest_release.clone() {
                self.updating_app = true;
                self.updater_status = None;
                let tx = self.ui_tx.clone();
                self.rt.spawn(async move {
                    let res = download_and_install_release(rel).await;
                    let _ = tx.send(AsyncUiMsg::AppImageActionDone(res));
                });
            }
        }
    }
}

impl eframe::App for TraductorApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cancel_signal.cancel();
        self.cfg.save();
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_zoom_shortcuts(ctx);
        self.flush_cfg_if_due();
        self.poll_async(ctx);
        if self.running
            || self.inspecting
            || self.testing_connection
            || self.detecting_ai
            || self.checking_update
            || self.updating_app
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        // Drag & drop PDF anywhere on the window
        let file_hovered = !self.running && ctx.input(|i| !i.raw.hovered_files.is_empty());
        if !self.running {
            let dropped: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|f| f.path.clone())
                    .collect()
            });
            for p in dropped {
                if p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("pdf"))
                    .unwrap_or(false)
                {
                    self.select_pdf(p);
                    break;
                }
            }
        }

        // ================= TOP HEADER =================
        egui::TopBottomPanel::top("header")
            .frame(
                egui::Frame::NONE
                    .fill(ui_kit::BG_CANVAS)
                    .inner_margin(Margin::symmetric(16, 9))
                    .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Traductor PDF a HTML")
                            .strong()
                            .size(14.5)
                            .color(ui_kit::TEXT_PRIMARY),
                    );
                    egui::Frame::NONE
                        .fill(ui_kit::BG_SURFACE_ALT)
                        .corner_radius(CornerRadius::same(5))
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!("v{APP_VERSION}"))
                                    .monospace()
                                    .size(10.5)
                                    .color(ui_kit::TEXT_MUTED),
                            );
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        match &self.paths {
                            Ok(p) => {
                                let hover = format!(
                                    "Python: {}\nScripts: {}",
                                    p.python_bin.display(),
                                    p.scripts_dir.display()
                                );
                                ui.label(RichText::new("Motor listo").small().color(ui_kit::TEXT_SECONDARY))
                                    .on_hover_text(&hover);
                                ui_kit::status_dot(ui, ui_kit::OK, true);
                            }
                            Err(e) => {
                                ui.label(RichText::new("Sin motor").small().color(ui_kit::ERR))
                                    .on_hover_text(e);
                                ui_kit::status_dot(ui, ui_kit::ERR, false);
                            }
                        }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);

                        // Compact zoom pill
                        egui::Frame::NONE
                            .fill(ui_kit::BG_SURFACE)
                            .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(3, 1))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let zoom_pct = (self.cfg.ui_zoom * 100.0).round() as i32;
                                if ui_kit::ghost_button(ui, true, "+")
                                    .on_hover_text("Aumentar zoom (Ctrl +)")
                                    .clicked()
                                {
                                    self.apply_zoom_delta(ctx, 0.1);
                                }
                                if ui_kit::ghost_button(ui, true, &format!("{zoom_pct}%"))
                                    .on_hover_text("Restablecer 100% (Ctrl 0)")
                                    .clicked()
                                {
                                    self.reset_zoom(ctx);
                                }
                                if ui_kit::ghost_button(ui, true, "-")
                                    .on_hover_text("Disminuir zoom (Ctrl -)")
                                    .clicked()
                                {
                                    self.apply_zoom_delta(ctx, -0.1);
                                }
                            });

                        ui.add_space(4.0);
                        if ui_kit::ghost_button(ui, true, "Acerca de")
                            .on_hover_text("Autor, instalación con appimage-setup y actualizaciones desde GitHub")
                            .clicked()
                        {
                            self.show_about_window = true;
                        }
                    });
                });
            });

        // ================= BOTTOM ACTION BAR =================
        egui::TopBottomPanel::bottom("footer")
            .frame(
                egui::Frame::NONE
                    .fill(ui_kit::BG_CANVAS)
                    .inner_margin(Margin::symmetric(16, 10))
                    .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.running {
                        let pct = (self.progress * 100.0).clamp(0.0, 100.0);
                        ui_kit::slim_progress_bar(ui, self.progress, ui_kit::ACCENT, 180.0, 6.0);
                        ui.label(
                            RichText::new(format!("{pct:.0}%"))
                                .monospace()
                                .small()
                                .strong(),
                        );
                        ui.label(
                            RichText::new(&self.stage_title)
                                .small()
                                .color(ui_kit::TEXT_SECONDARY),
                        );
                    } else if let Some(info) = &self.pdf_info {
                        ui.label(
                            RichText::new(format!(
                                "{} págs · {} caps · {}",
                                info.num_pages,
                                info.num_chapters,
                                self.current_theme_name()
                            ))
                            .small()
                            .color(ui_kit::TEXT_MUTED),
                        );
                    } else {
                        ui.label(
                            RichText::new("Selecciona o arrastra un PDF para comenzar")
                                .small()
                                .color(ui_kit::TEXT_MUTED),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.running {
                            let lbl = if self.cancelling { "Cancelando..." } else { "Cancelar" };
                            if ui_kit::danger_button(ui, !self.cancelling, lbl).clicked() {
                                self.request_cancel();
                            }
                        } else {
                            let ai_ready =
                                self.cfg.provider != ProviderKind::Auto || !self.detecting_ai;
                            let can_start = self.pdf_path.is_some()
                                && self.paths.is_ok()
                                && !self.inspecting
                                && ai_ready;
                            if ui_kit::primary_button(
                                ui,
                                can_start,
                                "Traducir a HTML",
                                Vec2::new(158.0, 32.0),
                            )
                            .clicked()
                            {
                                self.start_translation();
                            }
                        }

                        if self.has_progress_session
                            && ui_kit::secondary_button(ui, true, "Ver progreso").clicked()
                        {
                            self.show_progress_window = true;
                        }
                    });
                });
            });

        // ================= CENTRAL WORKSPACE =================
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui_kit::BG_CANVAS).inner_margin(Margin::same(16)))
            .show(ctx, |ui| {
                // Conditional error / ready banners
                if let Err(e) = &self.paths {
                    egui::Frame::NONE
                        .fill(ui_kit::ERR_BG)
                        .stroke(Stroke::new(1.0, ui_kit::ERR_BORDER))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui_kit::icon_cross(ui, ui_kit::ERR);
                                ui.label(RichText::new(e).small().color(ui_kit::TEXT_PRIMARY));
                            });
                        });
                    ui.add_space(10.0);
                }

                if let Some(res) = self.ready_result.clone() {
                    egui::Frame::NONE
                        .fill(ui_kit::OK_BG)
                        .stroke(Stroke::new(1.0, ui_kit::OK_BORDER))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui_kit::icon_check(ui, ui_kit::OK);
                                ui.label(
                                    RichText::new(format!(
                                        "HTML listo · {:.1} MB · {} capítulos",
                                        res.size_mb, res.chapters_done
                                    ))
                                    .strong()
                                    .small()
                                    .color(ui_kit::TEXT_PRIMARY),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if let Some(saved) = &self.saved_html_path {
                                        if let Some(dir) = saved.parent() {
                                            if ui_kit::secondary_button(ui, true, "Carpeta").clicked() {
                                                let _ = open::that(dir);
                                            }
                                        }
                                        if ui_kit::secondary_button(ui, true, "Abrir").clicked() {
                                            let _ = open::that(saved);
                                        }
                                    }
                                    if ui_kit::primary_button(ui, true, "Guardar HTML...", Vec2::new(124.0, 26.0)).clicked() {
                                        self.prompt_save_html();
                                    }
                                });
                            });
                            if let Some((ok, msg)) = &self.save_feedback {
                                ui.label(
                                    RichText::new(msg)
                                        .small()
                                        .color(if *ok { ui_kit::OK } else { ui_kit::WARN }),
                                );
                            }
                        });
                    ui.add_space(10.0);
                }

                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.columns(2, |cols| {
                        // ================= LEFT COLUMN: DOCUMENTO, PORTADA, TEMA =================
                        ui_kit::card(&mut cols[0], |ui| {
                            ui.horizontal(|ui| {
                                ui_kit::section_title(ui, "Documento");
                                if self.pdf_path.is_some() {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui_kit::ghost_button(ui, !self.running, "Cambiar").clicked() {
                                            if let Some(path) = rfd::FileDialog::new()
                                                .set_title("Seleccionar PDF")
                                                .add_filter("PDF", &["pdf"])
                                                .pick_file()
                                            {
                                                self.select_pdf(path);
                                            }
                                        }
                                    });
                                }
                            });
                            ui.add_space(6.0);

                            if let Some(pdf) = &self.pdf_path.clone() {
                                let fname = pdf
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("documento.pdf");
                                ui.label(RichText::new(fname).strong().size(13.0))
                                    .on_hover_text(pdf.display().to_string());

                                ui.horizontal(|ui| {
                                    if self.inspecting {
                                        ui.spinner();
                                        ui.label(RichText::new("Analizando...").small().color(ui_kit::TEXT_SECONDARY));
                                    } else if let Some(err) = &self.inspect_error {
                                        ui_kit::icon_cross(ui, ui_kit::ERR);
                                        ui.label(RichText::new(err).small().color(ui_kit::ERR));
                                    } else if let Some(info) = &self.pdf_info {
                                        ui_kit::status_dot(ui, ui_kit::OK, false);
                                        ui.label(
                                            RichText::new(format!(
                                                "{} págs · {} capítulos",
                                                info.num_pages, info.num_chapters
                                            ))
                                            .small()
                                            .color(ui_kit::TEXT_SECONDARY),
                                        )
                                        .on_hover_text("El PDF original solo se lee y nunca se borra");
                                    }
                                });

                                ui.add_space(6.0);
                                ui.add_enabled(
                                    !self.running,
                                    egui::TextEdit::singleline(&mut self.book_title)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Título del HTML en español"),
                                );

                                ui.add_space(4.0);
                                egui::CollapsingHeader::new(
                                    RichText::new("Metadatos editoriales")
                                        .small()
                                        .color(ui_kit::TEXT_SECONDARY),
                                )
                                .id_salt("meta_collapse")
                                .default_open(false)
                                .show(ui, |ui| {
                                    egui::Grid::new("meta_grid")
                                        .num_columns(2)
                                        .spacing([8.0, 6.0])
                                        .show(ui, |ui| {
                                            ui.label(RichText::new("Subtítulo").small().color(ui_kit::TEXT_SECONDARY));
                                            ui.add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.book_subtitle)
                                                    .desired_width(f32::INFINITY)
                                                    .hint_text("Autores · Editorial · Edición"),
                                            );
                                            ui.end_row();

                                            ui.label(RichText::new("Etiqueta").small().color(ui_kit::TEXT_SECONDARY));
                                            ui.add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.book_kicker)
                                                    .desired_width(f32::INFINITY),
                                            );
                                            ui.end_row();
                                        });
                                });
                            } else if ui_kit::pdf_dropzone(ui, !self.running, file_hovered).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title("Seleccionar PDF")
                                    .add_filter("PDF", &["pdf"])
                                    .pick_file()
                                {
                                    self.select_pdf(path);
                                }
                            }
                        });

                        cols[0].add_space(10.0);

                        // Cover Card
                        ui_kit::card(&mut cols[0], |ui| {
                            ui.horizontal(|ui| {
                                ui_kit::section_title(ui, "Portada");
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let changed = ui_kit::segmented_control(
                                        ui,
                                        !self.running,
                                        &mut self.cfg.cover_mode,
                                        &[
                                            (CoverMode::PdfImage, "Imagen", "Portada con imagen del PDF o archivo propio"),
                                            (CoverMode::EditorialOnly, "Editorial", "Solo título y estadísticas, sin imagen"),
                                            (CoverMode::None, "Ninguna", "Abrir directo en índice y capítulos"),
                                        ],
                                    );
                                    if changed {
                                        self.mark_cfg_dirty();
                                    }
                                });
                            });

                            if self.cfg.cover_mode != CoverMode::None {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        if self.cfg.cover_mode == CoverMode::PdfImage {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("Página").small().color(ui_kit::TEXT_SECONDARY));
                                                let max_p = self
                                                    .pdf_info
                                                    .as_ref()
                                                    .map(|i| i.num_pages.max(1))
                                                    .unwrap_or(999);
                                                let dv = ui.add_enabled(
                                                    !self.running && self.custom_cover_path.is_none(),
                                                    egui::DragValue::new(&mut self.cover_page)
                                                        .range(1..=max_p),
                                                );
                                                // Debounce inspect until drag stops or Enter/focus loss
                                                if (dv.drag_stopped() || dv.lost_focus())
                                                    && self.cover_page != self.last_inspected_cover_page
                                                    && self.pdf_path.is_some()
                                                {
                                                    self.trigger_inspect(false);
                                                }

                                                if let Some(custom) = &self.custom_cover_path.clone() {
                                                    let cname = custom
                                                        .file_name()
                                                        .and_then(|s| s.to_str())
                                                        .unwrap_or("imagen");
                                                    ui.label(RichText::new(cname).small().color(ui_kit::ACCENT));
                                                    if ui_kit::ghost_button(ui, !self.running, "x")
                                                        .on_hover_text("Volver a página del PDF")
                                                        .clicked()
                                                    {
                                                        self.custom_cover_path = None;
                                                        self.cover_error = None;
                                                        self.trigger_inspect(false);
                                                    }
                                                } else if ui_kit::secondary_button(ui, !self.running, "Imagen propia...").clicked() {
                                                    if let Some(img) = rfd::FileDialog::new()
                                                        .set_title("Elegir imagen de portada")
                                                        .add_filter("Imágenes", &["png", "jpg", "jpeg", "webp"])
                                                        .pick_file()
                                                    {
                                                        match self.load_preview_texture(ctx, &img, true) {
                                                            Ok(()) => {
                                                                self.custom_cover_path = Some(img);
                                                                self.cover_error = None;
                                                            }
                                                            Err(e) => {
                                                                self.cover_error = Some(e);
                                                            }
                                                        }
                                                    }
                                                }
                                            });
                                            if let Some(err) = &self.cover_error {
                                                ui.label(RichText::new(err).small().color(ui_kit::ERR));
                                            }
                                            ui.add_space(4.0);
                                        }

                                        if ui
                                            .add_enabled(
                                                !self.running,
                                                egui::Checkbox::new(&mut self.cfg.show_ecg_line, "Trazado ECG"),
                                            )
                                            .changed()
                                        {
                                            self.mark_cfg_dirty();
                                        }
                                    });

                                    if self.cfg.cover_mode == CoverMode::PdfImage {
                                        if let Some(tex) = &self.cover_texture {
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                let sz = tex.size_vec2();
                                                let scale = (68.0 / sz.x.max(1.0)).min(92.0 / sz.y.max(1.0));
                                                egui::Frame::NONE
                                                    .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                                                    .corner_radius(CornerRadius::same(5))
                                                    .show(ui, |ui| {
                                                        ui.add(egui::Image::new((tex.id(), sz * scale)).corner_radius(4.0));
                                                    });
                                            });
                                        }
                                    }
                                });
                            }
                        });

                        cols[0].add_space(10.0);

                        // Theme Card (4x2 visual mini-previews)
                        ui_kit::card(&mut cols[0], |ui| {
                            self.render_theme_grid(ui);
                        });

                        // ================= RIGHT COLUMN: MOTOR DE IA, GUÍAS Y OPCIONES =================
                        ui_kit::card(&mut cols[1], |ui| {
                            ui.horizontal(|ui| {
                                ui_kit::section_title(ui, "Motor de IA");
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if self.testing_connection {
                                        ui.spinner();
                                    } else if ui_kit::ghost_button(ui, !self.running, "Probar")
                                        .on_hover_text("Probar conexión con el motor activo")
                                        .clicked()
                                    {
                                        self.cfg.save();
                                        self.testing_connection = true;
                                        self.connection_status = None;
                                        let cfg = self.cfg.clone();
                                        let detected = self.resolved_detected_backend();
                                        let tx = self.ui_tx.clone();
                                        self.rt.spawn(async move {
                                            let res = match LlmClient::new(cfg, detected) {
                                                Ok(c) => c.test_connection().await,
                                                Err(e) => Err(e),
                                            };
                                            let _ = tx.send(AsyncUiMsg::ConnectionTested(res));
                                        });
                                    }
                                    if ui_kit::ghost_button(
                                        ui,
                                        !self.running && !self.detecting_ai,
                                        "Reescanear",
                                    )
                                    .on_hover_text("Buscar herramientas de IA instaladas")
                                    .clicked()
                                    {
                                        self.trigger_ai_detection();
                                    }
                                });
                            });
                            ui.add_space(6.0);

                            // Compact 1-line status strip
                            if self.detecting_ai {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(RichText::new("Detectando IA...").small().color(ui_kit::TEXT_SECONDARY));
                                });
                                ui.add_space(4.0);
                            } else if self.cfg.provider == ProviderKind::Auto {
                                if let Some(active) = self.resolved_detected_backend() {
                                    egui::Frame::NONE
                                        .fill(ui_kit::OK_BG)
                                        .stroke(Stroke::new(1.0, ui_kit::OK_BORDER))
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui_kit::status_dot(ui, ui_kit::OK, true);
                                                ui.label(
                                                    RichText::new(&active.label)
                                                        .strong()
                                                        .small()
                                                        .color(Color32::WHITE),
                                                );
                                                ui.label(
                                                    RichText::new("· listo")
                                                        .small()
                                                        .color(ui_kit::OK),
                                                );
                                            });
                                        })
                                        .response
                                        .on_hover_text(&active.detail);

                                    if self.detection.backends.len() > 1 {
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            for (idx, b) in self.detection.backends.iter().enumerate() {
                                                let sel = idx == self.selected_auto_idx;
                                                if ui
                                                    .add_enabled(
                                                        !self.running,
                                                        egui::Button::new(RichText::new(&b.label).small())
                                                            .selected(sel),
                                                    )
                                                    .clicked()
                                                {
                                                    self.selected_auto_idx = idx;
                                                    self.connection_status = None;
                                                }
                                            }
                                        });
                                    }
                                } else {
                                    egui::Frame::NONE
                                        .fill(ui_kit::WARN_BG)
                                        .stroke(Stroke::new(1.0, ui_kit::WARN_BORDER))
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui_kit::status_dot(ui, ui_kit::WARN, false);
                                                ui.label(
                                                    RichText::new("Sin IA local detectada — elige un proveedor abajo")
                                                        .small()
                                                        .color(ui_kit::WARN),
                                                );
                                            });
                                        })
                                        .response
                                        .on_hover_text("Instala Antigravity, Gemini CLI, Claude, Codex, Ollama o LM Studio, o usa una API Key");
                                }
                                ui.add_space(6.0);
                            }

                            // Provider selector
                            let prev_prov = self.cfg.provider;
                            ui.add_enabled_ui(!self.running, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Proveedor").small().color(ui_kit::TEXT_SECONDARY));
                                    egui::ComboBox::from_id_salt("provider_combo")
                                        .width((ui.available_width() - 8.0).max(160.0))
                                        .selected_text(self.cfg.provider.short_label())
                                        .show_ui(ui, |ui| {
                                            for pk in [
                                                ProviderKind::Auto,
                                                ProviderKind::AntigravityCli,
                                                ProviderKind::GeminiCli,
                                                ProviderKind::ClaudeCli,
                                                ProviderKind::CodexCli,
                                                ProviderKind::Ollama,
                                                ProviderKind::LmStudio,
                                                ProviderKind::Gemini,
                                                ProviderKind::OpenAiCompatible,
                                            ] {
                                                ui.selectable_value(&mut self.cfg.provider, pk, pk.short_label())
                                                    .on_hover_text(pk.label());
                                            }
                                        });
                                });
                            });
                            if self.cfg.provider != prev_prov {
                                self.connection_status = None;
                                self.mark_cfg_dirty();
                            }

                            // Provider-specific fields (strictly minimal)
                            match self.cfg.provider {
                                ProviderKind::Auto => {
                                    if let Some(b) = self.resolved_detected_backend() {
                                        if b.kind.is_cli() {
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("Modelo").small().color(ui_kit::TEXT_SECONDARY));
                                                if ui
                                                    .add_enabled(
                                                        !self.running,
                                                        egui::TextEdit::singleline(&mut self.cfg.cli_model)
                                                            .desired_width(f32::INFINITY)
                                                            .hint_text("Por defecto"),
                                                    )
                                                    .changed()
                                                {
                                                    self.mark_cfg_dirty();
                                                }
                                            });
                                        }
                                    }
                                }
                                ProviderKind::AntigravityCli
                                | ProviderKind::GeminiCli
                                | ProviderKind::ClaudeCli
                                | ProviderKind::CodexCli => {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        if let Some(b) = self.detection.find_kind(self.cfg.provider) {
                                            ui_kit::status_dot(ui, ui_kit::OK, false);
                                            ui.label(RichText::new("Detectado").small().color(ui_kit::OK))
                                                .on_hover_text(&b.detail);
                                        } else {
                                            ui_kit::status_dot(ui, ui_kit::WARN, false);
                                            ui.label(RichText::new("No encontrado").small().color(ui_kit::WARN));
                                        }
                                        ui.add_space(8.0);
                                        if ui
                                            .add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.cfg.cli_model)
                                                    .desired_width(f32::INFINITY)
                                                    .hint_text("Modelo (por defecto)"),
                                            )
                                            .changed()
                                        {
                                            self.mark_cfg_dirty();
                                        }
                                    });
                                }
                                ProviderKind::LmStudio => {
                                    ui.add_space(6.0);
                                    egui::Grid::new("lm_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                        ui.label(RichText::new("URL").small().color(ui_kit::TEXT_SECONDARY));
                                        if ui
                                            .add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.cfg.lmstudio_base_url)
                                                    .desired_width(f32::INFINITY),
                                            )
                                            .changed()
                                        {
                                            self.mark_cfg_dirty();
                                        }
                                        ui.end_row();

                                        ui.label(RichText::new("Modelo").small().color(ui_kit::TEXT_SECONDARY));
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add_enabled(
                                                    !self.running,
                                                    egui::TextEdit::singleline(&mut self.cfg.lmstudio_model)
                                                        .desired_width(160.0)
                                                        .hint_text("Automático"),
                                                )
                                                .changed()
                                            {
                                                self.mark_cfg_dirty();
                                            }
                                            if ui_kit::secondary_button(ui, !self.running, "Detectar").clicked() {
                                                let url = self.cfg.lmstudio_base_url.clone();
                                                let tx = self.ui_tx.clone();
                                                self.rt.spawn(async move {
                                                    let _ = tx.send(AsyncUiMsg::LmStudioModels(
                                                        LlmClient::list_lmstudio_models(&url).await,
                                                    ));
                                                });
                                            }
                                        });
                                        ui.end_row();
                                    });
                                    if !self.lmstudio_models.is_empty() {
                                        let mut picked = None;
                                        ui.horizontal_wrapped(|ui| {
                                            for m in &self.lmstudio_models {
                                                if ui
                                                    .add_enabled(!self.running, egui::Button::new(RichText::new(m).small()))
                                                    .clicked()
                                                {
                                                    picked = Some(m.clone());
                                                }
                                            }
                                        });
                                        if let Some(m) = picked {
                                            self.cfg.lmstudio_model = m;
                                            self.mark_cfg_dirty();
                                        }
                                    }
                                }
                                ProviderKind::Ollama => {
                                    ui.add_space(6.0);
                                    egui::Grid::new("ol_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                        ui.label(RichText::new("URL").small().color(ui_kit::TEXT_SECONDARY));
                                        if ui
                                            .add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.cfg.ollama_base_url)
                                                    .desired_width(f32::INFINITY),
                                            )
                                            .changed()
                                        {
                                            self.mark_cfg_dirty();
                                        }
                                        ui.end_row();

                                        ui.label(RichText::new("Modelo").small().color(ui_kit::TEXT_SECONDARY));
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add_enabled(
                                                    !self.running,
                                                    egui::TextEdit::singleline(&mut self.cfg.ollama_model)
                                                        .desired_width(160.0),
                                                )
                                                .changed()
                                            {
                                                self.mark_cfg_dirty();
                                            }
                                            if ui_kit::secondary_button(ui, !self.running, "Detectar").clicked() {
                                                let url = self.cfg.ollama_base_url.clone();
                                                let tx = self.ui_tx.clone();
                                                self.rt.spawn(async move {
                                                    let _ = tx.send(AsyncUiMsg::OllamaModels(
                                                        LlmClient::list_ollama_models(&url).await,
                                                    ));
                                                });
                                            }
                                        });
                                        ui.end_row();
                                    });
                                    if !self.ollama_models.is_empty() {
                                        let mut picked = None;
                                        ui.horizontal_wrapped(|ui| {
                                            for m in &self.ollama_models {
                                                if ui
                                                    .add_enabled(!self.running, egui::Button::new(RichText::new(m).small()))
                                                    .clicked()
                                                {
                                                    picked = Some(m.clone());
                                                }
                                            }
                                        });
                                        if let Some(m) = picked {
                                            self.cfg.ollama_model = m;
                                            self.mark_cfg_dirty();
                                        }
                                    }
                                }
                                ProviderKind::Gemini => {
                                    ui.add_space(6.0);
                                    egui::Grid::new("gem_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                        ui.label(RichText::new("API Key").small().color(ui_kit::TEXT_SECONDARY));
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add_enabled(
                                                    !self.running,
                                                    egui::TextEdit::singleline(&mut self.cfg.gemini_api_key)
                                                        .password(!self.show_api_key)
                                                        .desired_width(185.0)
                                                        .hint_text("AIza... o $GEMINI_API_KEY"),
                                                )
                                                .changed()
                                            {
                                                self.mark_cfg_dirty();
                                            }
                                            ui.checkbox(&mut self.show_api_key, "Ver");
                                        });
                                        ui.end_row();

                                        ui.label(RichText::new("Modelo").small().color(ui_kit::TEXT_SECONDARY));
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add_enabled(
                                                    !self.running,
                                                    egui::TextEdit::singleline(&mut self.cfg.gemini_model)
                                                        .desired_width(150.0),
                                                )
                                                .changed()
                                            {
                                                self.mark_cfg_dirty();
                                            }
                                            if ui_kit::ghost_button(ui, !self.running, "2.5-flash").clicked() {
                                                self.cfg.gemini_model = "gemini-2.5-flash".to_string();
                                                self.mark_cfg_dirty();
                                            }
                                            if ui_kit::ghost_button(ui, !self.running, "2.5-pro").clicked() {
                                                self.cfg.gemini_model = "gemini-2.5-pro".to_string();
                                                self.mark_cfg_dirty();
                                            }
                                        });
                                        ui.end_row();
                                    });
                                    if ui
                                        .add_enabled(
                                            !self.running,
                                            egui::Checkbox::new(&mut self.cfg.remember_api_keys, "Guardar clave localmente"),
                                        )
                                        .changed()
                                    {
                                        self.mark_cfg_dirty();
                                    }
                                }
                                ProviderKind::OpenAiCompatible => {
                                    ui.add_space(6.0);
                                    egui::Grid::new("oai_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                        ui.label(RichText::new("URL").small().color(ui_kit::TEXT_SECONDARY));
                                        if ui
                                            .add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.cfg.openai_base_url)
                                                    .desired_width(f32::INFINITY),
                                            )
                                            .changed()
                                        {
                                            self.mark_cfg_dirty();
                                        }
                                        ui.end_row();

                                        ui.label(RichText::new("API Key").small().color(ui_kit::TEXT_SECONDARY));
                                        ui.horizontal(|ui| {
                                            if ui
                                                .add_enabled(
                                                    !self.running,
                                                    egui::TextEdit::singleline(&mut self.cfg.openai_api_key)
                                                        .password(!self.show_api_key)
                                                        .desired_width(185.0)
                                                        .hint_text("sk-..."),
                                                )
                                                .changed()
                                            {
                                                self.mark_cfg_dirty();
                                            }
                                            ui.checkbox(&mut self.show_api_key, "Ver");
                                        });
                                        ui.end_row();

                                        ui.label(RichText::new("Modelo").small().color(ui_kit::TEXT_SECONDARY));
                                        if ui
                                            .add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.cfg.openai_model)
                                                    .desired_width(f32::INFINITY),
                                            )
                                            .changed()
                                        {
                                            self.mark_cfg_dirty();
                                        }
                                        ui.end_row();
                                    });
                                    if ui
                                        .add_enabled(
                                            !self.running,
                                            egui::Checkbox::new(&mut self.cfg.remember_api_keys, "Guardar clave localmente"),
                                        )
                                        .changed()
                                    {
                                        self.mark_cfg_dirty();
                                    }
                                }
                            }

                            if let Some((ok, msg)) = &self.connection_status {
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    if *ok {
                                        ui_kit::icon_check(ui, ui_kit::OK);
                                    } else {
                                        ui_kit::icon_cross(ui, ui_kit::ERR);
                                    }
                                    ui.label(
                                        RichText::new(msg)
                                            .small()
                                            .color(if *ok { ui_kit::OK } else { ui_kit::ERR }),
                                    );
                                });
                            }
                        });

                        cols[1].add_space(10.0);

                        // Guidelines & Advanced Card
                        ui_kit::card(&mut cols[1], |ui| {
                            ui_kit::section_title(ui, "Opciones");
                            ui.add_space(6.0);

                            if ui
                                .add_enabled(
                                    !self.running,
                                    egui::Checkbox::new(
                                        &mut self.cfg.include_guidelines,
                                        "Actualizar guías clínicas vigentes",
                                    ),
                                )
                                .on_hover_text("Añade sección de recomendaciones ESC / AHA / ACC / EHRA al final de cada capítulo")
                                .changed()
                            {
                                self.mark_cfg_dirty();
                            }

                            if self.cfg.include_guidelines {
                                ui.indent("guias_indent", |ui| {
                                    ui.horizontal(|ui| {
                                        if let Some(gp) = &self.custom_guidelines_path.clone() {
                                            let gname = gp
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("guias.md");
                                            ui.label(RichText::new(gname).small().color(ui_kit::ACCENT));
                                            if ui_kit::ghost_button(ui, !self.running, "x").clicked() {
                                                self.custom_guidelines_path = None;
                                            }
                                        } else if ui_kit::secondary_button(ui, !self.running, "Cargar .md propio...").clicked() {
                                            if let Some(p) = rfd::FileDialog::new()
                                                .set_title("Seleccionar archivo de guías")
                                                .add_filter("Markdown / Texto", &["md", "txt"])
                                                .pick_file()
                                            {
                                                self.custom_guidelines_path = Some(p);
                                            }
                                        }

                                        if self.cfg.provider == ProviderKind::Gemini {
                                            if ui
                                                .add_enabled(
                                                    !self.running,
                                                    egui::Checkbox::new(
                                                        &mut self.cfg.gemini_use_search_grounding,
                                                        "Búsqueda web",
                                                    ),
                                                )
                                                .changed()
                                            {
                                                self.mark_cfg_dirty();
                                            }
                                        }
                                    });
                                });
                            }

                            ui.add_space(6.0);
                            ui.separator();
                            ui.add_space(4.0);

                            let comp_short = match self.cfg.compression {
                                ImageCompression::WebpHybrid90 => "WebP 90",
                                ImageCompression::WebpLossless => "WebP lossless",
                                ImageCompression::PngOriginal => "PNG",
                            };
                            let adv_summary = format!(
                                "Avanzado  ·  {comp_short} · {} DPI · {} hilos",
                                self.cfg.dpi, self.cfg.concurrency
                            );
                            egui::CollapsingHeader::new(
                                RichText::new(adv_summary).small().color(ui_kit::TEXT_SECONDARY),
                            )
                            .id_salt("adv_collapse")
                            .default_open(false)
                            .show(ui, |ui| {
                                ui.add_space(4.0);
                                egui::Grid::new("adv_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                                    ui.label(RichText::new("Capítulos").small().color(ui_kit::TEXT_SECONDARY));
                                    ui.add_enabled(
                                        !self.running,
                                        egui::TextEdit::singleline(&mut self.chapter_range_expr)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("Todos (o ej. 1-3, 5)"),
                                    );
                                    ui.end_row();

                                    ui.label(RichText::new("Concurrencia").small().color(ui_kit::TEXT_SECONDARY));
                                    if ui
                                        .add_enabled(
                                            !self.running,
                                            egui::Slider::new(&mut self.cfg.concurrency, 1..=6),
                                        )
                                        .changed()
                                    {
                                        self.mark_cfg_dirty();
                                    }
                                    ui.end_row();

                                    ui.label(RichText::new("Figuras (DPI)").small().color(ui_kit::TEXT_SECONDARY));
                                    if ui
                                        .add_enabled(
                                            !self.running,
                                            egui::Slider::new(&mut self.cfg.dpi, 150..=300),
                                        )
                                        .changed()
                                    {
                                        self.mark_cfg_dirty();
                                    }
                                    ui.end_row();

                                    ui.label(RichText::new("Imágenes").small().color(ui_kit::TEXT_SECONDARY));
                                    let prev_comp = self.cfg.compression;
                                    ui.add_enabled_ui(!self.running, |ui| {
                                        egui::ComboBox::from_id_salt("img_comp_combo")
                                            .selected_text(match self.cfg.compression {
                                                ImageCompression::WebpHybrid90 => "WebP híbrido 90",
                                                ImageCompression::WebpLossless => "WebP sin pérdida",
                                                ImageCompression::PngOriginal => "PNG original",
                                            })
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut self.cfg.compression,
                                                    ImageCompression::WebpHybrid90,
                                                    "WebP híbrido 90",
                                                );
                                                ui.selectable_value(
                                                    &mut self.cfg.compression,
                                                    ImageCompression::WebpLossless,
                                                    "WebP sin pérdida",
                                                );
                                                ui.selectable_value(
                                                    &mut self.cfg.compression,
                                                    ImageCompression::PngOriginal,
                                                    "PNG original",
                                                );
                                            });
                                    });
                                    if self.cfg.compression != prev_comp {
                                        self.mark_cfg_dirty();
                                    }
                                    ui.end_row();
                                });

                                ui.add_space(4.0);
                                if ui
                                    .add_enabled(
                                        !self.running,
                                        egui::Checkbox::new(
                                            &mut self.cfg.resume_existing,
                                            "Reanudar progreso previo",
                                        ),
                                    )
                                    .changed()
                                {
                                    self.mark_cfg_dirty();
                                }
                            });
                        });
                    });
                });
            });

        self.render_progress_window(ctx);
        self.render_about_window(ctx);
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Traductor PDF a HTML v{APP_VERSION}");
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "--check-env") {
        println!("version={APP_VERSION}");
        let detected = quick_detect_summary();
        println!(
            "detected_ai={}",
            if detected.is_empty() {
                "none".to_string()
            } else {
                detected.join(", ")
            }
        );
        match RuntimePaths::discover() {
            Ok(p) => {
                println!("python_bin={}", p.python_bin.display());
                println!("scripts_dir={}", p.scripts_dir.display());
                println!("plantilla_dir={}", p.plantilla_dir.display());
                let out = std::process::Command::new(&p.python_bin)
                    .args([
                        "-c",
                        "import fitz, PIL, numpy; print('OK', fitz.__version__, PIL.__version__, numpy.__version__)",
                    ])
                    .output();
                match out {
                    Ok(o) if o.status.success() => {
                        println!("python_deps={}", String::from_utf8_lossy(&o.stdout).trim());
                        std::process::exit(0);
                    }
                    Ok(o) => {
                        eprintln!("python_deps_error={}", String::from_utf8_lossy(&o.stderr).trim());
                        std::process::exit(2);
                    }
                    Err(e) => {
                        eprintln!("python_exec_error={e}");
                        std::process::exit(2);
                    }
                }
            }
            Err(e) => {
                eprintln!("env_error={e}");
                std::process::exit(1);
            }
        }
    }

    let initial_pdf = args
        .into_iter()
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from);

    let window_title = format!("Traductor PDF a HTML v{APP_VERSION}");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1060.0, 695.0])
            .with_min_inner_size([860.0, 580.0])
            .with_title(&window_title),
        ..Default::default()
    };
    eframe::run_native(
        &window_title,
        options,
        Box::new(move |cc| Ok(Box::new(TraductorApp::new(cc, initial_pdf)))),
    )
}
