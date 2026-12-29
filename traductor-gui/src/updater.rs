use crate::config::UiLanguage;
use crate::i18n::t;
use crate::llm::CancelSignal;
use reqwest::Client;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub asset_name: String,
    pub asset_size: Option<u64>,
    pub download_url: String,
    pub sha256_url: Option<String>,
    pub html_url: String,
    pub is_newer: bool,
}

#[derive(Debug, Clone)]
pub struct UpdateProgress {
    pub fraction: f32,
    pub stage: String,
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

#[derive(Debug, Clone)]
pub struct ResidualDataItem {
    pub label_es: &'static str,
    pub label_en: &'static str,
    pub path: PathBuf,
    pub size_bytes: u64,
}

fn dir_size_bytes(path: &Path) -> u64 {
    if path.is_file() {
        return std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    }
    let mut total = 0u64;
    if let Ok(entries) = std::fs::read_dir(path) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_symlink() {
                continue;
            }
            if p.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else if let Ok(m) = e.metadata() {
                total = total.saturating_add(m.len());
            }
        }
    }
    total
}

pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Detects residual application directories (config, cache, previous jobs, updater temp files).
/// Never touches developer build caches or user-saved HTML/PDF files.
pub fn detect_residual_app_data() -> Vec<ResidualDataItem> {
    let mut items = Vec::new();
    let mut seen = Vec::<PathBuf>::new();
    let mut push_if_exists = |label_es: &'static str, label_en: &'static str, p: PathBuf| {
        if !p.exists() {
            return;
        }
        let canon = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if seen.contains(&canon) {
            return;
        }
        seen.push(canon);
        let size_bytes = dir_size_bytes(&p);
        items.push(ResidualDataItem {
            label_es,
            label_en,
            path: p,
            size_bytes,
        });
    };

    if let Some(proj) = directories::ProjectDirs::from("org", "TraductorPDFaHTML", "TraductorPDFaHTML")
    {
        push_if_exists(
            "Configuración y preferencias",
            "Configuration & preferences",
            proj.config_dir().to_path_buf(),
        );
        push_if_exists(
            "Caché y trabajos previos",
            "Cache & previous jobs",
            proj.cache_dir().to_path_buf(),
        );
        push_if_exists(
            "Datos locales de la app",
            "Local app data",
            proj.data_local_dir().to_path_buf(),
        );
    }

    let tmp = std::env::temp_dir();
    push_if_exists(
        "Temporales de actualización",
        "Updater temporary files",
        tmp.join("traductor-pdf-a-html-update"),
    );
    push_if_exists(
        "Script temporal de instalación",
        "Temporary installer runner",
        tmp.join("traductor-pdf-a-html-setup-runner"),
    );

    items
}

fn remove_residual_app_data_dirs() -> usize {
    let mut removed = 0usize;
    for item in detect_residual_app_data() {
        let ok = if item.path.is_dir() {
            std::fs::remove_dir_all(&item.path).is_ok()
        } else {
            std::fs::remove_file(&item.path).is_ok()
        };
        if ok {
            removed += 1;
        }
    }
    removed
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
    let apps_dir = xdg_data_home_dir()?.join("applications");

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
        .stdin(std::process::Stdio::null())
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
    let asset_size = app_asset["size"].as_u64().filter(|&s| s > 0);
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
        asset_size,
        download_url,
        sha256_url,
        html_url,
        is_newer,
    })
}

fn xdg_data_home_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME") {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))
}

fn canonical_desktop_path() -> Option<PathBuf> {
    xdg_data_home_dir().map(|d| d.join("applications/appimage-setup-traductor-pdf-a-html.desktop"))
}

fn is_traductor_desktop_entry(path: &Path, content: &str) -> bool {
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    if fname.contains("traductor-pdf-a-html") || fname.contains("traductor_pdf_a_html") {
        return true;
    }
    let lower = content.to_lowercase();
    lower.contains("startupwmclass=traductor-pdf-a-html")
        || lower.contains("traductor_pdf_a_html")
        || lower.contains("traductor-pdf-a-html")
        || lower.contains("name=traductor pdf a html")
}

/// Guarantees that GNOME's `.desktop` launcher points strictly to `installed_bin`
/// (`Exec=`, `X-AppImage-Setup-Path=`, `X-AppImage-Setup-File=`, `X-AppImage-Version=`),
/// removes any duplicate/stale `.desktop` files for older versions, and refreshes the
/// desktop database so GNOME immediately launches the new version.
pub fn sync_desktop_launcher(
    installed_bin: &Path,
    version_hint: Option<&str>,
    lang: UiLanguage,
) -> Result<PathBuf, String> {
    if !installed_bin.is_file() {
        return Err(format!(
            "{}: {}",
            t(
                lang,
                "No se encontró la AppImage instalada para actualizar el lanzador",
                "Could not find the installed AppImage to update the launcher"
            ),
            installed_bin.display()
        ));
    }

    let xdg_data = xdg_data_home_dir().ok_or_else(|| {
        t(
            lang,
            "No se pudo determinar ~/.local/share para el lanzador .desktop.",
            "Could not determine ~/.local/share for the .desktop launcher.",
        )
        .to_string()
    })?;
    let apps_dir = xdg_data.join("applications");
    let icons_dir = xdg_data.join("icons/appimage-setup");
    std::fs::create_dir_all(&apps_dir).map_err(|e| {
        format!(
            "{}: {e}",
            t(
                lang,
                "No se pudo crear la carpeta de lanzadores",
                "Could not create desktop launchers directory"
            )
        )
    })?;

    let desktop_file = apps_dir.join("appimage-setup-traductor-pdf-a-html.desktop");
    let existing_content = std::fs::read_to_string(&desktop_file).unwrap_or_default();

    let file_name = installed_bin
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Traductor_PDF_a_HTML.AppImage");
    let expected_exec = format!("\"{}\" %f", installed_bin.display());
    let expected_path = installed_bin.display().to_string();

    let resolved_version = version_hint
        .map(|v| v.trim().trim_start_matches(['v', 'V']).to_string())
        .filter(|v| !v.is_empty())
        .or_else(|| extract_version_from_filename(file_name))
        .or_else(|| desktop_key(&existing_content, "X-AppImage-Version"));

    let existing_icon = desktop_key(&existing_content, "Icon").filter(|i| Path::new(i).is_file());
    let icon_val = existing_icon
        .or_else(|| {
            let svg = icons_dir.join("traductor-pdf-a-html.svg");
            svg.is_file().then(|| svg.display().to_string())
        })
        .or_else(|| {
            let png = icons_dir.join("traductor-pdf-a-html.png");
            png.is_file().then(|| png.display().to_string())
        })
        .unwrap_or_else(|| "traductor-pdf-a-html".to_string());

    let comment = desktop_key(&existing_content, "Comment").unwrap_or_else(|| {
        "Traduce libros y documentos PDF a HTML autocontenidos con temas personalizables"
            .to_string()
    });
    let categories =
        desktop_key(&existing_content, "Categories").unwrap_or_else(|| "Office;".to_string());
    let mime_type = desktop_key(&existing_content, "MimeType")
        .unwrap_or_else(|| "application/pdf;".to_string());

    let needs_rewrite = desktop_key(&existing_content, "Exec").as_deref()
        != Some(expected_exec.as_str())
        || desktop_key(&existing_content, "X-AppImage-Setup-Path").as_deref()
            != Some(expected_path.as_str())
        || desktop_key(&existing_content, "X-AppImage-Setup-File").as_deref() != Some(file_name)
        || (resolved_version.is_some()
            && desktop_key(&existing_content, "X-AppImage-Version") != resolved_version)
        || desktop_key(&existing_content, "StartupWMClass").as_deref()
            != Some("traductor-pdf-a-html");

    if needs_rewrite {
        let mut out = String::with_capacity(512);
        out.push_str("[Desktop Entry]\n");
        out.push_str("Type=Application\n");
        out.push_str("Name=Traductor PDF a HTML\n");
        out.push_str(&format!("Comment={comment}\n"));
        out.push_str(&format!("Exec={expected_exec}\n"));
        out.push_str(&format!("Icon={icon_val}\n"));
        out.push_str(&format!("Categories={categories}\n"));
        out.push_str(&format!("MimeType={mime_type}\n"));
        out.push_str("Terminal=false\n");
        out.push_str("StartupNotify=true\n");
        out.push_str("StartupWMClass=traductor-pdf-a-html\n");
        if let Some(ver) = &resolved_version {
            out.push_str(&format!("X-AppImage-Version={ver}\n"));
        }
        out.push_str("X-AppImage-Setup=true\n");
        out.push_str(&format!("X-AppImage-Setup-File={file_name}\n"));
        out.push_str(&format!("X-AppImage-Setup-Path={expected_path}\n"));

        let tmp = apps_dir.join(format!(
            "appimage-setup-traductor-pdf-a-html.desktop.tmp.{}",
            std::process::id()
        ));
        std::fs::write(&tmp, &out).map_err(|e| {
            format!(
                "{}: {e}",
                t(
                    lang,
                    "No se pudo escribir el lanzador .desktop actualizado",
                    "Failed to write updated .desktop launcher"
                )
            )
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644));
        }
        std::fs::rename(&tmp, &desktop_file).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!(
                "{}: {e}",
                t(
                    lang,
                    "No se pudo reemplazar el lanzador .desktop de GNOME",
                    "Failed to replace GNOME .desktop launcher"
                )
            )
        })?;
    }

    // Remove any duplicate/stale .desktop files pointing to older versions
    let canon_main = std::fs::canonicalize(&desktop_file).unwrap_or_else(|_| desktop_file.clone());
    if let Ok(entries) = std::fs::read_dir(&apps_dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("desktop") {
                continue;
            }
            let canon_p = std::fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
            if canon_p == canon_main {
                continue;
            }
            if let Ok(txt) = std::fs::read_to_string(&p) {
                if is_traductor_desktop_entry(&p, &txt) {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }

    // Refresh desktop & icon databases so GNOME immediately sees the updated launcher
    if let Some(bin) = crate::detect::find_binary("update-desktop-database") {
        let _ = std::process::Command::new(bin)
            .arg(&apps_dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    let hicolor = xdg_data.join("icons/hicolor");
    if hicolor.is_dir() {
        if let Some(bin) = crate::detect::find_binary("gtk-update-icon-cache") {
            let _ = std::process::Command::new(bin)
                .args(["-q", "-t"])
                .arg(&hicolor)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }

    // Final verification: assert the on-disk launcher truly points to the new AppImage
    let verified = std::fs::read_to_string(&desktop_file).unwrap_or_default();
    let exec_ok = desktop_key(&verified, "Exec")
        .and_then(|e| parse_exec_path(&e))
        .map(|p| p == installed_bin)
        .unwrap_or(false);
    let path_ok = desktop_key(&verified, "X-AppImage-Setup-Path")
        .map(|p| PathBuf::from(p) == installed_bin)
        .unwrap_or(false);
    if !exec_ok || !path_ok {
        return Err(format!(
            "{} ({})",
            t(
                lang,
                "El lanzador .desktop de GNOME no apunta a la nueva versión",
                "GNOME .desktop launcher does not point to the new version"
            ),
            desktop_file.display()
        ));
    }

    Ok(desktop_file)
}

pub async fn install_appimage_file(
    appimage_path: &Path,
    move_file: bool,
    version_hint: Option<&str>,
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

    let out = tokio::time::timeout(Duration::from_secs(90), cmd.output())
        .await
        .map_err(|_| {
            t(
                lang,
                "Tiempo de espera agotado ejecutando appimage-setup (90 s).",
                "Timed out waiting for appimage-setup (90 s).",
            )
            .to_string()
        })?
        .map_err(|e| {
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
        if !bin.is_file() {
            return Err(format!(
                "{} ({})",
                t(
                    lang,
                    "appimage-setup terminó pero la nueva AppImage no apareció en ~/AppImages",
                    "appimage-setup exited but the new AppImage was not found in ~/AppImages"
                ),
                bin.display()
            ));
        }
        bin
    } else {
        appimage_path.to_path_buf()
    };

    // Always verify/sync GNOME's .desktop launcher so Exec= and X-AppImage-Version
    // can never stay pinned to an older version.
    if canonical_desktop_path().is_some() {
        sync_desktop_launcher(&installed_bin, version_hint, lang)?;
    }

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

pub async fn uninstall_installed_app(
    remove_residual_data: bool,
    lang: UiLanguage,
) -> Result<String, String> {
    let exec_bin = prepare_setup_runner(lang)?;
    let mut cmd = clean_command(&exec_bin);
    cmd.arg("--uninstall").arg("Traductor PDF a HTML");
    if remove_residual_data {
        cmd.arg("--purge");
    }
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

    if remove_residual_data {
        let _ = remove_residual_app_data_dirs();
        Ok(t(
            lang,
            "Aplicación y datos residuales eliminados correctamente.",
            "Application and residual data removed successfully.",
        )
        .to_string())
    } else {
        Ok(t(
            lang,
            "Aplicación desinstalada del menú y de ~/AppImages (se conservaron configuración y caché).",
            "Application uninstalled from the system menu and ~/AppImages (config and cache preserved).",
        )
        .to_string())
    }
}

/// Zero-rate-limit fallback when `api.github.com` returns 403/429: resolves
/// `https://github.com/{slug}/releases/latest` redirect to get the latest tag
/// and extracts the `.AppImage` asset link from GitHub's expanded_assets HTML.
async fn check_github_release_web_fallback(
    http: &Client,
    slug: &str,
    baseline_version: &str,
    ua: &str,
    lang: UiLanguage,
) -> Option<ReleaseInfo> {
    let web_url = format!("https://github.com/{slug}/releases/latest");
    let resp = http.get(&web_url).header("User-Agent", ua).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let final_url = resp.url().as_str().to_string();
    let tag = final_url.rsplit("/releases/tag/").next()?.trim().to_string();
    if tag.is_empty() || tag.contains('/') || tag.starts_with("http") {
        return None;
    }

    let assets_url = format!("https://github.com/{slug}/releases/expanded_assets/{tag}");
    let assets_html = http
        .get(&assets_url)
        .header("User-Agent", ua)
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;

    let href_re = regex::Regex::new(r#"href="(/[^"]+/releases/download/[^"]+)""#).ok()?;
    let mut app_href: Option<String> = None;
    let mut sha_hrefs: Vec<String> = Vec::new();
    for cap in href_re.captures_iter(&assets_html) {
        let href = &cap[1];
        let lower = href.to_lowercase();
        if lower.ends_with(".appimage") {
            if app_href.is_none() || lower.contains("x86_64") {
                app_href = Some(href.to_string());
            }
        } else if lower.ends_with(".appimage.sha256") {
            sha_hrefs.push(href.to_string());
        }
    }

    let app_rel = app_href?;
    let asset_name = app_rel.rsplit('/').next().unwrap_or("app.AppImage").to_string();
    let sha_suffix = format!("{asset_name}.sha256");
    let sha256_url = sha_hrefs
        .into_iter()
        .find(|h| h.ends_with(&sha_suffix))
        .map(|h| format!("https://github.com{h}"));
    let _ = lang;
    Some(ReleaseInfo {
        is_newer: is_newer_version(&tag, baseline_version),
        tag,
        asset_name,
        asset_size: None,
        download_url: format!("https://github.com{app_rel}"),
        sha256_url,
        html_url: final_url,
    })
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

    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        if let Some(info) =
            check_github_release_web_fallback(&http, &slug, baseline_version, &ua, lang).await
        {
            return Ok(info);
        }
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

fn format_download_progress(
    downloaded: u64,
    total_bytes: Option<u64>,
    started: Instant,
    tag: &str,
    lang: UiLanguage,
) -> UpdateProgress {
    let elapsed = started.elapsed().as_secs_f64().max(0.05);
    let speed_mb = (downloaded as f64 / (1024.0 * 1024.0)) / elapsed;
    let dl_mb = downloaded as f64 / (1024.0 * 1024.0);
    let (fraction, stage) = if let Some(tot) = total_bytes.filter(|&n| n > 0) {
        let ratio = (downloaded as f64 / tot as f64).clamp(0.0, 1.0) as f32;
        let tot_mb = tot as f64 / (1024.0 * 1024.0);
        (
            0.05 + 0.77 * ratio,
            format!(
                "{} {} — {:.1} / {:.1} MB ({:.1} MB/s)",
                t(lang, "Descargando", "Downloading"),
                tag,
                dl_mb,
                tot_mb,
                speed_mb
            ),
        )
    } else {
        (
            0.45,
            format!(
                "{} {} — {:.1} MB ({:.1} MB/s)",
                t(lang, "Descargando", "Downloading"),
                tag,
                dl_mb,
                speed_mb
            ),
        )
    };
    UpdateProgress { fraction, stage }
}

async fn download_file_with_curl<F>(
    curl_bin: &Path,
    url: &str,
    dst_file: &Path,
    total_bytes: Option<u64>,
    tag: &str,
    token: Option<&str>,
    cancel: &CancelSignal,
    on_progress: &F,
    lang: UiLanguage,
) -> Result<u64, String>
where
    F: Fn(UpdateProgress) + Send + Sync,
{
    let mut cmd = Command::new(curl_bin);
    cmd.kill_on_drop(true)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .arg("-fSL")
        .arg("--connect-timeout")
        .arg("20")
        .arg("--speed-time")
        .arg("25")
        .arg("--speed-limit")
        .arg("10240")
        .arg("-H")
        .arg("User-Agent: Traductor-PDF-a-HTML-Updater")
        .arg("-o")
        .arg(dst_file);
    if let Some(tok) = token {
        cmd.arg("-H").arg(format!("Authorization: Bearer {tok}"));
    }
    cmd.arg(url);

    let mut child = cmd.spawn().map_err(|e| format!("curl spawn: {e}"))?;
    let started = Instant::now();
    let mut last_bytes = 0u64;

    loop {
        if cancel.is_cancelled() {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err(t(lang, "Actualización cancelada.", "Update cancelled.").to_string());
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|e| format!("curl wait: {e}"))?
        {
            if !status.success() {
                let mut err_buf = String::new();
                if let Some(mut se) = child.stderr.take() {
                    use tokio::io::AsyncReadExt;
                    let _ = se.read_to_string(&mut err_buf).await;
                }
                return Err(format!(
                    "{} ({})",
                    t(lang, "Descarga fallida con curl", "Download failed with curl"),
                    err_buf.trim()
                ));
            }
            let final_size = std::fs::metadata(dst_file).map(|m| m.len()).unwrap_or(0);
            let tot_mb = final_size as f64 / (1024.0 * 1024.0);
            on_progress(UpdateProgress {
                fraction: 0.82,
                stage: format!(
                    "{} {} — {:.1} MB",
                    t(lang, "Descargado", "Downloaded"),
                    tag,
                    tot_mb
                ),
            });
            return Ok(final_size);
        }

        let downloaded = std::fs::metadata(dst_file).map(|m| m.len()).unwrap_or(0);
        if downloaded > last_bytes {
            last_bytes = downloaded;
            on_progress(format_download_progress(
                downloaded,
                total_bytes,
                started,
                tag,
                lang,
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

pub async fn download_and_install_release<F>(
    info: &ReleaseInfo,
    previous_installed: Option<&InstalledAppInfo>,
    cancel: &CancelSignal,
    on_progress: &F,
    lang: UiLanguage,
) -> Result<(PathBuf, String), String>
where
    F: Fn(UpdateProgress) + Send + Sync,
{
    let http = Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(30))
        .tcp_nodelay(true)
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

    on_progress(UpdateProgress {
        fraction: 0.04,
        stage: format!(
            "{} {}...",
            t(lang, "Conectando para descargar", "Connecting to download"),
            info.tag
        ),
    });

    let dst_file = tmp_dir.join(&info.asset_name);

    // Prefer system `curl` (Happy Eyeballs IPv4/IPv6 + HTTP/2 -> 25-75 MB/s on GitHub CDN);
    // fall back seamlessly to streamed `reqwest` if `curl` is not installed.
    let downloaded: u64 = if let Some(curl_bin) = crate::detect::find_binary("curl") {
        let dl_res = download_file_with_curl(
            &curl_bin,
            &info.download_url,
            &dst_file,
            info.asset_size,
            &info.tag,
            token.as_deref(),
            cancel,
            on_progress,
            lang,
        )
        .await;
        match dl_res {
            Ok(n) => n,
            Err(e) => {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(e);
            }
        }
    } else {
        let mut dl_req = http
            .get(&info.download_url)
            .header("User-Agent", "Traductor-PDF-a-HTML-Updater");
        if let Some(tok) = token.as_deref() {
            dl_req = dl_req.bearer_auth(tok);
        }
        let mut resp = dl_req.send().await.map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            format!(
                "{} {}: {e}",
                t(lang, "Error descargando", "Error downloading"),
                info.asset_name
            )
        })?;
        if !resp.status().is_success() {
            let st = resp.status();
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return Err(format!(
                "{} (HTTP {st})",
                t(lang, "Descarga fallida", "Download failed")
            ));
        }

        let total_bytes = resp
            .content_length()
            .filter(|&n| n > 0)
            .or(info.asset_size);

        let file = std::fs::File::create(&dst_file).map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            format!(
                "{}: {e}",
                t(
                    lang,
                    "Error creando archivo temporal",
                    "Error creating temporary file"
                )
            )
        })?;
        let mut writer = std::io::BufWriter::with_capacity(64 * 1024, file);
        let mut dl_count: u64 = 0;
        let started = Instant::now();
        let mut last_emit = Instant::now() - Duration::from_secs(1);

        loop {
            if cancel.is_cancelled() {
                drop(writer);
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return Err(t(lang, "Actualización cancelada.", "Update cancelled.").to_string());
            }
            let next_chunk = resp.chunk().await.map_err(|e| {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                format!(
                    "{}: {e}",
                    t(lang, "Error leyendo descarga", "Error reading download")
                )
            })?;
            let Some(chunk) = next_chunk else {
                break;
            };
            writer.write_all(&chunk).map_err(|e| {
                let _ = std::fs::remove_dir_all(&tmp_dir);
                format!(
                    "{}: {e}",
                    t(
                        lang,
                        "Error guardando descarga temporal",
                        "Error saving temporary download"
                    )
                )
            })?;
            dl_count = dl_count.saturating_add(chunk.len() as u64);

            if last_emit.elapsed() >= Duration::from_millis(110) {
                last_emit = Instant::now();
                on_progress(format_download_progress(
                    dl_count,
                    total_bytes,
                    started,
                    &info.tag,
                    lang,
                ));
            }
        }

        writer.flush().map_err(|e| {
            let _ = std::fs::remove_dir_all(&tmp_dir);
            format!(
                "{}: {e}",
                t(
                    lang,
                    "Error finalizando archivo descargado",
                    "Error finalizing downloaded file"
                )
            )
        })?;
        drop(writer);
        dl_count
    };

    let mut head_bytes = [0u8; 4];
    let head_ok = std::fs::File::open(&dst_file)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head_bytes))
        .is_ok();
    if !head_ok || !is_valid_elf_bytes(&head_bytes) || downloaded == 0 {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(t(
            lang,
            "El archivo descargado no es una AppImage ejecutable válida.",
            "The downloaded file is not a valid executable AppImage.",
        )
        .to_string());
    }

    if let Some(sha_url) = &info.sha256_url {
        on_progress(UpdateProgress {
            fraction: 0.84,
            stage: t(
                lang,
                "Verificando integridad SHA-256...",
                "Verifying SHA-256 checksum...",
            )
            .to_string(),
        });
        let mut sha_req = http
            .get(sha_url)
            .timeout(Duration::from_secs(20))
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
                        .stdin(std::process::Stdio::null())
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

    if cancel.is_cancelled() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return Err(t(lang, "Actualización cancelada.", "Update cancelled.").to_string());
    }

    on_progress(UpdateProgress {
        fraction: 0.90,
        stage: format!(
            "{} {}...",
            t(
                lang,
                "Instalando, actualizando lanzador GNOME y eliminando versión previa",
                "Installing, updating GNOME launcher, and removing previous version"
            ),
            info.tag
        ),
    });

    let install_res = install_appimage_file(&dst_file, true, Some(&info.tag), lang).await;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    let (new_appimage, _) = install_res?;

    // Defensive cleanup: ensure any previously installed AppImage in ~/AppImages is removed.
    if let Some(prev) = previous_installed {
        remove_old_installed_appimage(&prev.appimage_path, &new_appimage);
    }
    if let Some(running_app) = current_appimage_path() {
        remove_old_installed_appimage(&running_app, &new_appimage);
    }

    on_progress(UpdateProgress {
        fraction: 1.0,
        stage: format!(
            "{} {}. {}",
            t(lang, "Actualizado a", "Updated to"),
            info.tag,
            t(lang, "Reiniciando aplicación...", "Restarting application...")
        ),
    });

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

/// Silent startup check: returns `Some(ReleaseInfo)` only when GitHub has a
/// strictly newer release than the running or installed version. Returns `None`
/// when already up to date, offline, or on any error so nothing is shown.
pub async fn check_startup_update(
    repo: &str,
    running_version: &str,
    installed: Option<InstalledAppInfo>,
    lang: UiLanguage,
) -> Option<ReleaseInfo> {
    let rel = check_github_release(repo, running_version, lang).await.ok()?;
    let installed_older = installed
        .as_ref()
        .and_then(|i| i.version.as_deref())
        .map(|v| is_newer_version(&rel.tag, v))
        .unwrap_or(false);
    if rel.is_newer || installed_older {
        Some(rel)
    } else {
        None
    }
}

/// One-click update flow: checks GitHub Releases against installed/running version
/// (or reuses a release already discovered at startup), streams the download with
/// live progress, verifies ELF + SHA-256, installs the new AppImage, updates GNOME's
/// `.desktop` launcher, removes any previous version, and returns the path to relaunch.
pub async fn check_and_update_from_github<F>(
    repo: &str,
    running_version: &str,
    installed: Option<InstalledAppInfo>,
    known_release: Option<ReleaseInfo>,
    cancel: &CancelSignal,
    on_progress: F,
    lang: UiLanguage,
) -> Result<UpdateOutcome, String>
where
    F: Fn(UpdateProgress) + Send + Sync,
{
    let installed_ver = installed.as_ref().and_then(|i| i.version.as_deref());
    let baseline = installed_ver.unwrap_or(running_version);
    let rel = if let Some(mut pre) = known_release {
        pre.is_newer = is_newer_version(&pre.tag, baseline);
        pre
    } else {
        on_progress(UpdateProgress {
            fraction: 0.02,
            stage: t(
                lang,
                "Comprobando GitHub Releases...",
                "Checking GitHub Releases...",
            )
            .to_string(),
        });
        check_github_release(repo, baseline, lang).await?
    };
    let need_install =
        rel.is_newer || (installed.is_none() && is_newer_version(&rel.tag, running_version));

    if need_install {
        let (new_path, message) = download_and_install_release(
            &rel,
            installed.as_ref(),
            cancel,
            &on_progress,
            lang,
        )
        .await?;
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

    let remote_tag = rel.tag.trim();
    let baseline_clean = baseline.trim().trim_start_matches(['v', 'V']);
    let remote_clean = remote_tag.trim_start_matches(['v', 'V']);
    let message = if baseline_clean == remote_clean {
        format!(
            "{} (v{baseline_clean}).",
            t(
                lang,
                "Ya tienes la última versión",
                "You already have the latest version"
            )
        )
    } else {
        format!(
            "{} (local v{baseline_clean} · GitHub {remote_tag}).",
            t(
                lang,
                "Ya tienes la última versión",
                "You already have the latest version"
            )
        )
    };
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

    #[test]
    fn test_format_bytes_human() {
        assert_eq!(format_bytes_human(512), "512 B");
        assert_eq!(format_bytes_human(2048), "2 KB");
        assert_eq!(format_bytes_human(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn test_sync_desktop_launcher_replaces_old_version_and_duplicates() {
        let tmp = std::env::temp_dir().join(format!(
            "traductor-desktop-sync-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let xdg = tmp.join("xdg");
        let apps = xdg.join("applications");
        let icons = xdg.join("icons/appimage-setup");
        let appdir = tmp.join("AppImages");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(&icons).unwrap();
        std::fs::create_dir_all(&appdir).unwrap();

        let new_bin = appdir.join("Traductor_PDF_a_HTML-v1.7.5-x86_64.AppImage");
        std::fs::write(&new_bin, b"\x7fELFdummy").unwrap();
        std::fs::write(icons.join("traductor-pdf-a-html.svg"), "<svg/>").unwrap();

        // Simulate stale main .desktop pointing to old v1.7.2 + duplicate launcher
        let main_desktop = apps.join("appimage-setup-traductor-pdf-a-html.desktop");
        std::fs::write(
            &main_desktop,
            "[Desktop Entry]\nType=Application\nName=Traductor PDF a HTML\nExec=\"/old/Traductor_PDF_a_HTML-v1.7.2-x86_64.AppImage\" %f\nX-AppImage-Version=1.7.2\nX-AppImage-Setup-Path=/old/Traductor_PDF_a_HTML-v1.7.2-x86_64.AppImage\n",
        )
        .unwrap();
        let dup_desktop = apps.join("appimage-setup-traductor_pdf_a_html.desktop");
        std::fs::write(
            &dup_desktop,
            "[Desktop Entry]\nType=Application\nName=Traductor PDF a HTML\nExec=\"/old/Traductor_PDF_a_HTML-v1.7.0-x86_64.AppImage\"\n",
        )
        .unwrap();

        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        std::env::set_var("XDG_DATA_HOME", &xdg);
        let res = sync_desktop_launcher(&new_bin, Some("v1.7.5"), UiLanguage::Es);
        if let Some(prev) = prev_xdg {
            std::env::set_var("XDG_DATA_HOME", prev);
        } else {
            std::env::remove_var("XDG_DATA_HOME");
        }

        let updated = res.expect("sync_desktop_launcher should succeed");
        let content = std::fs::read_to_string(&updated).unwrap();
        assert!(content.contains(&format!("Exec=\"{}\" %f", new_bin.display())));
        assert!(content.contains(&format!("X-AppImage-Setup-Path={}", new_bin.display())));
        assert!(content.contains("X-AppImage-Setup-File=Traductor_PDF_a_HTML-v1.7.5-x86_64.AppImage"));
        assert!(content.contains("X-AppImage-Version=1.7.5"));
        assert!(content.contains("StartupWMClass=traductor-pdf-a-html"));
        assert!(!dup_desktop.exists(), "Stale duplicate launcher should be removed");

        let _ = std::fs::remove_dir_all(&tmp);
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
