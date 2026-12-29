use crate::config::{ImageCompression, ProcessingMode, ProviderKind, UiLanguage};
use crate::pipeline::PhaseId;

pub fn app_title(lang: UiLanguage) -> &'static str {
    match lang {
        UiLanguage::Es => "Traductor PDF a HTML",
        UiLanguage::En => "PDF to HTML Translator",
    }
}

pub fn default_kicker(lang: UiLanguage, mode: ProcessingMode) -> &'static str {
    match (lang, mode) {
        (UiLanguage::Es, ProcessingMode::TranslateEs) => "Edición Académica en Español",
        (UiLanguage::En, ProcessingMode::TranslateEs) => "Spanish Academic Edition",
        (UiLanguage::Es, ProcessingMode::DirectHtmlNoAi) => "Edición HTML",
        (UiLanguage::En, ProcessingMode::DirectHtmlNoAi) => "HTML Edition",
        (UiLanguage::Es, ProcessingMode::FormatWithAiOriginal) => "Edición Académica",
        (UiLanguage::En, ProcessingMode::FormatWithAiOriginal) => "Academic Edition",
    }
}

pub fn is_default_kicker(val: &str) -> bool {
    let t = val.trim();
    t.is_empty()
        || matches!(
            t,
            "Edición Académica en Español"
                | "Spanish Academic Edition"
                | "Edición HTML"
                | "HTML Edition"
                | "Edición Académica"
                | "Academic Edition"
        )
}

pub fn theme_name(lang: UiLanguage, id: &str) -> &'static str {
    match (lang, id) {
        (UiLanguage::Es, "light") => "Libro Clásico",
        (UiLanguage::En, "light") => "Classic Book",
        (UiLanguage::Es, "sepia") => "Edición Bolsillo",
        (UiLanguage::En, "sepia") => "Paperback Sepia",
        (UiLanguage::Es, "ivory") => "Revista Literaria",
        (UiLanguage::En, "ivory") => "Literary Review",
        (_, "nyt") => "New York Times",
        (UiLanguage::Es, "esc") => "Oxford / Académico",
        (UiLanguage::En, "esc") => "Oxford Academic",
        (_, "aha") => "The Economist",
        (UiLanguage::Es, "hrs") => "Nature / Ciencia",
        (UiLanguage::En, "hrs") => "Nature Science",
        (UiLanguage::Es, "sage") => "Biblioteca Verde",
        (UiLanguage::En, "sage") => "Botanical Library",
        (UiLanguage::Es, "contrast") => "Tinta Negra (AAA)",
        (UiLanguage::En, "contrast") => "High Contrast Ink",
        (UiLanguage::Es, "dark") => "Lectura Nocturna",
        (UiLanguage::En, "dark") => "Night Reading",
        (UiLanguage::Es, "nord") => "Nórdico / Pizarra",
        (UiLanguage::En, "nord") => "Nordic Slate",
        (UiLanguage::Es, "oled") => "Noche OLED",
        (UiLanguage::En, "oled") => "OLED Black",
        (UiLanguage::Es, _) => "Libro Clásico",
        (UiLanguage::En, _) => "Classic Book",
    }
}

pub fn theme_desc(lang: UiLanguage, id: &str) -> &'static str {
    match (lang, id) {
        (UiLanguage::Es, "light") => "Papel satinado limpio y azul marino editorial clásico",
        (UiLanguage::En, "light") => "Clean book paper with classic navy editorial accent",
        (UiLanguage::Es, "sepia") => "Papel ahuesado cálido para lectura prolongada sin fatiga",
        (UiLanguage::En, "sepia") => "Warm paperback cream tone for extended reading",
        (UiLanguage::Es, "ivory") => "Marfil y borgoña clásico (estilo ensayos y revistas literarias)",
        (UiLanguage::En, "ivory") => "Classic ivory and burgundy (literary journals & essays)",
        (UiLanguage::Es, "nyt") => "Prensa editorial clásica con tinta negra, filetes y azul NYT",
        (UiLanguage::En, "nyt") => "Classic newspaper typography with crisp black rules and NYT blue",
        (UiLanguage::Es, "esc") => "Azul Oxford profundo y celeste sobrio (editoriales universitarias)",
        (UiLanguage::En, "esc") => "Deep Oxford navy and crisp sky blue (university press style)",
        (UiLanguage::Es, "aha") => "Blanco nítido, filete rojo carmesí y barra carbón de revista",
        (UiLanguage::En, "aha") => "Crisp white paper with crimson masthead rule and charcoal sidebar",
        (UiLanguage::Es, "hrs") => "Azul petróleo y turquesa (monografías y revistas científicas)",
        (UiLanguage::En, "hrs") => "Deep petrol blue and cyan (scientific journals & monographs)",
        (UiLanguage::Es, "sage") => "Verde salvia y esmeralda relajante (enciclopedias y cuadernos)",
        (UiLanguage::En, "sage") => "Calming sage green and emerald (field guides & reference books)",
        (UiLanguage::Es, "contrast") => "Blanco y negro puro de máxima legibilidad WCAG AAA",
        (UiLanguage::En, "contrast") => "Pure black-on-white maximum WCAG AAA legibility",
        (UiLanguage::Es, "dark") => "Azul medianoche equilibrado para lectura con poca luz",
        (UiLanguage::En, "dark") => "Balanced midnight blue for comfortable night reading",
        (UiLanguage::Es, "nord") => "Paleta pizarra ártica suave (ideal para libros técnicos y código)",
        (UiLanguage::En, "nord") => "Soft low-glare Arctic slate palette (great for technical books)",
        (UiLanguage::Es, "oled") => "Negro puro de máximo descanso visual en pantallas OLED",
        (UiLanguage::En, "oled") => "True black for maximum visual comfort on OLED displays",
        _ => "",
    }
}

pub fn provider_short(lang: UiLanguage, pk: ProviderKind) -> &'static str {
    match (lang, pk) {
        (UiLanguage::Es, ProviderKind::Auto) => "Automático",
        (UiLanguage::En, ProviderKind::Auto) => "Automatic",
        (_, ProviderKind::AntigravityCli) => "Antigravity (agy)",
        (_, ProviderKind::GeminiCli) => "Gemini CLI",
        (_, ProviderKind::ClaudeCli) => "Claude Code",
        (_, ProviderKind::CodexCli) => "Codex CLI",
        (_, ProviderKind::LmStudio) => "LM Studio",
        (_, ProviderKind::Ollama) => "Ollama",
        (_, ProviderKind::Gemini) => "Gemini API",
        (_, ProviderKind::OpenAiCompatible) => "OpenAI-compatible",
    }
}

pub fn provider_long(lang: UiLanguage, pk: ProviderKind) -> &'static str {
    match (lang, pk) {
        (UiLanguage::Es, ProviderKind::Auto) => "Automático (usa la IA ya instalada en tu PC)",
        (UiLanguage::En, ProviderKind::Auto) => "Automatic (uses AI already installed on your PC)",
        (UiLanguage::Es, ProviderKind::AntigravityCli) => "Antigravity CLI (agy — sesión actual, sin API Key)",
        (UiLanguage::En, ProviderKind::AntigravityCli) => "Antigravity CLI (agy — current session, no API Key)",
        (UiLanguage::Es, ProviderKind::GeminiCli) => "Gemini CLI (cuenta Google — sin API Key)",
        (UiLanguage::En, ProviderKind::GeminiCli) => "Gemini CLI (Google account — no API Key)",
        (UiLanguage::Es, ProviderKind::ClaudeCli) => "Claude Code CLI (sesión Claude — sin API Key)",
        (UiLanguage::En, ProviderKind::ClaudeCli) => "Claude Code CLI (Claude session — no API Key)",
        (UiLanguage::Es, ProviderKind::CodexCli) => "Codex CLI (sesión ChatGPT/OpenAI — sin API Key)",
        (UiLanguage::En, ProviderKind::CodexCli) => "Codex CLI (ChatGPT/OpenAI session — no API Key)",
        (UiLanguage::Es, ProviderKind::LmStudio) => "LM Studio local (sin API Key)",
        (UiLanguage::En, ProviderKind::LmStudio) => "Local LM Studio (no API Key)",
        (UiLanguage::Es, ProviderKind::Ollama) => "Ollama local (100 % offline)",
        (UiLanguage::En, ProviderKind::Ollama) => "Local Ollama (100% offline)",
        (UiLanguage::Es, ProviderKind::Gemini) => "Gemini API (Google AI Studio — API Key)",
        (UiLanguage::En, ProviderKind::Gemini) => "Gemini API (Google AI Studio — API Key)",
        (UiLanguage::Es, ProviderKind::OpenAiCompatible) => "OpenAI-compatible (OpenAI / OpenRouter / DeepSeek)",
        (UiLanguage::En, ProviderKind::OpenAiCompatible) => "OpenAI-compatible (OpenAI / OpenRouter / DeepSeek)",
    }
}

pub fn compression_label(lang: UiLanguage, c: ImageCompression) -> &'static str {
    match (lang, c) {
        (UiLanguage::Es, ImageCompression::WebpHybrid90) => "WebP híbrido 90",
        (UiLanguage::En, ImageCompression::WebpHybrid90) => "Hybrid WebP 90",
        (UiLanguage::Es, ImageCompression::WebpLossless) => "WebP sin pérdida",
        (UiLanguage::En, ImageCompression::WebpLossless) => "Lossless WebP",
        (UiLanguage::Es, ImageCompression::PngOriginal) => "PNG original",
        (UiLanguage::En, ImageCompression::PngOriginal) => "Original PNG",
    }
}

pub fn compression_short(lang: UiLanguage, c: ImageCompression) -> &'static str {
    match (lang, c) {
        (_, ImageCompression::WebpHybrid90) => "WebP 90",
        (UiLanguage::Es, ImageCompression::WebpLossless) => "WebP lossless",
        (UiLanguage::En, ImageCompression::WebpLossless) => "WebP lossless",
        (_, ImageCompression::PngOriginal) => "PNG",
    }
}

pub fn phase_label(lang: UiLanguage, phase: PhaseId, mode: ProcessingMode) -> &'static str {
    match (lang, phase) {
        (UiLanguage::Es, PhaseId::Extract) => "Extracción",
        (UiLanguage::En, PhaseId::Extract) => "Extraction",
        (UiLanguage::Es, PhaseId::Split) => "Fragmentos",
        (UiLanguage::En, PhaseId::Split) => "Chunking",
        (UiLanguage::Es, PhaseId::Guidelines) => "Guías",
        (UiLanguage::En, PhaseId::Guidelines) => "Guidelines",
        (UiLanguage::Es, PhaseId::Translate) => match mode {
            ProcessingMode::TranslateEs => "Traducción",
            ProcessingMode::DirectHtmlNoAi => "Conversión HTML",
            ProcessingMode::FormatWithAiOriginal => "Maquetación IA",
        },
        (UiLanguage::En, PhaseId::Translate) => match mode {
            ProcessingMode::TranslateEs => "Translation",
            ProcessingMode::DirectHtmlNoAi => "HTML Conversion",
            ProcessingMode::FormatWithAiOriginal => "AI Formatting",
        },
        (UiLanguage::Es, PhaseId::Assemble) => "Validación",
        (UiLanguage::En, PhaseId::Assemble) => "Validation",
        (UiLanguage::Es, PhaseId::Package) => "Empaquetado",
        (UiLanguage::En, PhaseId::Package) => "Packaging",
    }
}

pub fn mode_cta(lang: UiLanguage, mode: ProcessingMode) -> &'static str {
    match (lang, mode) {
        (UiLanguage::Es, ProcessingMode::TranslateEs) => "Traducir a HTML",
        (UiLanguage::En, ProcessingMode::TranslateEs) => "Translate to HTML",
        (UiLanguage::Es, ProcessingMode::DirectHtmlNoAi) => "Convertir a HTML",
        (UiLanguage::En, ProcessingMode::DirectHtmlNoAi) => "Convert to HTML",
        (UiLanguage::Es, ProcessingMode::FormatWithAiOriginal) => "Maquetar a HTML",
        (UiLanguage::En, ProcessingMode::FormatWithAiOriginal) => "Format to HTML",
    }
}

/// Small shorthand helper for inline bilingual literals.
#[inline]
pub fn t<'a>(lang: UiLanguage, es: &'a str, en: &'a str) -> &'a str {
    match lang {
        UiLanguage::Es => es,
        UiLanguage::En => en,
    }
}
