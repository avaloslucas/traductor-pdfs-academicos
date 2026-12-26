use crate::config::ProviderKind;
use reqwest::Client;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct DetectedBackend {
    pub kind: ProviderKind,
    pub label: String,
    pub detail: String,
    pub binary_path: Option<PathBuf>,
    pub base_url: Option<String>,
    pub model: Option<String>,
    pub env_key_var: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DetectionReport {
    pub backends: Vec<DetectedBackend>,
}

impl DetectionReport {
    pub fn best(&self) -> Option<&DetectedBackend> {
        self.backends.first()
    }

    pub fn find_kind(&self, kind: ProviderKind) -> Option<&DetectedBackend> {
        self.backends.iter().find(|b| b.kind == kind)
    }
}

/// Searches PATH plus common user install locations (~/.local/bin, ~/.npm-global/bin, etc.)
/// because desktop-launched AppImages often inherit a minimal PATH.
pub fn find_binary(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_os) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_os));
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [
            ".local/bin",
            ".npm-global/bin",
            ".cargo/bin",
            ".volta/bin",
            ".asdf/shims",
            ".bun/bin",
            "bin",
        ] {
            let candidate = home.join(rel);
            if !dirs.contains(&candidate) {
                dirs.push(candidate);
            }
        }
        // Check nvm active/latest node bin sorted numerically (v22 > v9)
        let nvm_dir = home.join(".nvm/versions/node");
        if let Ok(entries) = std::fs::read_dir(nvm_dir) {
            let mut versions: Vec<((u32, u32, u32), PathBuf)> = entries
                .flatten()
                .filter_map(|e| {
                    let bin = e.path().join("bin");
                    if !bin.is_dir() {
                        return None;
                    }
                    let name = e.file_name().to_string_lossy().to_string();
                    let parts: Vec<u32> = name
                        .trim_start_matches('v')
                        .split('.')
                        .filter_map(|s| s.parse::<u32>().ok())
                        .collect();
                    let key = (
                        parts.first().copied().unwrap_or(0),
                        parts.get(1).copied().unwrap_or(0),
                        parts.get(2).copied().unwrap_or(0),
                    );
                    Some((key, bin))
                })
                .collect();
            versions.sort_by(|a, b| b.0.cmp(&a.0));
            for (_, v) in versions {
                if !dirs.contains(&v) {
                    dirs.push(v);
                }
            }
        }
    }
    for sys in ["/usr/local/bin", "/usr/bin", "/bin", "/opt/homebrew/bin"] {
        let p = PathBuf::from(sys);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }

    for dir in dirs {
        let full = dir.join(name);
        if is_executable(&full) {
            return Some(full);
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn pick_best_local_model(models: &[String]) -> Option<String> {
    if models.is_empty() {
        return None;
    }
    let preferred = ["qwen", "gemma", "llama", "deepseek", "mistral", "phi"];
    for kw in preferred {
        if let Some(m) = models.iter().find(|m| m.to_lowercase().contains(kw)) {
            return Some(m.clone());
        }
    }
    models.first().cloned()
}

async fn probe_ollama(base_url: &str) -> Option<DetectedBackend> {
    let http = Client::builder()
        .timeout(Duration::from_millis(900))
        .connect_timeout(Duration::from_millis(600))
        .build()
        .ok()?;
    let url = format!("{}/api/tags", base_url.trim_end_matches('/'));
    let resp = http.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().await.ok()?;
    let models: Vec<String> = val["models"]
        .as_array()?
        .iter()
        .filter_map(|m| m["name"].as_str().map(|s| s.to_string()))
        .collect();
    let best = pick_best_local_model(&models)?;
    Some(DetectedBackend {
        kind: ProviderKind::Ollama,
        label: format!("Ollama local ({best})"),
        detail: format!("{} modelo(s) en {base_url} · 100 % offline", models.len()),
        binary_path: None,
        base_url: Some(base_url.to_string()),
        model: Some(best),
        env_key_var: None,
    })
}

async fn probe_lmstudio(base_url: &str) -> Option<DetectedBackend> {
    let http = Client::builder()
        .timeout(Duration::from_millis(900))
        .connect_timeout(Duration::from_millis(600))
        .build()
        .ok()?;
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let resp = http.get(&url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().await.ok()?;
    let models: Vec<String> = val["data"]
        .as_array()?
        .iter()
        .filter_map(|m| m["id"].as_str().map(|s| s.to_string()))
        .collect();
    let best = pick_best_local_model(&models)?;
    Some(DetectedBackend {
        kind: ProviderKind::LmStudio,
        label: format!("LM Studio ({best})"),
        detail: format!("Servidor local activo en {base_url} · sin API Key"),
        binary_path: None,
        base_url: Some(base_url.to_string()),
        model: Some(best),
        env_key_var: None,
    })
}

pub async fn detect_installed_ai(ollama_url: &str, lmstudio_url: &str) -> DetectionReport {
    let mut backends = Vec::new();

    // 1. Installed AI CLIs (use the user's existing login — zero API key needed)
    let cli_specs = [
        (
            "agy",
            ProviderKind::AntigravityCli,
            "Antigravity (agy)",
            "Usa tu sesión actual de Antigravity · sin API Key",
        ),
        (
            "gemini",
            ProviderKind::GeminiCli,
            "Gemini CLI (Google)",
            "Usa tu cuenta de Google en Gemini CLI · sin API Key",
        ),
        (
            "claude",
            ProviderKind::ClaudeCli,
            "Claude Code (claude)",
            "Usa tu sesión de Claude ya iniciada · sin API Key",
        ),
        (
            "codex",
            ProviderKind::CodexCli,
            "Codex CLI (OpenAI)",
            "Usa tu sesión de ChatGPT/OpenAI · sin API Key",
        ),
    ];

    for (bin, kind, label, detail) in cli_specs {
        if let Some(path) = find_binary(bin) {
            backends.push(DetectedBackend {
                kind,
                label: label.to_string(),
                detail: format!("{detail} ({})", path.display()),
                binary_path: Some(path),
                base_url: None,
                model: None,
                env_key_var: None,
            });
        }
    }

    // 2. Local AI servers (probed in parallel with short timeout)
    let (ollama_res, lmstudio_res) =
        tokio::join!(probe_ollama(ollama_url), probe_lmstudio(lmstudio_url));
    if let Some(ol) = ollama_res {
        backends.push(ol);
    }
    if let Some(lm) = lmstudio_res {
        backends.push(lm);
    }

    // 3. Environment API keys already configured in the user's shell
    for var in ["GEMINI_API_KEY", "GOOGLE_API_KEY"] {
        if std::env::var(var).map(|v| !v.trim().is_empty()).unwrap_or(false) {
            backends.push(DetectedBackend {
                kind: ProviderKind::Gemini,
                label: format!("Gemini API (variable ${var})"),
                detail: "Clave detectada automáticamente en el entorno".to_string(),
                binary_path: None,
                base_url: None,
                model: Some("gemini-2.5-flash".to_string()),
                env_key_var: Some(var.to_string()),
            });
            break;
        }
    }

    let env_openai = [
        ("OPENAI_API_KEY", "https://api.openai.com/v1", "gpt-4o-mini", "OpenAI API"),
        ("OPENROUTER_API_KEY", "https://openrouter.ai/api/v1", "google/gemini-2.5-flash", "OpenRouter API"),
        ("DEEPSEEK_API_KEY", "https://api.deepseek.com/v1", "deepseek-chat", "DeepSeek API"),
    ];
    for (var, url, model, name) in env_openai {
        if std::env::var(var).map(|v| !v.trim().is_empty()).unwrap_or(false) {
            backends.push(DetectedBackend {
                kind: ProviderKind::OpenAiCompatible,
                label: format!("{name} (variable ${var})"),
                detail: "Clave detectada automáticamente en el entorno".to_string(),
                binary_path: None,
                base_url: Some(url.to_string()),
                model: Some(model.to_string()),
                env_key_var: Some(var.to_string()),
            });
        }
    }

    DetectionReport { backends }
}

/// Fast synchronous CLI + env check for `--check-env` diagnostics.
pub fn quick_detect_summary() -> Vec<String> {
    let mut found = Vec::new();
    for (bin, name) in [
        ("agy", "Antigravity(agy)"),
        ("gemini", "GeminiCLI(gemini)"),
        ("claude", "ClaudeCLI(claude)"),
        ("codex", "CodexCLI(codex)"),
        ("ollama", "Ollama(bin)"),
    ] {
        if let Some(p) = find_binary(bin) {
            found.push(format!("{name}:{}", p.display()));
        }
    }
    for var in ["GEMINI_API_KEY", "GOOGLE_API_KEY", "OPENAI_API_KEY", "OPENROUTER_API_KEY", "DEEPSEEK_API_KEY"] {
        if std::env::var(var).map(|v| !v.trim().is_empty()).unwrap_or(false) {
            found.push(format!("env:${var}"));
        }
    }
    found
}
