use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub struct ThemeSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub desc: &'static str,
    pub page_bg: [u8; 3],
    pub surface_bg: [u8; 3],
    pub sidebar_bg: [u8; 3],
    pub accent: [u8; 3],
    pub text: [u8; 3],
}

pub const THEMES: &[ThemeSpec] = &[
    ThemeSpec {
        id: "light",
        name: "Claro clínico",
        desc: "Fondo limpio y acento azul hospitalario",
        page_bg: [242, 245, 248],
        surface_bg: [255, 255, 255],
        sidebar_bg: [12, 31, 51],
        accent: [13, 50, 84],
        text: [24, 34, 47],
    },
    ThemeSpec {
        id: "sepia",
        name: "Sepia estudio",
        desc: "Papel cálido para lectura prolongada",
        page_bg: [237, 230, 216],
        surface_bg: [249, 245, 236],
        sidebar_bg: [31, 27, 22],
        accent: [110, 78, 42],
        text: [42, 35, 28],
    },
    ThemeSpec {
        id: "ivory",
        name: "Marfil editorial",
        desc: "Estilo Lancet / NEJM con acento borgoña",
        page_bg: [242, 237, 228],
        surface_bg: [250, 248, 243],
        sidebar_bg: [34, 28, 27],
        accent: [109, 27, 45],
        text: [35, 31, 30],
    },
    ThemeSpec {
        id: "nyt",
        name: "New York Times",
        desc: "Prensa editorial clásica con tinta negra y azul NYT",
        page_bg: [245, 245, 243],
        surface_bg: [255, 255, 255],
        sidebar_bg: [18, 18, 18],
        accent: [50, 104, 145],
        text: [18, 18, 18],
    },
    ThemeSpec {
        id: "esc",
        name: "Estilo ESC",
        desc: "European Society of Cardiology — azul marino y celeste",
        page_bg: [237, 242, 248],
        surface_bg: [255, 255, 255],
        sidebar_bg: [0, 33, 71],
        accent: [0, 119, 200],
        text: [19, 34, 56],
    },
    ThemeSpec {
        id: "aha",
        name: "Estilo AHA",
        desc: "American Heart Association — rojo cardiovascular",
        page_bg: [247, 243, 244],
        surface_bg: [255, 255, 255],
        sidebar_bg: [28, 18, 21],
        accent: [193, 14, 33],
        text: [31, 23, 25],
    },
    ThemeSpec {
        id: "hrs",
        name: "Estilo HRS",
        desc: "Heart Rhythm Society — azul petróleo y turquesa",
        page_bg: [237, 244, 246],
        surface_bg: [255, 255, 255],
        sidebar_bg: [7, 30, 48],
        accent: [0, 131, 143],
        text: [19, 37, 51],
    },
    ThemeSpec {
        id: "sage",
        name: "Quirófano verde",
        desc: "Verde salvia relajante con acento esmeralda",
        page_bg: [235, 242, 238],
        surface_bg: [248, 251, 249],
        sidebar_bg: [14, 38, 32],
        accent: [17, 77, 63],
        text: [24, 41, 36],
    },
    ThemeSpec {
        id: "contrast",
        name: "Alto contraste",
        desc: "Máxima legibilidad WCAG AAA",
        page_bg: [240, 240, 240],
        surface_bg: [255, 255, 255],
        sidebar_bg: [0, 0, 0],
        accent: [0, 43, 115],
        text: [0, 0, 0],
    },
    ThemeSpec {
        id: "dark",
        name: "Oscuro guardia",
        desc: "Azul nocturno equilibrado para guardia",
        page_bg: [10, 17, 26],
        surface_bg: [17, 27, 39],
        sidebar_bg: [8, 14, 22],
        accent: [91, 164, 223],
        text: [220, 229, 238],
    },
    ThemeSpec {
        id: "nord",
        name: "Nord azul",
        desc: "Paleta ártica suave de bajo deslumbramiento",
        page_bg: [36, 41, 51],
        surface_bg: [46, 52, 64],
        sidebar_bg: [31, 36, 45],
        accent: [136, 192, 208],
        text: [229, 233, 240],
    },
    ThemeSpec {
        id: "oled",
        name: "Noche OLED",
        desc: "Negro puro para pantallas OLED",
        page_bg: [0, 0, 0],
        surface_bg: [9, 11, 14],
        sidebar_bg: [3, 4, 6],
        accent: [121, 192, 255],
        text: [230, 237, 243],
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UiLanguage {
    #[default]
    Es,
    En,
}

impl UiLanguage {
    pub fn code(self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ProcessingMode {
    #[default]
    TranslateEs,
    DirectHtmlNoAi,
    FormatWithAiOriginal,
}

impl ProcessingMode {
    pub fn uses_ai(self) -> bool {
        !matches!(self, Self::DirectHtmlNoAi)
    }

    pub fn cache_tag(self) -> &'static str {
        match self {
            Self::TranslateEs => "es",
            Self::DirectHtmlNoAi => "direct",
            Self::FormatWithAiOriginal => "fmt",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoverMode {
    PdfImage,
    EditorialOnly,
    None,
}

impl CoverMode {
    pub fn as_cli_arg(self) -> &'static str {
        match self {
            Self::PdfImage => "imagen",
            Self::EditorialOnly => "editorial",
            Self::None => "ninguna",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageCompression {
    WebpHybrid90,
    WebpLossless,
    PngOriginal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderKind {
    Auto,
    AntigravityCli,
    GeminiCli,
    ClaudeCli,
    CodexCli,
    LmStudio,
    Ollama,
    Gemini,
    OpenAiCompatible,
}

impl ProviderKind {
    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automático (usa la IA ya instalada en tu PC)",
            Self::AntigravityCli => "Antigravity CLI (agy — sesión actual, sin API Key)",
            Self::GeminiCli => "Gemini CLI (cuenta Google — sin API Key)",
            Self::ClaudeCli => "Claude Code CLI (sesión Claude — sin API Key)",
            Self::CodexCli => "Codex CLI (sesión ChatGPT/OpenAI — sin API Key)",
            Self::LmStudio => "LM Studio local (sin API Key)",
            Self::Ollama => "Ollama local (100 % offline)",
            Self::Gemini => "Gemini API (Google AI Studio — API Key)",
            Self::OpenAiCompatible => "OpenAI-compatible (OpenAI / OpenRouter / DeepSeek)",
        }
    }

    #[allow(dead_code)]
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Auto => "Automático",
            Self::AntigravityCli => "Antigravity (agy)",
            Self::GeminiCli => "Gemini CLI",
            Self::ClaudeCli => "Claude Code",
            Self::CodexCli => "Codex CLI",
            Self::LmStudio => "LM Studio",
            Self::Ollama => "Ollama",
            Self::Gemini => "Gemini API",
            Self::OpenAiCompatible => "OpenAI-compatible",
        }
    }

    pub fn is_cli(self) -> bool {
        matches!(
            self,
            Self::AntigravityCli | Self::GeminiCli | Self::ClaudeCli | Self::CodexCli
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub ui_language: UiLanguage,
    pub processing_mode: ProcessingMode,
    pub provider: ProviderKind,
    pub cli_model: String,
    pub gemini_api_key: String,
    pub gemini_model: String,
    pub gemini_use_search_grounding: bool,
    pub openai_base_url: String,
    pub openai_api_key: String,
    pub openai_model: String,
    pub ollama_base_url: String,
    pub ollama_model: String,
    pub lmstudio_base_url: String,
    pub lmstudio_model: String,
    pub remember_api_keys: bool,
    pub default_theme: String,
    pub cover_mode: CoverMode,
    pub show_ecg_line: bool,
    pub include_guidelines: bool,
    pub dpi: u32,
    pub compression: ImageCompression,
    pub concurrency: usize,
    pub resume_existing: bool,
    pub ui_zoom: f32,
    pub github_repo: String,
    pub last_save_dir: Option<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            ui_language: UiLanguage::Es,
            processing_mode: ProcessingMode::TranslateEs,
            provider: ProviderKind::Auto,
            cli_model: String::new(),
            gemini_api_key: String::new(),
            gemini_model: "gemini-2.5-flash".to_string(),
            gemini_use_search_grounding: true,
            openai_base_url: "https://api.openai.com/v1".to_string(),
            openai_api_key: String::new(),
            openai_model: "gpt-4o-mini".to_string(),
            ollama_base_url: "http://localhost:11434".to_string(),
            ollama_model: "qwen2.5:14b".to_string(),
            lmstudio_base_url: "http://localhost:1234/v1".to_string(),
            lmstudio_model: String::new(),
            remember_api_keys: true,
            default_theme: "light".to_string(),
            cover_mode: CoverMode::PdfImage,
            show_ecg_line: true,
            include_guidelines: true,
            dpi: 220,
            compression: ImageCompression::WebpHybrid90,
            concurrency: 3,
            resume_existing: true,
            ui_zoom: 1.0,
            github_repo: std::env::var("TRADUCTOR_GITHUB_REPO")
                .unwrap_or_else(|_| "avaloslucas/traductor-pdfs-academicos".to_string()),
            last_save_dir: None,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        directories::ProjectDirs::from("org", "TraductorPDFaHTML", "TraductorPDFaHTML")
            .map(|d| d.config_dir().join("config.json"))
    }

    fn legacy_config_path() -> Option<PathBuf> {
        directories::ProjectDirs::from("org", "BibliotecaMedica", "TraductorMedico")
            .map(|d| d.config_dir().join("config.json"))
    }

    pub fn load() -> Self {
        if let Some(path) = Self::config_path() {
            if let Ok(txt) = std::fs::read_to_string(&path) {
                if let Ok(mut cfg) = serde_json::from_str::<Self>(&txt) {
                    if cfg.github_repo.trim().eq_ignore_ascii_case("avaloslucas/traductor-pdf-a-html") {
                        cfg.github_repo = "avaloslucas/traductor-pdfs-academicos".to_string();
                        cfg.save();
                    }
                    return cfg;
                }
            }
        }
        // Migrate settings seamlessly from v1.0.0 if present
        if let Some(legacy) = Self::legacy_config_path() {
            if let Ok(txt) = std::fs::read_to_string(&legacy) {
                if let Ok(mut cfg) = serde_json::from_str::<Self>(&txt) {
                    if cfg.provider == ProviderKind::Gemini && cfg.gemini_api_key.trim().is_empty() {
                        cfg.provider = ProviderKind::Auto;
                    }
                    cfg.save();
                    return cfg;
                }
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut to_save = self.clone();
        if !to_save.remember_api_keys {
            to_save.gemini_api_key.clear();
            to_save.openai_api_key.clear();
        }
        if let Ok(json) = serde_json::to_string_pretty(&to_save) {
            let tmp_path = path.with_extension("json.tmp");
            if std::fs::write(&tmp_path, json).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(0o600));
                }
                let _ = std::fs::rename(&tmp_path, &path);
            }
        }
    }
}
