use crate::config::{AppConfig, CoverMode, ImageCompression};
use crate::detect::DetectedBackend;
use crate::llm::{
    build_guidelines_prompt, build_translation_prompt, strip_markdown_fences, LlmClient,
    SYSTEM_PROMPT_TRANSLATE,
};
use crate::runtime::{parse_chapter_range, sanitize_filename, RuntimePaths};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::process::Command;
use tokio::sync::{mpsc, Semaphore};

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct PdfChapterMeta {
    pub chapter: u32,
    pub title: String,
    pub pdf_start: u32,
    pub pdf_end: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct PdfInspectInfo {
    pub pdf_path: String,
    pub num_pages: u32,
    pub title: String,
    pub author: String,
    #[allow(dead_code)]
    pub subject: String,
    pub num_chapters: usize,
    pub chapters: Vec<PdfChapterMeta>,
    pub cover_preview: Option<CoverPreviewInfo>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct CoverPreviewInfo {
    pub page: u32,
    pub file: String,
    pub width_px: u32,
    pub height_px: u32,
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
    pub show_ecg_line: bool,
    pub default_theme: String,
    pub include_guidelines: bool,
    pub custom_guidelines_path: Option<PathBuf>,
    pub chapter_range_expr: String,
    pub dpi: u32,
    pub compression: ImageCompression,
    pub concurrency: usize,
    pub resume_existing: bool,
    pub config: AppConfig,
    pub detected_backend: Option<DetectedBackend>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct PipelineResult {
    pub temp_html_path: PathBuf,
    pub suggested_filename: String,
    pub size_mb: f64,
    pub chapters_done: usize,
    pub work_dir: PathBuf,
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

    pub fn label(self) -> &'static str {
        match self {
            PhaseId::Extract => "1. Extracción PDF",
            PhaseId::Split => "2. Fragmentación",
            PhaseId::Guidelines => "3. Guías clínicas",
            PhaseId::Translate => "4. Traducción IA",
            PhaseId::Assemble => "5. Validación y capítulos",
            PhaseId::Package => "6. Empaquetado HTML",
        }
    }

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
    #[allow(dead_code)]
    word_count_body_en: usize,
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
    let preview_png = preview_dir.join(format!(
        "cover_p{}_{}.png",
        cover_page,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));

    let script = paths.scripts_dir.join("extraer_libro.py");
    let output = Command::new(&paths.python_bin)
        .arg(&script)
        .arg("--pdf")
        .arg(pdf_path)
        .arg("--meta-only")
        .arg("--cover-page")
        .arg(cover_page.to_string())
        .arg("--cover-out")
        .arg(&preview_png)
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
    tx: &mpsc::UnboundedSender<PipelineEvent>,
) -> Result<String, String> {
    let script = paths.scripts_dir.join(script_name);
    let output = Command::new(&paths.python_bin)
        .arg(&script)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("Error ejecutando {script_name}: {e}"))?;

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
    cancel: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<PipelineEvent>,
) {
    let res = run_pipeline_inner(paths, req, cancel.clone(), tx.clone()).await;
    match res {
        Ok(result) => {
            let _ = tx.send(PipelineEvent::ReadyToSave(result));
        }
        Err(e) if cancel.load(Ordering::Relaxed) || e == "CANCELADO" => {
            let _ = tx.send(PipelineEvent::Cancelled);
        }
        Err(e) => {
            let _ = tx.send(PipelineEvent::Failed(e));
        }
    }
}

async fn run_pipeline_inner(
    paths: RuntimePaths,
    req: JobRequest,
    cancel: Arc<AtomicBool>,
    tx: mpsc::UnboundedSender<PipelineEvent>,
) -> Result<PipelineResult, String> {
    let check_cancel = || -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            Err("CANCELADO".to_string())
        } else {
            Ok(())
        }
    };

    let llm = LlmClient::new(req.config.clone(), req.detected_backend.clone())?;
    llm.validate_settings()?;
    let _ = tx.send(PipelineEvent::Log(format!(
        "Motor de IA activo: {}",
        llm.active_backend_label()
    )));

    let selected_chapters = parse_chapter_range(&req.chapter_range_expr)?;
    let work_dir = paths.work_dir_for_pdf(&req.pdf_path);
    let base_str = work_dir.to_string_lossy().to_string();

    if !req.resume_existing && work_dir.exists() {
        let _ = std::fs::remove_dir_all(&work_dir);
    }

    // Create isolated work directories (original PDF is ONLY READ, never moved or deleted)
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

    // Copy master CSS & JS from _motor/plantilla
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

    // Write libro_meta.json
    let meta = serde_json::json!({
        "slug": work_dir.file_name().and_then(|s| s.to_str()).unwrap_or("libro"),
        "titulo": req.book_title,
        "titulo_archivo": req.book_title,
        "subtitulo": req.book_subtitle,
        "kicker": req.book_kicker,
        "mostrar_ecg": req.show_ecg_line,
        "tema_defecto": req.default_theme,
        "modo_portada": req.cover_mode.as_cli_arg(),
    });
    std::fs::write(
        work_dir.join("libro_meta.json"),
        serde_json::to_string_pretty(&meta).unwrap_or_default(),
    )
    .map_err(|e| format!("Error escribiendo libro_meta.json: {e}"))?;

    let _ = tx.send(PipelineEvent::Log(format!(
        "PDF original (solo lectura, no se borrará): {}",
        req.pdf_path.display()
    )));
    let _ = tx.send(PipelineEvent::Log(format!(
        "Directorio temporal de trabajo: {}",
        work_dir.display()
    )));

    // Handle cover image
    let cover_dst = work_dir.join("salida_html/assets/img/portada.png");
    if cover_dst.exists() && req.cover_mode != CoverMode::PdfImage {
        let _ = std::fs::remove_file(&cover_dst);
    }

    // Stage 1: Extract PDF
    check_cancel()?;
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Extract,
        status: PhaseStatus::Active,
    });
    let _ = tx.send(PipelineEvent::Stage {
        title: "Extrayendo texto, referencias y figuras del PDF...".to_string(),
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
            let _ = tx.send(PipelineEvent::Log(format!(
                "Portada personalizada copiada desde {}",
                custom.display()
            )));
        } else {
            extract_args.push("--extract-cover".to_string());
            extract_args.push("--cover-page".to_string());
            extract_args.push(req.cover_page.to_string());
        }
    }

    for c in &selected_chapters {
        extract_args.push(c.to_string());
    }
    run_python(&paths, "extraer_libro.py", &extract_args, &tx).await?;
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Extract,
        status: PhaseStatus::Done,
    });
    check_cancel()?;

    // Read manifest
    let manifest_path = work_dir.join("work/libro_manifest.json");
    let manifest_txt = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("No se pudo leer libro_manifest.json: {e}"))?;
    let chapters: Vec<ChapterManifestSummary> = serde_json::from_str(&manifest_txt)
        .map_err(|e| format!("libro_manifest.json inválido: {e}"))?;
    if chapters.is_empty() {
        return Err("No se extrajo ningún capítulo del PDF (revisa el rango de capítulos).".to_string());
    }

    // Stage 2: Split long chapters into LLM-safe chunks (~8k target, >11k split)
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Split,
        status: PhaseStatus::Active,
    });
    let _ = tx.send(PipelineEvent::Stage {
        title: "Preparando fragmentos de capítulos largos...".to_string(),
        progress: 0.14,
    });
    let mut split_args = vec![
        "--base-dir".to_string(),
        base_str.clone(),
        "--target-words".to_string(),
        "8000".to_string(),
        "--max-words".to_string(),
        "11000".to_string(),
    ];
    for c in &chapters {
        split_args.push(c.chapter.to_string());
    }
    run_python(&paths, "dividir_fuente.py", &split_args, &tx).await?;
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Split,
        status: PhaseStatus::Done,
    });
    check_cancel()?;

    // Stage 3: Clinical guidelines (optional)
    let guidelines_file = work_dir.join("guias/guias_actualizadas.md");
    let guidelines_md: Option<String> = if req.include_guidelines {
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Guidelines,
            status: PhaseStatus::Active,
        });
        let _ = tx.send(PipelineEvent::Stage {
            title: "Compilando guías clínicas vigentes...".to_string(),
            progress: 0.18,
        });
        let loaded = if let Some(custom_g) = &req.custom_guidelines_path {
            let content = std::fs::read_to_string(custom_g)
                .map_err(|e| format!("Error leyendo archivo de guías: {e}"))?;
            let _ = std::fs::write(&guidelines_file, &content);
            let _ = tx.send(PipelineEvent::Log(format!(
                "Guías clínicas cargadas desde {}",
                custom_g.display()
            )));
            Some(content)
        } else if req.resume_existing && guidelines_file.exists() {
            let content = std::fs::read_to_string(&guidelines_file).unwrap_or_default();
            if !content.trim().is_empty() {
                let _ = tx.send(PipelineEvent::Log(
                    "Reutilizando guias_actualizadas.md de la sesión previa.".to_string(),
                ));
                Some(content)
            } else {
                None
            }
        } else {
            let titles: Vec<String> = chapters.iter().map(|c| c.title_en.clone()).collect();
            let prompt = build_guidelines_prompt(&req.book_title, &titles);
            let _ = tx.send(PipelineEvent::Log(
                "Consultando guías clínicas vigentes con el proveedor configurado...".to_string(),
            ));
            let md = llm
                .complete(
                    "Eres un especialista en medicina basada en la evidencia. Compila solo guías y recomendaciones reales y verificables.",
                    &prompt,
                    true,
                )
                .await?;
            let _ = std::fs::write(&guidelines_file, &md);
            let _ = tx.send(PipelineEvent::Log(format!(
                "Guías compiladas ({} caracteres).",
                md.len()
            )));
            Some(md)
        };
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Guidelines,
            status: PhaseStatus::Done,
        });
        loaded
    } else {
        let _ = tx.send(PipelineEvent::PhaseUpdate {
            phase: PhaseId::Guidelines,
            status: PhaseStatus::Skipped,
        });
        None
    };

    check_cancel()?;

    // Build translation work queue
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
    let mut chunked_chapters = Vec::new();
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
            detail: "En cola".to_string(),
        })
        .collect();
    let _ = tx.send(PipelineEvent::UnitsPlan(plan));
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Translate,
        status: PhaseStatus::Active,
    });

    let total_units = units.len();
    let _ = tx.send(PipelineEvent::Stage {
        title: format!("Traduciendo (0/{total_units})..."),
        progress: 0.20,
    });
    let sem = Arc::new(Semaphore::new(req.concurrency.clamp(1, 8)));
    let done_counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut handles = Vec::new();

    for unit in units {
        let sem = sem.clone();
        let llm = llm.clone();
        let cancel = cancel.clone();
        let tx = tx.clone();
        let done_counter = done_counter.clone();
        let book_title = req.book_title.clone();
        let guias_arc = guidelines_md.clone();
        let include_guias = req.include_guidelines;
        let resume = req.resume_existing;

        handles.push(tokio::spawn(async move {
            if cancel.load(Ordering::Relaxed) {
                return Err("CANCELADO".to_string());
            }

            if resume && unit.out_path.exists() {
                if let Ok(m) = std::fs::metadata(&unit.out_path) {
                    if m.len() > 600 {
                        let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
                        let frac = 0.20 + 0.65 * (done as f32 / total_units.max(1) as f32);
                        let _ = tx.send(PipelineEvent::UnitUpdate {
                            index: unit.index,
                            status: UnitStatus::Resumed,
                            detail: format!("Reutilizado ({:.1} KB)", m.len() as f64 / 1024.0),
                        });
                        let _ = tx.send(PipelineEvent::Log(format!(
                            "Cap. {:02} (parte {}/{}) ya traducido — omitido (reanudar).",
                            unit.cap, unit.part_idx, unit.total_parts
                        )));
                        let _ = tx.send(PipelineEvent::Stage {
                            title: format!("Traduciendo ({done}/{total_units})..."),
                            progress: frac,
                        });
                        return Ok(());
                    }
                }
            }

            let _permit = sem
                .acquire_owned()
                .await
                .map_err(|_| "Semáforo cerrado".to_string())?;
            if cancel.load(Ordering::Relaxed) {
                return Err("CANCELADO".to_string());
            }

            let src_txt = std::fs::read_to_string(&unit.src_path).map_err(|e| {
                format!(
                    "Error leyendo fuente {}: {e}",
                    unit.src_path.display()
                )
            })?;
            let src_words = src_txt.split_whitespace().count();

            let _ = tx.send(PipelineEvent::UnitUpdate {
                index: unit.index,
                status: UnitStatus::Running,
                detail: format!("Traduciendo (~{src_words} pal.)..."),
            });
            let _ = tx.send(PipelineEvent::Log(format!(
                "Traduciendo Cap. {:02} ({}/{}) — {}...",
                unit.cap, unit.part_idx, unit.total_parts, unit.title_en
            )));

            let prompt = build_translation_prompt(
                &book_title,
                unit.cap,
                &unit.title_en,
                unit.part_idx,
                unit.total_parts,
                &src_txt,
                guias_arc.as_deref(),
                include_guias,
            );

            let raw_html = match llm.complete(SYSTEM_PROMPT_TRANSLATE, &prompt, false).await {
                Ok(h) => h,
                Err(e) => {
                    let _ = tx.send(PipelineEvent::UnitUpdate {
                        index: unit.index,
                        status: UnitStatus::Error,
                        detail: e.chars().take(80).collect(),
                    });
                    return Err(e);
                }
            };
            if cancel.load(Ordering::Relaxed) {
                return Err("CANCELADO".to_string());
            }

            let clean_html = strip_markdown_fences(&raw_html);
            if let Some(parent) = unit.out_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&unit.out_path, &clean_html).map_err(|e| {
                format!(
                    "Error escribiendo {}: {e}",
                    unit.out_path.display()
                )
            })?;

            let done = done_counter.fetch_add(1, Ordering::SeqCst) + 1;
            let frac = 0.20 + 0.65 * (done as f32 / total_units.max(1) as f32);
            let _ = tx.send(PipelineEvent::UnitUpdate {
                index: unit.index,
                status: UnitStatus::Done,
                detail: format!("Listo ({:.1} KB)", clean_html.len() as f64 / 1024.0),
            });
            let _ = tx.send(PipelineEvent::Log(format!(
                "✓ Cap. {:02} ({}/{}) completado ({} bytes).",
                unit.cap,
                unit.part_idx,
                unit.total_parts,
                clean_html.len()
            )));
            let _ = tx.send(PipelineEvent::Stage {
                title: format!("Traduciendo ({done}/{total_units})..."),
                progress: frac,
            });
            Ok(())
        }));
    }

    for h in handles {
        let r = h
            .await
            .map_err(|e| format!("Error interno en tarea de traducción: {e}"))?;
        r?;
    }
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Translate,
        status: PhaseStatus::Done,
    });
    check_cancel()?;

    // Stage 4: Stitch chunked chapters + wrap all chapters
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Assemble,
        status: PhaseStatus::Active,
    });
    let _ = tx.send(PipelineEvent::Stage {
        title: "Ensamblando capítulos y validando integridad...".to_string(),
        progress: 0.87,
    });

    if !chunked_chapters.is_empty() {
        let mut args = vec!["--base-dir".to_string(), base_str.clone()];
        for c in &chunked_chapters {
            args.push(c.to_string());
        }
        // unir_partes also runs envolver & validar; ignore non-zero validation here and run full report below
        let _ = run_python(&paths, "unir_partes.py", &args, &tx).await;
    }

    let mut wrap_args = vec![
        "--base-dir".to_string(),
        base_str.clone(),
        "--titulo".to_string(),
        req.book_title.clone(),
        "--tema".to_string(),
        req.default_theme.clone(),
        "all".to_string(),
    ];
    run_python(&paths, "envolver_capitulo.py", &wrap_args, &tx).await?;
    wrap_args.clear();

    // Run validator (log warnings/errors without hard-aborting if user still wants to inspect HTML)
    let mut val_args = vec!["--base-dir".to_string(), base_str.clone()];
    for ch in &chapters {
        val_args.push(ch.chapter.to_string());
    }
    if let Err(e) = run_python(&paths, "validar_html.py", &val_args, &tx).await {
        let _ = tx.send(PipelineEvent::Log(format!(
            "AVISO del validador (se continúa con el empaquetado): {e}"
        )));
    }
    check_cancel()?;

    // Stage 5: Assemble master index.html
    let _ = tx.send(PipelineEvent::Stage {
        title: "Generando índice maestro y buscador offline...".to_string(),
        progress: 0.92,
    });
    let mut idx_args = vec![
        "--base-dir".to_string(),
        base_str.clone(),
        "--titulo".to_string(),
        req.book_title.clone(),
        "--subtitulo".to_string(),
        req.book_subtitle.clone(),
        "--kicker".to_string(),
        req.book_kicker.clone(),
        "--tema".to_string(),
        req.default_theme.clone(),
        "--modo-portada".to_string(),
        req.cover_mode.as_cli_arg().to_string(),
    ];
    if req.show_ecg_line {
        idx_args.push("--ecg".to_string());
    } else {
        idx_args.push("--sin-ecg".to_string());
    }
    run_python(&paths, "ensamblar_indice.py", &idx_args, &tx).await?;
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Assemble,
        status: PhaseStatus::Done,
    });
    check_cancel()?;

    // Stage 6: Package standalone single-file HTML
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Package,
        status: PhaseStatus::Active,
    });
    let _ = tx.send(PipelineEvent::Stage {
        title: "Empaquetando HTML único autocontenido...".to_string(),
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
    run_python(&paths, "empaquetar_unico.py", &pkg_args, &tx).await?;
    let _ = tx.send(PipelineEvent::PhaseUpdate {
        phase: PhaseId::Package,
        status: PhaseStatus::Done,
    });

    let bytes = std::fs::metadata(&temp_html_path)
        .map(|m| m.len())
        .unwrap_or(0);
    let size_mb = bytes as f64 / (1024.0 * 1024.0);
    let suggested_filename = sanitize_filename(&req.book_title);

    let _ = tx.send(PipelineEvent::Stage {
        title: "¡HTML generado! Elige dónde guardarlo.".to_string(),
        progress: 1.0,
    });

    Ok(PipelineResult {
        temp_html_path,
        suggested_filename,
        size_mb,
        chapters_done: chapters.len(),
        work_dir,
    })
}
