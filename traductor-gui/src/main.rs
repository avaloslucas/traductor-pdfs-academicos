mod config;
mod detect;
mod llm;
mod pipeline;
mod runtime;

use crate::config::{AppConfig, CoverMode, ImageCompression, ProviderKind, THEMES};
use crate::detect::{detect_installed_ai, quick_detect_summary, DetectedBackend, DetectionReport};
use crate::llm::LlmClient;
use crate::pipeline::{
    inspect_pdf, run_pipeline, JobRequest, PdfInspectInfo, PhaseId, PhaseStatus, PipelineEvent,
    PipelineResult, UnitProgressInfo, UnitStatus,
};
use crate::runtime::RuntimePaths;
use eframe::egui::{self, Color32, ColorImage, CornerRadius, RichText, Stroke, TextureHandle, Vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

enum AsyncUiMsg {
    Inspected(Result<PdfInspectInfo, String>),
    ConnectionTested(Result<String, String>),
    OllamaModels(Result<Vec<String>, String>),
    LmStudioModels(Result<Vec<String>, String>),
    AiDetected(DetectionReport),
}

struct TraductorApp {
    rt: tokio::runtime::Runtime,
    paths: Result<RuntimePaths, String>,
    cfg: AppConfig,

    // PDF & book metadata
    pdf_path: Option<PathBuf>,
    pdf_info: Option<PdfInspectInfo>,
    inspecting: bool,
    inspect_error: Option<String>,
    book_title: String,
    book_subtitle: String,
    book_kicker: String,

    // Cover options
    cover_page: u32,
    custom_cover_path: Option<PathBuf>,
    cover_texture: Option<TextureHandle>,
    cover_texture_source: Option<PathBuf>,

    // Guidelines & advanced
    custom_guidelines_path: Option<PathBuf>,
    chapter_range_expr: String,
    show_api_key: bool,
    show_advanced: bool,
    ollama_models: Vec<String>,
    lmstudio_models: Vec<String>,
    detection: DetectionReport,
    selected_auto_idx: usize,
    detecting_ai: bool,
    connection_status: Option<(bool, String)>,
    testing_connection: bool,

    // Running pipeline state & progress window
    running: bool,
    show_progress_window: bool,
    has_progress_session: bool,
    cancel_flag: Arc<AtomicBool>,
    progress: f32,
    stage_title: String,
    started_at: Option<Instant>,
    finished_elapsed: Option<Duration>,
    translate_started_at: Option<Instant>,
    phase_states: [PhaseStatus; 6],
    unit_progress: Vec<UnitProgressInfo>,
    error_message: Option<String>,
    logs: Vec<String>,
    pipeline_rx: Option<mpsc::UnboundedReceiver<PipelineEvent>>,
    ui_rx: mpsc::UnboundedReceiver<AsyncUiMsg>,
    ui_tx: mpsc::UnboundedSender<AsyncUiMsg>,

    // Result & saved path
    ready_result: Option<PipelineResult>,
    saved_html_path: Option<PathBuf>,
    save_feedback: Option<(bool, String)>,
}

impl TraductorApp {
    fn new(_cc: &eframe::CreationContext<'_>, initial_pdf: Option<PathBuf>) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("No se pudo iniciar Tokio");
        let cfg = AppConfig::load();
        let paths = RuntimePaths::discover();
        let (ui_tx, ui_rx) = mpsc::unbounded_channel();

        let mut app = Self {
            rt,
            paths,
            cfg,
            pdf_path: None,
            pdf_info: None,
            inspecting: false,
            inspect_error: None,
            book_title: String::new(),
            book_subtitle: String::new(),
            book_kicker: "Edición Académica en Español".to_string(),
            cover_page: 1,
            custom_cover_path: None,
            cover_texture: None,
            cover_texture_source: None,
            custom_guidelines_path: None,
            chapter_range_expr: String::new(),
            show_api_key: false,
            show_advanced: false,
            ollama_models: Vec::new(),
            lmstudio_models: Vec::new(),
            detection: DetectionReport::default(),
            selected_auto_idx: 0,
            detecting_ai: false,
            connection_status: None,
            testing_connection: false,
            running: false,
            show_progress_window: false,
            has_progress_session: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            progress: 0.0,
            stage_title: "Listo para traducir un PDF".to_string(),
            started_at: None,
            finished_elapsed: None,
            translate_started_at: None,
            phase_states: [PhaseStatus::Pending; 6],
            unit_progress: Vec::new(),
            error_message: None,
            logs: Vec::new(),
            pipeline_rx: None,
            ui_rx,
            ui_tx,
            ready_result: None,
            saved_html_path: None,
            save_feedback: None,
        };
        if let Some(p) = initial_pdf {
            if p.exists() {
                app.select_pdf(p);
            }
        }
        app.trigger_ai_detection();
        app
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
        self.ready_result = None;
        self.saved_html_path = None;
        self.save_feedback = None;
        self.cover_page = 1;
        self.custom_cover_path = None;
        self.cover_texture = None;
        self.cover_texture_source = None;

        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            self.book_title = stem.replace('_', " ");
        }
        self.trigger_inspect();
    }

    fn trigger_inspect(&mut self) {
        let Some(pdf) = self.pdf_path.clone() else {
            return;
        };
        let Ok(paths) = self.paths.clone() else {
            return;
        };
        let page = self.cover_page.max(1);
        let tx = self.ui_tx.clone();
        self.inspecting = true;
        self.inspect_error = None;
        self.rt.spawn(async move {
            let res = inspect_pdf(&paths, &pdf, page).await;
            let _ = tx.send(AsyncUiMsg::Inspected(res));
        });
    }

    fn load_preview_texture(&mut self, ctx: &egui::Context, img_path: &Path) {
        if self.cover_texture_source.as_deref() == Some(img_path) && self.cover_texture.is_some() {
            return;
        }
        if let Ok(dyn_img) = image::open(img_path) {
            let thumb = dyn_img.thumbnail(280, 380).to_rgba8();
            let size = [thumb.width() as usize, thumb.height() as usize];
            let pixels = thumb.into_raw();
            let color_image = ColorImage::from_rgba_unmultiplied(size, &pixels);
            let tex = ctx.load_texture("cover_preview", color_image, egui::TextureOptions::LINEAR);
            self.cover_texture = Some(tex);
            self.cover_texture_source = Some(img_path.to_path_buf());
        }
    }

    fn prompt_save_html(&mut self) {
        let Some(res) = self.ready_result.clone() else {
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .set_title("Guardar HTML traducido en tu colección")
            .set_file_name(&res.suggested_filename)
            .add_filter("Libro HTML autocontenido", &["html", "htm"]);
        if let Some(dir) = &self.cfg.last_save_dir {
            if dir.exists() {
                dialog = dialog.set_directory(dir);
            }
        }
        if let Some(mut dest) = dialog.save_file() {
            if dest.extension().is_none() {
                dest.set_extension("html");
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
                        format!(
                            "Guardado en: {} (el PDF original permanece intacto)",
                            dest.display()
                        ),
                    ));
                    self.logs.push(format!("HTML guardado en: {}", dest.display()));
                }
                Err(e) => {
                    self.save_feedback = Some((false, format!("Error al guardar HTML: {e}")));
                }
            }
        } else {
            self.save_feedback = Some((
                false,
                "Guardado cancelado. Puedes pulsar «Guardar HTML en...» cuando quieras."
                    .to_string(),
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

        let (tx, rx) = mpsc::unbounded_channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flag = cancel.clone();
        self.pipeline_rx = Some(rx);
        self.running = true;
        self.show_progress_window = true;
        self.has_progress_session = true;
        self.progress = 0.02;
        self.stage_title = "Iniciando flujo de traducción...".to_string();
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

    fn poll_async(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.ui_rx.try_recv() {
            match msg {
                AsyncUiMsg::Inspected(Ok(info)) => {
                    self.inspecting = false;
                    if !info.title.trim().is_empty() {
                        self.book_title = info.title.clone();
                    }
                    if !info.author.trim().is_empty() && self.book_subtitle.trim().is_empty() {
                        self.book_subtitle = info.author.clone();
                    }
                    if self.custom_cover_path.is_none() {
                        if let Some(cp) = &info.cover_preview {
                            self.load_preview_texture(ctx, Path::new(&cp.file));
                        }
                    }
                    self.pdf_info = Some(info);
                }
                AsyncUiMsg::Inspected(Err(e)) => {
                    self.inspecting = false;
                    self.inspect_error = Some(e);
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
                            }
                        }
                        self.ollama_models = models;
                        self.connection_status = Some((
                            true,
                            format!("{} modelos detectados en Ollama.", self.ollama_models.len()),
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
                            }
                        }
                        self.lmstudio_models = models;
                        self.connection_status = Some((
                            true,
                            format!(
                                "{} modelo(s) detectados en LM Studio.",
                                self.lmstudio_models.len()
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
            }
        }

        let mut finished = false;
        let mut should_prompt_save = false;
        if let Some(rx) = &mut self.pipeline_rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    PipelineEvent::Log(line) => self.logs.push(line),
                    PipelineEvent::Stage { title, progress } => {
                        self.stage_title = title;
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
                        self.progress = 1.0;
                        if let Some(st) = self.started_at {
                            self.finished_elapsed = Some(st.elapsed());
                        }
                        self.stage_title = format!(
                            "¡Listo! {:.1} MB ({} capítulos). Elige dónde guardar el HTML.",
                            result.size_mb, result.chapters_done
                        );
                        self.ready_result = Some(result);
                        finished = true;
                        should_prompt_save = true;
                    }
                    PipelineEvent::Failed(err) => {
                        self.running = false;
                        if let Some(st) = self.started_at {
                            self.finished_elapsed = Some(st.elapsed());
                        }
                        for st in &mut self.phase_states {
                            if *st == PhaseStatus::Active {
                                *st = PhaseStatus::Error;
                            }
                        }
                        self.error_message = Some(err.clone());
                        self.stage_title = "Error durante el proceso".to_string();
                        self.logs.push(format!("ERROR: {err}"));
                        finished = true;
                    }
                    PipelineEvent::Cancelled => {
                        self.running = false;
                        if let Some(st) = self.started_at {
                            self.finished_elapsed = Some(st.elapsed());
                        }
                        self.stage_title = "Traducción cancelada (puedes reanudar más tarde)".to_string();
                        self.logs.push("Proceso cancelado por el usuario.".to_string());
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

    fn render_theme_selector(&mut self, ui: &mut egui::Ui) {
        ui.label(
            RichText::new("Tema predeterminado del HTML final")
                .strong()
                .size(14.0),
        );
        ui.label(
            RichText::new("Todos los temas estarán además disponibles en el menú desplegable dentro del HTML.")
                .small()
                .color(Color32::GRAY),
        );
        ui.add_space(6.0);

        egui::Grid::new("theme_grid")
            .num_columns(2)
            .spacing([8.0, 8.0])
            .show(ui, |ui| {
                for (i, t) in THEMES.iter().enumerate() {
                    let selected = self.cfg.default_theme == t.id;
                    let fill = Color32::from_rgb(t.surface_bg[0], t.surface_bg[1], t.surface_bg[2]);
                    let txt_col = Color32::from_rgb(t.text[0], t.text[1], t.text[2]);
                    let acc_col = Color32::from_rgb(t.accent[0], t.accent[1], t.accent[2]);
                    let side_col = Color32::from_rgb(t.sidebar_bg[0], t.sidebar_bg[1], t.sidebar_bg[2]);

                    let stroke = if selected {
                        Stroke::new(2.2, Color32::from_rgb(22, 119, 200))
                    } else {
                        Stroke::new(1.0, Color32::from_gray(110))
                    };

                    let frame = egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(8));

                    let resp = frame
                        .show(ui, |ui| {
                            ui.set_min_width(185.0);
                            ui.horizontal(|ui| {
                                // Mini color preview bar
                                let (rect, _) = ui.allocate_exact_size(
                                    Vec2::new(26.0, 26.0),
                                    egui::Sense::hover(),
                                );
                                let left_rect = egui::Rect::from_min_max(
                                    rect.min,
                                    egui::pos2(rect.min.x + 9.0, rect.max.y),
                                );
                                let right_rect = egui::Rect::from_min_max(
                                    egui::pos2(rect.min.x + 9.0, rect.min.y),
                                    rect.max,
                                );
                                ui.painter().rect_filled(left_rect, CornerRadius::same(3), side_col);
                                ui.painter().rect_filled(right_rect, CornerRadius::same(3), acc_col);

                                ui.vertical(|ui| {
                                    let prefix = if selected { "✓ " } else { "" };
                                    ui.label(
                                        RichText::new(format!("{prefix}{}", t.name))
                                            .strong()
                                            .size(12.5)
                                            .color(txt_col),
                                    );
                                    ui.label(
                                        RichText::new(t.desc)
                                            .size(10.5)
                                            .color(txt_col.gamma_multiply(0.75)),
                                    );
                                });
                            });
                        })
                        .response
                        .interact(egui::Sense::click());

                    if resp.clicked() && !self.running {
                        self.cfg.default_theme = t.id.to_string();
                        self.cfg.save();
                    }

                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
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

    fn render_progress_window(&mut self, ctx: &egui::Context) {
        if !self.show_progress_window {
            return;
        }
        let mut open = self.show_progress_window;
        let mut hide_clicked = false;
        let mut trigger_save = false;
        let mut trigger_cancel = false;

        egui::Window::new("Progreso de la traducción")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(Vec2::new(760.0, 560.0))
            .min_size(Vec2::new(540.0, 400.0))
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                // Header info: title + elapsed + ETA
                ui.horizontal(|ui| {
                    let title = if self.book_title.trim().is_empty() {
                        "Documento PDF".to_string()
                    } else {
                        self.book_title.clone()
                    };
                    ui.label(RichText::new(title).strong().size(15.5));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let elapsed = self
                            .finished_elapsed
                            .or_else(|| self.started_at.map(|s| s.elapsed()))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!("⏱ Transcurrido: {}", Self::format_duration(elapsed)))
                                .monospace()
                                .small(),
                        );

                        // Compute ETA from freshly translated units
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
                                        RichText::new(format!("⏳ Restante aprox.: {}", Self::format_duration(eta)))
                                            .monospace()
                                            .small()
                                            .color(Color32::from_rgb(90, 175, 235)),
                                    );
                                }
                            }
                        }
                    });
                });

                ui.add_space(6.0);
                let pct = (self.progress * 100.0).clamp(0.0, 100.0);
                ui.add(
                    egui::ProgressBar::new(self.progress)
                        .desired_height(22.0)
                        .text(format!("{pct:.0}% — {}", self.stage_title))
                        .animate(self.running),
                );
                ui.add_space(8.0);

                // Phase stepper (2 rows x 3 cols)
                ui.group(|ui| {
                    ui.label(RichText::new("Etapas del flujo").strong().size(12.5));
                    ui.add_space(4.0);
                    egui::Grid::new("phases_grid")
                        .num_columns(3)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            for (idx, phase) in PhaseId::ALL.iter().enumerate() {
                                let st = self.phase_states[phase.index()];
                                ui.horizontal(|ui| {
                                    match st {
                                        PhaseStatus::Pending => {
                                            ui.label(RichText::new("○").color(Color32::GRAY));
                                            ui.label(RichText::new(phase.label()).color(Color32::GRAY).small());
                                        }
                                        PhaseStatus::Active => {
                                            ui.spinner();
                                            ui.label(
                                                RichText::new(phase.label())
                                                    .strong()
                                                    .color(Color32::from_rgb(70, 165, 240))
                                                    .small(),
                                            );
                                        }
                                        PhaseStatus::Done => {
                                            ui.label(RichText::new("✓").strong().color(Color32::from_rgb(45, 185, 110)));
                                            ui.label(RichText::new(phase.label()).color(Color32::from_rgb(45, 185, 110)).small());
                                        }
                                        PhaseStatus::Skipped => {
                                            ui.label(RichText::new("—").color(Color32::GRAY));
                                            ui.label(RichText::new(format!("{} (omitida)", phase.label())).color(Color32::GRAY).small());
                                        }
                                        PhaseStatus::Error => {
                                            ui.label(RichText::new("✕").strong().color(Color32::from_rgb(230, 80, 80)));
                                            ui.label(RichText::new(phase.label()).color(Color32::from_rgb(230, 80, 80)).small());
                                        }
                                    }
                                });
                                if idx % 3 == 2 {
                                    ui.end_row();
                                }
                            }
                        });
                });

                ui.add_space(6.0);

                // Error banner if failed
                if let Some(err) = &self.error_message {
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(95, 24, 24))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.label(RichText::new(format!("Error: {err}")).color(Color32::WHITE).small());
                        });
                    ui.add_space(6.0);
                }

                // Success / save banner inside progress window
                if let Some(res) = &self.ready_result {
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(18, 72, 52))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "✓ Traducción finalizada: {:.1} MB ({} capítulos). El PDF original no fue modificado.",
                                        res.size_mb, res.chapters_done
                                    ))
                                    .strong()
                                    .color(Color32::WHITE)
                                    .small(),
                                );
                            });
                            if let Some((ok, msg)) = &self.save_feedback {
                                ui.label(
                                    RichText::new(msg).small().color(if *ok {
                                        Color32::from_rgb(185, 245, 215)
                                    } else {
                                        Color32::from_rgb(255, 215, 160)
                                    }),
                                );
                            }
                        });
                    ui.add_space(6.0);
                }

                // Live chapters / parts progress list
                let total_u = self.unit_progress.len();
                let done_u = self
                    .unit_progress
                    .iter()
                    .filter(|u| matches!(u.status, UnitStatus::Done | UnitStatus::Resumed))
                    .count();
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Capítulos / fragmentos").strong().size(12.5));
                        if total_u > 0 {
                            ui.label(
                                RichText::new(format!("({done_u}/{total_u} completados)"))
                                    .small()
                                    .color(Color32::GRAY),
                            );
                        }
                    });
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical()
                        .id_salt("progress_units_scroll")
                        .max_height(180.0)
                        .show(ui, |ui| {
                            if self.unit_progress.is_empty() {
                                ui.label(
                                    RichText::new("Esperando lista de capítulos tras la extracción del PDF...")
                                        .small()
                                        .color(Color32::GRAY),
                                );
                            } else {
                                egui::Grid::new("units_table")
                                    .num_columns(4)
                                    .striped(true)
                                    .spacing([10.0, 4.0])
                                    .show(ui, |ui| {
                                        ui.label(RichText::new("Cap.").strong().small());
                                        ui.label(RichText::new("Título").strong().small());
                                        ui.label(RichText::new("Estado").strong().small());
                                        ui.label(RichText::new("Detalle").strong().small());
                                        ui.end_row();

                                        for u in &self.unit_progress {
                                            let cap_lbl = if u.total_parts > 1 {
                                                format!("{:02} ({}/{})", u.cap, u.part, u.total_parts)
                                            } else {
                                                format!("{:02}", u.cap)
                                            };
                                            ui.label(RichText::new(cap_lbl).monospace().small());
                                            let short_title: String = u.title_en.chars().take(42).collect();
                                            ui.label(RichText::new(short_title).small());
                                            ui.horizontal(|ui| match u.status {
                                                UnitStatus::Pending => {
                                                    ui.label(RichText::new("Pendiente").small().color(Color32::GRAY));
                                                }
                                                UnitStatus::Running => {
                                                    ui.spinner();
                                                    ui.label(
                                                        RichText::new("Traduciendo")
                                                            .small()
                                                            .strong()
                                                            .color(Color32::from_rgb(70, 165, 240)),
                                                    );
                                                }
                                                UnitStatus::Done => {
                                                    ui.label(
                                                        RichText::new("✓ Completado")
                                                            .small()
                                                            .color(Color32::from_rgb(45, 185, 110)),
                                                    );
                                                }
                                                UnitStatus::Resumed => {
                                                    ui.label(
                                                        RichText::new("↷ Reanudado")
                                                            .small()
                                                            .color(Color32::from_rgb(130, 195, 165)),
                                                    );
                                                }
                                                UnitStatus::Error => {
                                                    ui.label(
                                                        RichText::new("✕ Error")
                                                            .small()
                                                            .color(Color32::from_rgb(230, 80, 80)),
                                                    );
                                                }
                                            });
                                            ui.label(RichText::new(&u.detail).small().color(Color32::GRAY));
                                            ui.end_row();
                                        }
                                    });
                            }
                        });
                });

                ui.add_space(6.0);

                // Live technical log inside progress window
                ui.collapsing("📋 Registro detallado en tiempo real", |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("progress_win_log")
                        .max_height(130.0)
                        .stick_to_bottom(true)
                        .show(ui, |ui| {
                            for line in &self.logs {
                                ui.label(RichText::new(line).monospace().size(10.5));
                            }
                        });
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);

                // Bottom action buttons inside progress window
                ui.horizontal(|ui| {
                    if self.running {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Cancelar traducción").color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(175, 42, 42)),
                            )
                            .clicked()
                        {
                            trigger_cancel = true;
                        }
                    } else if self.ready_result.is_some() {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("💾 Guardar HTML en...").strong().color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(13, 86, 140)),
                            )
                            .clicked()
                        {
                            trigger_save = true;
                        }
                        if let Some(saved) = &self.saved_html_path {
                            if ui.button("🌐 Abrir HTML").clicked() {
                                let _ = open::that(saved);
                            }
                            if let Some(dir) = saved.parent() {
                                if ui.button("📁 Abrir carpeta").clicked() {
                                    let _ = open::that(dir);
                                }
                            }
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Ocultar ventana").clicked() {
                            hide_clicked = true;
                        }
                    });
                });
            });

        self.show_progress_window = open && !hide_clicked;
        if trigger_cancel {
            self.cancel_flag.store(true, Ordering::Relaxed);
        }
        if trigger_save {
            self.prompt_save_html();
        }
    }
}

impl eframe::App for TraductorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_async(ctx);
        if self.running || self.inspecting || self.testing_connection || self.detecting_ai {
            ctx.request_repaint_after(std::time::Duration::from_millis(80));
        }

        // Handle drag & drop of PDF files anywhere on the window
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

        // Top header bar
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.heading(
                    RichText::new(format!("Traductor PDF a HTML v{APP_VERSION}"))
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match &self.paths {
                        Ok(p) => {
                            ui.label(
                                RichText::new("● Motor autocontenido listo")
                                    .color(Color32::from_rgb(34, 150, 90))
                                    .small(),
                            )
                            .on_hover_text(format!(
                                "Python: {}\nScripts: {}",
                                p.python_bin.display(),
                                p.scripts_dir.display()
                            ));
                        }
                        Err(e) => {
                            ui.label(RichText::new("● Motor no detectado").color(Color32::RED).small())
                                .on_hover_text(e);
                        }
                    }
                });
            });
            ui.add_space(4.0);
        });

        // Bottom status & action bar
        egui::TopBottomPanel::bottom("footer").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let reserved = if self.has_progress_session { 360.0 } else { 230.0 };
                ui.add(
                    egui::ProgressBar::new(self.progress)
                        .desired_width((ui.available_width() - reserved).max(120.0))
                        .text(&self.stage_title),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.running {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Cancelar").color(Color32::WHITE))
                                    .fill(Color32::from_rgb(175, 42, 42)),
                            )
                            .clicked()
                        {
                            self.cancel_flag.store(true, Ordering::Relaxed);
                        }
                    } else {
                        let can_start = self.pdf_path.is_some() && self.paths.is_ok();
                        if ui
                            .add_enabled(
                                can_start,
                                egui::Button::new(
                                    RichText::new("Traducir y generar HTML")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(13, 86, 140))
                                .min_size(Vec2::new(205.0, 30.0)),
                            )
                            .clicked()
                        {
                            self.start_translation();
                        }
                    }

                    if self.has_progress_session
                        && ui.button("📊 Ver progreso").clicked()
                    {
                        self.show_progress_window = true;
                    }
                });
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if let Err(e) = &self.paths {
                egui::Frame::NONE
                    .fill(Color32::from_rgb(90, 22, 22))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.label(RichText::new(e).color(Color32::WHITE));
                    });
                ui.add_space(8.0);
            }

            // Highlight banner when HTML is ready to save / already saved
            if let Some(res) = self.ready_result.clone() {
                egui::Frame::NONE
                    .fill(Color32::from_rgb(20, 72, 54))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "✓ HTML generado ({:.1} MB · {} capítulos).",
                                    res.size_mb, res.chapters_done
                                ))
                                .strong()
                                .color(Color32::WHITE),
                            );
                            if ui.button("💾 Guardar HTML en...").clicked() {
                                self.prompt_save_html();
                            }
                            if let Some(saved) = &self.saved_html_path {
                                if ui.button("🌐 Abrir HTML").clicked() {
                                    let _ = open::that(saved);
                                }
                                if let Some(dir) = saved.parent() {
                                    if ui.button("📁 Abrir carpeta").clicked() {
                                        let _ = open::that(dir);
                                    }
                                }
                            }
                        });
                        if let Some((ok, msg)) = &self.save_feedback {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(msg)
                                    .small()
                                    .color(if *ok {
                                        Color32::from_rgb(185, 245, 215)
                                    } else {
                                        Color32::from_rgb(255, 210, 160)
                                    }),
                            );
                        }
                    });
                ui.add_space(10.0);
            }

            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.columns(2, |cols| {
                    // ================= LEFT COLUMN: PDF, COVER, THEME =================
                    cols[0].group(|ui| {
                        ui.label(RichText::new("1. Documento PDF (no se borra ni modifica)").strong().size(14.5));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!self.running, egui::Button::new("📂 Seleccionar PDF..."))
                                .clicked()
                            {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title("Seleccionar libro o artículo PDF")
                                    .add_filter("Documentos PDF", &["pdf"])
                                    .pick_file()
                                {
                                    self.select_pdf(path);
                                }
                            }
                            ui.label(
                                RichText::new("o arrastra un archivo .pdf aquí")
                                    .small()
                                    .color(Color32::GRAY),
                            );
                        });

                        if let Some(pdf) = &self.pdf_path {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("Archivo: {}", pdf.display()))
                                    .small()
                                    .monospace(),
                            );
                        }
                        if self.inspecting {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Analizando capítulos y portada del PDF...");
                            });
                        }
                        if let Some(err) = &self.inspect_error {
                            ui.label(RichText::new(err).color(Color32::RED).small());
                        }
                        if let Some(info) = &self.pdf_info {
                            ui.label(
                                RichText::new(format!(
                                    "✓ {} páginas · {} capítulos detectados (PDF original protegido)",
                                    info.num_pages, info.num_chapters
                                ))
                                .small()
                                .color(Color32::from_rgb(40, 155, 95)),
                            );
                        }

                        ui.add_space(8.0);
                        egui::Grid::new("meta_grid")
                            .num_columns(2)
                            .spacing([8.0, 6.0])
                            .show(ui, |ui| {
                                ui.label("Título (ES):");
                                ui.add_enabled(
                                    !self.running,
                                    egui::TextEdit::singleline(&mut self.book_title)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Ej. Tratado de Cardiología"),
                                );
                                ui.end_row();

                                ui.label("Subtítulo / Autores:");
                                ui.add_enabled(
                                    !self.running,
                                    egui::TextEdit::singleline(&mut self.book_subtitle)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Autores · Editorial · Edición"),
                                );
                                ui.end_row();

                                ui.label("Etiqueta superior:");
                                ui.add_enabled(
                                    !self.running,
                                    egui::TextEdit::singleline(&mut self.book_kicker)
                                        .desired_width(f32::INFINITY),
                                );
                                ui.end_row();
                            });
                    });

                    cols[0].add_space(8.0);

                    // Cover section
                    cols[0].group(|ui| {
                        ui.label(RichText::new("2. Portada de la página principal").strong().size(14.5));
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.set_min_width(240.0);
                                let mut mode_changed = false;
                                mode_changed |= ui
                                    .add_enabled(
                                        !self.running,
                                        egui::RadioButton::new(
                                            self.cfg.cover_mode == CoverMode::PdfImage,
                                            "Incluir portada con imagen (pág. del PDF o propia)",
                                        ),
                                    )
                                    .clicked()
                                    .then(|| self.cfg.cover_mode = CoverMode::PdfImage)
                                    .is_some();
                                mode_changed |= ui
                                    .add_enabled(
                                        !self.running,
                                        egui::RadioButton::new(
                                            self.cfg.cover_mode == CoverMode::EditorialOnly,
                                            "Portada editorial sin imagen (solo título y estadísticas)",
                                        ),
                                    )
                                    .clicked()
                                    .then(|| self.cfg.cover_mode = CoverMode::EditorialOnly)
                                    .is_some();
                                mode_changed |= ui
                                    .add_enabled(
                                        !self.running,
                                        egui::RadioButton::new(
                                            self.cfg.cover_mode == CoverMode::None,
                                            "Sin portada (abrir directo en índice y capítulos)",
                                        ),
                                    )
                                    .clicked()
                                    .then(|| self.cfg.cover_mode = CoverMode::None)
                                    .is_some();
                                if mode_changed {
                                    self.cfg.save();
                                }

                                if self.cfg.cover_mode == CoverMode::PdfImage {
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label("Página del PDF:");
                                        let max_p = self
                                            .pdf_info
                                            .as_ref()
                                            .map(|i| i.num_pages.max(1))
                                            .unwrap_or(999);
                                        let resp = ui.add_enabled(
                                            !self.running && self.custom_cover_path.is_none(),
                                            egui::DragValue::new(&mut self.cover_page)
                                                .range(1..=max_p),
                                        );
                                        if resp.changed() && self.pdf_path.is_some() {
                                            self.trigger_inspect();
                                        }
                                        if ui
                                            .add_enabled(
                                                !self.running,
                                                egui::Button::new("Imagen propia..."),
                                            )
                                            .clicked()
                                        {
                                            if let Some(img) = rfd::FileDialog::new()
                                                .set_title("Elegir imagen de portada")
                                                .add_filter("Imágenes", &["png", "jpg", "jpeg", "webp"])
                                                .pick_file()
                                            {
                                                self.load_preview_texture(ctx, &img);
                                                self.custom_cover_path = Some(img);
                                            }
                                        }
                                        if self.custom_cover_path.is_some()
                                            && ui.button("Usar pág. PDF").clicked()
                                        {
                                            self.custom_cover_path = None;
                                            self.trigger_inspect();
                                        }
                                    });
                                }

                                if self.cfg.cover_mode != CoverMode::None {
                                    ui.add_space(4.0);
                                    if ui
                                        .add_enabled(
                                            !self.running,
                                            egui::Checkbox::new(
                                                &mut self.cfg.show_ecg_line,
                                                "Mostrar trazado ECG decorativo en portada",
                                            ),
                                        )
                                        .changed()
                                    {
                                        self.cfg.save();
                                    }
                                }
                            });

                            // Cover thumbnail preview
                            if self.cfg.cover_mode == CoverMode::PdfImage {
                                if let Some(tex) = &self.cover_texture {
                                    let sz = tex.size_vec2();
                                    let scale = (115.0 / sz.x.max(1.0)).min(155.0 / sz.y.max(1.0));
                                    ui.add(egui::Image::new((tex.id(), sz * scale)).corner_radius(4.0));
                                }
                            }
                        });
                    });

                    cols[0].add_space(8.0);

                    // Themes section
                    cols[0].group(|ui| {
                        self.render_theme_selector(ui);
                    });

                    // ================= RIGHT COLUMN: PROVIDER, GUIDELINES, LOGS =================
                    cols[1].group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("3. Motor de traducción (IA)").strong().size(14.5));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .add_enabled(!self.running && !self.detecting_ai, egui::Button::new("🔄 Reescanear").small())
                                    .clicked()
                                {
                                    self.trigger_ai_detection();
                                }
                            });
                        });
                        ui.add_space(4.0);

                        if self.detecting_ai {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new("Buscando IA instalada en tu computadora...").small());
                            });
                            ui.add_space(4.0);
                        } else if self.cfg.provider == ProviderKind::Auto {
                            if let Some(active) = self.resolved_detected_backend() {
                                egui::Frame::NONE
                                    .fill(Color32::from_rgb(18, 66, 48))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::same(9))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(format!("✓ IA lista automáticamente: {}", active.label))
                                                .strong()
                                                .color(Color32::WHITE),
                                        );
                                        ui.label(
                                            RichText::new(&active.detail)
                                                .small()
                                                .color(Color32::from_rgb(190, 240, 215)),
                                        );
                                        ui.label(
                                            RichText::new("Solo selecciona tu PDF y pulsa «Traducir y generar HTML».")
                                                .small()
                                                .color(Color32::from_rgb(220, 250, 235)),
                                        );
                                    });

                                if self.detection.backends.len() > 1 {
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("También detectadas:").small());
                                        for (idx, b) in self.detection.backends.iter().enumerate() {
                                            let is_sel = idx == self.selected_auto_idx;
                                            if ui
                                                .selectable_label(is_sel, RichText::new(&b.label).small())
                                                .clicked()
                                                && !self.running
                                            {
                                                self.selected_auto_idx = idx;
                                                self.connection_status = None;
                                            }
                                        }
                                    });
                                }
                            } else {
                                egui::Frame::NONE
                                    .fill(Color32::from_rgb(76, 56, 18))
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::same(9))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new("No se detectó una IA ya iniciada en esta PC")
                                                .strong()
                                                .color(Color32::from_rgb(255, 235, 180)),
                                        );
                                        ui.label(
                                            RichText::new("Puedes usar Antigravity (agy), Gemini CLI, Claude CLI, Codex CLI, Ollama o LM Studio sin API Key, o elegir Gemini API / OpenAI abajo.")
                                                .small()
                                                .color(Color32::from_rgb(245, 225, 175)),
                                        );
                                    });
                            }
                            ui.add_space(6.0);
                        }

                        let prev_prov = self.cfg.provider;
                        egui::ComboBox::from_label("Modo / Proveedor")
                            .width((ui.available_width() - 120.0).max(160.0))
                            .selected_text(self.cfg.provider.label())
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
                                    ui.selectable_value(&mut self.cfg.provider, pk, pk.label());
                                }
                            });
                        if self.cfg.provider != prev_prov {
                            self.connection_status = None;
                            self.cfg.save();
                        }

                        ui.add_space(6.0);
                        match self.cfg.provider {
                            ProviderKind::Auto => {
                                if let Some(b) = self.resolved_detected_backend() {
                                    if b.kind.is_cli() {
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("Modelo opcional:").small());
                                            ui.add_enabled(
                                                !self.running,
                                                egui::TextEdit::singleline(&mut self.cfg.cli_model)
                                                    .desired_width(180.0)
                                                    .hint_text("Vacío = por defecto"),
                                            );
                                        });
                                    }
                                }
                            }
                            ProviderKind::AntigravityCli
                            | ProviderKind::GeminiCli
                            | ProviderKind::ClaudeCli
                            | ProviderKind::CodexCli => {
                                if let Some(b) = self.detection.find_kind(self.cfg.provider) {
                                    ui.label(
                                        RichText::new(format!("✓ Detectado: {}", b.detail))
                                            .small()
                                            .color(Color32::from_rgb(34, 150, 90)),
                                    );
                                } else {
                                    ui.label(
                                        RichText::new("⚠ Comando no encontrado en el sistema. Instálalo o elige otro proveedor.")
                                            .small()
                                            .color(Color32::from_rgb(220, 140, 50)),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    ui.label("Modelo (opcional):");
                                    ui.add_enabled(
                                        !self.running,
                                        egui::TextEdit::singleline(&mut self.cfg.cli_model)
                                            .desired_width(210.0)
                                            .hint_text("Vacío = modelo por defecto"),
                                    );
                                });
                            }
                            ProviderKind::LmStudio => {
                                egui::Grid::new("lmstudio_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                    ui.label("URL LM Studio:");
                                    ui.add_enabled(
                                        !self.running,
                                        egui::TextEdit::singleline(&mut self.cfg.lmstudio_base_url)
                                            .desired_width(f32::INFINITY),
                                    );
                                    ui.end_row();

                                    ui.label("Modelo:");
                                    ui.horizontal(|ui| {
                                        ui.add_enabled(
                                            !self.running,
                                            egui::TextEdit::singleline(&mut self.cfg.lmstudio_model)
                                                .desired_width(180.0)
                                                .hint_text("Vacío = modelo cargado"),
                                        );
                                        if ui.button("Detectar modelos").clicked() {
                                            let url = self.cfg.lmstudio_base_url.clone();
                                            let tx = self.ui_tx.clone();
                                            self.rt.spawn(async move {
                                                let res = LlmClient::list_lmstudio_models(&url).await;
                                                let _ = tx.send(AsyncUiMsg::LmStudioModels(res));
                                            });
                                        }
                                    });
                                    ui.end_row();
                                });
                                if !self.lmstudio_models.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("Cargados:").small());
                                        for m in &self.lmstudio_models {
                                            if ui.small_button(m).clicked() {
                                                self.cfg.lmstudio_model = m.clone();
                                            }
                                        }
                                    });
                                }
                            }
                            ProviderKind::Gemini => {
                                egui::Grid::new("gemini_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                    ui.label("API Key:");
                                    ui.horizontal(|ui| {
                                        ui.add_enabled(
                                            !self.running,
                                            egui::TextEdit::singleline(&mut self.cfg.gemini_api_key)
                                                .password(!self.show_api_key)
                                                .desired_width(220.0)
                                                .hint_text("AIza... (o $GEMINI_API_KEY)"),
                                        );
                                        ui.checkbox(&mut self.show_api_key, "Ver");
                                    });
                                    ui.end_row();

                                    ui.label("Modelo:");
                                    ui.horizontal(|ui| {
                                        ui.add_enabled(
                                            !self.running,
                                            egui::TextEdit::singleline(&mut self.cfg.gemini_model)
                                                .desired_width(180.0),
                                        );
                                        if ui.small_button("2.5-flash").clicked() {
                                            self.cfg.gemini_model = "gemini-2.5-flash".to_string();
                                        }
                                        if ui.small_button("2.5-pro").clicked() {
                                            self.cfg.gemini_model = "gemini-2.5-pro".to_string();
                                        }
                                    });
                                    ui.end_row();
                                });
                            }
                            ProviderKind::OpenAiCompatible => {
                                egui::Grid::new("openai_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                    ui.label("URL Base:");
                                    ui.add_enabled(
                                        !self.running,
                                        egui::TextEdit::singleline(&mut self.cfg.openai_base_url)
                                            .desired_width(f32::INFINITY)
                                            .hint_text("https://api.openai.com/v1"),
                                    );
                                    ui.end_row();

                                    ui.label("API Key:");
                                    ui.horizontal(|ui| {
                                        ui.add_enabled(
                                            !self.running,
                                            egui::TextEdit::singleline(&mut self.cfg.openai_api_key)
                                                .password(!self.show_api_key)
                                                .desired_width(220.0)
                                                .hint_text("sk-... (o $OPENAI_API_KEY)"),
                                        );
                                        ui.checkbox(&mut self.show_api_key, "Ver");
                                    });
                                    ui.end_row();

                                    ui.label("Modelo:");
                                    ui.add_enabled(
                                        !self.running,
                                        egui::TextEdit::singleline(&mut self.cfg.openai_model)
                                            .desired_width(f32::INFINITY),
                                    );
                                    ui.end_row();
                                });
                            }
                            ProviderKind::Ollama => {
                                egui::Grid::new("ollama_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                    ui.label("URL Ollama:");
                                    ui.add_enabled(
                                        !self.running,
                                        egui::TextEdit::singleline(&mut self.cfg.ollama_base_url)
                                            .desired_width(f32::INFINITY),
                                    );
                                    ui.end_row();

                                    ui.label("Modelo:");
                                    ui.horizontal(|ui| {
                                        ui.add_enabled(
                                            !self.running,
                                            egui::TextEdit::singleline(&mut self.cfg.ollama_model)
                                                .desired_width(180.0),
                                        );
                                        if ui.button("Detectar modelos").clicked() {
                                            let url = self.cfg.ollama_base_url.clone();
                                            let tx = self.ui_tx.clone();
                                            self.rt.spawn(async move {
                                                let res = LlmClient::list_ollama_models(&url).await;
                                                let _ = tx.send(AsyncUiMsg::OllamaModels(res));
                                            });
                                        }
                                    });
                                    ui.end_row();
                                });
                                if !self.ollama_models.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(RichText::new("Instalados:").small());
                                        for m in &self.ollama_models {
                                            if ui.small_button(m).clicked() {
                                                self.cfg.ollama_model = m.clone();
                                            }
                                        }
                                    });
                                }
                            }
                        }

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!self.running && !self.testing_connection, egui::Button::new("🔌 Probar conexión"))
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
                            if matches!(self.cfg.provider, ProviderKind::Gemini | ProviderKind::OpenAiCompatible)
                                && ui
                                    .checkbox(&mut self.cfg.remember_api_keys, "Recordar claves localmente")
                                    .changed()
                            {
                                self.cfg.save();
                            }
                        });
                        if self.testing_connection {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Probando conexión...");
                            });
                        }
                        if let Some((ok, msg)) = &self.connection_status {
                            ui.label(
                                RichText::new(msg).small().color(if *ok {
                                    Color32::from_rgb(34, 150, 90)
                                } else {
                                    Color32::from_rgb(220, 70, 70)
                                }),
                            );
                        }
                    });

                    cols[1].add_space(8.0);

                    // Guidelines & advanced options
                    cols[1].group(|ui| {
                        ui.label(RichText::new("4. Guías clínicas y opciones").strong().size(14.5));
                        ui.add_space(4.0);
                        if ui
                            .add_enabled(
                                !self.running,
                                egui::Checkbox::new(
                                    &mut self.cfg.include_guidelines,
                                    "Incluir actualización de guías clínicas vigentes (ESC / AHA / ACC / etc.)",
                                ),
                            )
                            .changed()
                        {
                            self.cfg.save();
                        }

                        if self.cfg.include_guidelines {
                            if self.cfg.provider == ProviderKind::Gemini {
                                ui.add_enabled(
                                    !self.running,
                                    egui::Checkbox::new(
                                        &mut self.cfg.gemini_use_search_grounding,
                                        "Usar búsqueda web de Google (Grounding) al verificar guías",
                                    ),
                                );
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .add_enabled(
                                        !self.running,
                                        egui::Button::new("Cargar guias_actualizadas.md propio..."),
                                    )
                                    .clicked()
                                {
                                    if let Some(p) = rfd::FileDialog::new()
                                        .set_title("Seleccionar archivo Markdown de guías")
                                        .add_filter("Markdown / Texto", &["md", "txt"])
                                        .pick_file()
                                    {
                                        self.custom_guidelines_path = Some(p);
                                    }
                                }
                                if let Some(gp) = &self.custom_guidelines_path {
                                    ui.label(
                                        RichText::new(
                                            gp.file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("guias.md"),
                                        )
                                        .small(),
                                    );
                                    if ui.small_button("✕").clicked() {
                                        self.custom_guidelines_path = None;
                                    }
                                }
                            });
                        }

                        ui.add_space(6.0);
                        ui.collapsing("⚙ Opciones avanzadas", |ui| {
                            self.show_advanced = true;
                            egui::Grid::new("adv_grid").num_columns(2).spacing([8.0, 6.0]).show(ui, |ui| {
                                ui.label("Capítulos (vacío = todos):");
                                ui.add_enabled(
                                    !self.running,
                                    egui::TextEdit::singleline(&mut self.chapter_range_expr)
                                        .hint_text("Ej. 1-3, 5"),
                                );
                                ui.end_row();

                                ui.label("Concurrencia (hilos API):");
                                ui.add_enabled(
                                    !self.running,
                                    egui::Slider::new(&mut self.cfg.concurrency, 1..=6),
                                );
                                ui.end_row();

                                ui.label("Resolución figuras (DPI):");
                                ui.add_enabled(
                                    !self.running,
                                    egui::Slider::new(&mut self.cfg.dpi, 150..=300),
                                );
                                ui.end_row();

                                ui.label("Compresión de imágenes:");
                                egui::ComboBox::from_id_salt("img_comp_combo")
                                    .selected_text(match self.cfg.compression {
                                        ImageCompression::WebpHybrid90 => "WebP híbrido q=90 (Recomendado)",
                                        ImageCompression::WebpLossless => "WebP sin pérdida",
                                        ImageCompression::PngOriginal => "PNG original (mayor tamaño)",
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.cfg.compression,
                                            ImageCompression::WebpHybrid90,
                                            "WebP híbrido q=90 (Recomendado)",
                                        );
                                        ui.selectable_value(
                                            &mut self.cfg.compression,
                                            ImageCompression::WebpLossless,
                                            "WebP sin pérdida",
                                        );
                                        ui.selectable_value(
                                            &mut self.cfg.compression,
                                            ImageCompression::PngOriginal,
                                            "PNG original (mayor tamaño)",
                                        );
                                    });
                                ui.end_row();
                            });

                            ui.checkbox(
                                &mut self.cfg.resume_existing,
                                "Reanudar progreso guardado si el PDF ya se empezó a traducir",
                            );
                        });
                    });

                    cols[1].add_space(8.0);

                    // Live log panel
                    cols[1].group(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Registro del proceso").strong().size(13.5));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if !self.logs.is_empty() && !self.running && ui.small_button("Limpiar").clicked() {
                                    self.logs.clear();
                                }
                            });
                        });
                        egui::ScrollArea::vertical()
                            .id_salt("log_scroll")
                            .max_height(220.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                if self.logs.is_empty() {
                                    ui.label(
                                        RichText::new("Selecciona un PDF, elige portada y tema, configura tu proveedor de IA y pulsa «Traducir y generar HTML».")
                                            .small()
                                            .color(Color32::GRAY),
                                    );
                                } else {
                                    for line in &self.logs {
                                        ui.label(RichText::new(line).monospace().size(11.0));
                                    }
                                }
                            });
                    });
                });
            });
        });

        self.render_progress_window(ctx);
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
                    .args(["-c", "import fitz, PIL, numpy; print('OK', fitz.__version__, PIL.__version__, numpy.__version__)"])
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
            .with_inner_size([1120.0, 760.0])
            .with_min_inner_size([880.0, 620.0])
            .with_title(&window_title),
        ..Default::default()
    };
    eframe::run_native(
        &window_title,
        options,
        Box::new(move |cc| Ok(Box::new(TraductorApp::new(cc, initial_pdf)))),
    )
}
