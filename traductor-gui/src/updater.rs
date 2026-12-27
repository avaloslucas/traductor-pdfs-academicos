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

#[derive(Debug, Clone)]
pub struct InstalledAppInfo {
    pub appimage_path: PathBuf,
    pub desktop_path: PathBuf,
    pub version: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpdateOutcome {
    pub release: ReleaseInfo,
    pub message: String,
    pub relaunch_path: Option<PathBuf>,
}

fn appimage_install_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("APPIMAGE_DIR") {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("AppImages"))
}

fn is_valid_elf_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[..4] == b"\x7fELF"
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

fn desktop_key(content: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    for line in content.lines() {
        if let Some(val) = line.strip_prefix(&prefix) {
            let trimmed = val.trim().trim_end_matches('\r');
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_version_from_filename(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let idx = lower.find("-v")?;
    let rest = &name[idx + 2..];
    let ver: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if parse_semver(&ver).is_some() {
        Some(ver)
    } else {
        None
    }
}

fn parse_exec_path(exec_val: &str) -> Option<PathBuf> {
    let trimmed = exec_val.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest.find('"')?;
        Some(PathBuf::from(&rest[..end]))
    } else {
        trimmed.split_whitespace().next().map(PathBuf::from)
    }
}

/// Detects whether Traductor PDF a HTML is currently installed in the desktop menu + ~/AppImages.
pub fn detect_installed_app() -> Option<InstalledAppInfo> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let xdg_data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let apps_dir = xdg_data.join("applications");

    let mut candidates = vec![apps_dir.join("appimage-setup-traductor-pdf-a-html.desktop")];
    if let Ok(entries) = std::fs::read_dir(&apps_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("desktop")
                && !candidates.contains(&p)
            {
                let fname = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                if fname.contains("traductor-pdf-a-html") || fname.contains("traductor_pdf_a_html")
                {
                    candidates.push(p);
                }
            }
        }
    }

    for desktop_path in candidates {
        if !desktop_path.is_file() {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&desktop_path) else {
            continue;
        };
        let app_path = desktop_key(&content, "X-AppImage-Setup-Path")
            .map(PathBuf::from)
            .or_else(|| desktop_key(&content, "Exec").and_then(|e| parse_exec_path(&e)));
        let Some(appimage_path) = app_path else {
            continue;
        };
        if !appimage_path.is_file() {
            continue;
        }
        let version = desktop_key(&content, "X-AppImage-Version").or_else(|| {
            appimage_path
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(extract_version_from_filename)
        });
        return Some(InstalledAppInfo {
            appimage_path,
            desktop_path,
            version,
        });
    }
    None
}

fn prepare_setup_runner(lang: UiLanguage) -> Result<PathBuf, String> {
    let setup_bin = find_appimage_setup().ok_or_else(|| {
        t(
            lang,
            "No se encontró el script 'appimage-setup' ni en la AppImage ni en el sistema.",
            "Could not find 'appimage-setup' inside the AppImage or on the system.",
        )
        .to_string()
    })?;
    let runner_dir = std::env::temp_dir().join("traductor-pdf-a-html-setup-runner");
    let _ = std::fs::create_dir_all(&runner_dir);
    let runner_script = runner_dir.join("appimage-setup");
    if std::fs::copy(&setup_bin, &runner_script).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&runner_script, std::fs::Permissions::from_mode(0o755));
        }
        Ok(runner_script)
    } else {
        Ok(setup_bin)
    }
}

fn clean_command(bin: &Path) -> Command {
    let mut cmd = Command::new(bin);
    cmd.kill_on_drop(true)
        .env_remove("APPIMAGE")
        .env_remove("APPDIR")
        .env_remove("ARGV0")
        .env_remove("OWD")
        .env_remove("PYTHONHOME")
        .env_remove("TRADUCTOR_PYTHON")
        .env_remove("TRADUCTOR_MOTOR_DIR")
        .env_remove("LD_LIBRARY_PATH");
    cmd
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
    baseline_version: &str,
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

    let is_newer = is_newer_version(&tag, baseline_version);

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
) -> Result<(PathBuf, String), String> {
    let exec_bin = prepare_setup_runner(lang)?;
    let mut cmd = clean_command(&exec_bin);
    cmd.arg("--install")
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

    let file_name = appimage_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let installed_bin = if let Some(appimage_dir) = appimage_install_dir() {
        let bin = appimage_dir.join(file_name);
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let xdg_data = std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".local/share"));
            let desktop_file =
                xdg_data.join("applications/appimage-setup-traductor-pdf-a-html.desktop");
            if !bin.is_file() || !desktop_file.is_file() {
                return Err(format!(
                    "{} ({} / {})",
                    t(
                        lang,
                        "appimage-setup terminó pero no se verificó la instalación en el menú",
                        "appimage-setup exited but the menu installation could not be verified"
                    ),
                    bin.display(),
                    desktop_file.display()
                ));
            }
        }
        bin
    } else {
        appimage_path.to_path_buf()
    };

    Ok((
        installed_bin,
        t(
            lang,
            "Instalada correctamente en ~/AppImages y menú del sistema.",
            "Installed successfully to ~/AppImages and the system menu.",
        )
        .to_string(),
    ))
}

pub async fn uninstall_installed_app(lang: UiLanguage) -> Result<String, String> {
    let exec_bin = prepare_setup_runner(lang)?;
    let mut cmd = clean_command(&exec_bin);
    cmd.arg("--uninstall").arg("Traductor PDF a HTML");
    let out = cmd.output().await.map_err(|e| {
        format!(
            "{}: {e}",
            t(
                lang,
                "Error ejecutando appimage-setup --uninstall",
                "Failed to execute appimage-setup --uninstall"
            )
        )
    })?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() && detect_installed_app().is_some() {
        return Err(format!(
            "{}: {}",
            t(lang, "Desinstalación falló", "Uninstall failed"),
            if !stderr.is_empty() { stderr } else { stdout }
        ));
    }

    Ok(t(
        lang,
        "Aplicación desinstalada del menú y de ~/AppImages.",
        "Application uninstalled from the system menu and ~/AppImages.",
    )
    .to_string())
}

pub async fn check_github_release(
    repo: &str,
    baseline_version: &str,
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
    let ua = format!("Traductor-PDF-a-HTML/{baseline_version}");
    let token = github_token();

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
        return extract_release_info(&val, baseline_version, lang);
    }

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
                                if let Ok(info) =
                                    extract_release_info(rel, baseline_version, lang)
                                {
                                    return Ok(info);
                                }
                            }
                        }
                        if !arr.is_empty() {
                            return Err(t(
                                lang,
                                "Hay releases en GitHub, pero ninguno adjunta un archivo .AppImage.",
                                "GitHub releases exist, but none attach an .AppImage file.",
                            )
                            .to_string());
                        }
                    }
                }
            }
        }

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
            t(
                lang,
                "No se encontró el repositorio público",
                "Public repository"
            ),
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

fn remove_old_installed_appimage(old_path: &Path, new_path: &Path) {
    let Some(install_dir) = appimage_install_dir() else {
        return;
    };
    let Ok(old_canon) = std::fs::canonicalize(old_path) else {
        return;
    };
    let Ok(new_canon) = std::fs::canonicalize(new_path) else {
        return;
    };
    let Ok(dir_canon) = std::fs::canonicalize(&install_dir) else {
        return;
    };
    if old_canon != new_canon && old_canon.starts_with(&dir_canon) {
        let _ = std::fs::remove_file(&old_canon);
    }
}

pub async fn download_and_install_release(
    info: &ReleaseInfo,
    previous_installed: Option<&InstalledAppInfo>,
    lang: UiLanguage,
) -> Result<(PathBuf, String), String> {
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
    if !is_valid_elf_bytes(&bytes) {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(t(
            lang,
            "El archivo descargado no es una AppImage ejecutable válida.",
            "The downloaded file is not a valid executable AppImage.",
        )
        .to_string());
    }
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

    let install_res = install_appimage_file(&dst_file, true, lang).await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let (new_appimage, _) = install_res?;

    // Defensive cleanup: ensure any previously installed AppImage in ~/AppImages is removed.
    if let Some(prev) = previous_installed {
        remove_old_installed_appimage(&prev.appimage_path, &new_appimage);
    }
    if let Some(running_app) = current_appimage_path() {
        remove_old_installed_appimage(&running_app, &new_appimage);
    }

    Ok((
        new_appimage,
        format!(
            "{} {}. {}",
            t(lang, "Actualizado a", "Updated to"),
            info.tag,
            t(
                lang,
                "Reiniciando aplicación...",
                "Restarting application..."
            )
        ),
    ))
}

/// Spawns the newly installed AppImage in a detached session with a clean
/// environment after a short delay so the current process can exit and
/// unmount its FUSE image cleanly before the new version opens.
pub fn relaunch_appimage(appimage_path: &Path, lang: UiLanguage) -> Result<(), String> {
    if !appimage_path.is_file() {
        return Err(format!(
            "{}: {}",
            t(
                lang,
                "No se encontró la nueva AppImage para reiniciar",
                "Could not find the new AppImage to restart"
            ),
            appimage_path.display()
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::process::CommandExt;

        let _ = std::fs::set_permissions(appimage_path, std::fs::Permissions::from_mode(0o755));

        let mut cmd = if let Some(setsid_bin) = crate::detect::find_binary("setsid") {
            let mut c = std::process::Command::new(setsid_bin);
            c.arg("/bin/sh")
                .arg("-c")
                .arg("sleep 0.4; exec \"$1\"")
                .arg("relaunch")
                .arg(appimage_path);
            c
        } else {
            let mut c = std::process::Command::new("/bin/sh");
            c.arg("-c")
                .arg("sleep 0.4; exec \"$1\"")
                .arg("relaunch")
                .arg(appimage_path);
            c.process_group(0);
            c
        };

        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .env_remove("APPIMAGE")
            .env_remove("APPDIR")
            .env_remove("ARGV0")
            .env_remove("OWD")
            .env_remove("PYTHONHOME")
            .env_remove("TRADUCTOR_PYTHON")
            .env_remove("TRADUCTOR_MOTOR_DIR")
            .env_remove("LD_LIBRARY_PATH");

        cmd.spawn().map_err(|e| {
            format!(
                "{}: {e}",
                t(
                    lang,
                    "No se pudo reiniciar automáticamente la nueva versión",
                    "Failed to automatically restart into the new version"
                )
            )
        })?;
        Ok(())
    }

    #[cfg(not(unix))]
    {
        let _ = lang;
        std::process::Command::new(appimage_path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// One-click update flow: checks GitHub Releases against installed/running version;
/// if a newer release exists, downloads, verifies SHA-256, installs the new AppImage,
/// removes any previous installed version cleanly, and returns the path to relaunch.
pub async fn check_and_update_from_github(
    repo: &str,
    running_version: &str,
    installed: Option<InstalledAppInfo>,
    lang: UiLanguage,
) -> Result<UpdateOutcome, String> {
    let installed_ver = installed.as_ref().and_then(|i| i.version.as_deref());
    let baseline = installed_ver.unwrap_or(running_version);
    let rel = check_github_release(repo, baseline, lang).await?;
    let need_install =
        rel.is_newer || (installed.is_none() && is_newer_version(&rel.tag, running_version));

    if need_install {
        let (new_path, message) =
            download_and_install_release(&rel, installed.as_ref(), lang).await?;
        return Ok(UpdateOutcome {
            release: rel,
            message,
            relaunch_path: Some(new_path),
        });
    }

    if let Some(inst) = installed.as_ref() {
        if let Some(ver) = inst.version.as_deref() {
            if is_newer_version(ver, running_version) && inst.appimage_path.is_file() {
                let message = format!(
                    "{} (v{ver}). {}",
                    t(
                        lang,
                        "La última versión ya está instalada",
                        "The latest version is already installed"
                    ),
                    t(
                        lang,
                        "Reiniciando aplicación...",
                        "Restarting application..."
                    )
                );
                return Ok(UpdateOutcome {
                    release: rel,
                    message,
                    relaunch_path: Some(inst.appimage_path.clone()),
                });
            }
        }
    }

    let message = format!(
        "{} (v{baseline}).",
        t(
            lang,
            "Ya tienes la última versión",
            "You already have the latest version"
        )
    );
    Ok(UpdateOutcome {
        release: rel,
        message,
        relaunch_path: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison() {
        assert!(is_newer_version("v1.7.0", "1.6.5"));
        assert!(is_newer_version("v2.0.0", "1.9.9"));
        assert!(!is_newer_version("v1.7.0", "1.7.0"));
        assert!(!is_newer_version("1.6.4", "1.6.5"));
    }

    #[test]
    fn test_validate_repo_slug() {
        assert_eq!(
            validate_repo_slug(
                "https://github.com/avaloslucas/traductor-pdfs-academicos.git",
                UiLanguage::Es
            )
            .unwrap(),
            "avaloslucas/traductor-pdfs-academicos"
        );
        assert_eq!(
            validate_repo_slug("avaloslucas/traductor-pdfs-academicos", UiLanguage::En).unwrap(),
            "avaloslucas/traductor-pdfs-academicos"
        );
        assert!(validate_repo_slug("invalid-repo", UiLanguage::En).is_err());
    }

    #[test]
    fn test_extract_version_from_filename() {
        assert_eq!(
            extract_version_from_filename("Traductor_PDF_a_HTML-v1.6.5-x86_64.AppImage").as_deref(),
            Some("1.6.5")
        );
        assert_eq!(extract_version_from_filename("app.AppImage"), None);
    }

    #[test]
    fn test_elf_magic_and_relaunch_validation() {
        assert!(is_valid_elf_bytes(b"\x7fELF\x02\x01\x01\x00"));
        assert!(!is_valid_elf_bytes(b"<!DOCTYPE html>"));
        assert!(!is_valid_elf_bytes(b""));
        assert!(relaunch_appimage(Path::new("/nonexistent/missing.AppImage"), UiLanguage::Es).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn test_relaunch_spawns_detached_with_clean_env() {
        let tmp = std::env::temp_dir().join(format!(
            "traductor-relaunch-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let script = tmp.join("dummy.AppImage");
        let marker = tmp.join("ran.txt");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s|%s' \"${{APPIMAGE:-CLEAN}}\" \"${{APPDIR:-CLEAN}}\" > \"{}\"\n",
                marker.display()
            ),
        )
        .unwrap();

        relaunch_appimage(&script, UiLanguage::Es).unwrap();

        let mut ok = false;
        for _ in 0..30 {
            if let Ok(txt) = std::fs::read_to_string(&marker) {
                assert_eq!(txt, "CLEAN|CLEAN");
                ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(ok, "Detached relaunch script did not execute within timeout");
    }
}
