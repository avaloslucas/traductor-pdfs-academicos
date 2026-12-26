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
        _ => remote.trim().trim_start_matches(['v', 'V']) != local.trim().trim_start_matches(['v', 'V']),
    }
}

pub fn validate_repo_slug(repo: &str) -> Result<String, String> {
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
        return Err("Usa el formato usuario/repositorio (ej. avaloslucas/traductor-pdf-a-html).".to_string());
    }
    Ok(format!("{}/{}", parts[0], parts[1]))
}

pub fn find_appimage_setup() -> Option<PathBuf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()));

    // Prefer our bundled appimage-setup (supports --update + cleans old versions), then workspace, then system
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

pub async fn install_appimage_file(appimage_path: &Path, move_file: bool) -> Result<String, String> {
    let setup_bin = find_appimage_setup().ok_or_else(|| {
        "No se encontró el script 'appimage-setup' ni en la AppImage ni en el sistema.".to_string()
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

    let out = cmd
        .output()
        .await
        .map_err(|e| format!("Error ejecutando appimage-setup: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(format!(
            "appimage-setup falló: {}",
            if !stderr.is_empty() { stderr } else { stdout }
        ));
    }
    Ok(if stdout.is_empty() {
        "Instalación completada en ~/AppImages y menú del sistema.".to_string()
    } else {
        stdout
    })
}

pub async fn check_github_release(repo: &str, current_version: &str) -> Result<ReleaseInfo, String> {
    let slug = validate_repo_slug(repo)?;
    let http = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("Error creando cliente HTTP: {e}"))?;
    let url = format!("https://api.github.com/repos/{slug}/releases/latest");
    let resp = http
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", format!("Traductor-PDF-a-HTML/{current_version}"))
        .send()
        .await
        .map_err(|e| format!("No se pudo consultar GitHub: {e}"))?;

    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| format!("Error leyendo respuesta de GitHub: {e}"))?;
    if !status.is_success() {
        return Err(format!(
            "GitHub HTTP {status} al consultar {slug} (verifica que el repositorio y un release público existan)."
        ));
    }

    let val: Value =
        serde_json::from_str(&text).map_err(|e| format!("JSON inválido de GitHub: {e}"))?;
    let tag = val["tag_name"]
        .as_str()
        .ok_or_else(|| "El release no tiene tag_name.".to_string())?
        .to_string();
    let html_url = val["html_url"].as_str().unwrap_or("").to_string();
    let assets = val["assets"]
        .as_array()
        .ok_or_else(|| "El release no tiene archivos adjuntos.".to_string())?;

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
        .ok_or_else(|| format!("El release {tag} no contiene ningún archivo .AppImage."))?;

    let asset_name = app_asset["name"].as_str().unwrap_or("app.AppImage").to_string();
    let download_url = app_asset["browser_download_url"]
        .as_str()
        .ok_or_else(|| "Falta URL de descarga del .AppImage.".to_string())?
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

pub async fn download_and_install_release(info: ReleaseInfo) -> Result<String, String> {
    let http = Client::builder()
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(|e| format!("Error creando cliente HTTP: {e}"))?;

    let tmp_dir = std::env::temp_dir().join("traductor-pdf-a-html-update");
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("No se pudo crear carpeta temporal: {e}"))?;

    let dst_file = tmp_dir.join(&info.asset_name);
    let resp = http
        .get(&info.download_url)
        .header("User-Agent", "Traductor-PDF-a-HTML-Updater")
        .send()
        .await
        .map_err(|e| format!("Error descargando {}: {e}", info.asset_name))?;
    if !resp.status().is_success() {
        return Err(format!("Descarga fallida (HTTP {})", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Error leyendo descarga: {e}"))?;
    std::fs::write(&dst_file, &bytes)
        .map_err(|e| format!("Error guardando descarga temporal: {e}"))?;

    // Verify SHA-256 checksum if published alongside the release
    if let Some(sha_url) = &info.sha256_url {
        if let Ok(r) = http
            .get(sha_url)
            .header("User-Agent", "Traductor-PDF-a-HTML-Updater")
            .send()
            .await
        {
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
                            return Err("La verificación SHA-256 del archivo descargado falló.".to_string());
                        }
                    }
                }
            }
        }
    }

    let res = install_appimage_file(&dst_file, true).await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    res.map(|msg| {
        format!(
            "Actualizado a {} correctamente. Reinicia la app para usar la nueva versión.\n{msg}",
            info.tag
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
            validate_repo_slug("https://github.com/avaloslucas/traductor-pdf-a-html.git").unwrap(),
            "avaloslucas/traductor-pdf-a-html"
        );
        assert_eq!(
            validate_repo_slug("avaloslucas/traductor-pdf-a-html").unwrap(),
            "avaloslucas/traductor-pdf-a-html"
        );
        assert!(validate_repo_slug("invalid-repo").is_err());
    }
}
