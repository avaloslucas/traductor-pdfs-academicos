use crate::config::UiLanguage;
use crate::i18n::t;
use reqwest::Client;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub asset_name: String,
    pub download_url: String,
    pub sha256_url: Option<String>,
    pub html_url: String,
    pub is_newer: bool,
}

pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let clean = raw.trim().trim_start_matches(['v', 'V']);
    let main = clean.split(['-', '+']).next().unwrap_or(clean);
    let mut parts = main.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(remote: &str, local: &str) -> bool {
    match (parse_semver(remote), parse_semver(local)) {
        (Some(r), Some(l)) => r > l,
        _ => {
            remote.trim().trim_start_matches(['v', 'V'])
                != local.trim().trim_start_matches(['v', 'V'])
        }
    }
}

pub fn validate_repo_slug(repo: &str, lang: UiLanguage) -> Result<String, String> {
    let trimmed = repo
        .trim()
        .trim_start_matches("https://github.com/")
        .trim_start_matches("http://github.com/")
        .trim_end_matches(".git")
        .trim_matches('/');
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() != 2
        || parts[0].is_empty()
        || parts[1].is_empty()
        || !parts.iter().all(|p| {
            p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    {
        return Err(t(
            lang,
            "Usa el formato usuario/repositorio (ej. avaloslucas/traductor-pdfs-academicos).",
            "Use the format owner/repository (e.g. avaloslucas/traductor-pdfs-academicos).",
        )
        .to_string());
    }
    Ok(format!("{}/{}", parts[0], parts[1]))
}

pub fn find_appimage_setup() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    let candidates: Vec<PathBuf> = [
        exe_dir.as_ref().map(|d| d.join("appimage-setup")),
        std::env::current_dir()
            .ok()
            .map(|d| d.join("traductor-gui/scripts/appimage-setup")),
        std::env::current_dir()
            .ok()
            .map(|d| d.join("scripts/appimage-setup")),
        crate::detect::find_binary("appimage-setup"),
    ]
    .into_iter()
    .flatten()
    .collect();

    candidates.into_iter().find(|p| p.is_file())
}

pub fn current_appimage_path() -> Option<PathBuf> {
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
}

fn github_token() -> Option<String> {
    std::env::var("GITHUB_TOKEN")
        .ok()
        .or_else(|| std::env::var("GH_TOKEN").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn build_gh_request(
    http: &Client,
    url: &str,
    user_agent: &str,
    token: Option<&str>,
) -> reqwest::RequestBuilder {
    let mut req = http
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", user_agent);
    if let Some(tok) = token {
        req = req.bearer_auth(tok);
    }
    req
}

fn extract_release_info(
    val: &Value,
    current_version: &str,
    lang: UiLanguage,
) -> Result<ReleaseInfo, String> {
    let tag = val["tag_name"]
        .as_str()
        .ok_or_else(|| {
            t(
                lang,
                "El release no tiene tag_name.",
                "Release does not have a tag_name.",
            )
            .to_string()
        })?
        .to_string();
    let html_url = val["html_url"].as_str().unwrap_or("").to_string();
    let assets = val["assets"].as_array().ok_or_else(|| {
        t(
            lang,
            "El release no tiene archivos adjuntos.",
            "Release has no attached assets.",
        )
        .to_string()
    })?;

    let app_asset = assets
        .iter()
        .find(|a| {
            let n = a["name"].as_str().unwrap_or("").to_lowercase();
            n.ends_with(".appimage") && n.contains("x86_64")
        })
        .or_else(|| {
            assets.iter().find(|a| {
                a["name"]
                    .as_str()
                    .unwrap_or("")
                    .to_lowercase()
                    .ends_with(".appimage")
            })
        })
        .ok_or_else(|| {
            format!(
                "{} {tag} {}",
                t(lang, "El release", "Release"),
                t(
                    lang,
                    "no contiene ningún archivo .AppImage.",
                    "does not contain any .AppImage file."
                )
            )
        })?;

    let asset_name = app_asset["name"]
        .as_str()
        .unwrap_or("app.AppImage")
        .to_string();
    let download_url = app_asset["browser_download_url"]
        .as_str()
        .ok_or_else(|| {
            t(
                lang,
                "Falta URL de descarga del .AppImage.",
                "Missing .AppImage download URL.",
            )
            .to_string()
        })?
        .to_string();

    let sha_name = format!("{asset_name}.sha256");
    let sha256_url = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(sha_name.as_str()))
        .and_then(|a| a["browser_download_url"].as_str().map(|s| s.to_string()));

    let is_newer = is_newer_version(&tag, current_version);

    Ok(ReleaseInfo {
        tag,
        asset_name,
        download_url,
        sha256_url,
        html_url,
        is_newer,
    })
}

pub async fn install_appimage_file(
    appimage_path: &Path,
    move_file: bool,
    lang: UiLanguage,
) -> Result<String, String> {
    let setup_bin = find_appimage_setup().ok_or_else(|| {
        t(
            lang,
            "No se encontró el script 'appimage-setup' ni en la AppImage ni en el sistema.",
            "Could not find 'appimage-setup' inside the AppImage or on the system.",
        )
        .to_string()
    })?;

    let mut cmd = Command::new(&setup_bin);
    cmd.kill_on_drop(true)
        .arg("--install")
        .arg(appimage_path)
        .arg("--name")
        .arg("Traductor PDF a HTML");
    if move_file {
        cmd.arg("--move");
    }

    let out = cmd.output().await.map_err(|e| {
        format!(
            "{}: {e}",
            t(
                lang,
                "Error ejecutando appimage-setup",
                "Failed to execute appimage-setup"
            )
        )
    })?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(format!(
            "{}: {}",
            t(lang, "appimage-setup falló", "appimage-setup failed"),
            if !stderr.is_empty() { stderr } else { stdout }
        ));
    }
    Ok(if stdout.is_empty() {
        t(
            lang,
            "Instalación completada en ~/AppImages y menú del sistema.",
            "Installed to ~/AppImages and the system application menu.",
        )
        .to_string()
    } else {
        stdout
    })
}

pub async fn check_github_release(
    repo: &str,
    current_version: &str,
    lang: UiLanguage,
) -> Result<ReleaseInfo, String> {
    let slug = validate_repo_slug(repo, lang)?;
    let http = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| {
            format!(
                "{}: {e}",
                t(lang, "Error creando cliente HTTP", "HTTP client error")
            )
        })?;
    let ua = format!("Traductor-PDF-a-HTML/{current_version}");
    let token = github_token();

    // 1. Try /releases/latest
    let latest_url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let resp = build_gh_request(&http, &latest_url, &ua, token.as_deref())
        .send()
        .await
        .map_err(|e| {
            format!(
                "{}: {e}",
                t(lang, "No se pudo consultar GitHub", "Could not reach GitHub")
            )
        })?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| {
        format!(
            "{}: {e}",
            t(
                lang,
                "Error leyendo respuesta de GitHub",
                "Failed reading GitHub response"
            )
        )
    })?;

    if status.is_success() {
        let val: Value = serde_json::from_str(&text).map_err(|e| {
            format!(
                "{}: {e}",
                t(lang, "JSON inválido de GitHub", "Invalid JSON from GitHub")
            )
        })?;
        return extract_release_info(&val, current_version, lang);
    }

    // 2. If 404, fall back to /releases?per_page=5 (supports pre-releases) and distinguish missing repo vs no releases
    if status == reqwest::StatusCode::NOT_FOUND {
        let list_url = format!("https://api.github.com/repos/{slug}/releases?per_page=5");
        if let Ok(r2) = build_gh_request(&http, &list_url, &ua, token.as_deref())
            .send()
            .await
        {
            if r2.status().is_success() {
                if let Ok(t2) = r2.text().await {
                    if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(&t2) {
                        for rel in &arr {
                            if !rel["draft"].as_bool().unwrap_or(false) {
                                if let Ok(info) = extract_release_info(rel, current_version, lang) {
                                    return Ok(info);
                                }
                            }
                        }
                        if !arr.is_empty() {
                            return Err(format!(
                                "{}",
                                t(
                                    lang,
                                    "Hay releases en GitHub, pero ninguno adjunta un archivo .AppImage.",
                                    "GitHub releases exist, but none attach an .AppImage file."
                                )
                            ));
                        }
                    }
                }
            }
        }

        // Check whether the repository itself exists
        let repo_url = format!("https://api.github.com/repos/{slug}");
        if let Ok(r3) = build_gh_request(&http, &repo_url, &ua, token.as_deref())
            .send()
            .await
        {
            if r3.status().is_success() {
                return Err(format!(
                    "{} {slug} {}",
                    t(lang, "El repositorio", "Repository"),
                    t(
                        lang,
                        "existe, pero aún no tiene ningún Release con .AppImage publicado.",
                        "exists, but has no published Release with an .AppImage yet."
                    )
                ));
            }
        }

        return Err(format!(
            "{} {slug} {}",
            t(lang, "No se encontró el repositorio público", "Public repository"),
            t(
                lang,
                "en GitHub (no existe o es privado). Verifica el nombre o publica el proyecto.",
                "was not found on GitHub (missing or private). Check the name or publish the repo."
            )
        ));
    }

    Err(format!(
        "GitHub HTTP {status} {} {slug}.",
        t(lang, "al consultar", "while querying")
    ))
}

pub async fn download_and_install_release(
    info: ReleaseInfo,
    lang: UiLanguage,
) -> Result<String, String> {
    let http = Client::builder()
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| {
            format!(
                "{}: {e}",
                t(lang, "Error creando cliente HTTP", "HTTP client error")
            )
        })?;
    let token = github_token();

    let tmp_dir = std::env::temp_dir().join("traductor-pdf-a-html-update");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).map_err(|e| {
        format!(
            "{}: {e}",
            t(
                lang,
                "No se pudo crear carpeta temporal",
                "Could not create temp directory"
            )
        )
    })?;

    let dst_file = tmp_dir.join(&info.asset_name);
    let mut dl_req = http
        .get(&info.download_url)
        .header("User-Agent", "Traductor-PDF-a-HTML-Updater");
    if let Some(tok) = token.as_deref() {
        dl_req = dl_req.bearer_auth(tok);
    }
    let resp = dl_req.send().await.map_err(|e| {
        format!(
            "{} {}: {e}",
            t(lang, "Error descargando", "Error downloading"),
            info.asset_name
        )
    })?;
    if !resp.status().is_success() {
        return Err(format!(
            "{} (HTTP {})",
            t(lang, "Descarga fallida", "Download failed"),
            resp.status()
        ));
    }
    let bytes = resp.bytes().await.map_err(|e| {
        format!(
            "{}: {e}",
            t(lang, "Error leyendo descarga", "Error reading download")
        )
    })?;
    std::fs::write(&dst_file, &bytes).map_err(|e| {
        format!(
            "{}: {e}",
            t(
                lang,
                "Error guardando descarga temporal",
                "Error saving temporary download"
            )
        )
    })?;

    // Verify SHA-256 checksum if published alongside the release
    if let Some(sha_url) = &info.sha256_url {
        let mut sha_req = http
            .get(sha_url)
            .header("User-Agent", "Traductor-PDF-a-HTML-Updater");
        if let Some(tok) = token.as_deref() {
            sha_req = sha_req.bearer_auth(tok);
        }
        if let Ok(r) = sha_req.send().await {
            if r.status().is_success() {
                if let Ok(sha_txt) = r.text().await {
                    let sha_path = tmp_dir.join(format!("{}.sha256", info.asset_name));
                    let _ = std::fs::write(&sha_path, sha_txt);
                    let chk = Command::new("sha256sum")
                        .kill_on_drop(true)
                        .current_dir(&tmp_dir)
                        .arg("-c")
                        .arg(&sha_path)
                        .output()
                        .await;
                    if let Ok(o) = chk {
                        if !o.status.success() {
                            let _ = std::fs::remove_dir_all(&tmp_dir);
                            return Err(t(
                                lang,
                                "La verificación SHA-256 del archivo descargado falló.",
                                "SHA-256 verification of the downloaded file failed.",
                            )
                            .to_string());
                        }
                    }
                }
            }
        }
    }

    let res = install_appimage_file(&dst_file, true, lang).await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    res.map(|msg| {
        format!(
            "{} {} {}\n{msg}",
            t(lang, "Actualizado a", "Updated to"),
            info.tag,
            t(
                lang,
                "correctamente. Reinicia la app para usar la nueva versión.",
                "successfully. Restart the app to use the new version."
            )
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison() {
        assert!(is_newer_version("v1.5.1", "1.5.0"));
        assert!(is_newer_version("v2.0.0", "1.9.9"));
        assert!(!is_newer_version("v1.5.0", "1.5.0"));
        assert!(!is_newer_version("1.4.9", "1.5.0"));
    }

    #[test]
    fn test_validate_repo_slug() {
        assert_eq!(
            validate_repo_slug(
                "https://github.com/avaloslucas/traductor-pdf-a-html.git",
                UiLanguage::Es
            )
            .unwrap(),
            "avaloslucas/traductor-pdf-a-html"
        );
        assert_eq!(
            validate_repo_slug("avaloslucas/traductor-pdf-a-html", UiLanguage::En).unwrap(),
            "avaloslucas/traductor-pdf-a-html"
        );
        assert!(validate_repo_slug("invalid-repo", UiLanguage::En).is_err());
    }
}
