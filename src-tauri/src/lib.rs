mod facts;
mod ipc;
mod model;
mod overlay;
mod remote;
mod speech;
mod tray;

use glib::variant::ToVariant;
use gtk::{gdk, gio, glib};
use model::{
    Chatter, Deadline, IdleBehavior, Notice, Settings, Store, Theme, TrayIconStyle, command_time,
};
use overlay::{Action, MonitorInfo, Overlay};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    sync::Mutex,
    time::{Duration, Instant},
};
use tanuki_animation::{Ambient, Signals};
use tanuki_command::{
    CATALOG, Request, SAY_TOPICS, SayRotation, evaluate, format_json, run_custom, validate_custom,
};
use tanuki_event::{Event, Kind, Message, now, source_label};
use tanuki_pet::{Pet, Preview, State as PetState};
use tauri::{AppHandle, LogicalSize, Manager, RunEvent, Size, State, WebviewWindowBuilder};
use webkit2gtk::WebViewExt;

pub use ipc::send;

struct Candidate {
    pet: Pet,
    bytes: Vec<u8>,
}

struct AppData {
    store: Store,
    pet: Pet,
    pet_revision: u64,
    candidate: Option<Candidate>,
    preview_generation: u64,
    say: SayRotation,
    fact_history: facts::History,
    recent_jokes: std::collections::VecDeque<u32>,
    last_fact: Option<facts::Fact>,
    monitors: Vec<MonitorInfo>,
    route: &'static str,
    route_revision: u64,
    overlay_supported: bool,
    issue: Option<String>,
    last_activity: Instant,
    idle_delays: Option<(Duration, Duration)>,
}

impl AppData {
    fn mark_activity(&mut self) {
        self.last_activity = Instant::now();
        self.idle_delays = None;
    }
}

type Managed = Mutex<AppData>;

#[derive(Serialize)]
struct View {
    settings: Settings,
    monitors: Vec<MonitorInfo>,
    installed: Vec<String>,
    pet_name: String,
    inbox: Vec<Notice>,
    deadlines: Vec<Deadline>,
    route: &'static str,
    route_revision: u64,
    overlay_supported: bool,
    last_codex_event: Option<i64>,
    issue: Option<String>,
    catalog: &'static [tanuki_command::Entry],
    pet_revision: u64,
    say_topics: &'static [&'static str],
    last_fact: Option<facts::Fact>,
}

#[tauri::command]
fn view(data: State<'_, Managed>) -> View {
    let data = data.lock().unwrap();
    let saved = &data.store.saved;
    View {
        settings: saved.settings.clone(),
        monitors: data.monitors.clone(),
        installed: data.store.installed(),
        pet_name: data.pet.name.clone(),
        inbox: saved.inbox.iter().rev().cloned().collect(),
        deadlines: saved.deadlines.clone(),
        route: data.route,
        route_revision: data.route_revision,
        catalog: CATALOG,
        say_topics: &SAY_TOPICS,
        pet_revision: data.pet_revision,
        last_fact: data.last_fact.clone(),
        overlay_supported: data.overlay_supported,
        last_codex_event: saved
            .sessions
            .iter()
            .filter(|session| session.source == "codex")
            .map(|session| session.updated)
            .max(),
        issue: data.issue.clone(),
    }
}

#[derive(Deserialize)]
struct SettingsForm {
    monitor: String,
    size: i32,
    speed: f64,
    click_through: bool,
    hidden: bool,
    idle_sound: bool,
    idle_behavior: IdleBehavior,
    theme: Theme,
    tray_icon: Option<TrayIconStyle>,
    commands: Vec<tanuki_command::CustomCommand>,
}

#[tauri::command]
fn save_settings(data: State<'_, Managed>, form: SettingsForm) -> Result<(), String> {
    if !(48..=384).contains(&form.size)
        || !form.speed.is_finite()
        || !(0.25..=3.0).contains(&form.speed)
    {
        return Err("Choose a size from 48 to 384 px and a speed from 0.25× to 3×".into());
    }
    if !form.idle_behavior.valid() {
        return Err("Enter idle timings from 1 to 86,400 seconds. The maximum must be at least the minimum.".into());
    }
    validate_custom(&form.commands)?;
    let mut data = data.lock().unwrap();
    let mut next = data.store.saved.clone();
    let settings = &mut next.settings;
    if form.monitor != settings.monitor
        && !data
            .monitors
            .iter()
            .any(|monitor| monitor.id == form.monitor)
    {
        return Err("That monitor is no longer connected".into());
    }
    settings.monitor = form.monitor;
    settings.size = form.size;
    settings.speed = form.speed;
    settings.click_through = form.click_through;
    settings.hidden = form.hidden;
    settings.idle_sound = form.idle_sound;
    settings.idle_behavior = form.idle_behavior;
    settings.theme = form.theme;
    settings.tray_icon = form.tray_icon;
    settings.commands = form.commands;
    data.store.commit(next)?;
    data.mark_activity();
    overlay::update_completions(&data.store.saved.settings.commands);
    data.issue = None;
    Ok(())
}

#[tauri::command]
async fn copy_text(app: AppHandle, text: String) -> Result<(), String> {
    if text.len() > 4 * 1024 * 1024 || text.contains('\0') {
        return Err("The result cannot be copied".into());
    }
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let result = if gdk::Display::default().is_some() {
            gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(&text);
            Ok(())
        } else {
            Err("Clipboard unavailable".into())
        };
        let _ = sender.send(result);
    })
    .map_err(|err| err.to_string())?;
    receiver.await.map_err(|err| err.to_string())?
}

async fn clipboard_text(app: &AppHandle) -> Result<String, String> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        if gdk::Display::default().is_none() {
            let _ = sender.send(None);
            return;
        }
        gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).request_text(move |_, text| {
            let _ = sender.send(text.map(str::to_owned));
        });
    })
    .map_err(|err| err.to_string())?;
    tokio::time::timeout(Duration::from_secs(3), receiver)
        .await
        .map_err(|_| "Timed out reading the clipboard")?
        .ok()
        .flatten()
        .ok_or_else(|| "The clipboard has no text".into())
}

#[derive(Serialize)]
struct CommandResult {
    text: String,
    clipboard: Option<String>,
    copied: bool,
}

#[tauri::command]
async fn run_command(app: AppHandle, input: String) -> Result<CommandResult, String> {
    execute_command(app, input, false).await
}

async fn execute_command(
    app: AppHandle,
    input: String,
    quick: bool,
) -> Result<CommandResult, String> {
    let input = if quick && !input.trim_start().starts_with('/') {
        format!("/{}", input.trim_start())
    } else {
        input
    };
    let state = app.state::<Managed>();
    let request = {
        let mut data = state.lock().unwrap();
        data.mark_activity();
        evaluate(
            &input,
            &data.store.saved.settings.commands,
            chrono::Utc::now(),
        )?
    };
    let name = input.split_whitespace().next().unwrap_or_default();
    let mut auto_copy = quick
        && matches!(
            name,
            "/cpf" | "/cnpj" | "/uuid" | "/password" | "/hash" | "/base64" | "/json" | "/lorem"
        );
    let text = match request {
        Request::Text(text) => text,
        Request::Say(topic) => {
            let topic = state.lock().unwrap().say.next(topic);
            if topic == "jokes" {
                let recent = state.lock().unwrap().recent_jokes.clone();
                let (id, joke) = facts::random_joke(recent).await?;
                let mut data = state.lock().unwrap();
                if data.recent_jokes.contains(&id) {
                    return Err("This joke just played. Try again.".into());
                }
                if data.recent_jokes.len() >= 12 {
                    data.recent_jokes.pop_front();
                }
                data.recent_jokes.push_back(id);
                joke
            } else {
                let recent = state.lock().unwrap().fact_history.recent();
                let fact = facts::fetch_say(topic, recent).await?;
                let mut data = state.lock().unwrap();
                if !data.fact_history.record(&fact) {
                    return Err("This fact just played. Try again.".into());
                }
                let message = fact.balloon();
                data.last_fact = Some(fact);
                message
            }
        }
        Request::Fact(topic) => get_fact(&app, topic).await?.balloon(),
        Request::Agents => state.lock().unwrap().store.saved.agent_summary(),
        Request::Json(input) => {
            let text = match input {
                Some(text) => text,
                None => clipboard_text(&app).await?,
            };
            format_json(&text)?
        }
        Request::Custom(command, args) => {
            auto_copy = command.auto_copy;
            tauri::async_runtime::spawn_blocking(move || run_custom(&command, &args))
                .await
                .map_err(|err| err.to_string())??
        }
        request => apply_local(&mut state.lock().unwrap().store, request)?,
    };
    let copied = auto_copy && !text.is_empty();
    if copied {
        copy_text(app, text.clone()).await?;
    }
    if let Some(display) = formatted_document(&input, &text) {
        return Ok(CommandResult {
            text: display,
            clipboard: Some(text),
            copied,
        });
    }
    Ok(CommandResult {
        text,
        clipboard: None,
        copied,
    })
}

#[tauri::command]
fn save_chatter(data: State<'_, Managed>, mut chatter: Chatter) -> Result<(), String> {
    chatter.validate()?;
    let mut data = data.lock().unwrap();
    let mut next = data.store.saved.clone();
    next.settings.chatter = chatter;
    data.store.commit(next)?;
    overlay::update_fact_topics(&data.store.saved.settings.chatter.topics);
    data.mark_activity();
    Ok(())
}

async fn get_fact(app: &AppHandle, topic: Option<String>) -> Result<facts::Fact, String> {
    let state = app.state::<Managed>();
    let (topic, recent) = {
        let mut data = state.lock().unwrap();
        let topics = data.store.saved.settings.chatter.topics.clone();
        let topic = topic
            .or_else(|| data.fact_history.topic(&topics))
            .ok_or("Add topics in Advanced or enter /fact followed by a topic.")?;
        (topic, data.fact_history.recent())
    };
    let fact = facts::fetch(topic, recent).await?;
    let mut data = state.lock().unwrap();
    data.fact_history.record(&fact);
    data.last_fact = Some(fact.clone());
    Ok(fact)
}

#[tauri::command]
async fn preview_fact(app: AppHandle, topic: String) -> Result<facts::Fact, String> {
    let fact = get_fact(&app, Some(topic)).await?;
    overlay::queue_action(Action::PreviewFact(fact.balloon()));
    Ok(fact)
}

fn formatted_document(input: &str, digits: &str) -> Option<String> {
    if !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    match (input.trim().split_whitespace().next(), digits.len()) {
        (Some("/cpf"), 11) => Some(format!(
            "{}.{}.{}-{}",
            &digits[..3],
            &digits[3..6],
            &digits[6..9],
            &digits[9..]
        )),
        (Some("/cnpj"), 14) => Some(format!(
            "{}.{}.{}/{}-{}",
            &digits[..2],
            &digits[2..5],
            &digits[5..8],
            &digits[8..12],
            &digits[12..]
        )),
        _ => None,
    }
}

#[cfg(test)]
#[test]
fn displays_punctuated_document_numbers() {
    assert_eq!(
        formatted_document("/cpf", "12345678909").as_deref(),
        Some("123.456.789-09")
    );
    assert_eq!(
        formatted_document("/cnpj", "12345678000195").as_deref(),
        Some("12.345.678/0001-95")
    );
    assert!(formatted_document("/uuid", "12345678909").is_none());
}

fn apply_local(store: &mut Store, request: Request) -> Result<String, String> {
    let mut next = store.saved.clone();
    let output = match request {
        Request::Sleep(value) => {
            next.settings.asleep = value.unwrap_or(!next.settings.asleep);
            if next.settings.asleep {
                "Sleep enabled"
            } else {
                "Sleep disabled"
            }
            .into()
        }
        Request::Note(None) => {
            return Ok(if next.notes.is_empty() {
                "No saved notes".into()
            } else {
                next.notes
                    .iter()
                    .rev()
                    .map(|note| format!("#{} {}", note.id, note.text.replace('\n', "\n   ")))
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        Request::Note(Some(note)) => format!("Saved note #{}", next.save_note(note)?),
        Request::RemoveNote(id) => {
            next.remove_note(id)?;
            format!("Removed note #{id}")
        }
        Request::Schedule {
            kind,
            deadline,
            label,
        } => {
            if next.deadlines.len() >= 200 {
                return Err("There are already 200 pending deadlines".into());
            }
            let output = format!("{label} scheduled for {}", command_time(deadline));
            next.deadlines.push(Deadline {
                kind,
                at: deadline,
                label,
            });
            output
        }
        _ => return Err("Unsupported local request".into()),
    };
    store.commit(next)?;
    Ok(output)
}

#[tauri::command]
fn mark_read(data: State<'_, Managed>, id: Option<u64>) -> Result<(), String> {
    let mut data = data.lock().unwrap();
    let mut next = data.store.saved.clone();
    for notice in &mut next.inbox {
        if id.is_none_or(|id| id == notice.id) {
            notice.read = true;
        }
    }
    data.store.commit(next)
}

#[derive(Serialize)]
struct PetDetails {
    name: String,
    id: String,
}

#[tauri::command]
async fn preview_archive(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<PetDetails, String> {
    let extension = request
        .headers()
        .get("x-tanuki-extension")
        .and_then(|value| value.to_str().ok());
    if !matches!(extension, Some("pet" | "zip")) {
        return Err("Choose a .pet or .zip archive".into());
    }
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("The pet archive upload is missing".into());
    };
    if bytes.len() > tanuki_pet::MAX_ARCHIVE {
        return Err("Pet archives must be at most 16 MiB".into());
    }
    prepare_pet(&app, bytes.clone(), false).await
}

#[tauri::command]
async fn create_pet_pack(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<PetDetails, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("The PNG upload is missing".into());
    };
    if bytes.len() > tanuki_pet::MAX_ARCHIVE {
        return Err("The combined upload must be at most 16 MiB".into());
    }
    prepare_pet(&app, bytes.clone(), true).await
}

async fn prepare_pet(app: &AppHandle, bytes: Vec<u8>, create: bool) -> Result<PetDetails, String> {
    let generation = {
        let state = app.state::<Managed>();
        let mut data = state.lock().unwrap();
        data.candidate = None;
        data.preview_generation += 1;
        data.preview_generation
    };
    let candidate = tauri::async_runtime::spawn_blocking(move || -> Result<Candidate, String> {
        let bytes = if create {
            tanuki_pet::build_archive(&bytes)?
        } else {
            bytes
        };
        let pet = Pet::from_archive(&bytes)?;
        Ok(Candidate { pet, bytes })
    })
    .await
    .map_err(|err| err.to_string())??;
    let details = PetDetails {
        name: candidate.pet.name.clone(),
        id: candidate.pet.id.clone(),
    };
    let state = app.state::<Managed>();
    let mut data = state.lock().unwrap();
    if generation != data.preview_generation {
        return Err("Preview was closed".into());
    }
    data.candidate = Some(candidate);
    Ok(details)
}

#[tauri::command]
fn discard_pet_preview(data: State<'_, Managed>) {
    let mut data = data.lock().unwrap();
    data.preview_generation += 1;
    data.candidate = None;
}

#[derive(Serialize)]
struct PackPreview {
    name: String,
    #[serde(flatten)]
    sheet: Preview,
}

#[tauri::command]
fn pet_preview(
    data: State<'_, Managed>,
    state: PetState,
    candidate: bool,
    id: Option<String>,
) -> Result<PackPreview, String> {
    let data = data.lock().unwrap();
    let loaded;
    let pet = if candidate {
        &data
            .candidate
            .as_ref()
            .ok_or("Choose a pet archive first")?
            .pet
    } else if let Some(id) = id.filter(|id| id != &data.pet.id) {
        loaded = data.store.read_pet(&id)?;
        &loaded
    } else {
        &data.pet
    };
    Ok(PackPreview {
        name: pet.name.clone(),
        sheet: pet.preview(state),
    })
}

#[tauri::command]
fn activate_pet(data: State<'_, Managed>, id: String) -> Result<(), String> {
    let mut data = data.lock().unwrap();
    if data.store.saved.settings.pet == id {
        return Ok(());
    }
    let pet = data.store.read_pet(&id)?;
    let mut next = data.store.saved.clone();
    next.settings.pet = id;
    data.store.commit(next)?;
    data.pet = pet;
    data.pet_revision += 1;
    data.mark_activity();
    data.issue = None;
    Ok(())
}

#[tauri::command]
fn remove_pet(data: State<'_, Managed>, id: String) -> Result<(), String> {
    data.lock().unwrap().store.remove_pet(&id)
}

#[tauri::command]
fn install_pet(data: State<'_, Managed>, id: String) -> Result<(), String> {
    let mut data = data.lock().unwrap();
    let candidate = data
        .candidate
        .as_ref()
        .filter(|candidate| candidate.pet.id == id)
        .ok_or("Preview the archive first")?;
    data.store.install_pet(&candidate.pet, &candidate.bytes)?;
    data.candidate = None;
    Ok(())
}

#[tauri::command]
fn replace_pet(data: State<'_, Managed>, id: String, target: String) -> Result<(), String> {
    let mut data = data.lock().unwrap();
    let candidate = data
        .candidate
        .as_ref()
        .filter(|candidate| candidate.pet.id == id)
        .ok_or("Preview the replacement pack first")?;
    let pet = data.store.replace_pet(&target, &candidate.bytes)?;
    if data.store.saved.settings.pet == target {
        data.pet = pet;
        data.pet_revision += 1;
        data.issue = None;
        data.mark_activity();
    }
    data.candidate = None;
    Ok(())
}

#[derive(Clone, Serialize)]
struct ReleaseUpdate {
    version: String,
    new_states: Vec<String>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
}

#[derive(Default)]
struct ReleaseCheck(tokio::sync::Mutex<Option<(Instant, Option<ReleaseUpdate>)>>);

#[tauri::command]
async fn check_release(check: State<'_, ReleaseCheck>) -> Result<Option<ReleaseUpdate>, String> {
    let mut cached = check.0.lock().await;
    if let Some((time, update)) = cached.as_ref()
        && time.elapsed() < Duration::from_secs(600)
    {
        return Ok(update.clone());
    }
    let update = remote::lookup(|| {
        let release: Release = remote::get_json(
            remote::Provider::TanukiReleases,
            &[],
            Instant::now() + Duration::from_secs(5),
        )?;
        let version = release
            .tag_name
            .strip_prefix('v')
            .unwrap_or(&release.tag_name);
        let Ok(version) = semver::Version::parse(version) else {
            return Ok(None);
        };
        let current = semver::Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        if version <= current {
            return Ok(None);
        }
        let states = release
            .body
            .as_deref()
            .unwrap_or_default()
            .lines()
            .find_map(|line| {
                let data = line
                    .strip_prefix("<!-- tanuki-states: ")?
                    .strip_suffix(" -->")?;
                serde_json::from_str::<Vec<String>>(data).ok()
            })
            .unwrap_or_default();
        let new_states = states
            .into_iter()
            .filter(|state| {
                !state.is_empty()
                    && state.len() <= 32
                    && state
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
                    && !PetState::ALL.iter().any(|known| {
                        serde_json::to_value(known)
                            .ok()
                            .and_then(|value| value.as_str().map(|name| name == state))
                            .unwrap_or(false)
                    })
            })
            .take(12)
            .collect();
        Ok(Some(ReleaseUpdate {
            version: version.to_string(),
            new_states,
        }))
    })
    .await;
    *cached = Some((Instant::now(), update.as_ref().ok().cloned().flatten()));
    update
}

#[tauri::command]
fn hide_palette(app: AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or("Palette unavailable")?;
    window.hide().map_err(|err| err.to_string())?;
    discard_pet_preview(app.state::<Managed>());
    // Keep the ephemeral context and its local scheme, while releasing the page process.
    window
        .with_webview(|webview| webview.inner().terminate_web_process())
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

fn restore_palette_resizing(window: tauri::WebviewWindow, minimum: LogicalSize<f64>) {
    glib::timeout_add_local_once(Duration::from_millis(250), move || {
        let _ = window.set_max_size(None::<Size>);
        let _ = window.set_min_size(Some(minimum));
        let _ = window.set_resizable(true);
    });
}

fn open(app: &AppHandle, data: &mut AppData, route: &'static str) {
    data.route = route;
    data.route_revision += 1;
    data.mark_activity();
    let defaults = &app.config().app.windows[0];
    let hyprland = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some();
    let minimum = LogicalSize::new(
        defaults.min_width.unwrap_or(0.0),
        defaults.min_height.unwrap_or(0.0),
    );
    if let Some(window) = app.get_webview_window("main") {
        if matches!(window.is_visible(), Ok(false)) {
            let _ = window.set_fullscreen(false);
            let _ = window.unmaximize();
            if hyprland {
                // Hiding unmaps the window. Hyprland classifies it again when shown.
                let size = LogicalSize::new(defaults.width, defaults.height);
                let _ = window.set_min_size(Some(size));
                let _ = window.set_max_size(Some(size));
                let _ = window.set_size(size);
                let _ = window.set_resizable(false);
            }
            if let Err(error) = window.reload().and_then(|()| window.show()) {
                eprintln!("tanuki: unable to reopen the palette: {error}");
                return;
            }
            if hyprland {
                restore_palette_resizing(window.clone(), minimum);
            }
        }
        let _ = window.unminimize();
        let _ = window.set_focus();
        return;
    }
    let mut config = defaults.clone();
    if hyprland {
        // Hyprland floats fixed-size windows when they first map.
        config.resizable = false;
        config.min_width = Some(config.width);
        config.max_width = Some(config.width);
        config.min_height = Some(config.height);
        config.max_height = Some(config.height);
    }
    let dev_url = app
        .config()
        .build
        .dev_url
        .clone()
        .filter(|_| tauri::is_dev());
    let builder = WebviewWindowBuilder::from_config(app, &config).and_then(|builder| {
        builder
            .on_navigation(move |url| {
                if !url.username().is_empty() || url.password().is_some() {
                    return false;
                }
                let bundled = url.scheme() == "tauri"
                    && url.host_str() == Some("localhost")
                    && url.port().is_none();
                bundled
                    || dev_url
                        .as_ref()
                        .is_some_and(|dev| url.origin() == dev.origin())
            })
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .build()
    });
    match builder {
        Ok(window) if hyprland => restore_palette_resizing(window, minimum),
        Ok(_) => {}
        Err(error) => eprintln!("tanuki: unable to open the palette: {error}"),
    }
}

fn quick_confirmation(input: &str, mut result: CommandResult) -> String {
    if !result.copied {
        if let Some((end, _)) = result.text.char_indices().nth(512) {
            result.text.truncate(end);
            result.text.push('…');
        }
        return if result.text.trim().is_empty() {
            "Command finished".into()
        } else {
            result.text
        };
    }
    let command = input
        .trim_start()
        .trim_start_matches('/')
        .split_whitespace()
        .next();
    let text = result.text.trim();
    if matches!(command, Some("cpf" | "cnpj" | "uuid")) && !text.contains('\n') {
        format!("Copied to clipboard\n{text}")
    } else {
        "Copied to clipboard".into()
    }
}

fn activity_message(event: &Event) -> Option<(String, String)> {
    let source = source_label(&event.source);
    let title = match event.kind {
        Kind::SessionStart => format!("{source} connected"),
        Kind::PromptSubmitted => format!("{source} is working"),
        Kind::TurnCompleted | Kind::TaskSucceeded => format!("{source} · {}", event.kind.label()),
        _ => return None,
    };
    let project = event
        .project
        .as_deref()
        .and_then(|path| std::path::Path::new(path).file_name())
        .and_then(|name| name.to_str())
        .unwrap_or(&event.session)
        .to_owned();
    Some((title, project))
}

fn play_yawn() {
    tauri::async_runtime::spawn_blocking(|| {
        let Ok(mut sound) = tempfile::Builder::new().suffix(".wav").tempfile() else {
            return;
        };
        if sound
            .write_all(include_bytes!("../assets/yawn.wav"))
            .is_err()
        {
            return;
        }
        for executable in ["pw-play", "paplay"] {
            let command = tanuki_command::CustomCommand {
                name: "idle-yawn".into(),
                executable: executable.into(),
                args: vec![sound.path().to_string_lossy().into_owned()],
                timeout_ms: 2500,
                auto_copy: false,
            };
            if run_custom(&command, &[]).is_ok() {
                break;
            }
        }
    });
}

async fn desktop_notification(title: String, body: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
            .map_err(|error| format!("Desktop session bus unavailable: {error}"))?;
        let service = "org.freedesktop.Notifications";
        let hints = std::collections::HashMap::<String, glib::Variant>::new();
        let parameters = (
            "Tanuki",
            0u32,
            "dialog-information",
            title,
            glib::markup_escape_text(&body).as_str(),
            Vec::<String>::new(),
            hints,
            -1i32,
        )
            .to_variant();
        bus.call_sync(
            Some(service),
            "/org/freedesktop/Notifications",
            service,
            "Notify",
            Some(&parameters),
            None,
            gio::DBusCallFlags::NONE,
            2500,
            gio::Cancellable::NONE,
        )
        .map(|_| ())
        .map_err(|error| format!("Desktop notification unavailable: {error}"))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn test_notification(app: AppHandle) -> Result<bool, String> {
    let desktop = {
        let state = app.state::<Managed>();
        let data = state.lock().unwrap();
        !data.overlay_supported || data.store.saved.settings.hidden
    };
    if desktop {
        desktop_notification(
            "Tanuki test notification".into(),
            "Your desktop received a notification from Tanuki.".into(),
        )
        .await?;
    } else {
        overlay::queue_action(Action::TestNotification);
    }
    Ok(desktop)
}

fn run_overlay(
    app: AppHandle,
    server: ipc::Server,
    mut overlay: Overlay,
    mut tray: Option<tray::Tray>,
) {
    let mut last_check = std::time::Instant::now() - Duration::from_secs(1);
    let mut announcement = None::<String>;
    let mut balloon = None::<speech::Balloon>;
    let mut speech = speech::Speech::default();
    let mut work_cadence = speech::Cadence::default();
    let mut fact_cadence = speech::Cadence::default();
    let mut quiet_until = Instant::now();
    let mut pending_fact = false;
    let (fact_tx, fact_rx) = std::sync::mpsc::channel::<(Instant, Result<facts::Fact, String>)>();
    let mut quick_in_flight = false;
    const THINKING: &str = "Thinking…";
    let mut yawned = false;
    let (quick_tx, quick_rx) = std::sync::mpsc::channel::<Result<String, String>>();
    glib::timeout_add_local(Duration::from_millis(32), move || {
        let managed = app.state::<Managed>();
        let mut data = managed.lock().unwrap();
        let mut next = None;
        let time = now();
        while let Ok(action) = overlay.actions.try_recv() {
            if matches!(action, Action::Hover)
                && !data.store.saved.settings.idle_behavior.wake_on_hover
            {
                continue;
            }
            data.mark_activity();
            match action {
                Action::Pet => {
                    overlay.react();
                    let chatter = &data.store.saved.settings.chatter;
                    let now = Instant::now();
                    if chatter.interaction_lines && now >= quiet_until {
                        announcement = Some(speech.interaction());
                        quiet_until = now + chatter.work_interval.delay();
                    }
                }
                Action::Wake | Action::Hover => {
                    if data.store.saved.settings.asleep {
                        next.get_or_insert_with(|| data.store.saved.clone())
                            .settings
                            .asleep = false;
                    }
                    if announcement.as_ref().is_some_and(|text| text == "Yaaawn…") {
                        announcement = None;
                    }
                }
                Action::Move(monitor, x, y) => {
                    let settings = &mut next
                        .get_or_insert_with(|| data.store.saved.clone())
                        .settings;
                    overlay.place_drop(settings, monitor, x, y);
                }
                Action::Settings => open(&app, &mut data, "settings"),
                Action::Hide => {
                    next.get_or_insert_with(|| data.store.saved.clone())
                        .settings
                        .hidden = true
                }
                Action::TogglePet => {
                    let settings = &mut next
                        .get_or_insert_with(|| data.store.saved.clone())
                        .settings;
                    settings.hidden = !settings.hidden;
                }
                Action::PreviewFact(text) => speech.enqueue(text),
                Action::TestNotification => {
                    speech.enqueue("Hi! This is your test notification.".into());
                    overlay.react();
                }
                Action::Command(input) => {
                    quick_in_flight = true;
                    balloon = None;
                    let handle = app.clone();
                    let sender = quick_tx.clone();
                    tauri::async_runtime::spawn(async move {
                        let result = execute_command(handle, input.clone(), true)
                            .await
                            .map(|result| quick_confirmation(&input, result));
                        let _ = sender.send(result);
                    });
                }
                Action::Quit => {
                    app.exit(0);
                    return glib::ControlFlow::Break;
                }
            }
        }
        if let Ok(result) = quick_rx.try_recv() {
            quick_in_flight = false;
            let succeeded = result.is_ok();
            overlay.command_finished(succeeded);
            if succeeded {
                overlay.react();
            }
            balloon = Some(speech::Balloon::new(
                result.unwrap_or_else(|error| error),
                Instant::now(),
            ));
        }
        for message in server.messages() {
            match message {
                Message::OpenPalette => open(&app, &mut data, "commands"),
                Message::Event(event) => {
                    if event.kind == Kind::PermissionRequested {
                        continue;
                    }
                    data.mark_activity();
                    let saved = next.get_or_insert_with(|| data.store.saved.clone());
                    saved.absorb(&event, time);
                    if let Some((title, project)) = activity_message(&event) {
                        let complete =
                            matches!(event.kind, Kind::TurnCompleted | Kind::TaskSucceeded);
                        if saved.settings.chatter.agent_updates
                            && let Some(text) =
                                speech.agent(event.kind, source_label(&event.source), &project)
                        {
                            if complete {
                                speech.enqueue(text);
                            } else if Instant::now() >= quiet_until {
                                let now = Instant::now();
                                announcement = Some(text);
                                quiet_until = now + saved.settings.chatter.work_interval.delay();
                            }
                        }
                        if complete && (saved.settings.hidden || !overlay.supported) {
                            tauri::async_runtime::spawn(async move {
                                if let Err(error) = desktop_notification(title, project).await {
                                    eprintln!("tanuki: {error}");
                                }
                            });
                        }
                    }
                    if matches!(event.kind, Kind::TurnCompleted | Kind::TaskSucceeded) {
                        overlay.react();
                    }
                }
            }
        }
        if last_check.elapsed() >= Duration::from_secs(1) {
            last_check = std::time::Instant::now();
            let queued = next.is_some();
            let mut saved = next.take().unwrap_or_else(|| data.store.saved.clone());
            let (changed, ready) = saved.tick(time);
            for deadline in ready {
                speech.deadline(deadline.kind, &deadline.label);
                overlay.react();
            }
            // Commit queued changes even when this tick did not produce a notification.
            if changed || queued {
                next = Some(saved);
            }
        }
        let saved = next.as_ref().unwrap_or(&data.store.saved);
        let working = saved
            .sessions
            .iter()
            .any(|session| session.working() && session.last != Kind::PermissionRequested);
        let chatter = &saved.settings.chatter;
        let idle_behavior = saved.settings.idle_behavior;
        let idle_delays = if !working && idle_behavior.enabled {
            Some(data.idle_delays.unwrap_or_else(|| idle_behavior.delays()))
        } else {
            None
        };
        let ambient = idle_delays.map_or(Ambient::Awake, |(tired, sleep)| {
            Ambient::after(data.last_activity.elapsed(), tired, sleep)
        });
        overlay.set_theme(saved.settings.theme);
        if ambient == Ambient::Awake {
            yawned = false;
        }
        let should_yawn = ambient == Ambient::Tired && !saved.settings.asleep && !yawned;
        let idle_sound = saved.settings.idle_sound;
        let signals = Signals {
            attention: false,
            working: working || quick_in_flight,
            asleep: !quick_in_flight && (saved.settings.asleep || ambient == Ambient::Asleep),
            tired: !quick_in_flight && ambient == Ambient::Tired && !saved.settings.asleep,
        };
        if let Some(tray) = &mut tray {
            tray.update(saved.settings.tray_icon, saved.settings.hidden);
        }
        let now = Instant::now();
        if balloon
            .as_mut()
            .is_some_and(|line| !line.advance(now, overlay.holding_balloon()))
        {
            balloon = None;
        }
        let ready_to_speak = now >= quiet_until && balloon.is_none() && announcement.is_none();
        let work_interval = (chatter.working_lines && working).then_some(chatter.work_interval);
        if work_cadence.ready(work_interval, now)
            && ready_to_speak
            && !signals.asleep
            && overlay.is_visible()
        {
            announcement = Some(speech.working());
            quiet_until = now + chatter.work_interval.delay();
            work_cadence.postpone(chatter.work_interval, now);
        }
        if !overlay.is_visible() {
            announcement = None;
        } else if !quick_in_flight && balloon.is_none() {
            balloon = speech
                .pop()
                .or_else(|| announcement.take())
                .map(|text| speech::Balloon::new(text, now));
        }
        let shown_bubble = if quick_in_flight {
            THINKING
        } else {
            balloon.as_ref().map_or("", |line| line.text.as_str())
        };
        let (before, mut settings) = {
            let settings = &saved.settings;
            (
                (settings.monitor.clone(), settings.x, settings.y),
                settings.clone(),
            )
        };
        let monitors = overlay.draw(
            &mut settings,
            &data.pet,
            data.pet_revision,
            signals,
            shown_bubble,
        );
        let chatter = &settings.chatter;
        let fact_ready =
            fact_cadence.ready(chatter.idle_facts.then_some(chatter.fact_interval), now);
        let can_tell_fact = chatter.idle_facts
            && !quick_in_flight
            && !working
            && !signals.asleep
            && overlay.is_visible()
            && now >= quiet_until
            && data.last_activity.elapsed() >= Duration::from_secs(10);
        if let Ok((started, result)) = fact_rx.try_recv() {
            pending_fact = false;
            if can_tell_fact
                && started == data.last_activity
                && let Ok(fact) = result
                && chatter.topics.contains(&fact.topic)
            {
                announcement = Some(fact.balloon());
                quiet_until = now + chatter.fact_interval.delay();
                data.fact_history.record(&fact);
                data.last_fact = Some(fact);
            }
        }
        if can_tell_fact
            && fact_ready
            && !pending_fact
            && let Some(topic) = data.fact_history.topic(&chatter.topics)
        {
            pending_fact = true;
            fact_cadence.postpone(chatter.fact_interval, now);
            let recent = data.fact_history.recent();
            let idle_since = data.last_activity;
            let sender = fact_tx.clone();
            tauri::async_runtime::spawn(async move {
                let result = facts::fetch(topic, recent).await;
                let _ = sender.send((idle_since, result));
            });
        }
        if should_yawn && overlay.is_visible() {
            yawned = true;
            announcement = Some("Yaaawn…".into());
            if idle_sound {
                play_yawn();
            }
        }
        if before != (settings.monitor.clone(), settings.x, settings.y) {
            next.get_or_insert_with(|| data.store.saved.clone())
                .settings = settings;
        }
        data.monitors = monitors;
        data.idle_delays = idle_delays;
        if working {
            data.mark_activity();
        }
        if let Some(next) = next
            && let Err(issue) = data.store.commit(next)
        {
            data.issue = Some(issue);
        }
        glib::ControlFlow::Continue
    });
}

pub fn start(show: bool) -> Result<(), Box<dyn std::error::Error>> {
    if show && send(Message::OpenPalette).is_ok() {
        return Ok(());
    }
    let Some(server) = ipc::Server::bind()? else {
        if show {
            for _ in 0..30 {
                if send(Message::OpenPalette).is_ok() {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            return Err("Tanuki is already starting but did not accept the palette request".into());
        }
        return Ok(());
    };
    tauri::Builder::default()
        .manage(ReleaseCheck::default())
        .setup(move |app| {
            let root = app.path().app_local_data_dir()?;
            let mut store = Store::load(root)?;
            let mut issue = None;
            let pet = match store.read_pet(&store.saved.settings.pet) {
                Ok(pet) => pet,
                Err(err) => {
                    issue = Some(format!(
                        "Could not load the selected pet. Showing Tanuki. {err}"
                    ));
                    store.saved.settings.pet = tanuki_pet::DEFAULT_ID.into();
                    store.read_pet(tanuki_pet::DEFAULT_ID)?
                }
            };
            overlay::update_completions(&store.saved.settings.commands);
            overlay::update_fact_topics(&store.saved.settings.chatter.topics);
            let overlay = Overlay::new();
            let mut data = AppData {
                store,
                pet,
                pet_revision: 0,
                candidate: None,
                preview_generation: 0,
                say: SayRotation::default(),
                fact_history: facts::History::default(),
                recent_jokes: std::collections::VecDeque::new(),
                last_fact: None,
                monitors: Vec::new(),
                route: "commands",
                route_revision: 0,
                overlay_supported: overlay.supported,
                issue,
                last_activity: Instant::now(),
                idle_delays: None,
            };
            if show || !overlay.supported {
                open(app.handle(), &mut data, "commands");
            }
            app.manage(Mutex::new(data));
            let tray = match tray::Tray::new(app.handle()) {
                Ok(tray) => Some(tray),
                Err(error) => {
                    eprintln!("tanuki: system tray unavailable: {error}");
                    None
                }
            };
            run_overlay(app.handle().clone(), server, overlay, tray);
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main"
                && let tauri::WindowEvent::CloseRequested { api, .. } = event
            {
                api.prevent_close();
                if let Err(error) = hide_palette(window.app_handle().clone()) {
                    eprintln!("tanuki: unable to close the palette: {error}");
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            view,
            save_settings,
            save_chatter,
            preview_fact,
            run_command,
            copy_text,
            mark_read,
            preview_archive,
            create_pet_pack,
            discard_pet_preview,
            pet_preview,
            install_pet,
            replace_pet,
            check_release,
            activate_pet,
            remove_pet,
            hide_palette,
            test_notification,
            quit,
        ])
        .build(tauri::generate_context!())?
        .run(|_, event| {
            if let RunEvent::ExitRequested {
                code: None, api, ..
            } = event
            {
                api.prevent_exit();
            }
        });
    Ok(())
}
