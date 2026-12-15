mod cep;
mod facts;
mod hooks;
mod ipc;
mod japanese;
mod markdown;
mod model;
mod overlay;
mod orch_talk;
mod remote;
mod speech;
mod tray;
mod updates;

use glib::variant::ToVariant;
use gtk::{gdk, gio, glib};
use model::{
    Chatter, Deadline, IdleBehavior, Notice, Settings, Store, Theme, TrayIconStyle, command_time,
};
use overlay::{Action, MonitorInfo, Overlay};
use serde::{Deserialize, Serialize};
use std::{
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
    japanese: japanese::Quiz,
    fact_history: facts::History,
    recent_jokes: std::collections::VecDeque<u32>,
    last_fact: Option<facts::Fact>,
    monitors: Vec<MonitorInfo>,
    route: &'static str,
    route_revision: u64,
    overlay_supported: bool,
    orch_revision: u64,
    orch_approvals: Vec<orch_talk::Approval>,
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
    orchestrator: orch_talk::Settings,
    orch_approvals: Vec<orch_talk::Approval>,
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
    cep_states: Vec<&'static str>,
    last_fact: Option<facts::Fact>,
    update: updates::UpdateView,
}

#[tauri::command]
fn view(data: State<'_, Managed>, update: State<'_, updates::Managed>) -> View {
    let data = data.lock().unwrap();
    let saved = &data.store.saved;
    View {
        orchestrator: saved.settings.orchestrator.clone().unwrap_or_default(),
        orch_approvals: data.orch_approvals.clone(),
        settings: saved.settings.clone(),
        update: update.lock().unwrap().view(),
        monitors: data.monitors.clone(),
        installed: data.store.installed(),
        pet_name: data.pet.name.clone(),
        inbox: saved.inbox.iter().rev().cloned().collect(),
        deadlines: saved.deadlines.clone(),
        route: data.route,
        route_revision: data.route_revision,
        catalog: CATALOG,
        say_topics: &SAY_TOPICS,
        cep_states: tanuki_command::CEP_STATES
            .iter()
            .map(|(uf, _)| *uf)
            .collect(),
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
    flip_sprite: bool,
    hidden: bool,
    idle_behavior: IdleBehavior,
    theme: Theme,
    tray_icon: Option<TrayIconStyle>,
    commands: Vec<tanuki_command::CustomCommand>,
}

#[tauri::command]
fn save_settings(data: State<'_, Managed>, form: SettingsForm) -> Result<(), String> {
    if !(48..=640).contains(&form.size)
        || !form.speed.is_finite()
        || !(0.25..=3.0).contains(&form.speed)
    {
        return Err("Choose a size from 48 to 640 px and a speed from 0.25× to 3×".into());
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
    settings.flip_sprite = form.flip_sprite;
    settings.hidden = form.hidden;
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
    #[serde(skip)]
    assistant_reply: bool,
}

#[tauri::command]
fn save_orchestrator(data: State<'_, Managed>, settings: orch_talk::Settings) -> Result<(), String> {
    if settings.executable.as_ref().is_some_and(|path| !path.is_absolute()) {
        return Err("Enter an absolute path to orch, or leave it blank for automatic discovery.".into());
    }
    let mut data = data.lock().unwrap();
    let mut next = data.store.saved.clone();
    next.settings.orchestrator = Some(settings);
    data.store.commit(next)?;
    data.orch_revision += 1;
    data.orch_approvals.clear();
    Ok(())
}

#[tauri::command]
async fn check_orchestrator(app: AppHandle, settings: orch_talk::Settings) -> Result<(), String> {
    let home = app.path().home_dir().ok();
    let path = orch_talk::executable(&settings, home.as_deref())?;
    orch_talk::approvals(path).await.map(|_| ())
}

#[tauri::command]
async fn resolve_orchestrator_approval(app: AppHandle, id: String, approve: bool) -> Result<(), String> {
    resolve_approval(&app, &id, approve, None).await
}

async fn resolve_approval(
    app: &AppHandle,
    id: &str,
    approve: bool,
    reviewed: Option<(u64, orch_talk::Approval)>,
) -> Result<(), String> {
    let state = app.state::<Managed>();
    let (settings, revision) = {
        let data = state.lock().unwrap();
        let settings = data.store.saved.settings.orchestrator.as_ref()
            .filter(|settings| settings.enabled)
            .ok_or("Orchestrator Talk mode is disabled.")?;
        let request = data.orch_approvals.iter().find(|item| item.id == id)
            .ok_or("This approval is no longer pending in Tanuki.")?;
        if reviewed.is_some_and(|(revision, item)| revision != data.orch_revision || &item != request) {
            return Err("This approval changed. Open it again to review it.".into());
        }
        request.validate_decision(approve)?;
        (settings.clone(), data.orch_revision)
    };
    let home = app.path().home_dir().ok();
    let path = orch_talk::executable(&settings, home.as_deref())?;
    orch_talk::resolve(path, id.to_owned(), approve).await?;
    let mut data = state.lock().unwrap();
    if data.orch_revision == revision {
        data.orch_revision += 1;
        data.orch_approvals.retain(|item| item.id != id);
    }
    Ok(())
}

fn approval_dialog(
    app: &AppHandle,
    revision: u64,
    request: orch_talk::Approval,
    sender: std::sync::mpsc::Sender<Result<(), String>>,
    decision_pending: std::rc::Rc<std::cell::Cell<bool>>,
) -> gtk::Dialog {
    use gtk::prelude::*;

    let dialog = gtk::Dialog::builder()
        .title("Tanuki · Assistant approval")
        .modal(true)
        .default_width(460)
        .default_height(340)
        .build();
    let cancel = dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Deny", gtk::ResponseType::Reject);
    if !request.requires_workspace_choice {
        dialog.add_button("Approve", gtk::ResponseType::Accept);
    }
    dialog.set_default_response(gtk::ResponseType::Cancel);
    dialog.connect_delete_event(|dialog, _| {
        dialog.hide();
        glib::Propagation::Stop
    });

    let content = dialog.content_area();
    content.set_border_width(12);
    let scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).build();
    let text = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    let mut review = request.summary.clone();
    if let Some(warning) = &request.warning {
        review.push_str(&format!("\n\n{warning}"));
    }
    review.push_str(&format!("\n\n{}", request.details));
    if request.requires_workspace_choice {
        review.push_str("\n\nOpen Orchestrator to choose how to move the workspace.");
    }
    text.buffer().expect("review text buffer").set_text(&review);
    scroll.add(&text);
    content.pack_start(&scroll, true, true, 0);

    let app = app.clone();
    dialog.connect_response(move |dialog, response| {
        dialog.hide();
        let approve = match response {
            gtk::ResponseType::Accept if !request.requires_workspace_choice => true,
            gtk::ResponseType::Reject => false,
            _ => return,
        };
        if decision_pending.replace(true) {
            return;
        }
        let (app, request, sender) = (app.clone(), request.clone(), sender.clone());
        tauri::async_runtime::spawn(async move {
            let id = request.id.clone();
            let result = resolve_approval(&app, &id, approve, Some((revision, request))).await;
            let _ = sender.send(result);
        });
    });
    dialog.show_all();
    cancel.grab_focus();
    dialog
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
    let state = app.state::<Managed>();
    let settings = {
        let mut data = state.lock().unwrap();
        data.mark_activity();
        data.store.saved.settings.orchestrator.clone().unwrap_or_default()
    };
    if settings.enabled && !input.trim_start().starts_with('/') {
        let home = app.path().home_dir().ok();
        let path = orch_talk::executable(&settings, home.as_deref())?;
        let text = orch_talk::send(path, input).await?;
        return Ok(CommandResult { text, clipboard: None, copied: false, assistant_reply: true });
    }
    let input = if quick && !input.trim_start().starts_with('/') {
        format!("/{}", input.trim_start())
    } else {
        input
    };
    let request = {
        let data = state.lock().unwrap();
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
            "/cpf"
                | "/cnpj"
                | "/cep"
                | "/uuid"
                | "/password"
                | "/hash"
                | "/base64"
                | "/json"
                | "/lorem"
        );
    let mut cep_address = None;
    let text = match request {
        Request::Text(text) => text,
        Request::Japanese(term) => {
            let practice = state.lock().unwrap().japanese.practice(&term);
            match practice {
                Some(result) => result?,
                None => japanese::lookup(term).await?,
            }
        }
        Request::Cep { state, prefix } => {
            let (digits, address) = cep::find(state, prefix).await?;
            cep_address = Some(address);
            digits
        }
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
    let formatted = formatted_document(&input, &text);
    let explicit_format = input.split_whitespace().any(|arg| arg == "--formatted");
    let explicit_raw = input.split_whitespace().any(|arg| arg == "--raw");
    let clipboard = formatted.as_ref().map(|display| {
        if explicit_format {
            display.clone()
        } else {
            text.clone()
        }
    });
    let copied = auto_copy && !text.is_empty();
    if copied {
        copy_text(app, clipboard.clone().unwrap_or_else(|| text.clone())).await?;
    }
    let display = if explicit_raw {
        text
    } else {
        formatted.unwrap_or(text)
    };
    Ok(CommandResult {
        text: cep_address.map_or_else(
            || display.clone(),
            |address| format!("CEP {display}\n{address}"),
        ),
        clipboard,
        copied,
        assistant_reply: false,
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
        (Some("/cep"), 8) => Some(format!("{}-{}", &digits[..5], &digits[5..])),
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
        return Err("Pet archives must be at most 64 MiB".into());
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
        return Err("The combined upload must be at most 64 MiB".into());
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
    switch_pet(&mut data, id)
}

fn switch_pet(data: &mut AppData, id: String) -> Result<(), String> {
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
    let mut data = data.lock().unwrap();
    if id != tanuki_pet::DEFAULT_ID && data.store.saved.settings.pet == id {
        switch_pet(&mut data, tanuki_pet::DEFAULT_ID.into())?;
    }
    data.store.remove_pet(&id)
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
    if id != target && data.store.installed().contains(&id) {
        return Err("An installed pet ID can only replace its own pack".into());
    }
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

fn quick_confirmation(input: &str, result: CommandResult) -> String {
    if !result.copied {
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
    if command == Some("cep") && text.starts_with("CEP ") {
        format!("{text}\nCEP copied")
    } else if matches!(command, Some("cpf" | "cnpj" | "cep" | "uuid")) && !text.contains('\n') {
        format!("Copied to clipboard\n{text}")
    } else {
        "Copied to clipboard".into()
    }
}

fn activity_message(event: &Event) -> Option<String> {
    let source = source_label(&event.source);
    let title = match event.kind {
        Kind::SessionStart => format!("{source} connected"),
        Kind::PromptSubmitted => format!("{source} is working"),
        Kind::TurnCompleted | Kind::TaskSucceeded => format!("{source} · {}", event.kind.label()),
        _ => return None,
    };
    Some(title)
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
    let mut update_announcement = None;
    let mut speech = speech::Speech::default();
    let mut pending_stops: Vec<(Instant, Event)> = Vec::new();
    let mut work_cadence = speech::Cadence::default();
    let mut fact_cadence = speech::Cadence::default();
    let mut quiet_until = Instant::now();
    let mut pending_fact = false;
    let (fact_tx, fact_rx) = std::sync::mpsc::channel::<(Instant, Result<facts::Fact, String>)>();
    let mut quick_in_flight = false;
    let mut next_orch_check = Instant::now();
    let mut orch_revision = None;
    let home = app.path().home_dir().ok();
    let (orch_tx, orch_rx) = std::sync::mpsc::channel();
    let (decision_tx, decision_rx) = std::sync::mpsc::channel();
    let mut review_dialog = None::<gtk::Dialog>;
    let approval_decision_pending = std::rc::Rc::new(std::cell::Cell::new(false));
    const THINKING: &str = "Thinking…";
    let mut yawned = false;
    let (quick_tx, quick_rx) = std::sync::mpsc::channel::<Result<String, String>>();
    glib::timeout_add_local(Duration::from_millis(32), move || {
        let managed = app.state::<Managed>();
        let mut data = managed.lock().unwrap();
        let mut next = None;
        let time = now();
        let settings = data.store.saved.settings.orchestrator.as_ref();
        let enabled = settings.is_some_and(|settings| settings.enabled);
        if orch_revision != Some(data.orch_revision) {
            orch_revision = Some(data.orch_revision);
            overlay.set_talk_mode(enabled);
            next_orch_check = Instant::now();
        }
        if let Some(settings) = settings.filter(|settings| settings.enabled)
            && Instant::now() >= next_orch_check
        {
            next_orch_check = Instant::now() + Duration::from_secs(5);
            if let Ok(path) = orch_talk::executable(settings, home.as_deref()) {
                let sender = orch_tx.clone();
                let revision = data.orch_revision;
                tauri::async_runtime::spawn(async move {
                    let approvals = orch_talk::approvals(path).await;
                    let _ = sender.send((revision, approvals));
                });
            }
        }
        while let Ok((revision, approvals)) = orch_rx.try_recv() {
            if revision != data.orch_revision || !enabled {
                continue;
            }
            let approvals = approvals.unwrap_or_default();
            if approvals.iter().any(|item| !data.orch_approvals.iter().any(|previous| previous.id == item.id)) {
                let message = "The Assistant needs your approval. Click the pet’s approval balloon or open Tanuki’s Inbox.";
                overlay.attention();
                if data.store.saved.settings.hidden || data.store.saved.settings.asleep || data.store.saved.settings.click_through || !overlay.supported {
                    tauri::async_runtime::spawn(async move {
                        let _ = desktop_notification("Orchestrator".into(), message.into()).await;
                    });
                }
            }
            data.orch_approvals = approvals;
        }
        if let Ok(result) = decision_rx.try_recv() {
            use gtk::prelude::*;
            approval_decision_pending.set(false);
            if let Err(error) = result {
                if let Some(dialog) = review_dialog.take() {
                    dialog.close();
                }
                let dialog = gtk::MessageDialog::builder()
                    .title("Tanuki · Assistant approval")
                    .message_type(gtk::MessageType::Error)
                    .buttons(gtk::ButtonsType::Close)
                    .text(&error)
                    .build();
                dialog.connect_response(|dialog, _| dialog.hide());
                dialog.connect_delete_event(|dialog, _| {
                    dialog.hide();
                    glib::Propagation::Stop
                });
                dialog.show_all();
                review_dialog = Some(dialog.upcast());
            }
        }
        while let Ok(action) = overlay.actions.try_recv() {
            if matches!(action, Action::Hover)
                && !data.store.saved.settings.idle_behavior.wake_on_hover
            {
                continue;
            }
            data.mark_activity();
            match action {
                Action::Pet => {
                    overlay.pet(&data.pet);
                    let chatter = &data.store.saved.settings.chatter;
                    let now = Instant::now();
                    if chatter.interaction_lines && now >= quiet_until {
                        announcement = data
                            .pet
                            .phrases
                            .get("interaction")
                            .and_then(|lines| speech.pet_line(7, lines))
                            .or_else(|| Some(speech.interaction()));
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
                Action::ReviewApproval => {
                    use gtk::prelude::*;
                    if let Some(dialog) = review_dialog.as_ref().filter(|dialog| dialog.is_visible()) {
                        dialog.present();
                    } else if !approval_decision_pending.get() && let Some(request) = data.orch_approvals.first() {
                        if let Some(dialog) = review_dialog.take() {
                            dialog.hide();
                        }
                        review_dialog = Some(approval_dialog(
                            &app,
                            data.orch_revision,
                            request.clone(),
                            decision_tx.clone(),
                            approval_decision_pending.clone(),
                        ));
                    }
                }
                Action::Resize(direction) => {
                    let settings = &mut next
                        .get_or_insert_with(|| data.store.saved.clone())
                        .settings;
                    let tenths = ((settings.size * 10 + 64) / 128 + direction).clamp(4, 50);
                    settings.size = ((tenths * 128 + 5) / 10).clamp(48, 640);
                }
                Action::FlipSprite => {
                    let settings = &mut next
                        .get_or_insert_with(|| data.store.saved.clone())
                        .settings;
                    settings.flip_sprite = !settings.flip_sprite;
                }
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
                Action::UpdateAvailable(version) => {
                    update_announcement = Some(format!(
                        "Tanuki {version} is available! Open the App tab to update."
                    ));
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
                        let result = execute_command(handle, input.clone(), true).await.map(|result| {
                            if result.assistant_reply { result.text } else { quick_confirmation(&input, result) }
                        });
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
        let mut ready = Vec::new();
        for message in server.messages() {
            match message {
                Message::Event(event)
                    if event.kind == Kind::TurnCompleted && event.turn_id.is_some() =>
                {
                    if let Some((_, pending)) = pending_stops.iter_mut().find(|(_, pending)| {
                        pending.source == event.source
                            && pending.session == event.session
                            && pending.turn_id == event.turn_id
                    }) {
                        if event.reply_preview.is_some() {
                            pending.reply_preview = event.reply_preview;
                        }
                        if event.session_title.is_some() {
                            pending.session_title = event.session_title;
                        }
                    } else {
                        pending_stops.push((Instant::now() + Duration::from_millis(350), event));
                    }
                }
                Message::Event(event)
                    if matches!(event.kind, Kind::PromptSubmitted | Kind::SessionEnd) =>
                {
                    // Process the end of a turn before a new prompt can mark the same session busy.
                    pending_stops.retain(|(_, pending)| {
                        if pending.source == event.source && pending.session == event.session {
                            ready.push(Message::Event(pending.clone()));
                            false
                        } else {
                            true
                        }
                    });
                    ready.push(Message::Event(event));
                }
                message => ready.push(message),
            }
        }
        pending_stops.retain(|(due, event)| {
            if Instant::now() >= *due {
                ready.push(Message::Event(event.clone()));
                false
            } else {
                true
            }
        });
        for message in ready {
            match message {
                Message::OpenPalette => open(&app, &mut data, "commands"),
                Message::Event(event) => {
                    if event.kind == Kind::PermissionRequested {
                        continue;
                    }
                    data.mark_activity();
                    let saved = next.get_or_insert_with(|| data.store.saved.clone());
                    if !saved.absorb(&event, time) {
                        continue;
                    }
                    if let Some(title) = activity_message(&event) {
                        let session = saved.sessions.iter().find(|session| {
                            session.source == event.source && session.session == event.session
                        });
                        let project = saved.settings.chatter.agent_context(
                            session
                                .and_then(|session| session.project.as_deref())
                                .or(event.project.as_deref()),
                            session.and_then(|session| session.title.as_deref()),
                        );
                        let complete =
                            matches!(event.kind, Kind::TurnCompleted | Kind::TaskSucceeded);
                        let reply = event
                            .reply_preview
                            .as_deref()
                            .filter(|_| complete && saved.settings.chatter.agent_reply_previews);
                        let missing_codex_preview = event.source == "codex"
                            && event.kind == Kind::TurnCompleted
                            && saved.settings.chatter.agent_reply_previews
                            && event.reply_preview.is_none();
                        if saved.settings.chatter.agent_updates
                            && !missing_codex_preview
                            && let Some(text) = speech.agent(
                                event.kind,
                                source_label(&event.source),
                                &project,
                                saved
                                    .settings
                                    .chatter
                                    .completion_lines
                                    .get(&saved.settings.pet)
                                    .map(Vec::as_slice)
                                    .unwrap_or_default(),
                            )
                        {
                            if complete {
                                speech.enqueue_agent(text, !project.is_empty(), reply);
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
        let working = saved.agents_working();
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
        let pet_asleep = saved.settings.asleep || ambient == Ambient::Asleep;
        let queued_message = speech.has_pending();
        if balloon.as_mut().is_some_and(|line| {
            !line.advance(now, overlay.holding_balloon() || pet_asleep, queued_message)
        }) {
            balloon = None;
        }
        let ready_to_speak = now >= quiet_until && balloon.is_none() && announcement.is_none();
        let work_interval = (chatter.working_lines && working).then_some(chatter.work_interval);
        if work_cadence.ready(work_interval, now)
            && ready_to_speak
            && !signals.asleep
            && overlay.is_visible()
        {
            announcement = data
                .pet
                .phrases
                .get("working")
                .and_then(|lines| speech.pet_line(6, lines))
                .or_else(|| Some(speech.working()));
            quiet_until = now + chatter.work_interval.delay();
            work_cadence.postpone(chatter.work_interval, now);
        }
        if !overlay.is_visible() {
            announcement = None;
        } else if !quick_in_flight && !pet_asleep && balloon.is_none() {
            if let Some(text) = update_announcement.take() {
                overlay.attention();
                balloon = Some(speech::Balloon::new(text, now));
            } else {
                balloon = speech.pop_balloon(now).or_else(|| {
                    announcement
                        .take()
                        .map(|text| speech::Balloon::new(text, now))
                });
            }
        }
        if let Some(line) = &mut balloon {
            line.cap_duration(Duration::from_secs(u64::from(
                chatter
                    .balloon_max_seconds
                    .clamp(1, model::BALLOON_MAX_SECONDS),
            )));
        }
        let approval_waiting = !data.orch_approvals.is_empty();
        let shown_bubble = if approval_waiting {
            if saved.settings.click_through {
                "Approval needed · Open Inbox"
            } else if approval_decision_pending.get() {
                "Sending approval decision…"
            } else {
                "Approval needed · Click to review"
            }
        } else if pet_asleep {
            ""
        } else if quick_in_flight {
            THINKING
        } else {
            balloon.as_ref().map_or("", speech::Balloon::display_text)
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
            if approval_waiting {
                speech::BalloonStyle::Approval
            } else if quick_in_flight {
                speech::BalloonStyle::Standard
            } else {
                balloon
                    .as_ref()
                    .map_or(speech::BalloonStyle::Standard, |line| line.style)
            },
        );
        let chatter = &settings.chatter;
        let idle_ready = fact_cadence.ready(
            (chatter.idle_facts || chatter.idle_lines).then_some(chatter.fact_interval),
            now,
        );
        let can_talk = (chatter.idle_facts || chatter.idle_lines)
            && !quick_in_flight
            && balloon.is_none()
            && announcement.is_none()
            && !working
            && ambient == Ambient::Awake
            && !settings.asleep
            && overlay.is_visible()
            && now >= quiet_until
            && data.last_activity.elapsed() >= Duration::from_secs(10);
        if let Ok((started, result)) = fact_rx.try_recv() {
            pending_fact = false;
            if can_talk && started == data.last_activity {
                if let Ok(fact) = result
                    && chatter.idle_facts
                    && chatter.topics.contains(&fact.topic)
                {
                    announcement = Some(fact.balloon());
                    data.fact_history.record(&fact);
                    data.last_fact = Some(fact);
                } else if chatter.idle_lines {
                    announcement = data
                        .pet
                        .phrases
                        .get("idle")
                        .and_then(|lines| speech.pet_line(8, lines))
                        .or_else(|| Some(speech.idle()));
                }
                if announcement.is_some() {
                    quiet_until = now + chatter.fact_interval.delay();
                }
            }
        }
        if can_talk && idle_ready && !pending_fact {
            fact_cadence.postpone(chatter.fact_interval, now);
            if chatter.idle_facts
                && let Some(topic) = data.fact_history.topic(&chatter.topics)
            {
                pending_fact = true;
                let recent = data.fact_history.recent();
                let idle_since = data.last_activity;
                let sender = fact_tx.clone();
                tauri::async_runtime::spawn(async move {
                    let result = facts::fetch(topic, recent).await;
                    let _ = sender.send((idle_since, result));
                });
            } else if chatter.idle_lines {
                announcement = data
                    .pet
                    .phrases
                    .get("idle")
                    .and_then(|lines| speech.pet_line(8, lines))
                    .or_else(|| Some(speech.idle()));
            }
        }
        if should_yawn && overlay.is_visible() {
            yawned = true;
            announcement = Some("Yaaawn…".into());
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
    let open_request = || Message::OpenPalette;
    if show && send(open_request()).is_ok() {
        return Ok(());
    }
    let Some(server) = ipc::Server::bind()? else {
        if show {
            for _ in 0..30 {
                if send(open_request()).is_ok() {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            return Err("Tanuki is already starting but did not accept the palette request".into());
        }
        return Ok(());
    };
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let root = app.path().app_local_data_dir()?;
            let mut store = Store::load(root)?;
            if store.saved.settings.orchestrator.is_none()
                && let Some(path) = orch_talk::legacy_executable()
            {
                store.saved.settings.orchestrator = Some(orch_talk::Settings {
                    enabled: true,
                    executable: Some(path),
                });
            }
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
                japanese: japanese::Quiz::default(),
                fact_history: facts::History::default(),
                recent_jokes: std::collections::VecDeque::new(),
                last_fact: None,
                monitors: Vec::new(),
                route: "commands",
                route_revision: 0,
                overlay_supported: overlay.supported,
                orch_revision: 0,
                orch_approvals: Vec::new(),
                issue,
                last_activity: Instant::now(),
                idle_delays: None,
            };
            if show || !overlay.supported {
                open(app.handle(), &mut data, "commands");
            }
            app.manage(Mutex::new(data));
            app.manage(Mutex::new(updates::Updates::new(app.handle())));
            let tray = match tray::Tray::new(app.handle()) {
                Ok(tray) => Some(tray),
                Err(error) => {
                    eprintln!("tanuki: system tray unavailable: {error}");
                    None
                }
            };
            run_overlay(app.handle().clone(), server, overlay, tray);
            updates::startup(app.handle());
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
            hooks::install_agent_hooks,
            hooks::agent_hooks_ready,
            updates::check_app_update,
            updates::download_app_update,
            updates::open_app_releases,
            view,
            save_settings,
            save_orchestrator,
            check_orchestrator,
            resolve_orchestrator_approval,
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
