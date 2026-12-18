use std::{sync::Mutex, time::Duration};

use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::overlay::{Action, queue_action};

const RELEASES: &str = "https://github.com/gustawalk/tanuki/releases";

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Idle,
    Checking,
    Current,
    Available,
    Downloading,
    Installing,
    DownloadOpened,
    Failed,
}

#[derive(Clone, Serialize)]
pub struct UpdateView {
    current_version: String,
    tauri_version: &'static str,
    appimage: bool,
    status: Status,
    version: Option<String>,
    notes: Option<String>,
    release_notes: String,
    progress: Option<u8>,
    error: Option<String>,
    direct_deb: bool,
}

pub struct Updates {
    view: UpdateView,
    available: Option<Update>,
}

pub type Managed = Mutex<Updates>;

impl Updates {
    pub fn new(app: &AppHandle) -> Self {
        let version = app.package_info().version.to_string();
        let release_notes = installed_release_notes(&version);
        Self {
            view: UpdateView {
                current_version: version,
                tauri_version: tauri::VERSION,
                appimage: std::env::var_os("APPIMAGE").is_some(),
                status: Status::Idle,
                version: None,
                notes: None,
                release_notes,
                progress: None,
                error: None,
                direct_deb: false,
            },
            available: None,
        }
    }

    pub fn view(&self) -> UpdateView {
        self.view.clone()
    }
}

fn deb_download(update: &Update) -> Option<&str> {
    if !cfg!(target_os = "linux") { return None; }
    let url = update.raw_json.get("downloads")?.get("deb")?.as_str()?;
    let file = url.strip_prefix(&format!("{RELEASES}/download/v{}/", update.version))?;
    (file.ends_with(".deb")
        && file
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')))
    .then_some(url)
}

#[cfg(windows)]
fn open_download(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let url: Vec<u16> = url.encode_utf16().chain(Some(0)).collect();
    let result = unsafe {
        ShellExecuteW(std::ptr::null_mut(), std::ptr::null(), url.as_ptr(), std::ptr::null(),
            std::ptr::null(), SW_SHOWNORMAL)
    };
    if result as usize > 32 { Ok(()) } else { Err("Could not open the release page.".into()) }
}

#[cfg(target_os = "linux")]
fn open_download(url: &str) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("Could not open the download: {error}"))
}

fn program(name: &str) -> Option<String> {
    ["/usr/bin", "/usr/sbin", "/bin", "/sbin"]
        .iter()
        .map(|directory| std::path::Path::new(directory).join(name))
        .find(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
}

fn download_deb(url: &str, path: &std::path::Path) -> Result<(), String> {
    let curl = program("curl").ok_or("curl is required to download Debian packages.")?;
    let status = std::process::Command::new(curl)
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--tlsv1.2",
            "--connect-timeout",
            "15",
            "--max-time",
            "300",
            "--output",
        ])
        .arg(path)
        .arg(url)
        .status()
        .map_err(|error| format!("Could not start the download: {error}"))?;
    if !status.success() {
        return Err("Could not download the update package.".into());
    }
    let mut magic = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut file| std::io::Read::read_exact(&mut file, &mut magic))
        .map_err(|error| format!("Could not read the update package: {error}"))?;
    if &magic != b"!<arch>\n" {
        return Err("The downloaded file is not a Debian package.".into());
    }
    Ok(())
}

fn install_deb(path: &std::path::Path) -> Result<(), String> {
    let pkexec =
        program("pkexec").ok_or("PolicyKit (pkexec) is required to install Debian packages.")?;
    let mut command = std::process::Command::new(pkexec);
    if let Some(apt_get) = program("apt-get") {
        command
            .arg(apt_get)
            .args(["install", "--yes", "--no-install-recommends"])
            .arg(path);
    } else if let Some(dpkg) = program("dpkg") {
        command.arg(dpkg).arg("--install").arg(path);
    } else {
        return Err("Neither apt-get nor dpkg is available to install the update.".into());
    }
    let status = command
        .status()
        .map_err(|error| format!("Could not start the system installer: {error}"))?;
    if status.success() {
        return Ok(());
    }
    Err(match status.code() {
        Some(126 | 127) => "Installation was cancelled or not authorized.".into(),
        _ => "The system installer could not install the update.".into(),
    })
}

fn installed_release_notes(version: &str) -> String {
    let heading = format!("## [{version}]");
    include_str!("../../CHANGELOG.md")
        .lines()
        .skip_while(|line| *line != heading)
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

fn busy(status: Status) -> bool {
    matches!(
        status,
        Status::Checking | Status::Downloading | Status::Installing
    )
}

pub fn startup(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = check(&app).await;
    });
}

async fn check(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<Managed>();
    {
        let mut updates = state.lock().unwrap();
        if busy(updates.view.status) {
            return Ok(());
        }
        updates.view.status = Status::Checking;
        updates.view.error = None;
        updates.view.progress = None;
    }
    let result = async {
        app.updater_builder()
            .timeout(Duration::from_secs(10))
            .build()?
            .check()
            .await
    }
    .await;
    let mut updates = state.lock().unwrap();
    match result {
        Ok(Some(update)) => {
            let newly_available = updates.view.version.as_ref() != Some(&update.version);
            updates.view.status = Status::Available;
            updates.view.version = Some(update.version.clone());
            updates.view.notes = update
                .body
                .as_deref()
                .map(|body| body.chars().take(4000).collect());
            updates.view.direct_deb = matches!(
                tauri::utils::platform::bundle_type(),
                Some(tauri::utils::config::BundleType::Deb)
            ) && deb_download(&update).is_some()
                && program("pkexec").is_some()
                && (program("apt-get").is_some() || program("dpkg").is_some());
            if newly_available {
                queue_action(Action::UpdateAvailable(update.version.clone()));
            }
            updates.available = Some(update);
            Ok(())
        }
        Ok(None) => {
            updates.view.status = Status::Current;
            updates.view.version = None;
            updates.view.notes = None;
            updates.view.direct_deb = false;
            updates.available = None;
            Ok(())
        }
        Err(error) => {
            eprintln!("tanuki: update check failed: {error}");
            updates.view.status = if updates.available.is_some() {
                Status::Available
            } else {
                Status::Failed
            };
            if updates.available.is_none() {
                updates.view.version = None;
                updates.view.notes = None;
                updates.view.direct_deb = false;
            }
            updates.view.error =
                Some(match error {
                    tauri_plugin_updater::Error::ReleaseNotFound => "The updater could not access the release manifest. Check that the latest release includes a publicly downloadable latest.json. For a private release, open GitHub and sign in to download the package.".into(),
                    other => format!("Could not check for updates: {other}"),
                });
            Ok(())
        }
    }
}

#[tauri::command]
pub async fn check_app_update(app: AppHandle) -> Result<(), String> {
    check(&app).await
}

#[tauri::command]
pub async fn download_app_update(app: AppHandle) -> Result<(), String> {
    let state = app.state::<Managed>();
    let update = {
        let mut updates = state.lock().unwrap();
        if !matches!(
            updates.view.status,
            Status::Available | Status::DownloadOpened
        ) {
            return Err("Check for an available update first.".into());
        }
        let update = updates.available.clone().ok_or("No update is available.")?;
        let signed_installer = updates.view.appimage || cfg!(windows);
        if !signed_installer && !updates.view.direct_deb {
            let release = format!("{RELEASES}/tag/v{}", update.version);
            open_download(&release)?;
            updates.view.status = Status::DownloadOpened;
            return Ok(());
        }
        if signed_installer && update.download_url.scheme() != "https" {
            return Err("The update download must use HTTPS.".into());
        }
        updates.view.status = Status::Downloading;
        updates.view.progress = signed_installer.then_some(0);
        updates.view.error = None;
        update
    };
    if cfg!(target_os = "linux") && !state.lock().unwrap().view.appimage {
        let url = deb_download(&update)
            .ok_or("The update does not include a Debian package.")?
            .to_owned();
        let install_app = app.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            let directory = tempfile::Builder::new()
                .prefix("tanuki-update-")
                .tempdir()
                .map_err(|error| format!("Could not prepare the download: {error}"))?;
            let package = directory.path().join("tanuki-update.deb");
            download_deb(&url, &package)?;
            install_app.state::<Managed>().lock().unwrap().view.status = Status::Installing;
            install_deb(&package)
        })
        .await;
        let error = match result {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error),
            Err(error) => Some(format!(
                "The system installer stopped unexpectedly: {error}"
            )),
        };
        if let Some(error) = error {
            eprintln!("tanuki: update installation failed: {error}");
            let mut updates = state.lock().unwrap();
            updates.view.status = Status::Available;
            updates.view.progress = None;
            updates.view.error = Some(error.clone());
            return Err(error);
        }
        app.restart();
    }
    let progress_app = app.clone();
    let install_app = app.clone();
    let mut downloaded = 0u64;
    let result = update
        .download_and_install(
            move |chunk, total| {
                downloaded = downloaded.saturating_add(chunk as u64);
                let percent = total
                    .filter(|total| *total > 0)
                    .map(|total| (downloaded.saturating_mul(100) / total).min(100) as u8);
                progress_app
                    .state::<Managed>()
                    .lock()
                    .unwrap()
                    .view
                    .progress = percent;
            },
            move || {
                let state = install_app.state::<Managed>();
                let mut updates = state.lock().unwrap();
                updates.view.status = Status::Installing;
                updates.view.progress = None;
            },
        )
        .await;
    if let Err(error) = result {
        eprintln!("tanuki: update installation failed: {error}");
        let mut updates = state.lock().unwrap();
        updates.view.status = Status::Available;
        updates.view.progress = None;
        let message = format!("Could not install the update: {error}");
        updates.view.error = Some(message.clone());
        return Err(message);
    }
    app.restart();
}

#[tauri::command]
pub fn open_app_releases(app: AppHandle) -> Result<(), String> {
    let state = app.state::<Managed>();
    let updates = state.lock().unwrap();
    let release = updates
        .available
        .as_ref()
        .map(|update| format!("{RELEASES}/tag/v{}", update.version));
    open_download(release.as_deref().unwrap_or(RELEASES))
}
