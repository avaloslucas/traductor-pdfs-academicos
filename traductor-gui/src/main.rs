mod config;
mod detect;
mod i18n;
mod llm;
mod pipeline;
mod runtime;
mod ui_kit;
mod updater;

use crate::config::{
    AppConfig, CoverMode, ImageCompression, ProcessingMode, ProviderKind, UiLanguage, THEMES,
};
use crate::detect::{detect_installed_ai, quick_detect_summary, DetectedBackend, DetectionReport};
use crate::i18n::{
    app_title, compression_label, compression_short, default_kicker, is_default_kicker, mode_cta,
    phase_label, provider_long, provider_short, t, theme_desc, theme_name,
};
use crate::llm::{CancelSignal, LlmClient};
use crate::pipeline::{
    inspect_pdf, run_pipeline, JobRequest, PdfInspectInfo, PhaseId, PhaseStatus, PipelineEvent,
    PipelineResult, UnitProgressInfo, UnitStatus,
};
use crate::runtime::RuntimePaths;
use crate::updater::{
    check_and_update_from_github, check_github_release, check_startup_update,
    current_appimage_path, detect_installed_app, detect_residual_app_data, format_bytes_human,
    install_appimage_file, relaunch_appimage, uninstall_installed_app, InstalledAppInfo,
    ReleaseInfo, ResidualDataItem, UpdateOutcome, UpdateProgress,
};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, Margin, RichText, Stroke, TextureHandle, Vec2,
};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const APP_ID: &str = "traductor-pdf-a-html";
const APP_ICON_PNG: &[u8] = include_bytes!("../assets/traductor-pdf-a-html.png");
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
    StartupUpdateAvailable(Option<ReleaseInfo>),
    UpdateProgress(UpdateProgress),
    UpdateFinished(Result<UpdateOutcome, String>),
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
    cover_palette_preview: Option<[Color32; 3]>,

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
    active_job_mode: ProcessingMode,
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
    installed_app: Option<InstalledAppInfo>,
    checking_startup_update: bool,
    updating_app: bool,
    update_progress: Option<UpdateProgress>,
    update_cancel: CancelSignal,
    available_update: Option<ReleaseInfo>,
    show_update_dialog: bool,
    update_banner_dismissed: bool,
    latest_release: Option<ReleaseInfo>,
    updater_status: Option<(bool, String)>,
    show_uninstall_dialog: bool,
    uninstall_remove_residual: bool,
    residual_data_items: Vec<ResidualDataItem>,
    skip_save_on_exit: bool,
    pending_exit_at: Option<Instant>,
}

impl TraductorApp {
    fn new(cc: &eframe::CreationContext<'_>, initial_pdf: Option<PathBuf>) -> Self {
        ui_kit::apply_modern_theme(&cc.egui_ctx);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("Failed to initialize Tokio runtime");
        let mut cfg = AppConfig::load();
        cfg.ui_zoom = cfg.ui_zoom.clamp(0.7, 2.0);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        cc.egui_ctx.set_zoom_factor(cfg.ui_zoom);
        let init_lang = cfg.ui_language;
        let init_mode = cfg.processing_mode;
        cc.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::Title(format!(
                "{} v{APP_VERSION}",
                app_title(init_lang)
            )));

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
            book_kicker: default_kicker(init_lang, init_mode).to_string(),
            cover_page: 1,
            last_inspected_cover_page: 1,
            custom_cover_path: None,
            cover_error: None,
            cover_texture: None,
            cover_texture_source: None,
            cover_palette_preview: None,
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
            active_job_mode: init_mode,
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
            installed_app: detect_installed_app(),
            checking_startup_update: false,
            updating_app: false,
            update_progress: None,
            update_cancel: CancelSignal::new(),
            available_update: None,
            show_update_dialog: false,
            update_banner_dismissed: false,
            latest_release: None,
            updater_status: None,
            show_uninstall_dialog: false,
            uninstall_remove_residual: true,
            residual_data_items: Vec::new(),
            skip_save_on_exit: false,
            pending_exit_at: None,
        };
        if let Some(p) = initial_pdf {
            if p.is_file() {
                app.select_pdf(p);
            }
        }
        app.trigger_ai_detection();
        app.trigger_startup_update_check(cc.egui_ctx.clone());
        app
    }

    fn lang(&self) -> UiLanguage {
        self.cfg.ui_language
    }

    fn set_language(&mut self, ctx: &egui::Context, next: UiLanguage) {
        if self.cfg.ui_language == next {
            return;
        }
        self.cfg.ui_language = next;
        if is_default_kicker(&self.book_kicker) {
            self.book_kicker = default_kicker(next, self.cfg.processing_mode).to_string();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "{} v{APP_VERSION}",
            app_title(next)
        )));
        self.mark_cfg_dirty();
    }

    fn sync_default_kicker(&mut self) {
        if is_default_kicker(&self.book_kicker) {
            self.book_kicker =
                default_kicker(self.cfg.ui_language, self.cfg.processing_mode).to_string();
        }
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
        if self.skip_save_on_exit {
            self.cfg_dirty_since = None;
            return;
        }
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
        self.cover_palette_preview = None;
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

    fn load_preview_texture(
        &mut self,
        ctx: &egui::Context,
        img_path: &Path,
        force: bool,
    ) -> Result<(), String> {
        if !force
            && self.cover_texture_source.as_deref() == Some(img_path)
            && self.cover_texture.is_some()
        {
            return Ok(());
        }
        let lang = self.lang();
        let dyn_img = image::open(img_path).map_err(|e| {
            format!(
                "{}: {e}",
                t(lang, "Imagen de portada inválida", "Invalid cover image")
            )
        })?;
        let thumb = dyn_img.thumbnail(240, 320).to_rgba8();
        let swatches = extract_cover_swatches(&thumb);
        let size = [thumb.width() as usize, thumb.height() as usize];
        let color_image = ColorImage::from_rgba_unmultiplied(size, &thumb.into_raw());
        let tex = ctx.load_texture("cover_preview", color_image, egui::TextureOptions::LINEAR);
        self.cover_texture = Some(tex);
        self.cover_texture_source = Some(img_path.to_path_buf());
        self.cover_palette_preview = Some(swatches);
        Ok(())
    }

    fn prompt_save_html(&mut self) {
        let Some(res) = self.ready_result.clone() else {
            return;
        };
        let lang = self.lang();
        let mut dialog = rfd::FileDialog::new()
            .set_title(t(
                lang,
                "Guardar HTML en tu colección",
                "Save HTML to your collection",
            ))
            .set_file_name(&res.suggested_filename)
            .add_filter(t(lang, "Libro HTML", "HTML Book"), &["html", "htm"]);
        if let Some(dir) = &self.cfg.last_save_dir {
            if dir.is_dir() {
                dialog = dialog.set_directory(dir);
            }
        }
        if let Some(mut dest) = dialog.save_file() {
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
                    self.save_feedback = Some((
                        true,
                        format!("{} {}", t(lang, "Guardado en", "Saved to"), dest.display()),
                    ));
                    self.push_log(format!(
                        "{}: {}",
                        t(lang, "HTML guardado en", "HTML saved to"),
                        dest.display()
                    ));
                }
                Err(e) => {
                    self.save_feedback = Some((
                        false,
                        format!("{}: {e}", t(lang, "Error al guardar", "Save error")),
                    ));
                }
            }
        } else {
            self.save_feedback = Some((
                false,
                t(
                    lang,
                    "Guardado cancelado. Usa «Guardar HTML...» cuando quieras.",
                    "Save cancelled. Click \"Save HTML...\" whenever you're ready.",
                )
                .to_string(),
            ));
        }
    }

    fn start_processing(&mut self) {
        let Some(pdf_path) = self.pdf_path.clone() else {
            return;
        };
        let Ok(paths) = self.paths.clone() else {
            return;
        };
        let lang = self.lang();
        self.cfg.save();
        self.cfg_dirty_since = None;

        let (tx, rx) = mpsc::unbounded_channel();
        let cancel = CancelSignal::new();
        self.cancel_signal = cancel.clone();
        self.pipeline_rx = Some(rx);
        self.running = true;
        self.cancelling = false;
        self.active_job_mode = self.cfg.processing_mode;
        self.show_progress_window = true;
        self.has_progress_session = true;
        self.progress = 0.02;
        self.stage_title = t(lang, "Iniciando...", "Starting...").to_string();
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
                .unwrap_or(t(lang, "Documento HTML", "HTML Document"))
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
            theme_cover_from_image: self.cfg.theme_cover_from_image,
            default_theme: self.cfg.default_theme.clone(),
            include_guidelines: self.cfg.include_guidelines && self.cfg.processing_mode.uses_ai(),
            custom_guidelines_path: self.custom_guidelines_path.clone(),
            chapter_range_expr: self.chapter_range_expr.clone(),
            dpi: self.cfg.dpi,
            compression: self.cfg.compression,
            concurrency: self.cfg.concurrency,
            resume_existing: self.cfg.resume_existing,
            processing_mode: self.cfg.processing_mode,
            ui_language: lang,
            config: self.cfg.clone(),
            detected_backend: self.resolved_detected_backend(),
        };

        self.rt.spawn(async move {
            run_pipeline(paths, req, cancel, tx).await;
        });
    }

    fn trigger_startup_update_check(&mut self, ctx: egui::Context) {
        let repo = self.cfg.github_repo.trim().to_string();
        if repo.is_empty() {
            return;
        }
        self.checking_startup_update = true;
        let installed = self.installed_app.clone();
        let lang = self.lang();
        let tx = self.ui_tx.clone();
        self.rt.spawn(async move {
            let rel = check_startup_update(&repo, APP_VERSION, installed, lang).await;
            let _ = tx.send(AsyncUiMsg::StartupUpdateAvailable(rel));
            ctx.request_repaint();
        });
    }

    fn start_auto_update(&mut self, ctx: egui::Context, reuse_known: bool) {
        if self.updating_app || self.running {
            return;
        }
        self.cfg.save();
        self.updating_app = true;
        self.updater_status = None;
        let lang = self.lang();
        self.update_progress = Some(UpdateProgress {
            fraction: 0.02,
            stage: t(
                lang,
                "Iniciando actualización...",
                "Starting update...",
            )
            .to_string(),
        });
        let cancel = CancelSignal::new();
        self.update_cancel = cancel.clone();
        let repo = self.cfg.github_repo.clone();
        let installed = detect_installed_app();
        let known = if reuse_known {
            self.available_update.clone()
        } else {
            None
        };
        let tx = self.ui_tx.clone();
        let progress_tx = self.ui_tx.clone();
        let progress_ctx = ctx.clone();
        self.rt.spawn(async move {
            let res = check_and_update_from_github(
                &repo,
                APP_VERSION,
                installed,
                known,
                &cancel,
                move |p| {
                    let _ = progress_tx.send(AsyncUiMsg::UpdateProgress(p));
                    progress_ctx.request_repaint();
                },
                lang,
            )
            .await;
            let _ = tx.send(AsyncUiMsg::UpdateFinished(res));
            ctx.request_repaint();
        });
    }

    fn request_cancel(&mut self) {
        if self.running && !self.cancelling {
            self.cancelling = true;
            self.stage_title = t(self.lang(), "Cancelando...", "Cancelling...").to_string();
            self.cancel_signal.cancel();
        }
    }

    fn poll_async(&mut self, ctx: &egui::Context) {
        let lang = self.lang();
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
                                    let _ =
                                        self.load_preview_texture(ctx, Path::new(&cp.file), true);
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
                            format!(
                                "{} {}",
                                self.ollama_models.len(),
                                t(lang, "modelos en Ollama", "models in Ollama")
                            ),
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
                            format!(
                                "{} {}",
                                self.lmstudio_models.len(),
                                t(lang, "modelos en LM Studio", "models in LM Studio")
                            ),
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
                AsyncUiMsg::StartupUpdateAvailable(maybe_rel) => {
                    self.checking_startup_update = false;
                    if let Some(rel) = maybe_rel {
                        self.latest_release = Some(rel.clone());
                        self.available_update = Some(rel);
                        self.show_update_dialog = true;
                        self.update_banner_dismissed = false;
                    }
                }
                AsyncUiMsg::UpdateProgress(p) => {
                    self.update_progress = Some(p);
                }
                AsyncUiMsg::UpdateFinished(res) => {
                    self.updating_app = false;
                    self.update_progress = None;
                    self.installed_app = detect_installed_app();
                    match res {
                        Ok(outcome) => {
                            self.latest_release = Some(outcome.release);
                            if let Some(new_bin) = outcome.relaunch_path {
                                self.available_update = None;
                                self.show_update_dialog = false;
                                self.cfg.save();
                                match relaunch_appimage(&new_bin, lang) {
                                    Ok(()) => {
                                        self.updater_status = Some((true, outcome.message));
                                        self.pending_exit_at =
                                            Some(Instant::now() + Duration::from_millis(250));
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                    }
                                    Err(e) => {
                                        self.updater_status = Some((
                                            false,
                                            format!("{} — {e}", outcome.message),
                                        ));
                                    }
                                }
                            } else {
                                self.available_update = None;
                                self.show_update_dialog = false;
                                self.updater_status = Some((true, outcome.message));
                            }
                        }
                        Err(e) => {
                            self.updater_status = Some((false, e));
                        }
                    }
                }
                AsyncUiMsg::AppImageActionDone(res) => {
                    self.updating_app = false;
                    self.installed_app = detect_installed_app();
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
                    PipelineEvent::BookTitleResolved(resolved_title) => {
                        self.book_title = resolved_title;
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
                            "{} · {:.1} MB · {} {}",
                            t(lang, "Listo", "Ready"),
                            result.size_mb,
                            result.chapters_done,
                            t(lang, "caps", "chaps")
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
                        self.stage_title =
                            t(lang, "Error en el proceso", "Processing error").to_string();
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
                        self.stage_title = t(
                            lang,
                            "Cancelado (puedes reanudar)",
                            "Cancelled (you can resume)",
                        )
                        .to_string();
                        if self.logs.len() >= MAX_LOGS {
                            self.logs.pop_front();
                        }
                        self.logs
                            .push_back(t(lang, "Proceso cancelado.", "Process cancelled.").to_string());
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
                for ev in &i.events {
                    if let egui::Event::Text(txt) = ev {
                        if txt == "+" {
                            step = 1;
                        } else if txt == "-" {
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
        theme_name(self.lang(), &self.cfg.default_theme)
    }

    fn render_theme_grid(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang();
        ui.horizontal(|ui| {
            ui_kit::section_title(ui, t(lang, "Tema de lectura", "Reading theme"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(self.current_theme_name())
                        .small()
                        .color(ui_kit::TEXT_SECONDARY),
                )
                .on_hover_text(t(
                    lang,
                    "El HTML final incluye un selector para cambiar entre los 12 temas",
                    "The output HTML includes a switcher for all 12 themes",
                ));
            });
        });
        ui.add_space(6.0);

        let cols = 4;
        let spacing = 7.0;
        let cell_w = ((ui.available_width() - spacing * (cols as f32 - 1.0)) / cols as f32).max(84.0);
        egui::Grid::new("theme_grid_4x3")
            .num_columns(cols)
            .spacing([spacing, spacing])
            .show(ui, |ui| {
                for (i, spec) in THEMES.iter().enumerate() {
                    let selected = self.cfg.default_theme == spec.id;
                    let resp = ui_kit::theme_swatch_card(
                        ui,
                        spec,
                        theme_name(lang, spec.id),
                        theme_desc(lang, spec.id),
                        selected,
                        !self.running,
                        cell_w,
                    );
                    if resp.clicked() && !self.running {
                        self.cfg.default_theme = spec.id.to_string();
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
        let lang = self.lang();
        let job_mode = self.active_job_mode;
        let mut open = self.show_progress_window;
        let mut hide_clicked = false;
        let mut trigger_save = false;
        let mut trigger_cancel = false;

        let bounds = modal_window_bounds(
            ctx.screen_rect(),
            Vec2::new(600.0, 390.0),
            Vec2::new(360.0, 220.0),
        );

        egui::Window::new(t(lang, "Progreso", "Progress"))
            .id(egui::Id::new("progress_modal_win_v3"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds.constrain_rect)
            .default_pos(bounds.default_pos)
            .default_size(bounds.default_size)
            .min_size(bounds.min_size)
            .max_size(bounds.max_size)
            .show(ctx, |ui| {
                // Reserve strict headroom for the bottom separator + action buttons (~56 px)
                // so the scroll body can never push the footer off-screen or fight resizing.
                const FOOTER_RESERVE: f32 = 64.0;
                let max_body_h = (bounds.max_size.y - FOOTER_RESERVE).max(96.0);
                let body_max_h = (ui.available_height() - FOOTER_RESERVE).clamp(96.0, max_body_h);

                egui::ScrollArea::vertical()
                    .id_salt("progress_body_scroll")
                    .max_height(body_max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        // Header: Title + Elapsed + ETA
                        ui.horizontal(|ui| {
                            let title = if self.book_title.trim().is_empty() {
                                t(lang, "Documento PDF", "PDF Document").to_string()
                            } else {
                                self.book_title.clone()
                            };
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
                                        .filter(|u| {
                                            matches!(
                                                u.status,
                                                UnitStatus::Pending | UnitStatus::Running
                                            )
                                        })
                                        .count();
                                    if fresh_done > 0 && remaining > 0 {
                                        if let Some(t_start) = self.translate_started_at {
                                            let per_unit = t_start.elapsed().as_secs_f64()
                                                / fresh_done as f64;
                                            let eta = Duration::from_secs_f64(
                                                (per_unit * remaining as f64).max(1.0),
                                            );
                                            ui.label(
                                                RichText::new(format!(
                                                    "~{} {} ·",
                                                    Self::format_duration(eta),
                                                    t(lang, "rest.", "left")
                                                ))
                                                .monospace()
                                                .small()
                                                .color(ui_kit::ACCENT),
                                            );
                                        }
                                    }
                                }

                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&title).strong().size(15.0),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&title);
                                    },
                                );
                            });
                        });

                        ui.add_space(6.0);

                        let pct = (self.progress * 100.0).clamp(0.0, 100.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format!("{pct:.0}%")).monospace().strong());
                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&self.stage_title)
                                                    .small()
                                                    .color(ui_kit::TEXT_SECONDARY),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(&self.stage_title);
                                    },
                                );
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
                        ui_kit::slim_progress_bar(
                            ui,
                            self.progress,
                            bar_color,
                            ui.available_width(),
                            7.0,
                        );

                        ui.add_space(10.0);

                        // 6-phase pill stepper (3x2 responsive columns — never expands window)
                        egui::Frame::NONE
                            .fill(ui_kit::BG_INPUT)
                            .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                for row in 0..2 {
                                    if row > 0 {
                                        ui.add_space(4.0);
                                    }
                                    ui.columns(3, |cols| {
                                        for col in 0..3 {
                                            let phase = PhaseId::ALL[row * 3 + col];
                                            let st = self.phase_states[phase.index()];
                                            let lbl = phase_label(lang, phase, job_mode);
                                            let (bg, border) = if st == PhaseStatus::Active {
                                                (
                                                    ui_kit::ACCENT_SOFT.gamma_multiply(0.55),
                                                    Stroke::new(1.0, ui_kit::ACCENT),
                                                )
                                            } else {
                                                (Color32::TRANSPARENT, Stroke::NONE)
                                            };
                                            egui::Frame::NONE
                                                .fill(bg)
                                                .stroke(border)
                                                .corner_radius(CornerRadius::same(5))
                                                .inner_margin(Margin::symmetric(6, 3))
                                                .show(&mut cols[col], |ui| {
                                                    ui.horizontal(|ui| match st {
                                                        PhaseStatus::Pending => {
                                                            ui_kit::icon_pending_ring(ui);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(lbl)
                                                                        .small()
                                                                        .color(ui_kit::TEXT_MUTED),
                                                                )
                                                                .truncate(),
                                                            );
                                                        }
                                                        PhaseStatus::Active => {
                                                            ui.spinner();
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(lbl)
                                                                        .small()
                                                                        .strong()
                                                                        .color(Color32::WHITE),
                                                                )
                                                                .truncate(),
                                                            );
                                                        }
                                                        PhaseStatus::Done => {
                                                            ui_kit::icon_check(ui, ui_kit::OK);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(lbl)
                                                                        .small()
                                                                        .color(ui_kit::OK),
                                                                )
                                                                .truncate(),
                                                            );
                                                        }
                                                        PhaseStatus::Skipped => {
                                                            ui_kit::icon_dash(
                                                                ui,
                                                                ui_kit::TEXT_MUTED,
                                                            );
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(lbl)
                                                                        .small()
                                                                        .color(ui_kit::TEXT_MUTED),
                                                                )
                                                                .truncate(),
                                                            );
                                                        }
                                                        PhaseStatus::Error => {
                                                            ui_kit::icon_cross(ui, ui_kit::ERR);
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(lbl)
                                                                        .small()
                                                                        .color(ui_kit::ERR),
                                                                )
                                                                .truncate(),
                                                            );
                                                        }
                                                    });
                                                });
                                        }
                                    });
                                }
                            });

                        ui.add_space(8.0);

                        if let Some(err) = &self.error_message {
                            egui::Frame::NONE
                                .fill(ui_kit::ERR_BG)
                                .stroke(Stroke::new(1.0, ui_kit::ERR_BORDER))
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::same(9))
                                .show(ui, |ui| {
                                    ui.horizontal_top(|ui| {
                                        ui_kit::icon_cross(ui, ui_kit::ERR);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(err)
                                                    .small()
                                                    .color(ui_kit::TEXT_PRIMARY),
                                            )
                                            .wrap(),
                                        );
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
                                                "{} · {:.1} MB · {} {}",
                                                t(lang, "HTML generado", "HTML generated"),
                                                res.size_mb,
                                                res.chapters_done,
                                                t(lang, "capítulos", "chapters")
                                            ))
                                            .strong()
                                            .small()
                                            .color(ui_kit::TEXT_PRIMARY),
                                        );
                                    });
                                    if let Some((ok, msg)) = &self.save_feedback {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(msg).small().color(if *ok {
                                                    ui_kit::OK
                                                } else {
                                                    ui_kit::WARN
                                                }),
                                            )
                                            .wrap(),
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
                            .filter(|u| {
                                matches!(u.status, UnitStatus::Done | UnitStatus::Resumed)
                            })
                            .count();
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(t(lang, "Capítulos", "Chapters"))
                                    .strong()
                                    .small()
                                    .color(ui_kit::TEXT_SECONDARY),
                            );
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

                        let running_word = match job_mode {
                            ProcessingMode::TranslateEs => t(lang, "Traduciendo", "Translating"),
                            ProcessingMode::DirectHtmlNoAi => t(lang, "Convirtiendo", "Converting"),
                            ProcessingMode::FormatWithAiOriginal => {
                                t(lang, "Maquetando", "Formatting")
                            }
                        };

                        let units_max_h = (body_max_h * 0.45).clamp(80.0, 260.0);
                        let avail_w = ui.available_width();
                        let title_chars = (((avail_w - 230.0).max(80.0)) / 7.2) as usize;
                        let title_chars = title_chars.clamp(12, 38);
                        let detail_chars = (((avail_w - 310.0).max(56.0)) / 7.2) as usize;
                        let detail_chars = detail_chars.clamp(8, 24);
                        egui::Frame::NONE
                            .fill(ui_kit::BG_INPUT)
                            .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::same(8))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .id_salt("progress_units_scroll")
                                    .max_height(units_max_h)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        if self.unit_progress.is_empty() {
                                            ui.label(
                                                RichText::new(t(
                                                    lang,
                                                    "Extrayendo estructura del PDF...",
                                                    "Extracting PDF structure...",
                                                ))
                                                .small()
                                                .color(ui_kit::TEXT_MUTED),
                                            );
                                        } else {
                                            egui::Grid::new("units_table")
                                                .num_columns(4)
                                                .min_col_width(24.0)
                                                .striped(true)
                                                .spacing([8.0, 5.0])
                                                .show(ui, |ui| {
                                                    for u in &self.unit_progress {
                                                        let cap_lbl = if u.total_parts > 1 {
                                                            format!(
                                                                "{:02}·{}/{}",
                                                                u.cap, u.part, u.total_parts
                                                            )
                                                        } else {
                                                            format!("{:02}", u.cap)
                                                        };
                                                        ui.label(
                                                            RichText::new(cap_lbl)
                                                                .monospace()
                                                                .small()
                                                                .color(ui_kit::TEXT_MUTED),
                                                        );
                                                        let short_t: String = u
                                                            .title_en
                                                            .chars()
                                                            .take(title_chars)
                                                            .collect();
                                                        ui.label(RichText::new(short_t).small())
                                                            .on_hover_text(&u.title_en);
                                                        ui.horizontal(|ui| match u.status {
                                                            UnitStatus::Pending => {
                                                                ui_kit::icon_pending_ring(ui);
                                                                ui.label(
                                                                    RichText::new(t(
                                                                        lang,
                                                                        "Pendiente",
                                                                        "Pending",
                                                                    ))
                                                                    .small()
                                                                    .color(ui_kit::TEXT_MUTED),
                                                                );
                                                            }
                                                            UnitStatus::Running => {
                                                                ui.spinner();
                                                                ui.label(
                                                                    RichText::new(running_word)
                                                                        .small()
                                                                        .strong()
                                                                        .color(ui_kit::ACCENT),
                                                                );
                                                            }
                                                            UnitStatus::Done => {
                                                                ui_kit::icon_check(ui, ui_kit::OK);
                                                                ui.label(
                                                                    RichText::new(t(
                                                                        lang, "Listo", "Done",
                                                                    ))
                                                                    .small()
                                                                    .color(ui_kit::OK),
                                                                );
                                                            }
                                                            UnitStatus::Resumed => {
                                                                ui_kit::icon_resumed(
                                                                    ui,
                                                                    ui_kit::TEAL,
                                                                );
                                                                ui.label(
                                                                    RichText::new(t(
                                                                        lang,
                                                                        "Reanudado",
                                                                        "Resumed",
                                                                    ))
                                                                    .small()
                                                                    .color(ui_kit::TEAL),
                                                                );
                                                            }
                                                            UnitStatus::Error => {
                                                                ui_kit::icon_cross(ui, ui_kit::ERR);
                                                                ui.label(
                                                                    RichText::new("Error")
                                                                        .small()
                                                                        .color(ui_kit::ERR),
                                                                );
                                                            }
                                                        });
                                                        let short_d: String = u
                                                            .detail
                                                            .chars()
                                                            .take(detail_chars)
                                                            .collect();
                                                        ui.label(
                                                            RichText::new(short_d)
                                                                .small()
                                                                .color(ui_kit::TEXT_MUTED),
                                                        )
                                                        .on_hover_text(&u.detail);
                                                        ui.end_row();
                                                    }
                                                });
                                        }
                                    });
                            });

                        ui.add_space(6.0);

                        // Collapsible virtualized technical log
                        let log_header = format!(
                            "{} ({})",
                            t(lang, "Registro técnico", "Technical log"),
                            self.logs.len()
                        );
                        egui::CollapsingHeader::new(
                            RichText::new(log_header)
                                .small()
                                .color(ui_kit::TEXT_SECONDARY),
                        )
                        .id_salt("progress_log_collapse")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui_kit::ghost_button(
                                            ui,
                                            !self.logs.is_empty(),
                                            t(lang, "Copiar", "Copy"),
                                        )
                                        .clicked()
                                        {
                                            let joined: String = self
                                                .logs
                                                .iter()
                                                .cloned()
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            ctx.copy_text(joined);
                                        }
                                    },
                                );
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
                                        .auto_shrink([false, true])
                                        .stick_to_bottom(true)
                                        .show_rows(ui, 15.0, total_rows, |ui, range| {
                                            for idx in range {
                                                if let Some(line) = self.logs.get(idx) {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(line)
                                                                .monospace()
                                                                .size(10.5)
                                                                .color(ui_kit::TEXT_SECONDARY),
                                                        )
                                                        .truncate(),
                                                    )
                                                    .on_hover_text(line);
                                                }
                                            }
                                        });
                                });
                        });
                    });

                ui.add_space(4.0);
                ui.separator();
                ui.add_space(2.0);

                // Window footer (always visible at bottom while resizing)
                ui.horizontal(|ui| {
                    if self.running {
                        let lbl = if self.cancelling {
                            t(lang, "Cancelando...", "Cancelling...")
                        } else {
                            t(lang, "Cancelar", "Cancel")
                        };
                        if ui_kit::danger_button(ui, !self.cancelling, lbl).clicked() {
                            trigger_cancel = true;
                        }
                    } else if self.ready_result.is_some() {
                        if ui_kit::primary_button(
                            ui,
                            true,
                            t(lang, "Guardar HTML...", "Save HTML..."),
                            Vec2::new(135.0, 28.0),
                        )
                        .clicked()
                        {
                            trigger_save = true;
                        }
                        if let Some(saved) = &self.saved_html_path {
                            if ui_kit::secondary_button(
                                ui,
                                true,
                                t(lang, "Abrir HTML", "Open HTML"),
                            )
                            .clicked()
                            {
                                let _ = open::that(saved);
                            }
                            if let Some(dir) = saved.parent() {
                                if ui_kit::secondary_button(
                                    ui,
                                    true,
                                    t(lang, "Carpeta", "Folder"),
                                )
                                .clicked()
                                {
                                    let _ = open::that(dir);
                                }
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::ghost_button(ui, true, t(lang, "Ocultar", "Hide")).clicked() {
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
        let lang = self.lang();
        let mut open = self.show_about_window;
        let mut close_clicked = false;
        let mut trigger_install_local = false;
        let mut trigger_uninstall = false;
        let mut trigger_update = false;

        let bounds = modal_window_bounds(
            ctx.screen_rect(),
            Vec2::new(470.0, 390.0),
            Vec2::new(320.0, 220.0),
        );

        egui::Window::new(t(lang, "Acerca de", "About"))
            .id(egui::Id::new("about_modal_win_v3"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds.constrain_rect)
            .vscroll(true)
            .default_pos(bounds.default_pos)
            .default_size(bounds.default_size)
            .min_size(bounds.min_size)
            .max_size(bounds.max_size)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(app_title(lang))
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
                    RichText::new(t(
                        lang,
                        "Convierte y traduce cualquier libro o documento PDF en una edición HTML autocontenida con figuras, tablas, portada tematizada, 12 temas de publicaciones clásicas y memoria de lectura.",
                        "Converts and translates any PDF book or document into a self-contained HTML edition with cropped figures, tables, cover-themed header, 12 classic publication themes, and reading memory.",
                    ))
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
                                ui.label(
                                    RichText::new(t(lang, "Autor", "Author"))
                                        .small()
                                        .color(ui_kit::TEXT_MUTED),
                                );
                                ui.label(
                                    RichText::new(APP_AUTHOR)
                                        .strong()
                                        .color(ui_kit::TEXT_PRIMARY),
                                );
                                ui.end_row();

                                ui.label(
                                    RichText::new(t(lang, "Correo", "Email"))
                                        .small()
                                        .color(ui_kit::TEXT_MUTED),
                                );
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(APP_EMAIL)
                                            .monospace()
                                            .small()
                                            .color(ui_kit::ACCENT),
                                    );
                                    if ui_kit::ghost_button(ui, true, t(lang, "Copiar", "Copy"))
                                        .clicked()
                                    {
                                        ctx.copy_text(APP_EMAIL.to_string());
                                        self.updater_status = Some((
                                            true,
                                            t(
                                                lang,
                                                "Correo copiado al portapapeles.",
                                                "Email copied to clipboard.",
                                            )
                                            .to_string(),
                                        ));
                                    }
                                    if ui_kit::ghost_button(ui, true, t(lang, "Escribir", "Email"))
                                        .clicked()
                                    {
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
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(t(
                                    lang,
                                    "Instalación y actualizaciones",
                                    "Installation & updates",
                                ))
                                .strong()
                                .small()
                                .color(ui_kit::TEXT_PRIMARY),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if let Some(inst) = &self.installed_app {
                                    let ver_lbl = inst
                                        .version
                                        .as_deref()
                                        .map(|v| format!("v{v}"))
                                        .unwrap_or_default();
                                    let status_txt = if ver_lbl.is_empty() {
                                        t(lang, "Instalada", "Installed").to_string()
                                    } else {
                                        format!(
                                            "{} ({ver_lbl})",
                                            t(lang, "Instalada", "Installed")
                                        )
                                    };
                                    let tip = format!(
                                        "{}\n{}",
                                        inst.appimage_path.display(),
                                        inst.desktop_path.display()
                                    );
                                    ui.label(RichText::new(status_txt).small().color(ui_kit::OK))
                                        .on_hover_text(tip);
                                    ui_kit::status_dot(ui, ui_kit::OK, true);
                                } else {
                                    ui.label(
                                        RichText::new(t(lang, "No instalada", "Not installed"))
                                            .small()
                                            .color(ui_kit::TEXT_MUTED),
                                    );
                                    ui_kit::status_dot(ui, ui_kit::TEXT_MUTED, false);
                                }
                            });
                        });
                        ui.add_space(6.0);

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("GitHub")
                                    .small()
                                    .color(ui_kit::TEXT_SECONDARY),
                            );
                            if ui
                                .add_enabled(
                                    !self.updating_app,
                                    egui::TextEdit::singleline(&mut self.cfg.github_repo)
                                        .desired_width(f32::INFINITY)
                                        .hint_text(t(lang, "usuario/repositorio", "owner/repo")),
                                )
                                .changed()
                            {
                                self.mark_cfg_dirty();
                            }
                        });

                        ui.add_space(8.0);
                        let busy = self.updating_app || self.running;
                        let is_installed = self.installed_app.is_some();
                        ui.horizontal_wrapped(|ui| {
                            if is_installed {
                                if ui_kit::danger_button(
                                    ui,
                                    !busy,
                                    t(lang, "Desinstalar", "Uninstall"),
                                )
                                .on_hover_text(t(
                                    lang,
                                    "Elimina el acceso del menú, el icono y la .AppImage de ~/AppImages",
                                    "Removes the menu launcher, icon, and .AppImage from ~/AppImages",
                                ))
                                .clicked()
                                {
                                    trigger_uninstall = true;
                                }
                            } else if ui_kit::secondary_button(
                                ui,
                                !busy,
                                t(lang, "Instalar", "Install"),
                            )
                            .on_hover_text(t(
                                lang,
                                "Instala la .AppImage en ~/AppImages y crea el acceso en el menú del sistema",
                                "Installs the .AppImage into ~/AppImages and creates a system menu launcher",
                            ))
                            .clicked()
                            {
                                trigger_install_local = true;
                            }

                            if ui_kit::primary_button(
                                ui,
                                !busy,
                                t(lang, "Actualizar", "Update"),
                                Vec2::new(112.0, 28.0),
                            )
                            .on_hover_text(t(
                                lang,
                                "Comprueba GitHub Releases; si hay nueva versión borra la previa, instala la nueva y reinicia la app automáticamente",
                                "Checks GitHub Releases; if a newer version exists, removes the previous one, installs the new version, and restarts automatically",
                            ))
                            .clicked()
                            {
                                trigger_update = true;
                            }

                            if let Some(rel) = &self.latest_release {
                                if !rel.html_url.is_empty()
                                    && ui_kit::ghost_button(
                                        ui,
                                        true,
                                        t(lang, "Ver release", "View release"),
                                    )
                                    .clicked()
                                {
                                    let _ = open::that(&rel.html_url);
                                }
                            }
                        });

                        if self.updating_app {
                            ui.add_space(6.0);
                            if let Some(up) = &self.update_progress {
                                let pct = (up.fraction * 100.0).clamp(0.0, 100.0);
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("{pct:.0}% · {}", up.stage))
                                                .small()
                                                .color(ui_kit::ACCENT),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&up.stage);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui_kit::ghost_button(
                                                ui,
                                                !self.update_cancel.is_cancelled(),
                                                t(lang, "Cancelar", "Cancel"),
                                            )
                                            .clicked()
                                            {
                                                self.update_cancel.cancel();
                                            }
                                        },
                                    );
                                });
                                ui.add_space(3.0);
                                ui_kit::slim_progress_bar(
                                    ui,
                                    up.fraction,
                                    ui_kit::ACCENT,
                                    ui.available_width(),
                                    6.0,
                                );
                            } else {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new(t(
                                            lang,
                                            "Procesando con appimage-setup / GitHub...",
                                            "Processing with appimage-setup / GitHub...",
                                        ))
                                        .small()
                                        .color(ui_kit::TEXT_SECONDARY),
                                    );
                                });
                            }
                        } else if let Some((ok, msg)) = &self.updater_status {
                            ui.add_space(6.0);
                            ui.horizontal_top(|ui| {
                                if *ok {
                                    ui_kit::icon_check(ui, ui_kit::OK);
                                } else {
                                    ui_kit::icon_cross(ui, ui_kit::ERR);
                                }
                                ui.add(
                                    egui::Label::new(RichText::new(msg).small().color(if *ok {
                                        ui_kit::OK
                                    } else {
                                        ui_kit::ERR
                                    }))
                                    .wrap(),
                                );
                            });
                        }
                    });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::ghost_button(ui, true, t(lang, "Cerrar", "Close")).clicked() {
                            close_clicked = true;
                        }
                    });
                });
            });

        self.show_about_window = open && !close_clicked;

        if trigger_install_local {
            let target = current_appimage_path().or_else(|| {
                rfd::FileDialog::new()
                    .set_title(t(
                        lang,
                        "Seleccionar archivo .AppImage para instalar",
                        "Select .AppImage file to install",
                    ))
                    .add_filter("AppImage", &["AppImage", "appimage"])
                    .pick_file()
            });
            if let Some(app_path) = target {
                self.updating_app = true;
                self.updater_status = None;
                let tx = self.ui_tx.clone();
                self.rt.spawn(async move {
                    let res = install_appimage_file(&app_path, false, None, lang)
                        .await
                        .map(|(_, msg)| msg);
                    let _ = tx.send(AsyncUiMsg::AppImageActionDone(res));
                });
            } else {
                self.updater_status = Some((
                    false,
                    t(
                        lang,
                        "No se seleccionó ninguna .AppImage para instalar.",
                        "No .AppImage file selected to install.",
                    )
                    .to_string(),
                ));
            }
        }

        if trigger_uninstall {
            self.residual_data_items = detect_residual_app_data();
            self.uninstall_remove_residual = !self.residual_data_items.is_empty();
            self.show_uninstall_dialog = true;
        }

        if trigger_update {
            self.start_auto_update(ctx.clone(), false);
        }
    }

    fn render_update_available_window(&mut self, ctx: &egui::Context) {
        if !self.show_update_dialog {
            return;
        }
        let Some(rel) = self.available_update.clone() else {
            self.show_update_dialog = false;
            return;
        };
        let lang = self.lang();
        let mut open = self.show_update_dialog;
        let mut trigger_update = false;
        let mut cancel_update = false;
        let mut later_clicked = false;

        let bounds = modal_window_bounds(
            ctx.screen_rect(),
            Vec2::new(450.0, 235.0),
            Vec2::new(340.0, 175.0),
        );

        egui::Window::new(t(
            lang,
            "Actualización disponible",
            "Update available",
        ))
        .id(egui::Id::new("startup_update_modal_v2"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .constrain_to(bounds.constrain_rect)
        .default_pos(bounds.default_pos)
        .default_size(bounds.default_size)
        .max_size(bounds.max_size)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui_kit::status_dot(ui, ui_kit::ACCENT, true);
                ui.label(
                    RichText::new(format!(
                        "{} {}",
                        t(lang, "Nueva versión disponible:", "New version available:"),
                        rel.tag
                    ))
                    .strong()
                    .size(14.5)
                    .color(ui_kit::TEXT_PRIMARY),
                );
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "{}: v{APP_VERSION}  ->  {} ({})",
                    t(lang, "Versión actual", "Current version"),
                    rel.tag,
                    rel.asset_name
                ))
                .small()
                .color(ui_kit::TEXT_SECONDARY),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(t(
                    lang,
                    "Se descargará la nueva versión, se actualizará el lanzador de GNOME, se eliminará la versión previa y la app se reiniciará automáticamente.",
                    "The new version will be downloaded, the GNOME launcher updated, the previous version removed, and the app restarted automatically.",
                ))
                .small()
                .color(ui_kit::TEXT_MUTED),
            );

            if self.updating_app {
                ui.add_space(10.0);
                let (frac, stage_txt) = if let Some(up) = &self.update_progress {
                    (up.fraction, up.stage.clone())
                } else {
                    (
                        0.02,
                        t(
                            lang,
                            "Preparando actualización...",
                            "Preparing update...",
                        )
                        .to_string(),
                    )
                };
                let pct = (frac * 100.0).clamp(0.0, 100.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{pct:.0}%"))
                                .monospace()
                                .small()
                                .strong()
                                .color(ui_kit::TEXT_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&stage_txt).small().color(ui_kit::ACCENT),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&stage_txt);
                        });
                    });
                });
                ui.add_space(4.0);
                ui_kit::slim_progress_bar(ui, frac, ui_kit::ACCENT, ui.available_width(), 7.0);
            } else if let Some((false, err)) = &self.updater_status {
                ui.add_space(8.0);
                ui.horizontal_top(|ui| {
                    ui_kit::icon_cross(ui, ui_kit::ERR);
                    ui.add(
                        egui::Label::new(RichText::new(err).small().color(ui_kit::ERR)).wrap(),
                    );
                });
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.updating_app {
                    if ui_kit::danger_button(
                        ui,
                        !self.update_cancel.is_cancelled(),
                        t(lang, "Cancelar", "Cancel"),
                    )
                    .clicked()
                    {
                        cancel_update = true;
                    }
                } else {
                    if ui_kit::primary_button(
                        ui,
                        !self.running,
                        t(lang, "Actualizar ahora", "Update now"),
                        Vec2::new(132.0, 28.0),
                    )
                    .clicked()
                    {
                        trigger_update = true;
                    }
                    if !rel.html_url.is_empty()
                        && ui_kit::ghost_button(
                            ui,
                            true,
                            t(lang, "Ver notas", "Release notes"),
                        )
                        .clicked()
                    {
                        let _ = open::that(&rel.html_url);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui_kit::ghost_button(ui, true, t(lang, "Más tarde", "Later"))
                            .clicked()
                        {
                            later_clicked = true;
                        }
                    });
                }
            });
        });

        self.show_update_dialog = open && !later_clicked;
        if cancel_update {
            self.update_cancel.cancel();
        }
        if trigger_update {
            self.start_auto_update(ctx.clone(), true);
        }
    }

    fn render_uninstall_confirm_window(&mut self, ctx: &egui::Context) {
        if !self.show_uninstall_dialog {
            return;
        }
        let lang = self.lang();
        let mut open = self.show_uninstall_dialog;
        let mut cancel_clicked = false;
        let mut confirm_clicked = false;

        let bounds = modal_window_bounds(
            ctx.screen_rect(),
            Vec2::new(460.0, 290.0),
            Vec2::new(340.0, 200.0),
        );

        egui::Window::new(t(
            lang,
            "Confirmar desinstalación",
            "Confirm uninstall",
        ))
        .id(egui::Id::new("uninstall_confirm_modal_v1"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .constrain_to(bounds.constrain_rect)
        .vscroll(true)
        .default_pos(bounds.default_pos)
        .default_size(bounds.default_size)
        .min_size(bounds.min_size)
        .max_size(bounds.max_size)
        .show(ctx, |ui| {
            ui.label(
                RichText::new(t(
                    lang,
                    "Se eliminarán la .AppImage de ~/AppImages, el acceso del menú de GNOME y el icono del sistema.",
                    "The .AppImage in ~/AppImages, the GNOME menu launcher, and the system icon will be removed.",
                ))
                .small()
                .color(ui_kit::TEXT_PRIMARY),
            );

            ui.add_space(10.0);

            if !self.residual_data_items.is_empty() {
                let total_bytes: u64 = self
                    .residual_data_items
                    .iter()
                    .map(|it| it.size_bytes)
                    .sum();
                egui::Frame::NONE
                    .fill(ui_kit::BG_INPUT)
                    .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.checkbox(
                            &mut self.uninstall_remove_residual,
                            RichText::new(format!(
                                "{} ({})",
                                t(
                                    lang,
                                    "Eliminar también datos residuales",
                                    "Also delete residual app data"
                                ),
                                format_bytes_human(total_bytes)
                            ))
                            .strong()
                            .small(),
                        );
                        ui.add_space(4.0);
                        for item in &self.residual_data_items {
                            let lbl = match lang {
                                UiLanguage::Es => item.label_es,
                                UiLanguage::En => item.label_en,
                            };
                            ui.label(
                                RichText::new(format!(
                                    "• {lbl} ({}): {}",
                                    format_bytes_human(item.size_bytes),
                                    item.path.display()
                                ))
                                .monospace()
                                .size(10.5)
                                .color(ui_kit::TEXT_SECONDARY),
                            );
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(t(
                                lang,
                                "Tus archivos PDF originales y los HTML guardados en tu biblioteca nunca se borran.",
                                "Your original PDF files and saved HTML books are never touched.",
                            ))
                            .small()
                            .color(ui_kit::TEXT_MUTED),
                        );
                    });
            } else {
                ui.label(
                    RichText::new(t(
                        lang,
                        "No se detectaron archivos residuales adicionales.",
                        "No additional residual data directories were found.",
                    ))
                    .small()
                    .color(ui_kit::TEXT_MUTED),
                );
            }

            ui.add_space(12.0);
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui_kit::danger_button(
                    ui,
                    !self.updating_app && !self.running,
                    t(lang, "Desinstalar", "Uninstall"),
                )
                .clicked()
                {
                    confirm_clicked = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui_kit::ghost_button(ui, true, t(lang, "Cancelar", "Cancel")).clicked() {
                        cancel_clicked = true;
                    }
                });
            });
        });

        self.show_uninstall_dialog = open && !cancel_clicked && !confirm_clicked;
        if confirm_clicked {
            let remove_residual = self.uninstall_remove_residual;
            if remove_residual {
                self.skip_save_on_exit = true;
                self.cfg_dirty_since = None;
            }
            self.updating_app = true;
            self.updater_status = None;
            let tx = self.ui_tx.clone();
            self.rt.spawn(async move {
                let res = uninstall_installed_app(remove_residual, lang).await;
                let _ = tx.send(AsyncUiMsg::AppImageActionDone(res));
            });
        }
    }
}

impl eframe::App for TraductorApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cancel_signal.cancel();
        if !self.skip_save_on_exit {
            self.cfg.save();
        }
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(deadline) = self.pending_exit_at {
            if Instant::now() >= deadline {
                std::process::exit(0);
            }
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        self.handle_zoom_shortcuts(ctx);
        self.flush_cfg_if_due();
        self.poll_async(ctx);
        if self.running
            || self.inspecting
            || self.testing_connection
            || self.detecting_ai
            || self.checking_startup_update
            || self.updating_app
        {
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        let lang = self.lang();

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
        let mut requested_lang: Option<UiLanguage> = None;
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
                        RichText::new(app_title(lang))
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
                                ui.label(
                                    RichText::new(t(lang, "Motor listo", "Engine ready"))
                                        .small()
                                        .color(ui_kit::TEXT_SECONDARY),
                                )
                                .on_hover_text(&hover);
                                ui_kit::status_dot(ui, ui_kit::OK, true);
                            }
                            Err(e) => {
                                ui.label(
                                    RichText::new(t(lang, "Sin motor", "No engine"))
                                        .small()
                                        .color(ui_kit::ERR),
                                )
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
                                    .on_hover_text(t(lang, "Aumentar zoom (Ctrl +)", "Zoom in (Ctrl +)"))
                                    .clicked()
                                {
                                    self.apply_zoom_delta(ctx, 0.1);
                                }
                                if ui_kit::ghost_button(ui, true, &format!("{zoom_pct}%"))
                                    .on_hover_text(t(
                                        lang,
                                        "Restablecer 100% (Ctrl 0)",
                                        "Reset 100% (Ctrl 0)",
                                    ))
                                    .clicked()
                                {
                                    self.reset_zoom(ctx);
                                }
                                if ui_kit::ghost_button(ui, true, "-")
                                    .on_hover_text(t(lang, "Disminuir zoom (Ctrl -)", "Zoom out (Ctrl -)"))
                                    .clicked()
                                {
                                    self.apply_zoom_delta(ctx, -0.1);
                                }
                            });

                        ui.add_space(4.0);

                        // Compact bilingual ES | EN switcher pill
                        egui::Frame::NONE
                            .fill(ui_kit::BG_SURFACE)
                            .stroke(Stroke::new(1.0, ui_kit::BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(2, 1))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (code_lang, lbl, tip) in [
                                    (UiLanguage::En, "EN", "Switch interface to English"),
                                    (UiLanguage::Es, "ES", "Cambiar interfaz a Español"),
                                ] {
                                    let active = lang == code_lang;
                                    let fill = if active {
                                        ui_kit::ACCENT_SOFT
                                    } else {
                                        Color32::TRANSPARENT
                                    };
                                    let stroke = if active {
                                        Stroke::new(1.0, ui_kit::ACCENT)
                                    } else {
                                        Stroke::NONE
                                    };
                                    let col = if active {
                                        Color32::WHITE
                                    } else {
                                        ui_kit::TEXT_SECONDARY
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new(lbl).small().color(col))
                                                .fill(fill)
                                                .stroke(stroke)
                                                .corner_radius(CornerRadius::same(4))
                                                .min_size(Vec2::new(26.0, 20.0)),
                                        )
                                        .on_hover_text(tip)
                                        .clicked()
                                    {
                                        requested_lang = Some(code_lang);
                                    }
                                }
                            });

                        ui.add_space(4.0);
                        let about_highlighted =
                            self.show_about_window || self.available_update.is_some();
                        let about_fill = if about_highlighted {
                            ui_kit::ACCENT_SOFT
                        } else {
                            ui_kit::BG_SURFACE_ALT
                        };
                        let about_stroke = if about_highlighted {
                            Stroke::new(1.0, ui_kit::ACCENT)
                        } else {
                            Stroke::new(1.0, ui_kit::BORDER_STRONG)
                        };
                        let about_txt_col = if about_highlighted {
                            Color32::WHITE
                        } else {
                            ui_kit::TEXT_PRIMARY
                        };
                        let about_lbl = if self.available_update.is_some() {
                            format!("{} •", t(lang, "Acerca de", "About"))
                        } else {
                            t(lang, "Acerca de", "About").to_string()
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(about_lbl)
                                        .small()
                                        .strong()
                                        .color(about_txt_col),
                                )
                                .fill(about_fill)
                                .stroke(about_stroke)
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(78.0, 24.0)),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(t(
                                lang,
                                "Autor, instalación con appimage-setup y actualizaciones desde GitHub",
                                "Author, appimage-setup installation & GitHub updates",
                            ))
                            .clicked()
                        {
                            self.installed_app = detect_installed_app();
                            self.show_about_window = true;
                        }
                    });
                });
            });

        if let Some(next_lang) = requested_lang {
            self.set_language(ctx, next_lang);
        }
        let lang = self.lang();

        // ================= SILENT STARTUP UPDATE OFFER (ONLY WHEN NEWER & MODAL CLOSED) =================
        let mut banner_trigger_update = false;
        let mut banner_cancel_update = false;
        if let Some(rel) = self.available_update.clone() {
            if !self.update_banner_dismissed && !self.show_update_dialog {
                egui::TopBottomPanel::top("update_banner")
                    .frame(
                        egui::Frame::NONE
                            .fill(ui_kit::ACCENT_SOFT)
                            .inner_margin(Margin::symmetric(16, 6))
                            .stroke(Stroke::new(1.0, ui_kit::ACCENT)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            if self.updating_app {
                                ui.spinner();
                                let (frac, stage) = if let Some(up) = &self.update_progress {
                                    (up.fraction, up.stage.as_str())
                                } else {
                                    (0.02, t(lang, "Actualizando...", "Updating..."))
                                };
                                ui_kit::slim_progress_bar(ui, frac, ui_kit::ACCENT, 130.0, 6.0);
                                ui.label(
                                    RichText::new(format!("{:.0}% · {stage}", frac * 100.0))
                                        .small()
                                        .strong()
                                        .color(Color32::WHITE),
                                );
                            } else {
                                ui_kit::status_dot(ui, ui_kit::ACCENT, true);
                                ui.label(
                                    RichText::new(format!(
                                        "{} {} ({} v{APP_VERSION})",
                                        t(
                                            lang,
                                            "Nueva actualización disponible:",
                                            "New update available:"
                                        ),
                                        rel.tag,
                                        t(lang, "actual", "current")
                                    ))
                                    .small()
                                    .strong()
                                    .color(Color32::WHITE),
                                );
                                if let Some((false, err)) = &self.updater_status {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("· {err}"))
                                                .small()
                                                .color(ui_kit::ERR),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(err);
                                }
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if self.updating_app {
                                        if ui_kit::ghost_button(
                                            ui,
                                            !self.update_cancel.is_cancelled(),
                                            t(lang, "Cancelar", "Cancel"),
                                        )
                                        .clicked()
                                        {
                                            banner_cancel_update = true;
                                        }
                                    } else {
                                        if ui_kit::ghost_button(
                                            ui,
                                            true,
                                            t(lang, "Más tarde", "Later"),
                                        )
                                        .clicked()
                                        {
                                            self.update_banner_dismissed = true;
                                        }
                                        if ui_kit::primary_button(
                                            ui,
                                            !self.running,
                                            t(lang, "Actualizar ahora", "Update now"),
                                            Vec2::new(118.0, 24.0),
                                        )
                                        .on_hover_text(t(
                                            lang,
                                            "Descarga la nueva versión, actualiza el lanzador de GNOME, borra la previa y reinicia automáticamente",
                                            "Downloads the new version, updates the GNOME launcher, removes the previous version, and restarts automatically",
                                        ))
                                        .clicked()
                                        {
                                            banner_trigger_update = true;
                                        }
                                    }
                                },
                            );
                        });
                    });
            }
        }
        if banner_cancel_update {
            self.update_cancel.cancel();
        }
        if banner_trigger_update {
            self.start_auto_update(ctx.clone(), true);
        }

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
                        let mode_short = match self.cfg.processing_mode {
                            ProcessingMode::TranslateEs => t(lang, "Traducir", "Translate"),
                            ProcessingMode::DirectHtmlNoAi => t(lang, "Solo HTML", "HTML only"),
                            ProcessingMode::FormatWithAiOriginal => {
                                t(lang, "Maquetar IA", "AI format")
                            }
                        };
                        ui.label(
                            RichText::new(format!(
                                "{} {} · {} {} · {} · {}",
                                info.num_pages,
                                t(lang, "págs", "pages"),
                                info.num_chapters,
                                t(lang, "caps", "chaps"),
                                mode_short,
                                self.current_theme_name()
                            ))
                            .small()
                            .color(ui_kit::TEXT_MUTED),
                        );
                    } else {
                        ui.label(
                            RichText::new(t(
                                lang,
                                "Selecciona o arrastra un PDF para comenzar",
                                "Select or drag a PDF to begin",
                            ))
                            .small()
                            .color(ui_kit::TEXT_MUTED),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.running {
                            let lbl = if self.cancelling {
                                t(lang, "Cancelando...", "Cancelling...")
                            } else {
                                t(lang, "Cancelar", "Cancel")
                            };
                            if ui_kit::danger_button(ui, !self.cancelling, lbl).clicked() {
                                self.request_cancel();
                            }
                        } else {
                            let ai_ready = !self.cfg.processing_mode.uses_ai()
                                || self.cfg.provider != ProviderKind::Auto
                                || !self.detecting_ai;
                            let can_start = self.pdf_path.is_some()
                                && self.paths.is_ok()
                                && !self.inspecting
                                && ai_ready;
                            if ui_kit::primary_button(
                                ui,
                                can_start,
                                mode_cta(lang, self.cfg.processing_mode),
                                Vec2::new(158.0, 32.0),
                            )
                            .clicked()
                            {
                                self.start_processing();
                            }
                        }

                        if self.has_progress_session
                            && ui_kit::secondary_button(
                                ui,
                                true,
                                t(lang, "Ver progreso", "View progress"),
                            )
                            .clicked()
                        {
                            self.show_progress_window = true;
                        }
                    });
                });
            });

        // ================= CENTRAL WORKSPACE =================
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(ui_kit::BG_CANVAS)
                    .inner_margin(Margin::same(16)),
            )
            .show(ctx, |ui| {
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
                                        "{} · {:.1} MB · {} {}",
                                        t(lang, "HTML listo", "HTML ready"),
                                        res.size_mb,
                                        res.chapters_done,
                                        t(lang, "capítulos", "chapters")
                                    ))
                                    .strong()
                                    .small()
                                    .color(ui_kit::TEXT_PRIMARY),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if let Some(saved) = &self.saved_html_path {
                                            if let Some(dir) = saved.parent() {
                                                if ui_kit::secondary_button(
                                                    ui,
                                                    true,
                                                    t(lang, "Carpeta", "Folder"),
                                                )
                                                .clicked()
                                                {
                                                    let _ = open::that(dir);
                                                }
                                            }
                                            if ui_kit::secondary_button(
                                                ui,
                                                true,
                                                t(lang, "Abrir", "Open"),
                                            )
                                            .clicked()
                                            {
                                                let _ = open::that(saved);
                                            }
                                        }
                                        if ui_kit::primary_button(
                                            ui,
                                            true,
                                            t(lang, "Guardar HTML...", "Save HTML..."),
                                            Vec2::new(124.0, 26.0),
                                        )
                                        .clicked()
                                        {
                                            self.prompt_save_html();
                                        }
                                    },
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
                    ui.add_space(10.0);
                }

                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.columns(2, |cols| {
                        // ================= LEFT COLUMN: DOCUMENTO, PORTADA, TEMA =================
                        ui_kit::card(&mut cols[0], |ui| {
                            ui.horizontal(|ui| {
                                ui_kit::section_title(ui, t(lang, "Documento", "Document"));
                                if self.pdf_path.is_some() {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui_kit::ghost_button(
                                                ui,
                                                !self.running,
                                                t(lang, "Cambiar", "Change"),
                                            )
                                            .clicked()
                                            {
                                                if let Some(path) = rfd::FileDialog::new()
                                                    .set_title(t(
                                                        lang,
                                                        "Seleccionar PDF",
                                                        "Select PDF",
                                                    ))
                                                    .add_filter("PDF", &["pdf"])
                                                    .pick_file()
                                                {
                                                    self.select_pdf(path);
                                                }
                                            }
                                        },
                                    );
                                }
                            });
                            ui.add_space(6.0);

                            if let Some(pdf) = &self.pdf_path.clone() {
                                let fname = pdf
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("document.pdf");
                                ui.label(RichText::new(fname).strong().size(13.0))
                                    .on_hover_text(pdf.display().to_string());

                                ui.horizontal(|ui| {
                                    if self.inspecting {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new(t(
                                                lang,
                                                "Analizando...",
                                                "Analyzing...",
                                            ))
                                            .small()
                                            .color(ui_kit::TEXT_SECONDARY),
                                        );
                                    } else if let Some(err) = &self.inspect_error {
                                        ui_kit::icon_cross(ui, ui_kit::ERR);
                                        ui.label(RichText::new(err).small().color(ui_kit::ERR));
                                    } else if let Some(info) = &self.pdf_info {
                                        ui_kit::status_dot(ui, ui_kit::OK, false);
                                        ui.label(
                                            RichText::new(format!(
                                                "{} {} · {} {}",
                                                info.num_pages,
                                                t(lang, "págs", "pages"),
                                                info.num_chapters,
                                                t(lang, "capítulos", "chapters")
                                            ))
                                            .small()
                                            .color(ui_kit::TEXT_SECONDARY),
                                        )
                                        .on_hover_text(t(
                                            lang,
                                            "El PDF original solo se lee y nunca se borra",
                                            "The original PDF is read-only and never deleted",
                                        ));
                                    }
                                });

                                ui.add_space(6.0);
                                let title_hint = if self.cfg.processing_mode == ProcessingMode::TranslateEs {
                                    t(lang, "Título del HTML en español", "Output HTML title (Spanish)")
                                } else {
                                    t(lang, "Título del documento HTML", "Output HTML title")
                                };
                                ui.add_enabled(
                                    !self.running,
                                    egui::TextEdit::singleline(&mut self.book_title)
                                        .desired_width(f32::INFINITY)
                                        .hint_text(title_hint),
                                );

                                ui.add_space(4.0);
                                egui::CollapsingHeader::new(
                                    RichText::new(t(
                                        lang,
                                        "Metadatos editoriales",
                                        "Editorial metadata",
                                    ))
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
                                            ui.label(
                                                RichText::new(t(lang, "Subtítulo", "Subtitle"))
                                                    .small()
                                                    .color(ui_kit::TEXT_SECONDARY),
                                            );
                                            ui.add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.book_subtitle)
                                                    .desired_width(f32::INFINITY)
                                                    .hint_text(t(
                                                        lang,
                                                        "Autores · Editorial · Edición",
                                                        "Authors · Publisher · Edition",
                                                    )),
                                            );
                                            ui.end_row();

                                            ui.label(
                                                RichText::new(t(lang, "Etiqueta", "Label"))
                                                    .small()
                                                    .color(ui_kit::TEXT_SECONDARY),
                                            );
                                            ui.add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.book_kicker)
                                                    .desired_width(f32::INFINITY),
                                            );
                                            ui.end_row();
                                        });
                                });
                            } else if ui_kit::pdf_dropzone(
                                ui,
                                !self.running,
                                file_hovered,
                                t(lang, "Suelta el PDF aquí", "Drop PDF here"),
                                t(
                                    lang,
                                    "Seleccionar o arrastrar PDF",
                                    "Select or drag a PDF",
                                ),
                                t(
                                    lang,
                                    "El archivo original nunca se modifica ni se borra",
                                    "Original file is never modified or deleted",
                                ),
                            )
                            .clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title(t(lang, "Seleccionar PDF", "Select PDF"))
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
                                ui_kit::section_title(ui, t(lang, "Portada", "Cover"));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let changed = ui_kit::segmented_control(
                                            ui,
                                            !self.running,
                                            &mut self.cfg.cover_mode,
                                            &[
                                                (
                                                    CoverMode::PdfImage,
                                                    t(lang, "Imagen", "Image"),
                                                    t(
                                                        lang,
                                                        "Portada con imagen del PDF o archivo propio",
                                                        "Cover using PDF page or custom image",
                                                    ),
                                                ),
                                                (
                                                    CoverMode::EditorialOnly,
                                                    t(lang, "Editorial", "Editorial"),
                                                    t(
                                                        lang,
                                                        "Solo título y estadísticas, sin imagen",
                                                        "Title and stats only, no image",
                                                    ),
                                                ),
                                                (
                                                    CoverMode::None,
                                                    t(lang, "Ninguna", "None"),
                                                    t(
                                                        lang,
                                                        "Abrir directo en índice y capítulos",
                                                        "Open directly on index and chapters",
                                                    ),
                                                ),
                                            ],
                                        );
                                        if changed {
                                            self.mark_cfg_dirty();
                                        }
                                    },
                                );
                            });

                            if self.cfg.cover_mode != CoverMode::None {
                                ui.add_space(8.0);
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        if self.cfg.cover_mode == CoverMode::PdfImage {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(t(lang, "Página", "Page"))
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                let max_p = self
                                                    .pdf_info
                                                    .as_ref()
                                                    .map(|i| i.num_pages.max(1))
                                                    .unwrap_or(999);
                                                let dv = ui.add_enabled(
                                                    !self.running
                                                        && self.custom_cover_path.is_none(),
                                                    egui::DragValue::new(&mut self.cover_page)
                                                        .range(1..=max_p),
                                                );
                                                if (dv.drag_stopped() || dv.lost_focus())
                                                    && self.cover_page
                                                        != self.last_inspected_cover_page
                                                    && self.pdf_path.is_some()
                                                {
                                                    self.trigger_inspect(false);
                                                }

                                                if let Some(custom) =
                                                    &self.custom_cover_path.clone()
                                                {
                                                    let cname = custom
                                                        .file_name()
                                                        .and_then(|s| s.to_str())
                                                        .unwrap_or("image");
                                                    ui.label(
                                                        RichText::new(cname)
                                                            .small()
                                                            .color(ui_kit::ACCENT),
                                                    );
                                                    if ui_kit::ghost_button(ui, !self.running, "x")
                                                        .on_hover_text(t(
                                                            lang,
                                                            "Volver a página del PDF",
                                                            "Revert to PDF page",
                                                        ))
                                                        .clicked()
                                                    {
                                                        self.custom_cover_path = None;
                                                        self.cover_error = None;
                                                        self.trigger_inspect(false);
                                                    }
                                                } else if ui_kit::secondary_button(
                                                    ui,
                                                    !self.running,
                                                    t(lang, "Imagen propia...", "Custom image..."),
                                                )
                                                .clicked()
                                                {
                                                    if let Some(img) = rfd::FileDialog::new()
                                                        .set_title(t(
                                                            lang,
                                                            "Elegir imagen de portada",
                                                            "Choose cover image",
                                                        ))
                                                        .add_filter(
                                                            t(lang, "Imágenes", "Images"),
                                                            &["png", "jpg", "jpeg", "webp"],
                                                        )
                                                        .pick_file()
                                                    {
                                                        match self
                                                            .load_preview_texture(ctx, &img, true)
                                                        {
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
                                                ui.label(
                                                    RichText::new(err).small().color(ui_kit::ERR),
                                                );
                                            }
                                            ui.add_space(4.0);
                                        }

                                        if self.cfg.cover_mode == CoverMode::PdfImage {
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .add_enabled(
                                                        !self.running,
                                                        egui::Checkbox::new(
                                                            &mut self.cfg.theme_cover_from_image,
                                                            t(
                                                                lang,
                                                                "Tematizar portada",
                                                                "Theme cover from image",
                                                            ),
                                                        ),
                                                    )
                                                    .on_hover_text(t(
                                                        lang,
                                                        "Adapta el fondo y acentos de la portada HTML a los colores de la tapa del libro",
                                                        "Adapts the HTML cover header gradient and accents to the book cover colors",
                                                    ))
                                                    .changed()
                                                {
                                                    self.mark_cfg_dirty();
                                                }
                                                if self.cfg.theme_cover_from_image {
                                                    if let Some(swatches) =
                                                        self.cover_palette_preview
                                                    {
                                                        ui.add_space(2.0);
                                                        for col in swatches {
                                                            let (rect, _) = ui.allocate_exact_size(
                                                                Vec2::splat(11.0),
                                                                egui::Sense::hover(),
                                                            );
                                                            ui.painter().circle_filled(
                                                                rect.center(),
                                                                4.8,
                                                                col,
                                                            );
                                                            ui.painter().circle_stroke(
                                                                rect.center(),
                                                                4.8,
                                                                Stroke::new(
                                                                    0.8,
                                                                    Color32::from_white_alpha(85),
                                                                ),
                                                            );
                                                        }
                                                    }
                                                }
                                            });
                                        }
                                    });

                                    if self.cfg.cover_mode == CoverMode::PdfImage {
                                        if let Some(tex) = &self.cover_texture {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let sz = tex.size_vec2();
                                                    let scale = (68.0 / sz.x.max(1.0))
                                                        .min(92.0 / sz.y.max(1.0));
                                                    egui::Frame::NONE
                                                        .stroke(Stroke::new(
                                                            1.0,
                                                            ui_kit::BORDER_SUBTLE,
                                                        ))
                                                        .corner_radius(CornerRadius::same(5))
                                                        .show(ui, |ui| {
                                                            ui.add(
                                                                egui::Image::new((
                                                                    tex.id(),
                                                                    sz * scale,
                                                                ))
                                                                .corner_radius(4.0),
                                                            );
                                                        });
                                                },
                                            );
                                        }
                                    }
                                });
                            }
                        });

                        cols[0].add_space(10.0);

                        // Theme Card (4x3 visual mini-previews)
                        ui_kit::card(&mut cols[0], |ui| {
                            self.render_theme_grid(ui);
                        });

                        // ================= RIGHT COLUMN: MODO / MOTOR DE IA / OPCIONES =================
                        ui_kit::card(&mut cols[1], |ui| {
                            // Top row: Mode segmented selector
                            ui.horizontal(|ui| {
                                ui_kit::section_title(ui, t(lang, "Modo", "Mode"));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let changed = ui_kit::segmented_control(
                                            ui,
                                            !self.running,
                                            &mut self.cfg.processing_mode,
                                            &[
                                                (
                                                    ProcessingMode::TranslateEs,
                                                    t(lang, "Traducir", "Translate"),
                                                    t(
                                                        lang,
                                                        "Traduce el PDF al español académico con IA",
                                                        "Translates PDF into academic Spanish with AI",
                                                    ),
                                                ),
                                                (
                                                    ProcessingMode::DirectHtmlNoAi,
                                                    t(lang, "Solo HTML", "HTML only"),
                                                    t(
                                                        lang,
                                                        "Convierte el PDF a HTML en su idioma original sin IA (100 % offline e instantáneo)",
                                                        "Converts PDF directly to HTML in its original language without AI (100% offline & instant)",
                                                    ),
                                                ),
                                                (
                                                    ProcessingMode::FormatWithAiOriginal,
                                                    t(lang, "Maquetar IA", "AI format"),
                                                    t(
                                                        lang,
                                                        "Conserva el idioma original pero usa IA para tablas, puntos clave y guías",
                                                        "Keeps original language verbatim while using AI for tables, takeaways & guidelines",
                                                    ),
                                                ),
                                            ],
                                        );
                                        if changed {
                                            self.sync_default_kicker();
                                            self.mark_cfg_dirty();
                                        }
                                    },
                                );
                            });

                            ui.add_space(8.0);

                            if !self.cfg.processing_mode.uses_ai() {
                                // Calm offline direct-conversion strip (no AI needed)
                                egui::Frame::NONE
                                    .fill(ui_kit::OK_BG)
                                    .stroke(Stroke::new(1.0, ui_kit::OK_BORDER))
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(10, 8))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui_kit::status_dot(ui, ui_kit::OK, true);
                                            ui.label(
                                                RichText::new(t(
                                                    lang,
                                                    "Sin IA · 100 % offline e instantáneo",
                                                    "No AI required · 100% offline & instant",
                                                ))
                                                .strong()
                                                .small()
                                                .color(Color32::WHITE),
                                            );
                                        });
                                        ui.add_space(3.0);
                                        ui.label(
                                            RichText::new(t(
                                                lang,
                                                "Conserva el idioma original del PDF con figuras recortadas, tablas, portada, buscador y los 12 temas.",
                                                "Preserves the PDF's original language with cropped figures, tables, cover, offline search, and all 12 themes.",
                                            ))
                                            .small()
                                            .color(ui_kit::TEXT_SECONDARY),
                                        );
                                    });
                            } else {
                                ui.separator();
                                ui.add_space(6.0);

                                ui.horizontal(|ui| {
                                    ui_kit::section_title(ui, t(lang, "Motor de IA", "AI Engine"));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if self.testing_connection {
                                                ui.spinner();
                                            } else if ui_kit::ghost_button(
                                                ui,
                                                !self.running,
                                                t(lang, "Probar", "Test"),
                                            )
                                            .on_hover_text(t(
                                                lang,
                                                "Probar conexión con el motor activo",
                                                "Test connection with active AI engine",
                                            ))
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
                                                    let _ =
                                                        tx.send(AsyncUiMsg::ConnectionTested(res));
                                                });
                                            }
                                            if ui_kit::ghost_button(
                                                ui,
                                                !self.running && !self.detecting_ai,
                                                t(lang, "Reescanear", "Rescan"),
                                            )
                                            .on_hover_text(t(
                                                lang,
                                                "Buscar herramientas de IA instaladas",
                                                "Scan for installed AI tools",
                                            ))
                                            .clicked()
                                            {
                                                self.trigger_ai_detection();
                                            }
                                        },
                                    );
                                });
                                ui.add_space(6.0);

                                // Compact 1-line status strip
                                if self.detecting_ai {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new(t(
                                                lang,
                                                "Detectando IA...",
                                                "Detecting AI...",
                                            ))
                                            .small()
                                            .color(ui_kit::TEXT_SECONDARY),
                                        );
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
                                                        RichText::new(t(
                                                            lang, "· listo", "· ready",
                                                        ))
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
                                                for (idx, b) in
                                                    self.detection.backends.iter().enumerate()
                                                {
                                                    let sel = idx == self.selected_auto_idx;
                                                    if ui
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::Button::new(
                                                                RichText::new(&b.label).small(),
                                                            )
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
                                                        RichText::new(t(
                                                            lang,
                                                            "Sin IA local detectada — elige un proveedor o usa «Solo HTML»",
                                                            "No local AI detected — choose a provider or use \"HTML only\"",
                                                        ))
                                                        .small()
                                                        .color(ui_kit::WARN),
                                                    );
                                                });
                                            })
                                            .response
                                            .on_hover_text(t(
                                                lang,
                                                "Instala Antigravity, Gemini CLI, Claude, Codex, Ollama o LM Studio, usa una API Key, o cambia al modo «Solo HTML»",
                                                "Install Antigravity, Gemini CLI, Claude, Codex, Ollama, or LM Studio, enter an API Key, or switch to \"HTML only\"",
                                            ));
                                    }
                                    ui.add_space(6.0);
                                }

                                // Provider selector
                                let prev_prov = self.cfg.provider;
                                ui.add_enabled_ui(!self.running, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(t(lang, "Proveedor", "Provider"))
                                                .small()
                                                .color(ui_kit::TEXT_SECONDARY),
                                        );
                                        egui::ComboBox::from_id_salt("provider_combo")
                                            .width((ui.available_width() - 8.0).max(160.0))
                                            .selected_text(provider_short(lang, self.cfg.provider))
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
                                                    ui.selectable_value(
                                                        &mut self.cfg.provider,
                                                        pk,
                                                        provider_short(lang, pk),
                                                    )
                                                    .on_hover_text(provider_long(lang, pk));
                                                }
                                            });
                                    });
                                });
                                if self.cfg.provider != prev_prov {
                                    self.connection_status = None;
                                    self.mark_cfg_dirty();
                                }

                                // Provider-specific fields
                                match self.cfg.provider {
                                    ProviderKind::Auto => {
                                        if let Some(b) = self.resolved_detected_backend() {
                                            if b.kind.is_cli() {
                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(t(lang, "Modelo", "Model"))
                                                            .small()
                                                            .color(ui_kit::TEXT_SECONDARY),
                                                    );
                                                    if ui
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::TextEdit::singleline(
                                                                &mut self.cfg.cli_model,
                                                            )
                                                            .desired_width(f32::INFINITY)
                                                            .hint_text(t(
                                                                lang,
                                                                "Por defecto",
                                                                "Default",
                                                            )),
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
                                            if let Some(b) =
                                                self.detection.find_kind(self.cfg.provider)
                                            {
                                                ui_kit::status_dot(ui, ui_kit::OK, false);
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "Detectado",
                                                        "Detected",
                                                    ))
                                                    .small()
                                                    .color(ui_kit::OK),
                                                )
                                                .on_hover_text(&b.detail);
                                            } else {
                                                ui_kit::status_dot(ui, ui_kit::WARN, false);
                                                ui.label(
                                                    RichText::new(t(
                                                        lang,
                                                        "No encontrado",
                                                        "Not found",
                                                    ))
                                                    .small()
                                                    .color(ui_kit::WARN),
                                                );
                                            }
                                            ui.add_space(8.0);
                                            if ui
                                                .add_enabled(
                                                    !self.running,
                                                    egui::TextEdit::singleline(
                                                        &mut self.cfg.cli_model,
                                                    )
                                                    .desired_width(f32::INFINITY)
                                                    .hint_text(t(
                                                        lang,
                                                        "Modelo (por defecto)",
                                                        "Model (default)",
                                                    )),
                                                )
                                                .changed()
                                            {
                                                self.mark_cfg_dirty();
                                            }
                                        });
                                    }
                                    ProviderKind::LmStudio => {
                                        ui.add_space(6.0);
                                        egui::Grid::new("lm_grid")
                                            .num_columns(2)
                                            .spacing([8.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new("URL")
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                if ui
                                                    .add_enabled(
                                                        !self.running,
                                                        egui::TextEdit::singleline(
                                                            &mut self.cfg.lmstudio_base_url,
                                                        )
                                                        .desired_width(f32::INFINITY),
                                                    )
                                                    .changed()
                                                {
                                                    self.mark_cfg_dirty();
                                                }
                                                ui.end_row();

                                                ui.label(
                                                    RichText::new(t(lang, "Modelo", "Model"))
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::TextEdit::singleline(
                                                                &mut self.cfg.lmstudio_model,
                                                            )
                                                            .desired_width(160.0)
                                                            .hint_text(t(
                                                                lang,
                                                                "Automático",
                                                                "Automatic",
                                                            )),
                                                        )
                                                        .changed()
                                                    {
                                                        self.mark_cfg_dirty();
                                                    }
                                                    if ui_kit::secondary_button(
                                                        ui,
                                                        !self.running,
                                                        t(lang, "Detectar", "Detect"),
                                                    )
                                                    .clicked()
                                                    {
                                                        let url =
                                                            self.cfg.lmstudio_base_url.clone();
                                                        let tx = self.ui_tx.clone();
                                                        self.rt.spawn(async move {
                                                            let _ = tx.send(
                                                                AsyncUiMsg::LmStudioModels(
                                                                    LlmClient::list_lmstudio_models(
                                                                        &url,
                                                                    )
                                                                    .await,
                                                                ),
                                                            );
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
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::Button::new(
                                                                RichText::new(m).small(),
                                                            ),
                                                        )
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
                                        egui::Grid::new("ol_grid")
                                            .num_columns(2)
                                            .spacing([8.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new("URL")
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                if ui
                                                    .add_enabled(
                                                        !self.running,
                                                        egui::TextEdit::singleline(
                                                            &mut self.cfg.ollama_base_url,
                                                        )
                                                        .desired_width(f32::INFINITY),
                                                    )
                                                    .changed()
                                                {
                                                    self.mark_cfg_dirty();
                                                }
                                                ui.end_row();

                                                ui.label(
                                                    RichText::new(t(lang, "Modelo", "Model"))
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::TextEdit::singleline(
                                                                &mut self.cfg.ollama_model,
                                                            )
                                                            .desired_width(160.0),
                                                        )
                                                        .changed()
                                                    {
                                                        self.mark_cfg_dirty();
                                                    }
                                                    if ui_kit::secondary_button(
                                                        ui,
                                                        !self.running,
                                                        t(lang, "Detectar", "Detect"),
                                                    )
                                                    .clicked()
                                                    {
                                                        let url = self.cfg.ollama_base_url.clone();
                                                        let tx = self.ui_tx.clone();
                                                        self.rt.spawn(async move {
                                                            let _ =
                                                                tx.send(AsyncUiMsg::OllamaModels(
                                                                    LlmClient::list_ollama_models(
                                                                        &url,
                                                                    )
                                                                    .await,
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
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::Button::new(
                                                                RichText::new(m).small(),
                                                            ),
                                                        )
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
                                        egui::Grid::new("gem_grid")
                                            .num_columns(2)
                                            .spacing([8.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new("API Key")
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::TextEdit::singleline(
                                                                &mut self.cfg.gemini_api_key,
                                                            )
                                                            .password(!self.show_api_key)
                                                            .desired_width(185.0)
                                                            .hint_text(t(
                                                                lang,
                                                                "AIza... o $GEMINI_API_KEY",
                                                                "AIza... or $GEMINI_API_KEY",
                                                            )),
                                                        )
                                                        .changed()
                                                    {
                                                        self.mark_cfg_dirty();
                                                    }
                                                    ui.checkbox(
                                                        &mut self.show_api_key,
                                                        t(lang, "Ver", "Show"),
                                                    );
                                                });
                                                ui.end_row();

                                                ui.label(
                                                    RichText::new(t(lang, "Modelo", "Model"))
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::TextEdit::singleline(
                                                                &mut self.cfg.gemini_model,
                                                            )
                                                            .desired_width(150.0),
                                                        )
                                                        .changed()
                                                    {
                                                        self.mark_cfg_dirty();
                                                    }
                                                    if ui_kit::ghost_button(
                                                        ui,
                                                        !self.running,
                                                        "2.5-flash",
                                                    )
                                                    .clicked()
                                                    {
                                                        self.cfg.gemini_model =
                                                            "gemini-2.5-flash".to_string();
                                                        self.mark_cfg_dirty();
                                                    }
                                                    if ui_kit::ghost_button(
                                                        ui,
                                                        !self.running,
                                                        "2.5-pro",
                                                    )
                                                    .clicked()
                                                    {
                                                        self.cfg.gemini_model =
                                                            "gemini-2.5-pro".to_string();
                                                        self.mark_cfg_dirty();
                                                    }
                                                });
                                                ui.end_row();
                                            });
                                        if ui
                                            .add_enabled(
                                                !self.running,
                                                egui::Checkbox::new(
                                                    &mut self.cfg.remember_api_keys,
                                                    t(
                                                        lang,
                                                        "Guardar clave localmente",
                                                        "Save key locally",
                                                    ),
                                                ),
                                            )
                                            .changed()
                                        {
                                            self.mark_cfg_dirty();
                                        }
                                    }
                                    ProviderKind::OpenAiCompatible => {
                                        ui.add_space(6.0);
                                        egui::Grid::new("oai_grid")
                                            .num_columns(2)
                                            .spacing([8.0, 6.0])
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new("URL")
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                if ui
                                                    .add_enabled(
                                                        !self.running,
                                                        egui::TextEdit::singleline(
                                                            &mut self.cfg.openai_base_url,
                                                        )
                                                        .desired_width(f32::INFINITY),
                                                    )
                                                    .changed()
                                                {
                                                    self.mark_cfg_dirty();
                                                }
                                                ui.end_row();

                                                ui.label(
                                                    RichText::new("API Key")
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add_enabled(
                                                            !self.running,
                                                            egui::TextEdit::singleline(
                                                                &mut self.cfg.openai_api_key,
                                                            )
                                                            .password(!self.show_api_key)
                                                            .desired_width(185.0)
                                                            .hint_text("sk-..."),
                                                        )
                                                        .changed()
                                                    {
                                                        self.mark_cfg_dirty();
                                                    }
                                                    ui.checkbox(
                                                        &mut self.show_api_key,
                                                        t(lang, "Ver", "Show"),
                                                    );
                                                });
                                                ui.end_row();

                                                ui.label(
                                                    RichText::new(t(lang, "Modelo", "Model"))
                                                        .small()
                                                        .color(ui_kit::TEXT_SECONDARY),
                                                );
                                                if ui
                                                    .add_enabled(
                                                        !self.running,
                                                        egui::TextEdit::singleline(
                                                            &mut self.cfg.openai_model,
                                                        )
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
                                                egui::Checkbox::new(
                                                    &mut self.cfg.remember_api_keys,
                                                    t(
                                                        lang,
                                                        "Guardar clave localmente",
                                                        "Save key locally",
                                                    ),
                                                ),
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
                            }
                        });

                        cols[1].add_space(10.0);

                        // Guidelines & Advanced Card
                        ui_kit::card(&mut cols[1], |ui| {
                            ui_kit::section_title(ui, t(lang, "Opciones", "Options"));
                            ui.add_space(6.0);

                            if self.cfg.processing_mode.uses_ai() {
                                if ui
                                    .add_enabled(
                                        !self.running,
                                        egui::Checkbox::new(
                                            &mut self.cfg.include_guidelines,
                                            t(
                                                lang,
                                                "Guías clínicas vigentes (medicina)",
                                                "Latest clinical guidelines (medical)",
                                            ),
                                        ),
                                    )
                                    .on_hover_text(t(
                                        lang,
                                        "Opcional para libros médicos: busca siempre las últimas guías vigentes (ESC, AHA/ACC, WHO, NICE...) y habilita el glosario de siglas médicas",
                                        "Optional for medical books: always fetches the latest published guidelines (ESC, AHA/ACC, WHO, NICE...) and enables the medical abbreviation glossary",
                                    ))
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
                                                    .unwrap_or("guidelines.md");
                                                ui.label(
                                                    RichText::new(gname)
                                                        .small()
                                                        .color(ui_kit::ACCENT),
                                                );
                                                if ui_kit::ghost_button(ui, !self.running, "x")
                                                    .clicked()
                                                {
                                                    self.custom_guidelines_path = None;
                                                }
                                            } else if ui_kit::secondary_button(
                                                ui,
                                                !self.running,
                                                t(
                                                    lang,
                                                    "Cargar .md propio...",
                                                    "Load custom .md...",
                                                ),
                                            )
                                            .clicked()
                                            {
                                                if let Some(p) = rfd::FileDialog::new()
                                                    .set_title(t(
                                                        lang,
                                                        "Seleccionar archivo de guías",
                                                        "Select guidelines file",
                                                    ))
                                                    .add_filter(
                                                        t(lang, "Markdown / Texto", "Markdown / Text"),
                                                        &["md", "txt"],
                                                    )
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
                                                            &mut self
                                                                .cfg
                                                                .gemini_use_search_grounding,
                                                            t(
                                                                lang,
                                                                "Búsqueda web",
                                                                "Web search",
                                                            ),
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
                            }

                            let comp_short = compression_short(lang, self.cfg.compression);
                            let adv_summary = if self.cfg.processing_mode.uses_ai() {
                                format!(
                                    "{}  ·  {comp_short} · {} DPI · {} {}",
                                    t(lang, "Avanzado", "Advanced"),
                                    self.cfg.dpi,
                                    self.cfg.concurrency,
                                    t(lang, "hilos", "threads")
                                )
                            } else {
                                format!(
                                    "{}  ·  {comp_short} · {} DPI",
                                    t(lang, "Avanzado", "Advanced"),
                                    self.cfg.dpi
                                )
                            };
                            egui::CollapsingHeader::new(
                                RichText::new(adv_summary)
                                    .small()
                                    .color(ui_kit::TEXT_SECONDARY),
                            )
                            .id_salt("adv_collapse")
                            .default_open(false)
                            .show(ui, |ui| {
                                ui.add_space(4.0);
                                egui::Grid::new("adv_grid")
                                    .num_columns(2)
                                    .spacing([10.0, 6.0])
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(t(lang, "Capítulos", "Chapters"))
                                                .small()
                                                .color(ui_kit::TEXT_SECONDARY),
                                        );
                                        ui.add_enabled(
                                            !self.running,
                                            egui::TextEdit::singleline(
                                                &mut self.chapter_range_expr,
                                            )
                                            .desired_width(f32::INFINITY)
                                            .hint_text(t(
                                                lang,
                                                "Todos (o ej. 1-3, 5)",
                                                "All (or e.g. 1-3, 5)",
                                            )),
                                        );
                                        ui.end_row();

                                        if self.cfg.processing_mode.uses_ai() {
                                            ui.label(
                                                RichText::new(t(
                                                    lang,
                                                    "Concurrencia",
                                                    "Concurrency",
                                                ))
                                                .small()
                                                .color(ui_kit::TEXT_SECONDARY),
                                            );
                                            if ui
                                                .add_enabled(
                                                    !self.running,
                                                    egui::Slider::new(
                                                        &mut self.cfg.concurrency,
                                                        1..=8,
                                                    ),
                                                )
                                                .changed()
                                            {
                                                self.mark_cfg_dirty();
                                            }
                                            ui.end_row();
                                        }

                                        ui.label(
                                            RichText::new(t(
                                                lang,
                                                "Figuras (DPI)",
                                                "Figures (DPI)",
                                            ))
                                            .small()
                                            .color(ui_kit::TEXT_SECONDARY),
                                        );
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

                                        ui.label(
                                            RichText::new(t(lang, "Imágenes", "Images"))
                                                .small()
                                                .color(ui_kit::TEXT_SECONDARY),
                                        );
                                        let prev_comp = self.cfg.compression;
                                        ui.add_enabled_ui(!self.running, |ui| {
                                            egui::ComboBox::from_id_salt("img_comp_combo")
                                                .selected_text(compression_label(
                                                    lang,
                                                    self.cfg.compression,
                                                ))
                                                .show_ui(ui, |ui| {
                                                    for comp in [
                                                        ImageCompression::WebpHybrid90,
                                                        ImageCompression::WebpLossless,
                                                        ImageCompression::PngOriginal,
                                                    ] {
                                                        ui.selectable_value(
                                                            &mut self.cfg.compression,
                                                            comp,
                                                            compression_label(lang, comp),
                                                        );
                                                    }
                                                });
                                        });
                                        if self.cfg.compression != prev_comp {
                                            self.mark_cfg_dirty();
                                        }
                                        ui.end_row();
                                    });

                                if self.cfg.processing_mode.uses_ai() {
                                    ui.add_space(4.0);
                                    if ui
                                        .add_enabled(
                                            !self.running,
                                            egui::Checkbox::new(
                                                &mut self.cfg.resume_existing,
                                                t(
                                                    lang,
                                                    "Reanudar progreso previo",
                                                    "Resume previous progress",
                                                ),
                                            ),
                                        )
                                        .changed()
                                    {
                                        self.mark_cfg_dirty();
                                    }
                                }
                            });
                        });
                    });
                });
            });

        self.render_progress_window(ctx);
        self.render_about_window(ctx);
        self.render_update_available_window(ctx);
        self.render_uninstall_confirm_window(ctx);
    }
}

struct ModalBounds {
    constrain_rect: egui::Rect,
    default_pos: egui::Pos2,
    default_size: Vec2,
    min_size: Vec2,
    max_size: Vec2,
}

/// Computes responsive inner content bounds for a resizable `egui::Window` so
/// its outer frame (title bar, margins, and resize handle) always remains
/// strictly inside `screen` at any resolution or UI zoom factor.
fn modal_window_bounds(screen: egui::Rect, preferred: Vec2, min_preferred: Vec2) -> ModalBounds {
    let pad_x = (screen.width() * 0.025).clamp(8.0, 16.0);
    let pad_y = (screen.height() * 0.025).clamp(8.0, 16.0);
    let constrain_rect = egui::Rect::from_min_max(
        egui::pos2(screen.left() + pad_x, screen.top() + pad_y),
        egui::pos2(
            (screen.right() - pad_x).max(screen.left() + 260.0),
            (screen.bottom() - pad_y).max(screen.top() + 200.0),
        ),
    );

    // Reserve outer window chrome: window_margin (16*2) + stroke (2) horizontally,
    // plus title bar + separator (~42 px) vertically.
    const CHROME_W: f32 = 40.0;
    const CHROME_H: f32 = 84.0;

    let max_w = (constrain_rect.width() - CHROME_W).max(240.0);
    let max_h = (constrain_rect.height() - CHROME_H).max(160.0);
    let def_w = preferred.x.min(max_w);
    let def_h = preferred.y.min(max_h);
    let min_w = min_preferred.x.min(max_w);
    let min_h = min_preferred.y.min(max_h);

    let est_outer_w = def_w + CHROME_W;
    let est_outer_h = def_h + CHROME_H;
    let pos_x = (constrain_rect.center().x - est_outer_w * 0.5).max(constrain_rect.left());
    let pos_y = (constrain_rect.center().y - est_outer_h * 0.5).max(constrain_rect.top());

    ModalBounds {
        constrain_rect,
        default_pos: egui::pos2(pos_x, pos_y),
        default_size: Vec2::new(def_w, def_h),
        min_size: Vec2::new(min_w, min_h),
        max_size: Vec2::new(max_w, max_h),
    }
}

fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    let d = max - min;
    if d < 1e-5 {
        return (0.0, 0.0, l);
    }
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - rf).abs() < 1e-5 {
        (gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }
    } else if (max - gf).abs() < 1e-5 {
        (bf - rf) / d + 2.0
    } else {
        (rf - gf) / d + 4.0
    };
    h /= 6.0;
    (h.rem_euclid(1.0), s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

fn hsl_to_color32(h: f32, s: f32, l: f32) -> Color32 {
    let h = h.rem_euclid(1.0);
    let s = s.clamp(0.0, 1.0);
    let l = l.clamp(0.0, 1.0);
    if s < 1e-5 {
        let v = (l * 255.0).round() as u8;
        return Color32::from_rgb(v, v, v);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue_to_rgb = |mut t: f32| -> f32 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    Color32::from_rgb(
        (hue_to_rgb(h + 1.0 / 3.0) * 255.0).round() as u8,
        (hue_to_rgb(h) * 255.0).round() as u8,
        (hue_to_rgb(h - 1.0 / 3.0) * 255.0).round() as u8,
    )
}

/// Extracts 3 harmonious preview swatches (deep background, mid gradient, light accent)
/// from the loaded book cover thumbnail, mirroring `ensamblar_indice.py`.
fn extract_cover_swatches(img: &image::RgbaImage) -> [Color32; 3] {
    // 18 hue buckets (20 deg each) weighted by saturation so book ink dominates over paper margins
    let mut bucket_w = [0.0_f32; 18];
    let mut bucket_h_sum = [0.0_f32; 18];
    let mut bucket_s_sum = [0.0_f32; 18];
    let mut chromatic_total = 0.0_f32;

    let step = ((img.width() * img.height()) / 1800).max(1) as usize;
    for (idx, px) in img.pixels().enumerate() {
        if idx % step != 0 || px[3] < 128 {
            continue;
        }
        let (h, s, l) = rgb_to_hsl(px[0], px[1], px[2]);
        if s < 0.14 || l > 0.90 || l < 0.08 {
            continue;
        }
        let b = ((h * 18.0).floor() as usize).min(17);
        let w = 0.55 + s * 1.45;
        bucket_w[b] += w;
        bucket_h_sum[b] += h * w;
        bucket_s_sum[b] += s * w;
        chromatic_total += w;
    }

    if chromatic_total < 1.0 {
        return [
            Color32::from_rgb(0x14, 0x16, 0x1a),
            Color32::from_rgb(0x35, 0x3b, 0x45),
            Color32::from_rgb(0xe8, 0xcf, 0x8a),
        ];
    }

    let mut order: Vec<usize> = (0..18).filter(|&i| bucket_w[i] > 0.0).collect();
    order.sort_by(|&a, &b| bucket_w[b].total_cmp(&bucket_w[a]));

    let b1 = order[0];
    let h1 = bucket_h_sum[b1] / bucket_w[b1];
    let s1 = (bucket_s_sum[b1] / bucket_w[b1]).clamp(0.24, 0.95);

    let mut h2 = (h1 + 0.04) % 1.0;
    let mut s2 = (s1 * 0.85).clamp(0.28, 0.68);
    let mut found_second = false;
    for &b in order.iter().skip(1) {
        let hc = bucket_h_sum[b] / bucket_w[b];
        let dh = (hc - h1).abs().min(1.0 - (hc - h1).abs());
        if dh >= 0.06 {
            h2 = hc;
            s2 = (bucket_s_sum[b] / bucket_w[b] * 0.85).clamp(0.25, 0.72);
            found_second = true;
            break;
        }
    }

    let sat_bg = (s1 * 0.78).clamp(0.24, 0.62);
    let accent_h = if found_second { h2 } else { (h1 + 0.09) % 1.0 };
    [
        hsl_to_color32(h1, sat_bg * 0.90, 0.14),
        hsl_to_color32(h2, (s2 * 0.85).min(0.64), 0.26),
        hsl_to_color32(accent_h, s1.clamp(0.45, 0.88), 0.78),
    ]
}

fn load_window_icon() -> Option<std::sync::Arc<egui::IconData>> {
    let img = image::load_from_memory(APP_ICON_PNG).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(std::sync::Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("Traductor PDF a HTML v{APP_VERSION}");
        std::process::exit(0);
    }
    if args.iter().any(|a| a == "--check-update") {
        let cfg = AppConfig::load();
        let baseline = args
            .windows(2)
            .find(|w| w[0] == "--baseline")
            .map(|w| w[1].clone())
            .unwrap_or_else(|| APP_VERSION.to_string());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio");
        let res = rt.block_on(check_github_release(
            &cfg.github_repo,
            &baseline,
            cfg.ui_language,
        ));
        match res {
            Ok(rel) => {
                println!("repo={}", cfg.github_repo);
                println!("baseline={baseline}");
                println!("latest_tag={}", rel.tag);
                println!("asset={}", rel.asset_name);
                println!("is_newer={}", rel.is_newer);
                println!("download_url={}", rel.download_url);
                std::process::exit(0);
            }
            Err(e) => {
                eprintln!("update_check_error={e}");
                std::process::exit(1);
            }
        }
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
                        eprintln!(
                            "python_deps_error={}",
                            String::from_utf8_lossy(&o.stderr).trim()
                        );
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

    let cfg_lang = AppConfig::load().ui_language;
    let window_title = format!("{} v{APP_VERSION}", app_title(cfg_lang));
    let mut viewport = egui::ViewportBuilder::default()
        .with_app_id(APP_ID)
        .with_inner_size([1060.0, 695.0])
        .with_min_inner_size([860.0, 580.0])
        .with_title(&window_title);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        APP_ID,
        options,
        Box::new(move |cc| Ok(Box::new(TraductorApp::new(cc, initial_pdf)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modal_bounds_stay_inside_viewport_at_high_zoom() {
        // Typical 1060x695 window at 120%..150% zoom (effective logical screen ~883x579 and ~706x463)
        for (w, h) in [(1060.0, 695.0), (883.0, 579.0), (706.0, 463.0), (600.0, 380.0)] {
            let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(w, h));
            let b = modal_window_bounds(screen, Vec2::new(600.0, 390.0), Vec2::new(360.0, 220.0));
            assert!(b.constrain_rect.left() >= 8.0);
            assert!(b.constrain_rect.top() >= 8.0);
            assert!(b.constrain_rect.right() <= w - 8.0);
            assert!(b.constrain_rect.bottom() <= h - 8.0);
            // Outer window (content + chrome) must never exceed constrain_rect
            assert!(b.max_size.x + 40.0 <= b.constrain_rect.width() + 0.5);
            assert!(b.max_size.y + 84.0 <= b.constrain_rect.height() + 0.5);
            assert!(b.default_size.x <= b.max_size.x && b.default_size.y <= b.max_size.y);
            assert!(b.min_size.x <= b.default_size.x && b.min_size.y <= b.default_size.y);
            assert!(b.default_pos.x >= b.constrain_rect.left());
            assert!(b.default_pos.y >= b.constrain_rect.top());
        }
    }

    #[test]
    fn progress_window_fits_viewport_and_does_not_ratchet_in_egui() {
        for (w, h) in [(1060.0, 695.0), (883.0, 579.0), (706.0, 463.0), (530.0, 347.0)] {
            for row_count in [0usize, 30usize] {
                let ctx = egui::Context::default();
                ui_kit::apply_modern_theme(&ctx);
                let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(w, h));
                let mut prev_h = 0.0_f32;

                for frame in 0..8 {
                    let raw = egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    };
                    let mut win_rect = egui::Rect::NOTHING;
                    let _ = ctx.run(raw, |ctx| {
                        let bounds = modal_window_bounds(
                            ctx.screen_rect(),
                            Vec2::new(600.0, 390.0),
                            Vec2::new(360.0, 220.0),
                        );
                        let resp = egui::Window::new("Progreso")
                            .id(egui::Id::new("test_progress_modal"))
                            .collapsible(false)
                            .resizable(true)
                            .constrain_to(bounds.constrain_rect)
                            .default_pos(bounds.default_pos)
                            .default_size(bounds.default_size)
                            .min_size(bounds.min_size)
                            .max_size(bounds.max_size)
                            .show(ctx, |ui| {
                                const FOOTER_RESERVE: f32 = 64.0;
                                let max_body_h = (bounds.max_size.y - FOOTER_RESERVE).max(96.0);
                                let body_max_h = (ui.available_height() - FOOTER_RESERVE)
                                    .clamp(96.0, max_body_h);
                                egui::ScrollArea::vertical()
                                    .id_salt("test_body_scroll")
                                    .max_height(body_max_h)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.label("Josephson's Clinical Cardiac Electrophysiology");
                                        for i in 0..row_count {
                                            ui.label(format!("Capítulo {:02} — Contenido", i + 1));
                                        }
                                    });
                                ui.add_space(4.0);
                                ui.separator();
                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    let _ = ui_kit::danger_button(ui, true, "Cancelar");
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let _ = ui_kit::ghost_button(ui, true, "Ocultar");
                                        },
                                    );
                                });
                            })
                            .unwrap();
                        win_rect = resp.response.rect;
                    });

                    assert!(
                        win_rect.left() >= screen.left() - 0.5
                            && win_rect.top() >= screen.top() - 0.5
                            && win_rect.right() <= screen.right() + 0.5
                            && win_rect.bottom() <= screen.bottom() + 0.5,
                        "Window overflowed viewport {w}x{h} (rows={row_count}, frame={frame}): {win_rect:?}"
                    );
                    if frame >= 3 {
                        assert!(
                            (win_rect.height() - prev_h).abs() <= 1.0,
                            "Window height ratcheted on {w}x{h} (rows={row_count}, frame={frame}): prev={prev_h}, cur={}",
                            win_rect.height()
                        );
                    }
                    prev_h = win_rect.height();
                }
            }
        }
    }

    #[test]
    fn cover_swatches_handle_color_and_grayscale_covers() {
        // Blue book cover -> dark blue gradient + bright accent
        let blue = image::RgbaImage::from_pixel(32, 32, image::Rgba([20, 75, 160, 255]));
        let sw = extract_cover_swatches(&blue);
        assert!(sw[0].b() > sw[0].r(), "Deep swatch should stay blue-toned");
        assert!(sw[2].r() > 140 || sw[2].g() > 140 || sw[2].b() > 140, "Accent must be bright");

        // Grayscale cover -> charcoal + warm champagne fallback
        let gray = image::RgbaImage::from_pixel(32, 32, image::Rgba([220, 220, 220, 255]));
        let sw_g = extract_cover_swatches(&gray);
        assert_eq!(sw_g[0], Color32::from_rgb(0x14, 0x16, 0x1a));
        assert_eq!(sw_g[2], Color32::from_rgb(0xe8, 0xcf, 0x8a));
    }

    #[test]
    fn legacy_config_with_show_ecg_line_deserializes_cleanly() {
        let old_json = r#"{"show_ecg_line": true, "include_guidelines": true, "default_theme": "esc"}"#;
        let cfg: AppConfig = serde_json::from_str(old_json).unwrap();
        assert!(cfg.theme_cover_from_image);
        assert!(cfg.include_guidelines);
        assert_eq!(cfg.default_theme, "esc");
    }
}
