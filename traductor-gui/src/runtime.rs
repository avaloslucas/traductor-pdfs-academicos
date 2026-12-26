use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct RuntimePaths {
    pub python_bin: PathBuf,
    pub scripts_dir: PathBuf,
    pub plantilla_dir: PathBuf,
    pub cache_root: PathBuf,
}

impl RuntimePaths {
    pub fn discover() -> Result<Self, String> {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()));

        // 1. Discover _motor (scripts + plantilla)
        let motor_candidates: Vec<PathBuf> = [
            std::env::var_os("TRADUCTOR_MOTOR_DIR").map(PathBuf::from),
            exe_dir
                .as_ref()
                .map(|d| d.join("../share/traductor-pdf-a-html")),
            exe_dir
                .as_ref()
                .map(|d| d.join("../share/traductor-medico")),
            std::env::current_dir().ok().map(|d| d.join("_motor")),
            std::env::current_dir()
                .ok()
                .and_then(|d| d.parent().map(|p| p.join("_motor"))),
            exe_dir.as_ref().map(|d| d.join("../../_motor")),
            exe_dir.as_ref().map(|d| d.join("../../../_motor")),
        ]
        .into_iter()
        .flatten()
        .collect();

        let motor_dir = motor_candidates
            .into_iter()
            .find(|d| d.join("scripts/extraer_libro.py").exists() && d.join("plantilla/academico.css").exists())
            .ok_or_else(|| {
                "No se encontró el directorio del motor (_motor/scripts y _motor/plantilla). \
                 Asegúrate de ejecutar la AppImage completa o definir TRADUCTOR_MOTOR_DIR."
                    .to_string()
            })?;

        // 2. Discover Python with PyMuPDF + Pillow + numpy
        let python_candidates: Vec<PathBuf> = [
            std::env::var_os("TRADUCTOR_PYTHON").map(PathBuf::from),
            exe_dir.as_ref().map(|d| d.join("../python/bin/python3")),
            exe_dir.as_ref().map(|d| d.join("../python/bin/python")),
            Some(PathBuf::from(
                "/var/home/lucas/.local/share/uv/tools/pdf2zh/bin/python",
            )),
            Some(PathBuf::from(
                "/home/lucas/.local/share/uv/tools/pdf2zh/bin/python",
            )),
            std::env::current_dir()
                .ok()
                .map(|d| d.join(".venv/bin/python3")),
            std::env::current_dir()
                .ok()
                .and_then(|d| d.parent().map(|p| p.join(".venv/bin/python3"))),
            Some(PathBuf::from("python3")),
        ]
        .into_iter()
        .flatten()
        .collect();

        let python_bin = python_candidates
            .into_iter()
            .find(|p| p == Path::new("python3") || p.exists())
            .unwrap_or_else(|| PathBuf::from("python3"));

        let cache_root = directories::ProjectDirs::from("org", "TraductorPDFaHTML", "TraductorPDFaHTML")
            .map(|d| d.cache_dir().to_path_buf())
            .unwrap_or_else(|| std::env::temp_dir().join("traductor-pdf-a-html-cache"));

        Ok(Self {
            python_bin,
            scripts_dir: motor_dir.join("scripts"),
            plantilla_dir: motor_dir.join("plantilla"),
            cache_root,
        })
    }

    pub fn work_dir_for_pdf(&self, pdf_path: &Path) -> PathBuf {
        let stem = pdf_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("libro");
        let slug: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let short_slug: String = slug.chars().take(42).collect();

        let mut hasher = DefaultHasher::new();
        pdf_path.to_string_lossy().hash(&mut hasher);
        if let Ok(meta) = std::fs::metadata(pdf_path) {
            meta.len().hash(&mut hasher);
        }
        let h = hasher.finish();
        self.cache_root
            .join("trabajos")
            .join(format!("{}-{:08x}", if short_slug.is_empty() { "libro" } else { &short_slug }, (h & 0xffff_ffff) as u32))
    }
}

/// Parses chapter selection expressions like "1-3, 5, 8-10" into sorted chapter numbers.
/// Empty string returns `Ok(Vec::new())` meaning "all chapters".
pub fn parse_chapter_range(input: &str) -> Result<Vec<u32>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((a, b)) = p.split_once('-') {
            let start: u32 = a
                .trim()
                .parse()
                .map_err(|_| format!("Número de capítulo inválido: '{}'", a.trim()))?;
            let end: u32 = b
                .trim()
                .parse()
                .map_err(|_| format!("Número de capítulo inválido: '{}'", b.trim()))?;
            if start == 0 || end < start {
                return Err(format!("Rango de capítulos inválido: '{p}'"));
            }
            for n in start..=end {
                out.push(n);
            }
        } else {
            let n: u32 = p
                .parse()
                .map_err(|_| format!("Número de capítulo inválido: '{p}'"))?;
            if n == 0 {
                return Err("Los capítulos comienzan en 1".to_string());
            }
            out.push(n);
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

pub fn sanitize_filename(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "libro_traducido.html".to_string()
    } else if trimmed.to_lowercase().ends_with(".html") {
        trimmed.to_string()
    } else {
        format!("{trimmed}.html")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_chapter_range() {
        assert_eq!(parse_chapter_range("").unwrap(), Vec::<u32>::new());
        assert_eq!(parse_chapter_range("1-3, 5, 2").unwrap(), vec![1, 2, 3, 5]);
        assert!(parse_chapter_range("5-2").is_err());
        assert!(parse_chapter_range("abc").is_err());
    }

    #[test]
    fn test_sanitize_filename() {
        assert_eq!(
            sanitize_filename("Cardiología: Guía / 2025"),
            "Cardiología- Guía - 2025.html"
        );
        assert_eq!(sanitize_filename(""), "libro_traducido.html");
    }
}
