use crate::config::{AppConfig, CoverMode, ImageCompression, ProcessingMode, UiLanguage};
use crate::detect::DetectedBackend;
use crate::i18n::t;
use crate::llm::{
    build_format_only_prompt, build_guidelines_prompt, build_title_translation_prompt,
    build_translation_prompt, clean_translated_title, strip_markdown_fences, CancelSignal,
    LlmClient, SYSTEM_PROMPT_FORMAT_ONLY, SYSTEM_PROMPT_TITLE_ES, SYSTEM_PROMPT_TRANSLATE,
};
use crate::runtime::{parse_chapter_range, sanitize_filename, RuntimePaths};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::process::Command;
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;

/// Bump whenever extraer_libro.py output format changes so stale caches auto-refresh.
const EXTRACTOR_CACHE_VERSION: u32 = 2;

#[derive(Debug, Clone, Deserialize)]
pub struct PdfInspectInfo {
    pub num_pages: u32,
    pub title: String,
    pub author: String,
    pub num_chapters: usize,
    pub cover_preview: Option<CoverPreviewInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CoverPreviewInfo {
    pub file: String,
}

#[derive(Debug, Clone)]
pub struct JobRequest {
    pub pdf_path: PathBuf,
    pub book_title: String,
    pub book_subtitle: String,
    pub book_kicker: String,
    pub cover_mode: CoverMode,
    pub cover_page: u32,
    pub custom_cover_path: Option<PathBuf>,
    pub theme_cover_from_image: bool,
    pub default_theme: String,
    pub include_guidelines: bool,
    pub custom_guidelines_path: Option<PathBuf>,
    pub chapter_range_expr: String,
    pub dpi: u32,
    pub compression: ImageCompression,
    pub concurrency: usize,
    pub resume_existing: bool,
    pub processing_mode: ProcessingMode,
    pub ui_language: UiLanguage,
    pub config: AppConfig,
    pub detected_backend: Option<DetectedBackend>,
}

#[derive(Debug, Clone)]
pub struct PipelineResult {
    pub temp_html_path: PathBuf,
    pub suggested_filename: String,
    pub size_mb: f64,
    pub chapters_done: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseId {
    Extract,
    Split,
    Guidelines,
    Translate,
    Assemble,
    Package,
}

impl PhaseId {
    pub const ALL: [PhaseId; 6] = [
        PhaseId::Extract,
        PhaseId::Split,
        PhaseId::Guidelines,
        PhaseId::Translate,
        PhaseId::Assemble,
        PhaseId::Package,
    ];

    pub fn index(self) -> usize {
        match self {
            PhaseId::Extract => 0,
            PhaseId::Split => 1,
            PhaseId::Guidelines => 2,
            PhaseId::Translate => 3,
            PhaseId::Assemble => 4,
            PhaseId::Package => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaseStatus {
    Pending,
    Active,
    Done,
    Skipped,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitStatus {
    Pending,
    Running,
    Done,
    Resumed,
    Error,
}

#[derive(Debug, Clone)]
pub struct UnitProgressInfo {
    pub cap: u32,
    pub part: usize,
    pub total_parts: usize,
    pub title_en: String,
    pub status: UnitStatus,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub enum PipelineEvent {
    Log(String),
    Stage { title: String, progress: f32 },
    PhaseUpdate { phase: PhaseId, status: PhaseStatus },
    BookTitleResolved(String),
    UnitsPlan(Vec<UnitProgressInfo>),
    UnitUpdate {
        index: usize,
        status: UnitStatus,
        detail: String,
    },
    ReadyToSave(PipelineResult),
    Failed(String),
    Cancelled,
}

#[derive(Debug, Deserialize)]
struct ChapterManifestSummary {
    chapter: u32,
    slug: String,
    title_en: String,
}

#[derive(Debug, Deserialize)]
struct ChunkMeta {
    part: usize,
    file: String,
    out_html: String,
}

pub async fn inspect_pdf(
    paths: &RuntimePaths,
    pdf_path: &Path,
    cover_page: u32,
) -> Result<PdfInspectInfo, String> {
    let preview_dir = paths.cache_root.join("previews");
    std::fs::create_dir_all(&preview_dir)
        .map_err(|e| format!("No se pudo crear carpeta de vistas previas: {e}"))?;
    let preview_png = preview_dir.join("cover_preview_latest.png");

    let script = paths.scripts_dir.join("extraer_libro.py");
    let mut cmd = Command::new(&paths.python_bin);
    cmd.kill_on_drop(true)
        .arg(&script)
        .arg("--pdf")
        .arg(pdf_path)
        .arg("--meta-only")
        .arg("--cover-page")
        .arg(cover_page.to_string())
        .arg("--cover-out")
        .arg(&preview_png);

    let output = cmd
        .output()
        .await
        .map_err(|e| format!("Error ejecutando Python ({:?}): {e}", paths.python_bin))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "No se pudo analizar el PDF.\n{}\n{}",
            stderr.trim(),
            stdout.trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_line = stdout
        .lines()
        .rev()
        .find(|l| l.trim().starts_with('{'))
        .ok_or_else(|| format!("Salida inesperada del extractor: {stdout}"))?;

    serde_json::from_str::<PdfInspectInfo>(json_line)
        .map_err(|e| format!("Error leyendo metadatos del PDF: {e}"))
}

async fn run_python(
    paths: &RuntimePaths,
    script_name: &str,
    args: &[String],
    cancel: &CancelSignal,
    tx: &mpsc::UnboundedSender<PipelineEvent>,
) -> Result<String, String> {
    if cancel.is_cancelled() {
        return Err("CANCELADO".to_string());
    }
    let script = paths.scripts_dir.join(script_name);
    let mut cmd = Command::new(&paths.python_bin);
    cmd.kill_on_drop(true).arg(&script).args(args);

    let output = tokio::select! {
        _ = cancel.cancelled() => return Err("CANCELADO".to_string()),
        res = cmd.output() => res.map_err(|e| format!("Error ejecutando {script_name}: {e}"))?,
    };

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();

    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        let _ = tx.send(PipelineEvent::Log(format!("[{script_name}] {line}")));
    }
    if !output.status.success() {
        for line in stderr.lines().filter(|l| !l.trim().is_empty()) {
            let _ = tx.send(PipelineEvent::Log(format!("[{script_name} ERR] {line}")));
        }
        return Err(format!(
            "{script_name} falló (código {:?}): {}",
            output.status.code(),
            stderr.trim()
        ));
    }
    Ok(stdout)
}

pub async fn run_pipeline(
    paths: RuntimePaths,
    req: JobRequest,
    cancel: CancelSignal,
    tx: mpsc::UnboundedSender<PipelineEvent>,
) {
    let res = run_pipeline_inner(paths, req, cancel.clone(), tx.clone()).await;
    match res {
        Ok(result) => {
            let _ = tx.send(PipelineEvent::ReadyToSave(result));
        }
        Err(e) if cancel.is_cancelled() || e == "CANCELADO" => {
            let _ = tx.send(PipelineEvent::Cancelled);
        }
        Err(e) => {
            let _ = tx.send(PipelineEvent::Failed(e));
        }
    }
}

async fn resolve_spanish_book_title(
    llm: &LlmClient,
    work_dir: &Path,
    raw_title: &str,
    resume: bool,
    lang: UiLanguage,
    cancel: &CancelSignal,
    tx: &mpsc::UnboundedSender<PipelineEvent>,
) -> String {
    let title_cache = work_dir.join("work/titulo_es.json");
    if resume {
        if let Ok(txt) = std::fs::read_to_string(&title_cache) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&txt) {
                if val["src"].as_str() == Some(raw_title) {
                    if let Some(es) = val["es"].as_str() {
                        let clean = clean_translated_title(es, raw_title);
                        if !clean.is_empty() {
                            return clean;
                        }
                    }
                }
            }
        }
    }
    let prompt = build_title_translation_prompt(raw_title);
    match llm
        .complete(SYSTEM_PROMPT_TITLE_ES, &prompt, false, cancel)
        .await
    {
        Ok(reply) => {
            let translated = clean_translated_title(&reply, raw_title);
            let cache_val = serde_json::json!({ "src": raw_title, "es": &translated });
            let _ = std::fs::write(
                &title_cache,
                serde_json::to_string(&cache_val).unwrap_or_default(),
            );
            if translated != raw_title {
                let _ = tx.send(PipelineEvent::Log(format!(
                    "{}: {raw_title} -> {translated}",
                    t(lang, "Título traducido", "Translated title")
                )));
            }
            translated
        }
        Err(_) => raw_title.to_string(),
    }
}

async fn run_pipeline_inner(
    paths: RuntimePaths,
    req: JobRequest,
    cancel: CancelSignal,
    tx: mpsc::UnboundedSender<PipelineEvent>,
) -> Result<PipelineResult, String> {
    let check_cancel = || -> Result<(), String> {
        if cancel.is_cancelled() {
            Err("CANCELADO".to_string())
        } else {
            Ok(())
        }
    };

    let lang = req.ui_language;
    let mode = req.processing_mode;

    let llm: Option<LlmClient> = if mode.uses_ai() {
        let client = LlmClient::new(req.config.clone(), req.detected_backend.clone())?;
        client.validate_settings()?;
        let _ = tx.send(PipelineEvent::Log(format!(
            "{}: {}",
            t(lang, "Motor de IA activo", "Active AI engine"),
            client.active_backend_label()
        )));
        Some(client)
    } else {
        let _ = tx.send(PipelineEvent::Log(
            t(
                lang,
                "Modo directo PDF -> HTML sin IA (100 % offline, conserva idioma original).",
                "Direct PDF -> HTML mode without AI (100% offline, preserves original language).",
            )
            .to_string(),
        ));
        None
    };

    let selected_chapters = parse_chapter_range(&req.chapter_range_expr)?;
    let work_dir = paths.work_dir_for_pdf(&req.pdf_path, mode.cache_tag());
    let base_str = work_dir.to_string_lossy().to_string();

    if !req.resume_existing && work_dir.exists() {
        let _ = std::fs::remove_dir_all(&work_dir);
    }

    for sub in [
        "guias",
        "work",
        "salida_html/capitulos",
        "salida_html/assets/css",
        "salida_html/assets/js",
        "salida_html/assets/img",
    ] {
        std::fs::create_dir_all(work_dir.join(sub))
            .map_err(|e| format!("Error creando carpeta temporal {sub}: {e}"))?;
    }

    std::fs::copy(
        paths.plantilla_dir.join("academico.css"),
        work_dir.join("salida_html/assets/css/academico.css"),
    )
    .map_err(|e| format!("No se pudo copiar academico.css: {e}"))?;
    std::fs::copy(
        paths.plantilla_dir.join("app.js"),
        work_dir.join("salida_html/assets/js/app.js"),
    )
    .map_err(|e| format!("No se pudo copiar app.js: {e}"))?;

    let _ = tx.send(PipelineEvent::Log(format!(
        "PDF original (solo lectura): {}",
        req.pdf_path.display()
    )));

    let cover_dst = work_dir.join("salida_html/assets/img/portada.png");
    if cover_dst.exists() && req.cover_mode != CoverMode::PdfImage {
        let _ = std::fs::remove_file(&cover_dst);
    }

    // Stage 1: Extract PDF (reuses cached extraction when signature matches and resume is enabled)
    check_cancel()?;
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Extract,
        status: PhaseStatus::Active,
    });

    let extract_sig_path = work_dir.join("work/.extract_sig.json");
    let extract_sig = serde_json::json!({
        "v": EXTRACTOR_CACHE_VERSION,
        "dpi": req.dpi,
        "chapters": &selected_chapters,
        "cover_mode": req.cover_mode.as_cli_arg(),
        "cover_page": req.cover_page,
        "custom_cover": req.custom_cover_path.as_ref().map(|p| p.to_string_lossy().to_string()),
    })
    .to_string();

    let manifest_path = work_dir.join("work/libro_manifest.json");
    let can_reuse_extract = req.resume_existing
        && manifest_path.is_file()
        && std::fs::read_to_string(&extract_sig_path)
            .map(|s| s == extract_sig)
            .unwrap_or(false)
        && (req.cover_mode != CoverMode::PdfImage || cover_dst.is_file());

    if can_reuse_extract {
        let _ = tx.send(PipelineEvent::Log(
            t(
                lang,
                "Extracción PDF previa válida: reutilizando figuras y textos cacheados.",
                "Valid cached PDF extraction found: reusing figures and text.",
            )
            .to_string(),
        ));
        let _ = tx.send(PipelineEvent::Stage {
            title: t(lang, "Reutilizando extracción PDF...", "Reusing PDF extraction...").to_string(),
            progress: 0.12,
        });
    } else {
        let _ = tx.send(PipelineEvent::Stage {
            title: t(
                lang,
                "Extrayendo texto, referencias y figuras...",
                "Extracting text, references, and figures...",
            )
            .to_string(),
            progress: 0.08,
        });

        let mut extract_args = vec![
            "--base-dir".to_string(),
            base_str.clone(),
            "--pdf".to_string(),
            req.pdf_path.to_string_lossy().to_string(),
            "--dpi".to_string(),
            req.dpi.to_string(),
        ];

        if req.cover_mode == CoverMode::PdfImage {
            if let Some(custom) = &req.custom_cover_path {
                let img = image::open(custom)
                    .map_err(|e| format!("No se pudo abrir la imagen de portada personalizada: {e}"))?;
                img.save(&cover_dst)
                    .map_err(|e| format!("No se pudo guardar portada.png: {e}"))?;
            } else {
                extract_args.push("--extract-cover".to_string());
                extract_args.push("--cover-page".to_string());
                extract_args.push(req.cover_page.to_string());
            }
        }

        for c in &selected_chapters {
            extract_args.push(c.to_string());
        }
        run_python(&paths, "extraer_libro.py", &extract_args, &cancel, &tx).await?;
        let _ = std::fs::write(&extract_sig_path, &extract_sig);
    }

    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Extract,
        status: PhaseStatus::Done,
    });
    check_cancel()?;

    let manifest_txt = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("No se pudo leer libro_manifest.json: {e}"))?;
    let chapters: Vec<ChapterManifestSummary> = serde_json::from_str(&manifest_txt)
        .map_err(|e| format!("libro_manifest.json inválido: {e}"))?;
    if chapters.is_empty() {
        return Err(
            "No se extrajo ningún capítulo del PDF (revisa el rango de capítulos).".to_string(),
        );
    }

    let mut effective_book_title = req.book_title.clone();
    let mut chunked_chapters: Vec<u32> = Vec::new();

    if !mode.uses_ai() {
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Split,
            status: PhaseStatus::Skipped,
        });
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Guidelines,
            status: PhaseStatus::Skipped,
        });

        let plan: Vec<UnitProgressInfo> = chapters
            .iter()
            .map(|ch| UnitProgressInfo {
                cap: ch.chapter,
                part: 1,
                total_parts: 1,
                title_en: ch.title_en.clone(),
                status: UnitStatus::Pending,
                detail: t(lang, "En cola", "Queued").to_string(),
            })
            .collect();
        let _ = tx.send(PipelineEvent::UnitsPlan(plan));
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Translate,
            status: PhaseStatus::Active,
        });

        let total_caps = chapters.len();
        for (idx, ch) in chapters.iter().enumerate() {
            check_cancel()?;
            let _ = tx.send(PipelineEvent::UnitUpdate {
                index: idx,
                status: UnitStatus::Running,
                detail: t(lang, "Convirtiendo", "Converting").to_string(),
            });
            let frac = 0.20 + 0.65 * (idx as f32 / total_caps.max(1) as f32);
            let _ = tx.send(PipelineEvent::Stage {
                title: format!(
                    "{} ({}/{total_caps})...",
                    t(lang, "Convirtiendo a HTML", "Converting to HTML"),
                    idx + 1
                ),
                progress: frac,
            });
            let conv_args = vec![
                "--base-dir".to_string(),
                base_str.clone(),
                "--titulo".to_string(),
                effective_book_title.clone(),
                "--lang".to_string(),
                lang.code().to_string(),
                ch.chapter.to_string(),
            ];
            run_python(&paths, "convertir_directo.py", &conv_args, &cancel, &tx).await?;
            let art_len =
                std::fs::metadata(work_dir.join("work").join(&ch.slug).join("article.html"))
                    .map(|m| m.len())
                    .unwrap_or(0);
            let _ = tx.send(PipelineEvent::UnitUpdate {
                index: idx,
                status: UnitStatus::Done,
                detail: format!("{:.1} KB", art_len as f64 / 1024.0),
            });
        }
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Translate,
            status: PhaseStatus::Done,
        });
        check_cancel()?;
    } else {
        let llm = llm.expect("LlmClient required for AI modes");

        // Stage 2: Fast local chapter chunking (fail fast before any LLM calls)
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Split,
            status: PhaseStatus::Active,
        });
        let mut split_args = vec![
            "--base-dir".to_string(),
            base_str.clone(),
            "--target-words".to_string(),
            "7500".to_string(),
            "--max-words".to_string(),
            "10500".to_string(),
        ];
        for c in &chapters {
            split_args.push(c.chapter.to_string());
        }
        run_python(&paths, "dividir_fuente.py", &split_args, &cancel, &tx).await?;
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Split,
            status: PhaseStatus::Done,
        });
        check_cancel()?;

        // Stage 3: Translate book title + compile clinical guidelines in PARALLEL
        if req.include_guidelines {
            let _ = tx.send(PipelineEvent::PhaseUpdate {
                phase: PhaseId::Guidelines,
                status: PhaseStatus::Active,
            });
        } else {
            let _ = tx.send(PipelineEvent::PhaseUpdate {
                phase: PhaseId::Guidelines,
                status: PhaseStatus::Skipped,
            });
        }
        let _ = tx.send(PipelineEvent::Stage {
            title: t(
                lang,
                "Preparando título y guías clínicas...",
                "Preparing title and clinical guidelines...",
            )
            .to_string(),
            progress: 0.16,
        });

        let title_fut = async {
            if mode == ProcessingMode::TranslateEs {
                resolve_spanish_book_title(
                    &llm,
                    &work_dir,
                    &req.book_title,
                    req.resume_existing,
                    lang,
                    &cancel,
                    &tx,
                )
                .await
            } else {
                req.book_title.clone()
            }
        };

        let guidelines_file = work_dir.join("guias/guias_actualizadas.md");
        let chapter_titles: Vec<String> = chapters.iter().map(|c| c.title_en.clone()).collect();
        let guias_fut = async {
            if !req.include_guidelines {
                return Ok::<Option<String>, String>(None);
            }
            // Reuse cached guidelines only within a recent 24h resume session so
            // future runs always look up the latest clinical guidelines.
            let cached_guias = if req.resume_existing && guidelines_file.exists() {
                let is_fresh = std::fs::metadata(&guidelines_file)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .map(|age| age.as_secs() < 86_400)
                    .unwrap_or(false);
                if is_fresh {
                    std::fs::read_to_string(&guidelines_file)
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                } else {
                    None
                }
            } else {
                None
            };
            let loaded = if let Some(custom_g) = &req.custom_guidelines_path {
                let content = std::fs::read_to_string(custom_g)
                    .map_err(|e| format!("Error leyendo archivo de guías: {e}"))?;
                let _ = std::fs::write(&guidelines_file, &content);
                Some(content)
            } else if let Some(content) = cached_guias {
                let _ = tx.send(PipelineEvent::Log(
                    t(
                        lang,
                        "Reutilizando guias_actualizadas.md de la sesión previa.",
                        "Reusing guias_actualizadas.md from previous session.",
                    )
                    .to_string(),
                ));
                Some(content)
            } else {
                let prompt = build_guidelines_prompt(&req.book_title, &chapter_titles);
                match llm
                    .complete(
                        "Eres un especialista en medicina basada en la evidencia. Compila solo guías y recomendaciones reales y verificables.",
                        &prompt,
                        true,
                        &cancel,
                    )
                    .await
                {
                    Ok(md) => {
                        let _ = std::fs::write(&guidelines_file, &md);
                        let _ = tx.send(PipelineEvent::Log(format!(
                            "{} ({} chars).",
                            t(lang, "Guías compiladas", "Guidelines compiled"),
                            md.len()
                        )));
                        Some(md)
                    }
                    Err(e) if cancel.is_cancelled() || e == "CANCELADO" => {
                        return Err("CANCELADO".to_string());
                    }
                    Err(e) => {
                        let _ = tx.send(PipelineEvent::Log(format!(
                            "{} ({e}).",
                            t(
                                lang,
                                "AVISO: No se pudieron compilar guías automáticamente; se continúa el proceso",
                                "WARNING: Could not compile guidelines automatically; continuing"
                            )
                        )));
                        None
                    }
                }
            };
            let _ = tx.send(PipelineEvent::PhaseUpdate {
                phase: PhaseId::Guidelines,
                status: PhaseStatus::Done,
            });
            Ok(loaded)
        };

        let (resolved_title, guias_res) = tokio::join!(title_fut, guias_fut);
        let guidelines_md = guias_res?;
        effective_book_title = resolved_title;
        let _ = tx.send(PipelineEvent::BookTitleResolved(
            effective_book_title.clone(),
        ));
        check_cancel()?;

        struct UnitTask {
            index: usize,
            cap: u32,
            title_en: String,
            part_idx: usize,
            total_parts: usize,
            src_path: PathBuf,
            out_path: PathBuf,
        }

        let mut units = Vec::new();
        for ch in &chapters {
            let cdir = work_dir.join("work").join(&ch.slug);
            let chunks_json = cdir.join("chunks/chunks.json");
            if chunks_json.exists() {
                let txt = std::fs::read_to_string(&chunks_json)
                    .map_err(|e| format!("Error leyendo {}: {e}", chunks_json.display()))?;
                let parts: Vec<ChunkMeta> = serde_json::from_str(&txt)
                    .map_err(|e| format!("chunks.json inválido: {e}"))?;
                let total_parts = parts.len();
                chunked_chapters.push(ch.chapter);
                for pm in parts {
                    let idx = units.len();
                    units.push(UnitTask {
                        index: idx,
                        cap: ch.chapter,
                        title_en: ch.title_en.clone(),
                        part_idx: pm.part,
                        total_parts,
                        src_path: PathBuf::from(pm.file),
                        out_path: PathBuf::from(pm.out_html),
                    });
                }
            } else {
                let idx = units.len();
                units.push(UnitTask {
                    index: idx,
                    cap: ch.chapter,
                    title_en: ch.title_en.clone(),
                    part_idx: 1,
                    total_parts: 1,
                    src_path: cdir.join("source.txt"),
                    out_path: cdir.join("article.html"),
                });
            }
        }

        let plan: Vec<UnitProgressInfo> = units
            .iter()
            .map(|u| UnitProgressInfo {
                cap: u.cap,
                part: u.part_idx,
                total_parts: u.total_parts,
                title_en: u.title_en.clone(),
                status: UnitStatus::Pending,
                detail: t(lang, "En cola", "Queued").to_string(),
            })
            .collect();
        let _ = tx.send(PipelineEvent::UnitsPlan(plan));
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Translate,
            status: PhaseStatus::Active,
        });

        let verb = match mode {
            ProcessingMode::TranslateEs => t(lang, "Traduciendo", "Translating"),
            ProcessingMode::FormatWithAiOriginal => t(lang, "Maquetando con IA", "Formatting with AI"),
            ProcessingMode::DirectHtmlNoAi => t(lang, "Convirtiendo", "Converting"),
        };

        let total_units = units.len();
        let _ = tx.send(PipelineEvent::Stage {
            title: format!("{verb} (0/{total_units})..."),
            progress: 0.20,
        });
        // Optimized concurrency: up to 3 parallel workers for CLI tools, up to 8 for HTTP APIs
        let eff_concurrency = if llm.is_active_cli() {
            req.concurrency.clamp(1, 3)
        } else {
            req.concurrency.clamp(1, 8)
        };
        let sem = Arc::new(Semaphore::new(eff_concurrency));
        let done_counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut join_set: JoinSet<Result<(), String>> = JoinSet::new();

        for unit in units {
            let sem = sem.clone();
            let llm = llm.clone();
            let cancel = cancel.clone();
            let tx = tx.clone();
            let done_counter = done_counter.clone();
            let book_title = effective_book_title.clone();
            let guias_arc = guidelines_md.clone();
            let include_guias = req.include_guidelines;
            let resume = req.resume_existing;
            let verb_owned = verb.to_string();

            join_set.spawn(async move {
                if cancel.is_cancelled() {
                    return Err("CANCELADO".to_string());
                }

                if resume && unit.out_path.is_file() {
                    if let Ok(existing) = std::fs::read_to_string(&unit.out_path) {
                        if existing.len() > 400
                            && (existing.contains("</p>") || existing.contains("<h"))
                        {
                            let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
                            let frac = 0.20 + 0.65 * (done as f32 / total_units.max(1) as f32);
                            let _ = tx.send(PipelineEvent::UnitUpdate {
                                index: unit.index,
                                status: UnitStatus::Resumed,
                                detail: format!("{:.1} KB", existing.len() as f64 / 1024.0),
                            });
                            let _ = tx.send(PipelineEvent::Stage {
                                title: format!("{verb_owned} ({done}/{total_units})..."),
                                progress: frac,
                            });
                            return Ok(());
                        }
                    }
                }

                let _permit = tokio::select! {
                    _ = cancel.cancelled() => return Err("CANCELADO".to_string()),
                    p = sem.acquire_owned() => p.map_err(|_| "Semáforo cerrado".to_string())?,
                };
                if cancel.is_cancelled() {
                    return Err("CANCELADO".to_string());
                }

                let src_txt = std::fs::read_to_string(&unit.src_path)
                    .map_err(|e| format!("Error leyendo fuente {}: {e}", unit.src_path.display()))?;
                let src_words = src_txt.split_whitespace().count();

                let _ = tx.send(PipelineEvent::UnitUpdate {
                    index: unit.index,
                    status: UnitStatus::Running,
                    detail: format!("~{src_words} {}", t(lang, "pal.", "words")),
                });
                let _ = tx.send(PipelineEvent::Log(format!(
                    "{verb_owned} Cap. {:02} ({}/{}) — {}...",
                    unit.cap, unit.part_idx, unit.total_parts, unit.title_en
                )));

                let (sys_prompt, user_prompt) = if mode == ProcessingMode::FormatWithAiOriginal {
                    (
                        SYSTEM_PROMPT_FORMAT_ONLY,
                        build_format_only_prompt(
                            &book_title,
                            unit.cap,
                            &unit.title_en,
                            unit.part_idx,
                            unit.total_parts,
                            &src_txt,
                            guias_arc.as_deref(),
                            include_guias,
                        ),
                    )
                } else {
                    (
                        SYSTEM_PROMPT_TRANSLATE,
                        build_translation_prompt(
                            &book_title,
                            unit.cap,
                            &unit.title_en,
                            unit.part_idx,
                            unit.total_parts,
                            &src_txt,
                            guias_arc.as_deref(),
                            include_guias,
                        ),
                    )
                };

                let raw_html = match llm
                    .complete(sys_prompt, &user_prompt, false, &cancel)
                    .await
                {
                    Ok(h) => h,
                    Err(e) => {
                        if !cancel.is_cancelled() && e != "CANCELADO" {
                            let _ = tx.send(PipelineEvent::UnitUpdate {
                                index: unit.index,
                                status: UnitStatus::Error,
                                detail: e.chars().take(70).collect(),
                            });
                        }
                        return Err(e);
                    }
                };
                if cancel.is_cancelled() {
                    return Err("CANCELADO".to_string());
                }

                let clean_html = strip_markdown_fences(&raw_html);
                if let Some(parent) = unit.out_path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let tmp_out = unit.out_path.with_extension("html.tmp");
                std::fs::write(&tmp_out, &clean_html)
                    .map_err(|e| format!("Error escribiendo {}: {e}", tmp_out.display()))?;
                std::fs::rename(&tmp_out, &unit.out_path)
                    .map_err(|e| format!("Error guardando {}: {e}", unit.out_path.display()))?;

                let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
                let frac = 0.20 + 0.65 * (done as f32 / total_units.max(1) as f32);
                let _ = tx.send(PipelineEvent::UnitUpdate {
                    index: unit.index,
                    status: UnitStatus::Done,
                    detail: format!("{:.1} KB", clean_html.len() as f64 / 1024.0),
                });
                let _ = tx.send(PipelineEvent::Stage {
                    title: format!("{verb_owned} ({done}/{total_units})..."),
                    progress: frac,
                });
                Ok(())
            });
        }

        let mut first_error: Option<String> = None;
        loop {
            tokio::select! {
                _ = cancel.cancelled(), if first_error.is_none() => {
                    first_error = Some("CANCELADO".to_string());
                    join_set.abort_all();
                    break;
                }
                next = join_set.join_next() => {
                    match next {
                        Some(Ok(Ok(()))) => {}
                        Some(Ok(Err(e))) => {
                            first_error = Some(e);
                            cancel.cancel();
                            join_set.abort_all();
                            break;
                        }
                        Some(Err(join_err)) => {
                            if !join_err.is_cancelled() {
                                first_error = Some(format!("Error interno en tarea: {join_err}"));
                            }
                            cancel.cancel();
                            join_set.abort_all();
                            break;
                        }
                        None => break,
                    }
                }
            }
        }
        while join_set.join_next().await.is_some() {}
        if let Some(err) = first_error {
            return Err(err);
        }

        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Translate,
            status: PhaseStatus::Done,
        });
        check_cancel()?;
    }

    // Write final libro_meta.json with resolved (translated when TranslateEs) book title
    let meta = serde_json::json!({
        "slug": work_dir.file_name().and_then(|s| s.to_str()).unwrap_or("libro"),
        "titulo": effective_book_title,
        "titulo_archivo": effective_book_title,
        "subtitulo": req.book_subtitle,
        "kicker": req.book_kicker,
        "tematizar_portada": req.theme_cover_from_image,
        "glosario_medico": req.include_guidelines && mode.uses_ai(),
        "tema_defecto": req.default_theme,
        "modo_portada": req.cover_mode.as_cli_arg(),
    });
    std::fs::write(
        work_dir.join("libro_meta.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .map_err(|e| format!("Error escribiendo libro_meta.json: {e}"))?;

    // Stage 4: Stitch chunked chapters + wrap ONLY the chapters from this run
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Assemble,
        status: PhaseStatus::Active,
    });
    let _ = tx.send(PipelineEvent::Stage {
        title: t(
            lang,
            "Ensamblando y validando capítulos...",
            "Assembling and validating chapters...",
        )
        .to_string(),
        progress: 0.87,
    });

    if !chunked_chapters.is_empty() {
        let mut args = vec![
            "--base-dir".to_string(),
            base_str.clone(),
            "--solo-unir".to_string(),
        ];
        for c in &chunked_chapters {
            args.push(c.to_string());
        }
        run_python(&paths, "unir_partes.py", &args, &cancel, &tx).await?;
    }

    let chapter_nums: Vec<String> = chapters.iter().map(|c| c.chapter.to_string()).collect();

    let mut wrap_args = vec![
        "--base-dir".to_string(),
        base_str.clone(),
        "--titulo".to_string(),
        effective_book_title.clone(),
        "--tema".to_string(),
        req.default_theme.clone(),
    ];
    wrap_args.extend(chapter_nums.clone());
    run_python(&paths, "envolver_capitulo.py", &wrap_args, &cancel, &tx).await?;

    let mut val_args = vec!["--base-dir".to_string(), base_str.clone()];
    if !mode.uses_ai() {
        val_args.push("--directo".to_string());
    } else if !req.include_guidelines {
        val_args.push("--sin-guias".to_string());
    }
    val_args.extend(chapter_nums.clone());
    if let Err(e) = run_python(&paths, "validar_html.py", &val_args, &cancel, &tx).await {
        if cancel.is_cancelled() || e == "CANCELADO" {
            return Err("CANCELADO".to_string());
        }
        let _ = tx.send(PipelineEvent::Log(format!(
            "AVISO del validador (se continúa el empaquetado): {e}"
        )));
    }
    check_cancel()?;

    // Stage 5: Assemble master index.html
    let _ = tx.send(PipelineEvent::Stage {
        title: t(
            lang,
            "Generando índice y buscador offline...",
            "Generating index and offline search...",
        )
        .to_string(),
        progress: 0.92,
    });
    let mut idx_args = vec![
        "--base-dir".to_string(),
        base_str.clone(),
        "--titulo".to_string(),
        effective_book_title.clone(),
        "--subtitulo".to_string(),
        req.book_subtitle.clone(),
        "--kicker".to_string(),
        req.book_kicker.clone(),
        "--tema".to_string(),
        req.default_theme.clone(),
        "--modo-portada".to_string(),
        req.cover_mode.as_cli_arg().to_string(),
    ];
    if req.theme_cover_from_image {
        idx_args.push("--tematizar-portada".to_string());
    } else {
        idx_args.push("--sin-tematizar-portada".to_string());
    }
    if req.include_guidelines && mode.uses_ai() {
        idx_args.push("--glosario-medico".to_string());
    }
    idx_args.push("--capitulos".to_string());
    idx_args.extend(chapter_nums);
    run_python(&paths, "ensamblar_indice.py", &idx_args, &cancel, &tx).await?;
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Assemble,
        status: PhaseStatus::Done,
    });
    check_cancel()?;

    // Stage 6: Package standalone single-file HTML (parallel WebP)
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Package,
        status: PhaseStatus::Active,
    });
    let _ = tx.send(PipelineEvent::Stage {
        title: t(
            lang,
            "Empaquetando HTML autocontenido...",
            "Packaging self-contained HTML...",
        )
        .to_string(),
        progress: 0.96,
    });
    let temp_html_path = work_dir.join("salida_unica.html");
    let mut pkg_args = vec![
        "--src".to_string(),
        work_dir
            .join("salida_html/index.html")
            .to_string_lossy()
            .to_string(),
        "--out".to_string(),
        temp_html_path.to_string_lossy().to_string(),
    ];
    match req.compression {
        ImageCompression::WebpHybrid90 => {
            pkg_args.extend([
                "--webp".to_string(),
                "--quality".to_string(),
                "90".to_string(),
                "--hybrid".to_string(),
            ]);
        }
        ImageCompression::WebpLossless => {
            pkg_args.extend(["--webp".to_string(), "--lossless".to_string()]);
        }
        ImageCompression::PngOriginal => {}
    }
    run_python(&paths, "empaquetar_unico.py", &pkg_args, &cancel, &tx).await?;
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Package,
        status: PhaseStatus::Done,
    });

    let bytes = std::fs::metadata(&temp_html_path)
        .map(|m| m.len())
        .unwrap_or(0);
    let size_mb = bytes as f64 / (1024.0 * 1024.0);
    let suggested_filename = sanitize_filename(&effective_book_title);

    let _ = tx.send(PipelineEvent::Stage {
        title: t(lang, "HTML listo para guardar", "HTML ready to save").to_string(),
        progress: 1.0,
    });

    Ok(PipelineResult {
        temp_html_path,
        suggested_filename,
        size_mb,
        chapters_done: chapters.len(),
    })
}
