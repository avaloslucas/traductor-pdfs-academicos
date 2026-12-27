use crate::config::{AppConfig, ProviderKind};
use crate::detect::{find_binary, DetectedBackend};
use reqwest::Client;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::Notify;

#[derive(Clone, Default)]
pub struct CancelSignal {
    flag: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl CancelSignal {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let notified = self.notify.notified();
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }
}

#[derive(Clone)]
pub struct LlmClient {
    http: Client,
    cfg: AppConfig,
    detected: Option<DetectedBackend>,
}

impl LlmClient {
    pub fn new(cfg: AppConfig, detected: Option<DetectedBackend>) -> Result<Self, String> {
        let http = Client::builder()
            .timeout(Duration::from_secs(600))
            .connect_timeout(Duration::from_secs(20))
            .pool_max_idle_per_host(8)
            .tcp_nodelay(true)
            .build()
            .map_err(|e| format!("Error inicializando cliente HTTP: {e}"))?;
        Ok(Self {
            http,
            cfg,
            detected,
        })
    }

    fn effective_kind(&self) -> Result<ProviderKind, String> {
        if self.cfg.provider == ProviderKind::Auto {
            if let Some(d) = &self.detected {
                return Ok(d.kind);
            }
            if !self.resolve_gemini_key().is_empty() {
                return Ok(ProviderKind::Gemini);
            }
            if !self.resolve_openai_key().is_empty() {
                return Ok(ProviderKind::OpenAiCompatible);
            }
            return Err(
                "No se detectó ninguna IA instalada ni clave API configurada. Instala Antigravity, Gemini CLI, Claude CLI, Codex CLI, Ollama o LM Studio, o elige Gemini API / OpenAI."
                    .to_string(),
            );
        }
        Ok(self.cfg.provider)
    }

    pub fn is_active_cli(&self) -> bool {
        self.effective_kind().map(|k| k.is_cli()).unwrap_or(false)
    }

    pub fn active_backend_label(&self) -> String {
        if self.cfg.provider == ProviderKind::Auto {
            if let Some(d) = &self.detected {
                return d.label.clone();
            }
        }
        match self.effective_kind() {
            Ok(k) => k.short_label().to_string(),
            Err(_) => "Sin motor configurado".to_string(),
        }
    }

    fn resolve_gemini_key(&self) -> String {
        if self.cfg.provider == ProviderKind::Auto {
            if let Some(d) = &self.detected {
                if d.kind == ProviderKind::Gemini {
                    if let Some(var) = &d.env_key_var {
                        if let Ok(v) = std::env::var(var) {
                            if !v.trim().is_empty() {
                                return v.trim().to_string();
                            }
                        }
                    }
                }
            }
        }
        if !self.cfg.gemini_api_key.trim().is_empty() {
            return self.cfg.gemini_api_key.trim().to_string();
        }
        for var in ["GEMINI_API_KEY", "GOOGLE_API_KEY"] {
            if let Ok(v) = std::env::var(var) {
                if !v.trim().is_empty() {
                    return v.trim().to_string();
                }
            }
        }
        String::new()
    }

    fn resolve_openai_key(&self) -> String {
        if self.cfg.provider == ProviderKind::Auto {
            if let Some(d) = &self.detected {
                if d.kind == ProviderKind::OpenAiCompatible {
                    if let Some(var) = &d.env_key_var {
                        if let Ok(v) = std::env::var(var) {
                            if !v.trim().is_empty() {
                                return v.trim().to_string();
                            }
                        }
                    }
                }
            }
            return self.cfg.openai_api_key.trim().to_string();
        }
        if !self.cfg.openai_api_key.trim().is_empty() {
            return self.cfg.openai_api_key.trim().to_string();
        }
        // Only fall back to matching provider env var so keys are never sent to the wrong endpoint
        let base_lower = self.cfg.openai_base_url.to_lowercase();
        let var_opt = if base_lower.contains("openrouter.ai") {
            Some("OPENROUTER_API_KEY")
        } else if base_lower.contains("deepseek.com") {
            Some("DEEPSEEK_API_KEY")
        } else if base_lower.contains("api.openai.com") {
            Some("OPENAI_API_KEY")
        } else {
            None
        };
        if let Some(var) = var_opt {
            if let Ok(v) = std::env::var(var) {
                if !v.trim().is_empty() {
                    return v.trim().to_string();
                }
            }
        }
        String::new()
    }

    fn resolve_cli_binary(&self, kind: ProviderKind) -> Result<PathBuf, String> {
        if let Some(d) = &self.detected {
            if d.kind == kind {
                if let Some(p) = &d.binary_path {
                    if p.is_file() {
                        return Ok(p.clone());
                    }
                }
            }
        }
        let bin_name = match kind {
            ProviderKind::AntigravityCli => "agy",
            ProviderKind::GeminiCli => "gemini",
            ProviderKind::ClaudeCli => "claude",
            ProviderKind::CodexCli => "codex",
            _ => return Err("Proveedor no es una CLI.".to_string()),
        };
        find_binary(bin_name).ok_or_else(|| {
            format!(
                "No se encontró el comando '{bin_name}' en el sistema. Instálalo o elige otro motor de IA."
            )
        })
    }

    fn effective_openai_endpoint_and_model(&self) -> (String, String) {
        if self.cfg.provider == ProviderKind::Auto {
            let b = self
                .detected
                .as_ref()
                .filter(|d| d.kind == ProviderKind::OpenAiCompatible)
                .and_then(|d| d.base_url.as_deref())
                .unwrap_or(self.cfg.openai_base_url.trim());
            let m = self
                .detected
                .as_ref()
                .filter(|d| d.kind == ProviderKind::OpenAiCompatible)
                .and_then(|d| d.model.as_deref())
                .unwrap_or(self.cfg.openai_model.trim());
            (b.trim_end_matches('/').to_string(), m.to_string())
        } else {
            (
                self.cfg
                    .openai_base_url
                    .trim()
                    .trim_end_matches('/')
                    .to_string(),
                self.cfg.openai_model.trim().to_string(),
            )
        }
    }

    pub fn validate_settings(&self) -> Result<(), String> {
        let kind = self.effective_kind()?;
        match kind {
            ProviderKind::AntigravityCli
            | ProviderKind::GeminiCli
            | ProviderKind::ClaudeCli
            | ProviderKind::CodexCli => {
                let _ = self.resolve_cli_binary(kind)?;
            }
            ProviderKind::LmStudio => {
                let url = self
                    .detected
                    .as_ref()
                    .filter(|d| d.kind == ProviderKind::LmStudio)
                    .and_then(|d| d.base_url.as_deref())
                    .unwrap_or(self.cfg.lmstudio_base_url.trim());
                if url.is_empty() {
                    return Err(
                        "Falta la URL de LM Studio (ej. http://localhost:1234/v1).".to_string()
                    );
                }
            }
            ProviderKind::Gemini => {
                if self.resolve_gemini_key().is_empty() {
                    return Err(
                        "Falta la clave API de Gemini (o definir GEMINI_API_KEY).".to_string()
                    );
                }
                if self.cfg.gemini_model.trim().is_empty() {
                    return Err("Falta indicar el modelo de Gemini.".to_string());
                }
            }
            ProviderKind::OpenAiCompatible => {
                let (base, model) = self.effective_openai_endpoint_and_model();
                if base.is_empty() {
                    return Err("Falta la URL base del proveedor OpenAI-compatible.".to_string());
                }
                if model.is_empty() {
                    return Err("Falta indicar el modelo.".to_string());
                }
            }
            ProviderKind::Ollama => {
                if self.cfg.ollama_base_url.trim().is_empty() {
                    return Err("Falta la URL de Ollama (ej. http://localhost:11434).".to_string());
                }
                if self.effective_ollama_model().is_empty() {
                    return Err("Falta indicar el modelo de Ollama.".to_string());
                }
            }
            ProviderKind::Auto => unreachable!(),
        }
        Ok(())
    }

    fn effective_ollama_model(&self) -> String {
        if self.cfg.provider == ProviderKind::Auto {
            if let Some(m) = self
                .detected
                .as_ref()
                .filter(|d| d.kind == ProviderKind::Ollama)
                .and_then(|d| d.model.clone())
            {
                return m;
            }
        }
        self.cfg.ollama_model.trim().to_string()
    }

    pub async fn test_connection(&self) -> Result<String, String> {
        self.validate_settings()?;
        let label = self.active_backend_label();
        let dummy_cancel = CancelSignal::new();
        let reply = self
            .complete(
                "Responde únicamente con 'OK' sin texto adicional.",
                "Prueba de conexión.",
                false,
                &dummy_cancel,
            )
            .await?;
        let preview: String = reply.trim().chars().take(60).collect();
        Ok(format!("Conexión exitosa con {label} ({preview})"))
    }

    pub async fn list_lmstudio_models(base_url: &str) -> Result<Vec<String>, String> {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;
        let url = format!("{}/models", base_url.trim_end_matches('/'));
        let resp = http
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("No se pudo conectar con LM Studio en {url}: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("LM Studio devolvió HTTP {}", resp.status()));
        }
        let val: Value = resp.json().await.map_err(|e| e.to_string())?;
        let models = val["data"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m["id"].as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(models)
    }

    pub async fn list_ollama_models(base_url: &str) -> Result<Vec<String>, String> {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;
        let url = format!("{}/api/tags", base_url.trim_end_matches('/'));
        let resp = http
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("No se pudo conectar con Ollama en {url}: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Ollama devolvió HTTP {}", resp.status()));
        }
        let val: Value = resp.json().await.map_err(|e| e.to_string())?;
        let models = val["models"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|m| m["name"].as_str().map(|s| s.to_string()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(models)
    }

    pub async fn complete(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        use_search_grounding: bool,
        cancel: &CancelSignal,
    ) -> Result<String, String> {
        let kind = self.effective_kind()?;
        let max_attempts = if kind.is_cli() { 2 } else { 4 };
        let mut last_err = String::new();
        for attempt in 1..=max_attempts {
            if cancel.is_cancelled() {
                return Err("CANCELADO".to_string());
            }
            let fut = async {
                match kind {
                    ProviderKind::AntigravityCli
                    | ProviderKind::GeminiCli
                    | ProviderKind::ClaudeCli
                    | ProviderKind::CodexCli => {
                        self.call_cli(kind, system_prompt, user_prompt).await
                    }
                    ProviderKind::LmStudio => self.call_lmstudio(system_prompt, user_prompt).await,
                    ProviderKind::Gemini => {
                        self.call_gemini(system_prompt, user_prompt, use_search_grounding)
                            .await
                    }
                    ProviderKind::OpenAiCompatible => {
                        self.call_openai(system_prompt, user_prompt).await
                    }
                    ProviderKind::Ollama => self.call_ollama(system_prompt, user_prompt).await,
                    ProviderKind::Auto => unreachable!(),
                }
            };

            let res = tokio::select! {
                _ = cancel.cancelled() => return Err("CANCELADO".to_string()),
                r = fut => r,
            };

            match res {
                Ok(text) => return Ok(text),
                Err(e) => {
                    if cancel.is_cancelled() {
                        return Err("CANCELADO".to_string());
                    }
                    last_err = e.clone();
                    let retryable = !e.contains("auto-denied")
                        && (e.contains("429")
                            || e.contains("500")
                            || e.contains("502")
                            || e.contains("503")
                            || e.contains("504")
                            || e.contains("timed out")
                            || e.contains("connection")
                            || e.contains("no output produced")
                            || e.contains("respuesta vacía"));
                    if !retryable || attempt == max_attempts {
                        break;
                    }
                    let wait = Duration::from_secs(1u64 << (attempt - 1).min(3));
                    tokio::select! {
                        _ = cancel.cancelled() => return Err("CANCELADO".to_string()),
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
            }
        }
        Err(last_err)
    }

    async fn call_cli(
        &self,
        kind: ProviderKind,
        system_prompt: &str,
        user_prompt: &str,
    ) -> Result<String, String> {
        let bin = self.resolve_cli_binary(kind)?;
        let model_override = self.cfg.cli_model.trim();
        let combined_prompt = format!(
            "=== INSTRUCCIONES DEL SISTEMA ===\n\
             {system_prompt}\n\
             REGLA CRÍTICA DE MODO TEXTO PURO (SIN HERRAMIENTAS): NO ejecutes comandos de terminal, NO leas ni escribas archivos en disco, NO invoques herramientas, búsquedas ni subagentes. Todo el texto necesario ya está incluido en este mensaje. Responde DIRECTAMENTE con el resultado final como texto plano/HTML en tu mensaje.\n\n\
             === TAREA ===\n\
             {user_prompt}\n"
        );

        // Linux MAX_ARG_STRLEN is 128 KiB per argv element; guard agy's --print=<prompt>
        if kind == ProviderKind::AntigravityCli && combined_prompt.len() > 122_000 {
            return Err(format!(
                "El fragmento ({} KB) supera el límite de argumentos de Linux para agy (122 KB). Reduce el tamaño o divide el capítulo.",
                combined_prompt.len() / 1024
            ));
        }

        let empty_cwd = std::env::temp_dir().join("traductor-pdf-a-html-cli-empty");
        let _ = std::fs::create_dir_all(&empty_cwd);

        let mut cmd = Command::new(&bin);
        // kill_on_drop guarantees no orphan CLI child processes on cancel or timeout!
        cmd.kill_on_drop(true)
            .env_remove("PYTHONHOME")
            .env_remove("PYTHONNOUSERSITE")
            .current_dir(&empty_cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let uses_stdin = match kind {
            ProviderKind::AntigravityCli => {
                cmd.args(["--output-format", "text", "--disable-slash-commands"]);
                if !model_override.is_empty() {
                    cmd.args(["--model", model_override]);
                }
                cmd.arg(format!("--print={combined_prompt}"));
                cmd.stdin(Stdio::null());
                false
            }
            ProviderKind::GeminiCli => {
                cmd.args([
                    "-p",
                    "Devuelve únicamente el resultado solicitado según las instrucciones recibidas por entrada estándar.",
                ]);
                if !model_override.is_empty() {
                    cmd.args(["-m", model_override]);
                }
                cmd.stdin(Stdio::piped());
                true
            }
            ProviderKind::ClaudeCli => {
                cmd.args(["-p", "--output-format", "text"]);
                if !model_override.is_empty() {
                    cmd.args(["--model", model_override]);
                }
                cmd.stdin(Stdio::piped());
                true
            }
            ProviderKind::CodexCli => {
                cmd.args(["exec", "-"]);
                if !model_override.is_empty() {
                    cmd.args(["-m", model_override]);
                }
                cmd.stdin(Stdio::piped());
                true
            }
            _ => unreachable!(),
        };

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("No se pudo ejecutar {}: {e}", bin.display()))?;

        if uses_stdin {
            if let Some(mut stdin) = child.stdin.take() {
                // Ignore BrokenPipe so we still capture real stderr/exit code if CLI exits early
                if let Err(e) = stdin.write_all(combined_prompt.as_bytes()).await {
                    if e.kind() != std::io::ErrorKind::BrokenPipe {
                        return Err(format!("Error enviando texto a {}: {e}", bin.display()));
                    }
                }
                let _ = stdin.shutdown().await;
            }
        }

        let output = tokio::time::timeout(Duration::from_secs(600), child.wait_with_output())
            .await
            .map_err(|_| format!("Tiempo agotado esperando respuesta de {}", bin.display()))?
            .map_err(|e| format!("Error ejecutando {}: {e}", bin.display()))?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

        if !output.status.success() {
            let hint = if stderr.to_lowercase().contains("login")
                || stderr.to_lowercase().contains("auth")
                || stderr.to_lowercase().contains("unauthenticated")
            {
                " (Asegúrate de haber iniciado sesión en esa herramienta primero)."
            } else {
                ""
            };
            return Err(format!(
                "{} falló (código {:?}){hint}: {}",
                bin.file_name().and_then(|s| s.to_str()).unwrap_or("CLI"),
                output.status.code(),
                if !stderr.is_empty() {
                    stderr.chars().take(400).collect::<String>()
                } else {
                    stdout.chars().take(400).collect::<String>()
                }
            ));
        }
        if stdout.is_empty() {
            return Err(format!(
                "{} devolvió una respuesta vacía. {}",
                bin.display(),
                stderr.chars().take(250).collect::<String>()
            ));
        }
        Ok(stdout)
    }

    async fn call_lmstudio(&self, system_prompt: &str, user_prompt: &str) -> Result<String, String> {
        let base = self
            .detected
            .as_ref()
            .filter(|d| d.kind == ProviderKind::LmStudio && self.cfg.provider == ProviderKind::Auto)
            .and_then(|d| d.base_url.as_deref())
            .unwrap_or(self.cfg.lmstudio_base_url.trim())
            .trim_end_matches('/');
        let model =
            if !self.cfg.lmstudio_model.trim().is_empty() && self.cfg.provider == ProviderKind::LmStudio {
                self.cfg.lmstudio_model.trim().to_string()
            } else if let Some(m) = self
                .detected
                .as_ref()
                .filter(|d| d.kind == ProviderKind::LmStudio)
                .and_then(|d| d.model.clone())
            {
                m
            } else {
                Self::list_lmstudio_models(base)
                    .await?
                    .into_iter()
                    .next()
                    .ok_or_else(|| "LM Studio no tiene ningún modelo cargado.".to_string())?
            };
        self.call_openai_raw(base, "", &model, system_prompt, user_prompt)
            .await
    }

    async fn call_gemini(
        &self,
        system_prompt: &str,
        user_prompt: &str,
        use_search_grounding: bool,
    ) -> Result<String, String> {
        let model = self.cfg.gemini_model.trim();
        let key = self.resolve_gemini_key();
        // Send API key via HTTP header (never in URL query string so it never leaks in error logs!)
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
        );
        let mut body = json!({
            "systemInstruction": {
                "parts": [{ "text": system_prompt }]
            },
            "contents": [{
                "role": "user",
                "parts": [{ "text": user_prompt }]
            }],
            "generationConfig": {
                "temperature": 0.2,
                "maxOutputTokens": 65536
            }
        });
        if use_search_grounding && self.cfg.gemini_use_search_grounding {
            body["tools"] = json!([{ "google_search": {} }]);
        }

        let resp = self
            .http
            .post(&url)
            .header("x-goog-api-key", key)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Error de red con Gemini: {e}"))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("Error leyendo respuesta de Gemini: {e}"))?;
        if !status.is_success() {
            return Err(format!(
                "Gemini HTTP {}: {}",
                status,
                text.chars().take(400).collect::<String>()
            ));
        }
        let val: Value =
            serde_json::from_str(&text).map_err(|e| format!("JSON inválido de Gemini: {e}"))?;
        let cand = &val["candidates"][0];
        if let Some(reason) = cand["finishReason"].as_str() {
            if reason == "MAX_TOKENS" {
                return Err("Gemini truncó la respuesta (MAX_TOKENS).".to_string());
            }
            if reason == "SAFETY" || reason == "RECITATION" {
                return Err(format!("Gemini bloqueó la respuesta ({reason})."));
            }
        }
        let parts = cand["content"]["parts"].as_array().ok_or_else(|| {
            format!(
                "Respuesta de Gemini sin contenido: {}",
                text.chars().take(400).collect::<String>()
            )
        })?;
        let combined: String = parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if combined.trim().is_empty() {
            return Err("Gemini devolvió una respuesta vacía.".to_string());
        }
        Ok(combined)
    }

    async fn call_openai(&self, system_prompt: &str, user_prompt: &str) -> Result<String, String> {
        let (base, model) = self.effective_openai_endpoint_and_model();
        let key = self.resolve_openai_key();
        self.call_openai_raw(&base, &key, &model, system_prompt, user_prompt)
            .await
    }

    async fn call_openai_raw(
        &self,
        base: &str,
        api_key: &str,
        model: &str,
        system_prompt: &str,
        user_prompt: &str,
    ) -> Result<String, String> {
        let url = format!("{base}/chat/completions");
        let body = json!({
            "model": model,
            "temperature": 0.2,
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ]
        });
        let mut req = self.http.post(&url).json(&body);
        if !api_key.trim().is_empty() {
            req = req.bearer_auth(api_key.trim());
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("Error de red con API OpenAI-compatible: {e}"))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("Error leyendo respuesta OpenAI-compatible: {e}"))?;
        if !status.is_success() {
            return Err(format!(
                "API HTTP {}: {}",
                status,
                text.chars().take(400).collect::<String>()
            ));
        }
        let val: Value =
            serde_json::from_str(&text).map_err(|e| format!("JSON inválido de la API: {e}"))?;
        if val["choices"][0]["finish_reason"].as_str() == Some("length") {
            return Err("La API truncó la respuesta por límite de tokens (length).".to_string());
        }
        let content = val["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| {
                format!(
                    "Respuesta sin choices[0].message.content: {}",
                    text.chars().take(400).collect::<String>()
                )
            })?;
        Ok(content.to_string())
    }

    async fn call_ollama(&self, system_prompt: &str, user_prompt: &str) -> Result<String, String> {
        let base = self.cfg.ollama_base_url.trim().trim_end_matches('/');
        let url = format!("{base}/api/chat");
        let model = self.effective_ollama_model();
        let body = json!({
            "model": model,
            "stream": false,
            "options": {
                "temperature": 0.2,
                "num_ctx": 32768
            },
            "messages": [
                { "role": "system", "content": system_prompt },
                { "role": "user", "content": user_prompt }
            ]
        });
        let resp = self
            .http
            .post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Error de red con Ollama ({url}): {e}"))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("Error leyendo respuesta de Ollama: {e}"))?;
        if !status.is_success() {
            return Err(format!(
                "Ollama HTTP {}: {}",
                status,
                text.chars().take(400).collect::<String>()
            ));
        }
        let val: Value =
            serde_json::from_str(&text).map_err(|e| format!("JSON inválido de Ollama: {e}"))?;
        if val["done_reason"].as_str() == Some("length") {
            return Err("Ollama truncó la respuesta por límite de contexto/tokens.".to_string());
        }
        let content = val["message"]["content"].as_str().ok_or_else(|| {
            format!(
                "Respuesta de Ollama sin message.content: {}",
                text.chars().take(400).collect::<String>()
            )
        })?;
        Ok(content.to_string())
    }
}

/// Extracts clean HTML even if the LLM wrapped it in ```html ... ``` with leading/trailing prose.
pub fn strip_markdown_fences(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(start_idx) = trimmed.find("```") {
        let after_ticks = &trimmed[start_idx + 3..];
        let after_lang = after_ticks
            .split_once('\n')
            .map(|(_, body)| body)
            .unwrap_or(after_ticks);
        if let Some(end_idx) = after_lang.rfind("```") {
            return after_lang[..end_idx].trim().to_string();
        }
        return after_lang.trim().to_string();
    }
    trimmed.to_string()
}

pub const SYSTEM_PROMPT_TRANSLATE: &str = r#"Eres un traductor médico-académico de máximo nivel (español científico internacional).
Tu salida debe ser ÚNICAMENTE HTML5 limpio y válido, sin bloques de código Markdown (no uses ```html), sin comentarios explicativos fuera del HTML.
Reglas irrenunciables:
1. Traduce el 100 % del texto fuente con absoluta fidelidad científica. NUNCA resumas, condenses ni omitas párrafos, frases, cifras, fórmulas ni superíndices de citas bibliográficas.
2. Conserva la terminología médica precisa en español (manteniendo siglas estándar reconocidas y acrónimos internacionales entre paréntesis la primera vez cuando aporte claridad).
3. Resalta conceptos diagnósticos, terapéuticos o fisiopatológicos críticos de forma inline con <mark class="indispensable" data-indispensable="true">...</mark>.
4. Convierte CADA marcador [[FIGURA: ETIQUETA | RUTA_REL | WxH]] y su pie de foto en:
   <figure class="fig-medica" id="fig-id-unico"><img src="RUTA_REL" alt="Descripción breve" loading="lazy" decoding="async"><figcaption><strong>ETIQUETA.</strong> Traducción fiel del pie de figura...</figcaption></figure>
   Respetando EXACTAMENTE la ruta RUTA_REL.
5. Convierte CADA tabla (marcada con [[TABLA: X.Y]] o bloques tabulares) en:
   <div class="table-wrap"><table class="tabla-medica" id="tabla-X-Y"><caption><strong>Tabla X.Y.</strong> Título traducido</caption><thead>...</thead><tbody>...</tbody></table></div>
6. Elimina TODOS los marcadores internos [[PAGINA_PDF: N]], [[RANGO_PDF: ...]], [[FIGURA: ...]] y [[TABLA: ...]] del HTML final.
7. NO inventes recomendaciones clínicas, clases ni niveles de evidencia. En la sección .actualizacion-guias usa exclusivamente datos verificados del documento de guías proporcionado."#;

pub const SYSTEM_PROMPT_FORMAT_ONLY: &str = r#"You are a senior academic HTML5 typesetter.
Output ONLY clean, valid HTML5 — no Markdown code fences (never ```html) and no commentary outside the HTML.
Strict rules:
1. DO NOT TRANSLATE. Keep 100% of the source text in its exact original language, preserving every paragraph, sentence, number, formula, and citation superscript verbatim. Never summarize or omit content.
2. Highlight critical diagnostic, therapeutic, or core concepts inline with <mark class="indispensable" data-indispensable="true">...</mark>.
3. Convert EVERY [[FIGURA: LABEL | REL_PATH | WxH]] marker and its caption into:
   <figure class="fig-medica" id="fig-unique-id"><img src="REL_PATH" alt="Short description" loading="lazy" decoding="async"><figcaption><strong>LABEL.</strong> Original caption verbatim...</figcaption></figure>
   Preserving REL_PATH verbatim.
4. Convert EVERY table (marked with [[TABLA: X.Y]] or tabular blocks) into:
   <div class="table-wrap"><table class="tabla-medica" id="tabla-X-Y"><caption><strong>Table X.Y.</strong> Original caption</caption><thead>...</thead><tbody>...</tbody></table></div>
5. Remove ALL internal markers [[PAGINA_PDF: N]], [[RANGO_PDF: ...]], [[FIGURA: ...]], and [[TABLA: ...]] from the final HTML.
6. NEVER invent clinical guideline recommendations, classes, or levels of evidence. In .actualizacion-guias use strictly verified facts from the provided guidelines reference."#;

pub fn build_guidelines_prompt(book_title: &str, chapter_titles: &[String]) -> String {
    let toc_preview = chapter_titles
        .iter()
        .take(50)
        .enumerate()
        .map(|(i, t)| format!("{}. {}", i + 1, t))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "Redacta directamente en Markdown (NO crees archivos ni ejecutes comandos) una guía concisa de referencia con las guías de práctica clínica vigentes (ESC, AHA/ACC, EHRA, HRS, WHO, NICE, IDSA, NCCN u organismos internacionales pertinentes a la especialidad del libro) aplicables al tratado:\n\n\
         Título: {book_title}\n\n\
         Capítulos detectados:\n{toc_preview}\n\n\
         Reglas estrictas:\n\
         - Organiza por área temática con el nombre exacto de la guía, sociedad y año de publicación.\n\
         - Incluye solo recomendaciones, clases (I, IIa, IIb, III) y niveles de evidencia (A, B, C) reales y verificables. Si no tienes certeza exacta de una clase o nivel, omítelo o indícalo como recomendación general sin inventar.\n\
         - Si el libro no corresponde a medicina clínica con guías (p. ej. ciencia básica pura), indícalo brevemente.\n\
         - Devuelve ÚNICAMENTE el texto Markdown en tu respuesta."
    )
}

pub fn build_translation_prompt(
    book_title: &str,
    cap_num: u32,
    cap_title_en: &str,
    part_idx: usize,
    total_parts: usize,
    source_text: &str,
    guidelines_md: Option<&str>,
    include_guidelines_section: bool,
) -> String {
    let cap_pad = format!("{cap_num:02}");
    let part_rules = if total_parts == 1 {
        format!(
            "ESTRUCTURA (Capítulo completo en única parte):\n\
             - Envuelve todo en <article class=\"articulo-medico\" id=\"cap-{cap_pad}\"> ... </article>.\n\
             - Comienza con:\n\
               <header class=\"cap-header\">\n\
                 <div class=\"cap-kicker\">Capítulo {cap_num}</div>\n\
                 <h1>Título fiel en español</h1>\n\
                 <p class=\"cap-subtitle-en\">{cap_title_en} — {book_title}</p>\n\
               </header>\n\
               <nav class=\"cap-esquema\"><h3>Esquema del capítulo</h3><ul>...enlaces a los h2...</ul></nav>\n\
               <aside class=\"caja-indispensable\" id=\"cap-{cap_pad}-indispensable\" data-indispensable=\"true\"><h3>★ Puntos indispensables del capítulo</h3><ul>...puntos de alto rendimiento...</ul></aside>\n\
             - Usa <h2 id=\"cap-{cap_pad}-sec-N\"> para secciones principales y <h3>/<h4> para subsecciones.\n\
             - NO incluyas <section class=\"referencias\"> (las referencias originales en inglés se inyectan automáticamente).\n\
             - {guias_rule}",
            guias_rule = if include_guidelines_section {
                format!(
                    "Antes de </article>, incluye <section class=\"actualizacion-guias\" id=\"cap-{cap_pad}-guias\"><h2>Actualización según guías clínicas vigentes</h2>...usando badges <span class=\"badge-clase clase-I\">Clase I</span> y <span class=\"badge-ne\">NE A</span> SOLO cuando estén confirmados en el documento de guías; si es un capítulo de ciencia básica sin guías aplicables, añade una nota breve con class=\"actualizacion-guias guias-nota-basica\".</section>"
                )
            } else {
                format!(
                    "Antes de </article>, incluye una breve nota editorial <section class=\"actualizacion-guias guias-nota-basica\" id=\"cap-{cap_pad}-guias\"><h2>Nota editorial</h2><p>Traducción íntegra del texto original sin bloque externo de guías clínicas.</p></section>"
                )
            }
        )
    } else if part_idx == 1 {
        format!(
            "ESTRUCTURA (Parte 1 de {total_parts}):\n\
             - NO cierres con </article>, NO incluyas <section class=\"actualizacion-guias\"> ni <section class=\"referencias\">.\n\
             - Comienza con <header class=\"cap-header\"> (.cap-kicker: Capítulo {cap_num}, <h1> título en español, .cap-subtitle-en: {cap_title_en} — {book_title}), <nav class=\"cap-esquema\"> y <aside class=\"caja-indispensable\" id=\"cap-{cap_pad}-indispensable\" data-indispensable=\"true\"><h3>★ Puntos indispensables del capítulo</h3><ul>...</ul></aside>."
        )
    } else if part_idx < total_parts {
        format!(
            "ESTRUCTURA (Parte {part_idx} de {total_parts} — continuación intermedia):\n\
             - NO incluyas <article>, </article>, <header class=\"cap-header\">, <nav class=\"cap-esquema\">, caja-indispensable, actualizacion-guias ni referencias.\n\
             - Continúa directamente con los encabezados <h2 id=\"cap-{cap_pad}-p{part_idx}-sec-N\">, párrafos, figuras y tablas de este fragmento."
        )
    } else {
        format!(
            "ESTRUCTURA (Parte {part_idx} de {total_parts} — parte final):\n\
             - NO incluyas <article>, </article>, <header class=\"cap-header\">, <nav class=\"cap-esquema\">, caja-indispensable ni <section class=\"referencias\">.\n\
             - {guias_rule}",
            guias_rule = if include_guidelines_section {
                format!(
                    "Al final del fragmento, añade <section class=\"actualizacion-guias\" id=\"cap-{cap_pad}-guias\"><h2>Actualización según guías clínicas vigentes</h2>...usando únicamente datos verificados del documento de guías proporcionado.</section>"
                )
            } else {
                format!(
                    "Al final del fragmento, añade <section class=\"actualizacion-guias guias-nota-basica\" id=\"cap-{cap_pad}-guias\"><h2>Nota editorial</h2><p>Traducción íntegra del texto original sin bloque externo de guías clínicas.</p></section>"
                )
            }
        )
    };

    // Keep guidelines budget safe for Linux argv limits on CLI providers
    let max_guias_bytes = 95_000usize.saturating_sub(source_text.len()).min(10_000);
    let guias_block = if let Some(g) = guidelines_md {
        if max_guias_bytes > 500 {
            let mut clipped = String::new();
            for ch in g.chars() {
                if clipped.len() + ch.len_utf8() > max_guias_bytes {
                    break;
                }
                clipped.push(ch);
            }
            format!("\n\n=== GUÍAS CLÍNICAS DE REFERENCIA ===\n{clipped}\n=== FIN GUÍAS ===")
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    format!(
        "Libro: {book_title}\nCapítulo {cap_num}: {cap_title_en} (Parte {part_idx}/{total_parts})\n\n\
         {part_rules}{guias_block}\n\n\
         === TEXTO FUENTE EN INGLÉS (TRADUCIR 100 % SIN RESUMIR) ===\n{source_text}"
    )
}

pub fn build_format_only_prompt(
    book_title: &str,
    cap_num: u32,
    cap_title: &str,
    part_idx: usize,
    total_parts: usize,
    source_text: &str,
    guidelines_md: Option<&str>,
    include_guidelines_section: bool,
) -> String {
    let cap_pad = format!("{cap_num:02}");
    let part_rules = if total_parts == 1 {
        format!(
            "STRUCTURE (Complete chapter in a single part — KEEP ORIGINAL LANGUAGE VERBATIM, DO NOT TRANSLATE):\n\
             - Wrap everything in <article class=\"articulo-medico\" id=\"cap-{cap_pad}\"> ... </article>.\n\
             - Start with:\n\
               <header class=\"cap-header\">\n\
                 <div class=\"cap-kicker\">Chapter {cap_num}</div>\n\
                 <h1>{cap_title}</h1>\n\
                 <p class=\"cap-subtitle-en\">{book_title}</p>\n\
               </header>\n\
               <nav class=\"cap-esquema\"><h3>Chapter Outline</h3><ul>...links to h2...</ul></nav>\n\
               <aside class=\"caja-indispensable\" id=\"cap-{cap_pad}-indispensable\" data-indispensable=\"true\"><h3>★ Key Takeaways</h3><ul>...high-yield takeaways in original language...</ul></aside>\n\
             - Use <h2 id=\"cap-{cap_pad}-sec-N\"> for main sections and <h3>/<h4> for subsections.\n\
             - DO NOT include <section class=\"referencias\"> (original references are injected automatically).\n\
             - {guias_rule}",
            guias_rule = if include_guidelines_section {
                format!(
                    "Before </article>, include <section class=\"actualizacion-guias\" id=\"cap-{cap_pad}-guias\"><h2>Current Clinical Guidelines Update</h2>...using badges <span class=\"badge-clase clase-I\">Class I</span> and <span class=\"badge-ne\">LOE A</span> ONLY when confirmed in the guidelines reference; if basic science without clinical guidelines, add a brief note with class=\"actualizacion-guias guias-nota-basica\".</section>"
                )
            } else {
                "Do NOT add an external clinical guidelines block.".to_string()
            }
        )
    } else if part_idx == 1 {
        format!(
            "STRUCTURE (Part 1 of {total_parts} — KEEP ORIGINAL LANGUAGE VERBATIM, DO NOT TRANSLATE):\n\
             - Do NOT close with </article>, and do NOT include <section class=\"actualizacion-guias\"> or <section class=\"referencias\">.\n\
             - Start with <header class=\"cap-header\"> (.cap-kicker: Chapter {cap_num}, <h1> {cap_title}, .cap-subtitle-en: {book_title}), <nav class=\"cap-esquema\">, and <aside class=\"caja-indispensable\" id=\"cap-{cap_pad}-indispensable\" data-indispensable=\"true\"><h3>★ Key Takeaways</h3><ul>...</ul></aside>."
        )
    } else if part_idx < total_parts {
        format!(
            "STRUCTURE (Part {part_idx} of {total_parts} — middle continuation, KEEP ORIGINAL LANGUAGE VERBATIM):\n\
             - Do NOT include <article>, </article>, <header class=\"cap-header\">, <nav class=\"cap-esquema\">, caja-indispensable, actualizacion-guias, or references.\n\
             - Continue directly with <h2 id=\"cap-{cap_pad}-p{part_idx}-sec-N\">, paragraphs, figures, and tables."
        )
    } else {
        format!(
            "STRUCTURE (Part {part_idx} of {total_parts} — final part, KEEP ORIGINAL LANGUAGE VERBATIM):\n\
             - Do NOT include <article>, </article>, <header class=\"cap-header\">, <nav class=\"cap-esquema\">, caja-indispensable, or <section class=\"referencias\">.\n\
             - {guias_rule}",
            guias_rule = if include_guidelines_section {
                format!(
                    "At the end of the chunk, add <section class=\"actualizacion-guias\" id=\"cap-{cap_pad}-guias\"><h2>Current Clinical Guidelines Update</h2>...using only verified facts from the provided guidelines reference.</section>"
                )
            } else {
                "Do NOT add an external clinical guidelines block.".to_string()
            }
        )
    };

    let max_guias_bytes = 95_000usize.saturating_sub(source_text.len()).min(10_000);
    let guias_block = if let Some(g) = guidelines_md {
        if max_guias_bytes > 500 {
            let mut clipped = String::new();
            for ch in g.chars() {
                if clipped.len() + ch.len_utf8() > max_guias_bytes {
                    break;
                }
                clipped.push(ch);
            }
            format!("\n\n=== CLINICAL GUIDELINES REFERENCE ===\n{clipped}\n=== END GUIDELINES ===")
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    format!(
        "Book: {book_title}\nChapter {cap_num}: {cap_title} (Part {part_idx}/{total_parts})\n\n\
         {part_rules}{guias_block}\n\n\
         === SOURCE TEXT (DO NOT TRANSLATE — KEEP 100% VERBATIM IN ORIGINAL LANGUAGE) ===\n{source_text}"
    )
}

pub const SYSTEM_PROMPT_TITLE_ES: &str =
    "Eres un editor científico hispanohablante. Traduce el título del libro/documento al español académico natural. \
     Reglas: devuelve ÚNICAMENTE una sola línea con el título traducido, sin comillas, sin punto final, sin prefijos ni explicaciones. \
     Conserva nombres propios de autores, epónimos y edición cuando formen parte del título. Si el título ya está en español, devuélvelo tal cual.";

pub fn build_title_translation_prompt(raw_title: &str) -> String {
    format!("Traduce al español este título de libro o documento:\n{raw_title}")
}

pub fn clean_translated_title(raw: &str, fallback: &str) -> String {
    let first_line = raw
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && !l.starts_with("```"))
        .unwrap_or("");
    let stripped = first_line
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '«' | '»' | '*' | '`' | ' '))
        .trim_end_matches('.')
        .trim();
    if stripped.len() < 3
        || stripped.len() > 200
        || stripped.contains('<')
        || stripped.contains('\n')
    {
        fallback.trim().to_string()
    } else {
        stripped.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_translated_title() {
        assert_eq!(
            clean_translated_title("\"Electrofisiología Cardíaca Clínica de Josephson.\"\n", "Fallback"),
            "Electrofisiología Cardíaca Clínica de Josephson"
        );
        assert_eq!(
            clean_translated_title("```text\nArritmología Clínica\n```", "Fallback"),
            "Arritmología Clínica"
        );
        assert_eq!(clean_translated_title("", "Fallback"), "Fallback");
        assert_eq!(clean_translated_title("<h1>Bad</h1>", "Fallback"), "Fallback");
    }
}
