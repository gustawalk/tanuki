mod conversation;
mod cep;
mod facts;
mod hooks;
#[cfg_attr(windows, path = "ipc_windows.rs")]
mod ipc;
mod japanese;
mod markdown;
mod model;
mod overlay_common;
#[cfg_attr(windows, path = "overlay_windows.rs")]
mod overlay;
mod integration;
mod remote;
mod speech;
mod tray;
mod updates;

#[cfg(target_os = "linux")]
use {gtk::{gdk, gio, glib}, glib::variant::ToVariant};
use model::{
    Chatter, Deadline, IdleBehavior, Notice, Settings, Store, Theme, TrayIconStyle, command_time,
};
use overlay::{Action, ApprovalChoice, MonitorInfo, Overlay};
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
#[cfg(target_os = "linux")]
use tauri::{LogicalSize, Size};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewWindowBuilder, window::Color};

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
    palette_opening: bool,
    overlay_supported: bool,
    integration_revision: u64,
    integration_generation: u64,
    integration_change: tokio::sync::watch::Sender<u64>,
    integration_approvals: Vec<integration::Approval>,
    integration_replies: std::collections::VecDeque<(u64, String)>,
    integration_reply_id: u64,
    conversation_messages: std::collections::VecDeque<conversation::Message>,
    read_replies: std::collections::HashSet<u64>,
    integration_sent: u64,
    integration_activity: Option<integration::Activity>,
    integration_connection_error: Option<String>,
    integration_ready_after: Instant,
    integration_decisions: std::collections::HashSet<String>,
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
    active_integration: Option<integration::Manifest>,
    integration_approvals: Vec<integration::Approval>,
    integration_replies: Vec<(u64, String)>,
    conversation_messages: Vec<serde_json::Value>,
    read_replies: Vec<u64>,
    monitors: Vec<MonitorInfo>,
    installed: Vec<String>,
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
        active_integration: saved.settings.active_integration().cloned(),
        integration_approvals: data.integration_approvals.clone(),
        integration_replies: data.integration_replies.iter().cloned().collect(),
        conversation_messages: data.conversation_messages.iter().map(|message| serde_json::json!(message)).collect(),
        read_replies: data.read_replies.iter().copied().collect(),
        settings: saved.settings.clone(),
        update: update.lock().unwrap().view(),
        monitors: data.monitors.clone(),
        installed: data.store.installed(),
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
    #[cfg(windows)]
    {
        let _ = app;
        return tauri::async_runtime::spawn_blocking(move || {
            arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text))
                .map_err(|error| error.to_string())
        }).await.map_err(|error| error.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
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
}

#[cfg(windows)]
async fn clipboard_text(_: &AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_text())
            .map_err(|error| error.to_string())
    }).await.map_err(|error| error.to_string())?
}

#[cfg(target_os = "linux")]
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
    assistant_reply: bool,
    submission_uncertain: bool,
    local_command: bool,
}

#[tauri::command]
fn import_integration(data: State<'_, Managed>, manifest: String) -> Result<(), String> {
    if manifest.len() > 64 * 1024 {
        return Err("Integration manifests must be at most 64 KiB.".into());
    }
    let manifest = serde_json::from_str(&manifest).map_err(|error| format!("Invalid manifest: {error}"))?;
    let mut data = data.lock().unwrap();
    let mut next = data.store.saved.clone();
    next.settings.import_integration(manifest)?;
    data.store.commit(next)
}

#[tauri::command]
fn set_integration_enabled(data: State<'_, Managed>, id: String, enabled: bool) -> Result<(), String> {
    let mut data = data.lock().unwrap();
    let mut next = data.store.saved.clone();
    next.settings.set_integration_enabled(&id, enabled)?;
    save_integration_settings(&mut data, next)
}

#[tauri::command]
fn remove_integration(data: State<'_, Managed>, id: String) -> Result<(), String> {
    let mut data = data.lock().unwrap();
    let mut next = data.store.saved.clone();
    next.settings.remove_integration(&id)?;
    save_integration_settings(&mut data, next)
}

fn save_integration_settings(data: &mut AppData, next: model::Saved) -> Result<(), String> {
    let changed = next.settings.active_integration() != data.store.saved.settings.active_integration();
    data.store.commit(next)?;
    if changed {
        data.integration_generation += 1;
        data.integration_change.send_replace(data.integration_generation);
        data.integration_revision += 1;
        data.integration_approvals.clear();
        data.integration_replies.clear();
        data.integration_activity = None;
        data.integration_connection_error = None;
        data.integration_ready_after = Instant::now();
        for message in &mut data.conversation_messages {
            use conversation::Delivery;
            match message.delivery {
                Delivery::Sending => message.finish(Delivery::Unconfirmed,
                    Some("The integration changed during submission. Check the Assistant before sending again.".into())),
                Delivery::Queued | Delivery::Editing => message.finish(Delivery::Cancelled,
                    Some("The integration changed before dispatch.".into())),
                _ => {}
            }
        }
        data.read_replies.clear();
        data.integration_decisions.clear();
    }
    Ok(())
}

#[tauri::command]
async fn check_integration(app: AppHandle, id: String) -> Result<(), String> {
    let integration = app.state::<Managed>().lock().unwrap().store.saved.settings
        .integration(&id).cloned().ok_or("This integration is no longer installed.")?;
    integration::snapshot(&integration, None).await.map(|_| ())
}

#[tauri::command]
async fn resolve_integration_approval(app: AppHandle, id: String, approve: bool) -> Result<(), String> {
    resolve_approval(&app, &id, approve, None).await
}

async fn resolve_approval(
    app: &AppHandle,
    id: &str,
    approve: bool,
    reviewed: Option<(u64, integration::Approval)>,
) -> Result<(), String> {
    let state = app.state::<Managed>();
    let (settings, generation) = {
        let mut data = state.lock().unwrap();
        let settings = data.store.saved.settings.active_integration()
            .cloned().ok_or("Talk mode is disabled.")?;
        let request = data.integration_approvals.iter().find(|item| item.id == id)
            .ok_or("This approval is no longer pending in Tanuki.")?;
        if reviewed.is_some_and(|(revision, item)| revision != data.integration_revision || &item != request) {
            return Err("This approval changed. Review the current request.".into());
        }
        request.validate_decision(approve)?;
        if !data.integration_decisions.insert(id.to_owned()) {
            return Err("A decision is already being sent for this request.".into());
        }
        (settings, data.integration_generation)
    };
    let result = integration::resolve(&settings, id.to_owned(), approve).await;
    let mut data = state.lock().unwrap();
    if data.integration_generation == generation {
        data.integration_decisions.remove(id);
        if result.is_ok() {
            data.integration_revision += 1;
            data.integration_approvals.retain(|item| item.id != id);
        }
    }
    result
}

enum ChatControl {
    Decision { approve: bool, auto: bool, id: Option<String> },
    Ask(String),
}

fn chat_control(input: &str) -> Option<ChatControl> {
    let input = input.trim();
    if input == "ask mode" {
        return Some(ChatControl::Ask("*".into()));
    }
    if let Some(group) = input.strip_prefix("ask mode ") {
        return Some(ChatControl::Ask(group.trim().into()));
    }
    for (verb, approve, auto) in [
        ("approve and auto", true, true), ("approve", true, false),
        ("accept", true, false), ("deny", false, false), ("decline", false, false),
    ] {
        if input == verb {
            return Some(ChatControl::Decision { approve, auto, id: None });
        }
        if let Some(id) = input.strip_prefix(verb).and_then(|rest| rest.strip_prefix(' '))
            && !id.is_empty() && !id.contains(char::is_whitespace)
        {
            return Some(ChatControl::Decision { approve, auto, id: Some(id.into()) });
        }
    }
    None
}

struct QueuedPrompt {
    id: u64,
    generation: u64,
    settings: integration::Manifest,
}

fn log_talk_reply(data: &mut AppData, text: String) {
    data.integration_reply_id += 1;
    data.integration_replies.push_back((data.integration_reply_id, text));
    if data.integration_replies.len() > 100 {
        if let Some((id, _)) = data.integration_replies.pop_front() {
            data.read_replies.remove(&id);
        }
    }
}

fn start_talk_queue(app: &AppHandle, mut integration_change: tokio::sync::watch::Receiver<u64>) {
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<QueuedPrompt>(16);
    app.manage(sender);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        'prompts: while let Some(prompt) = receiver.recv().await {
            use conversation::Delivery;
            let state = app.state::<Managed>();
            let current = |data: &AppData| data.integration_generation == prompt.generation;
            let (text, images) = loop {
                let mut payload = None;
                let ready = integration::wait_for_idle(|| {
                    let mut data = state.lock().unwrap();
                    if !current(&data) { return Err("The integration changed.".into()); }
                    let activity = data.integration_activity;
                    let message = data.conversation_messages.iter_mut().find(|item| item.id == prompt.id)
                        .filter(|item| item.pending()).ok_or("Message cancelled.")?;
                    if message.delivery == Delivery::Editing {
                        return Ok((Some(integration::Activity::Working), None));
                    }
                    if activity == Some(integration::Activity::Idle) {
                        payload = message.dispatch();
                    }
                    Ok((activity, data.integration_connection_error.clone()))
                }).await;
                if let Some(payload) = payload { break payload; }
                let mut data = state.lock().unwrap();
                if !current(&data) { continue 'prompts; }
                let Some(message) = data.conversation_messages.iter_mut().find(|item| item.id == prompt.id)
                    .filter(|item| item.pending()) else { continue 'prompts };
                // An edit that won the race with the connection timeout keeps the message paused.
                if message.delivery == Delivery::Editing { continue; }
                message.finish(Delivery::Failed, ready.err());
                continue 'prompts;
            };
            let result = tokio::select! {
                biased;
                _ = integration_change.wait_for(|generation| *generation != prompt.generation) => continue,
                result = integration::submit(&prompt.settings, text, images) => result,
            };
            let mut data = state.lock().unwrap();
            if !current(&data) { continue; }
            let Some(message) = data.conversation_messages.iter_mut().find(|item| item.id == prompt.id)
                .filter(|message| message.pending()) else { continue };
            use integration::Submission;
            let (delivery, detail) = match result {
                Ok(Submission::Accepted) => (Delivery::Sent, None),
                Ok(Submission::Queued) => (Delivery::RemoteQueued, None),
                Ok(result @ Submission::Uncertain { .. }) => (Delivery::Unconfirmed, result.display_text().ok().map(|(text, _, _)| text)),
                Ok(Submission::Rejected { message }) | Err(message) => (Delivery::Failed, Some(message)),
            };
            message.finish(delivery, detail);
            // Require a new snapshot before dispatching another prompt.
            data.integration_activity = None;
            data.integration_ready_after = Instant::now();
        }
    });
}

#[tauri::command]
fn edit_chat_message(data: State<'_, Managed>, id: u64, action: String, text: Option<String>) -> Result<(), String> {
    data.lock().unwrap().conversation_messages.iter_mut()
        .find(|message| message.id == id).ok_or("This message is no longer available.")?
        .edit(&action, text)
}

#[tauri::command]
fn mark_chat_reply_read(data: State<'_, Managed>, id: u64) {
    let mut data = data.lock().unwrap();
    if data.integration_replies.iter().any(|(reply, _)| *reply == id) {
        data.read_replies.insert(id);
    }
}

fn routes_to_assistant(talk: bool, input: &str, custom: &[tanuki_command::CustomCommand]) -> bool {
    talk && !tanuki_command::recognizes(input, custom)
}

#[tauri::command]
async fn run_command(app: AppHandle, input: String, images: Option<Vec<String>>) -> Result<CommandResult, String> {
    execute_command(app, input, images.unwrap_or_default(), false).await
}

async fn execute_command(
    app: AppHandle,
    input: String,
    images: Vec<String>,
    quick: bool,
) -> Result<CommandResult, String> {
    let state = app.state::<Managed>();
    let (settings, generation, talk) = {
        let mut data = state.lock().unwrap();
        data.mark_activity();
        let settings = &data.store.saved.settings;
        (settings.active_integration().cloned(), data.integration_generation,
            routes_to_assistant(settings.active_integration().is_some(), &input, &settings.commands))
    };
    if let Some(settings) = settings
        && talk
    {
        let text = if images.is_empty() && let Some(control) = chat_control(&input) {
            match control {
                ChatControl::Ask(group) => {
                    integration::approval_mode(&settings, "ask-mode", group).await?;
                    "Workspace returned to Ask mode.".into()
                }
                ChatControl::Decision { approve, auto, id } => {
                    if auto {
                        return Err("Manage workspace Auto-Approval in the connected assistant. Approve the individual request separately.".into());
                    }
                    let (revision, request) = {
                        let data = state.lock().unwrap();
                        if data.integration_generation != generation {
                            return Err("The integration changed. Review the current request.".into());
                        }
                        let request = if let Some(id) = id {
                            data.integration_approvals.iter().find(|item| item.id == id)
                        } else if data.integration_approvals.len() == 1 {
                            data.integration_approvals.first()
                        } else { None };
                        (data.integration_revision, request.cloned().ok_or("Select one pending request by ID in Inbox.")?)
                    };
                    resolve_approval(&app, &request.id, approve, Some((revision, request.clone()))).await?;
                    if approve { "Approved.".into() } else { "Declined.".into() }
                }
            }
        } else {
            conversation::validate(&input, &images)?;
            let queue = app.state::<tokio::sync::mpsc::Sender<QueuedPrompt>>();
            let mut data = state.lock().unwrap();
            if data.integration_generation != generation {
                return Err("The integration changed. Review the draft before sending.".into());
            }
            let id = data.integration_reply_id + 1;
            queue.try_send(QueuedPrompt { id, generation, settings })
                .map_err(|_| "The Assistant prompt queue is full.")?;
            data.integration_reply_id = id;
            data.integration_sent = id;
            if data.conversation_messages.len() >= 100
                && let Some(index) = data.conversation_messages.iter().position(|item| !item.pending())
            {
                data.conversation_messages.remove(index);
            }
            data.conversation_messages.push_back(conversation::Message::new(id, input, images));
            "Message queued.".into()
        };
        let (assistant_reply, submission_uncertain) = (false, false);
        return Ok(CommandResult {
            text,
            clipboard: None,
            copied: false,
            assistant_reply,
            submission_uncertain,
            local_command: false,
        });
    }
    if !images.is_empty() { return Err("Images can be sent in Talk mode only.".into()); }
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
        submission_uncertain: false,
        local_command: true,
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
    app.state::<Managed>().lock().unwrap().palette_opening = false;
    window.hide().map_err(|err| err.to_string())?;
    discard_pet_preview(app.state::<Managed>());
    Ok(())
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

#[cfg(target_os = "linux")]
fn restore_palette_resizing(window: tauri::WebviewWindow, minimum: LogicalSize<f64>) {
    glib::timeout_add_local_once(Duration::from_millis(250), move || {
        let _ = window.set_max_size(None::<Size>);
        let _ = window.set_min_size(Some(minimum));
        let _ = window.set_resizable(true);
    });
}

fn palette_theme(theme: Theme) -> (&'static str, Color) {
    match theme {
        Theme::Forest => ("forest", Color(0x20, 0x25, 0x20, 255)),
        Theme::Slate => ("slate", Color(0x20, 0x2a, 0x38, 255)),
        Theme::Dusk => ("dusk", Color(0x2c, 0x24, 0x32, 255)),
        Theme::Paper => ("paper", Color(0xff, 0xf8, 0xe9, 255)),
    }
}

#[tauri::command]
fn palette_ready(window: tauri::WebviewWindow, route_revision: Option<u64>) -> Result<(), String> {
    let state = window.state::<Managed>();
    let theme = {
        let mut data = state.lock().unwrap();
        if !data.palette_opening || route_revision.is_some_and(|revision| revision != data.route_revision) {
            return Ok(());
        }
        data.palette_opening = false;
        data.store.saved.settings.theme
    };
    if !window.is_visible().map_err(|err| err.to_string())? {
        let _ = window.set_fullscreen(false);
        let _ = window.unmaximize();
        let _ = window.set_background_color(Some(palette_theme(theme).1));
        #[cfg(target_os = "linux")]
        let defaults = &window.app_handle().config().app.windows[0];
        #[cfg(target_os = "linux")]
        let hyprland = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some();
        #[cfg(target_os = "linux")]
        if hyprland {
            // Hyprland floats fixed-size windows when they map.
            let size = LogicalSize::new(defaults.width, defaults.height);
            let _ = window.set_min_size(Some(size));
            let _ = window.set_max_size(Some(size));
            let _ = window.set_size(size);
            let _ = window.set_resizable(false);
        }
        window.show().map_err(|err| err.to_string())?;
        #[cfg(target_os = "linux")]
        if hyprland {
            let minimum = LogicalSize::new(defaults.min_width.unwrap_or(0.0), defaults.min_height.unwrap_or(0.0));
            restore_palette_resizing(window.clone(), minimum);
        }
    }
    let _ = window.unminimize();
    let _ = window.set_focus();
    Ok(())
}

fn open(app: &AppHandle, data: &mut AppData, route: &'static str) {
    data.route = route;
    data.route_revision += 1;
    data.palette_opening = true;
    data.mark_activity();
    if let Some(window) = app.get_webview_window("main") {
        if let Err(error) = window.emit("palette-open", ()) {
            eprintln!("tanuki: unable to reopen the palette: {error}");
        }
        return;
    }
    let mut config = app.config().app.windows[0].clone();
    config.visible = false;
    let (theme, background) = palette_theme(data.store.saved.settings.theme);
    let initialization = format!(r#"
        const applyTheme = () => {{
            if (!document.documentElement) return false;
            document.documentElement.dataset.theme = '{theme}';
            return true;
        }};
        if (!applyTheme()) {{
            const observer = new MutationObserver(() => {{
                if (applyTheme()) observer.disconnect();
            }});
            observer.observe(document, {{ childList: true }});
        }}
    "#);
    let dev_url = app
        .config()
        .build
        .dev_url
        .clone()
        .filter(|_| tauri::is_dev());
    let builder = WebviewWindowBuilder::from_config(app, &config).and_then(|builder| {
        builder
            .background_color(background)
            .initialization_script(initialization)
            .on_navigation(move |url| {
                if !url.username().is_empty() || url.password().is_some() {
                    return false;
                }
                let bundled = url.scheme() == "tauri"
                    && url.host_str() == Some("localhost")
                    && url.port().is_none();
                let windows_bundle = cfg!(windows) && url.scheme() == "http"
                    && url.host_str() == Some("tauri.localhost") && url.port().is_none();
                bundled || windows_bundle
                    || dev_url
                        .as_ref()
                        .is_some_and(|dev| url.origin() == dev.origin())
            })
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .build()
    });
    if let Err(error) = builder {
        data.palette_opening = false;
        eprintln!("tanuki: unable to open the palette: {error}");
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

#[cfg(windows)]
async fn desktop_notification(title: String, body: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        notify_rust::Notification::new().summary(&title).body(&body).show()
            .map(|_| ()).map_err(|error| error.to_string())
    }).await.map_err(|error| error.to_string())?
}

#[cfg(target_os = "linux")]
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
    let mut next_integration_check = Instant::now();
    let mut integration_revision = None;
    let mut assistant_activity = None;
    let mut background_working = false;
    let mut assistant_settings = None;
    let mut reply_feed = integration::ReplyFeed::default();
    let mut assistant_replies = std::collections::VecDeque::new();
    let mut balloon_reply_id = 0;
    let mut integration_poll_in_flight = false;
    let (integration_tx, integration_rx) = std::sync::mpsc::channel();
    let (decision_tx, decision_rx) = std::sync::mpsc::channel();
    let mut reviewed_approval = None::<(u64, integration::Approval)>;
    let mut approval_index = 0;
    let mut approval_token = 0i32;
    let mut approval_decision_pending = false;
    let mut approval_notice = String::new();
    const THINKING: &str = "Thinking…";
    let mut quick_talk = false;
    let mut thinking_phrase = None;
    let mut integration_sent = 0;
    let mut yawned = false;
    let (quick_tx, quick_rx) = std::sync::mpsc::channel();
    let scheduler = app.clone();
    let tick = move || {
        let managed = app.state::<Managed>();
        let mut data = managed.lock().unwrap();
        let mut next = None;
        let time = now();
        let settings = data.store.saved.settings.active_integration();
        let enabled = settings.is_some();
        if assistant_settings.as_ref() != settings {
            assistant_settings = settings.cloned();
            assistant_activity = None;
            background_working = false;
            thinking_phrase = None;
            reply_feed = integration::ReplyFeed::default();
            assistant_replies.clear();
            approval_notice.clear();
        }
        if integration_revision != Some(data.integration_revision) {
            integration_revision = Some(data.integration_revision);
            overlay.set_talk_mode(enabled);
            next_integration_check = Instant::now();
        }
        if let Some(settings) = settings
            && Instant::now() >= next_integration_check
            && !integration_poll_in_flight
        {
            next_integration_check = Instant::now() + Duration::from_secs(
                if data.conversation_messages.iter().any(conversation::Message::pending) || assistant_activity == Some(integration::Activity::Working) { 1 } else { 3 }
            );
            let sender = integration_tx.clone();
            let revision = data.integration_revision;
            let cursor = reply_feed.cursor();
            let settings = settings.clone();
            integration_poll_in_flight = true;
            let started = Instant::now();
            tauri::async_runtime::spawn(async move {
                let snapshot = integration::snapshot(&settings, cursor).await;
                let _ = sender.send((revision, started, snapshot));
            });
        }
        while let Ok((revision, started, snapshot)) = integration_rx.try_recv() {
            integration_poll_in_flight = false;
            if revision != data.integration_revision || !enabled {
                continue;
            }
            let snapshot = match snapshot {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    data.integration_activity = None;
                    data.integration_connection_error = Some(error);
                    assistant_activity = None;
                    background_working = false;
                    continue;
                }
            };
            let approvals = snapshot.approvals;
            let activity = if approvals.is_empty() {
                snapshot.state
            } else {
                integration::Activity::Blocked
            };
            assistant_activity = Some(activity);
            background_working = snapshot.background_working;
            if started >= data.integration_ready_after {
                data.integration_activity = Some(activity);
                data.integration_connection_error = None;
            }
            for text in reply_feed.receive(snapshot.page) {
                log_talk_reply(&mut data, text);
            }
            if approvals.iter().any(|item| !data.integration_approvals.iter().any(|previous| previous.id == item.id)) {
                let message = "The Assistant needs your approval. Review it in pet chat or Tanuki’s Inbox.";
                overlay.attention();
                if data.store.saved.settings.hidden || data.store.saved.settings.asleep || data.store.saved.settings.click_through || !overlay.supported {
                    tauri::async_runtime::spawn(async move {
                        let _ = desktop_notification("Assistant approval".into(), message.into()).await;
                    });
                }
            }
            data.integration_approvals = approvals;
        }
        for (id, text) in &data.integration_replies {
            if *id > balloon_reply_id {
                assistant_replies.push_back(text.clone());
                balloon_reply_id = *id;
            }
        }
        if let Ok((generation, result)) = decision_rx.try_recv() {
            approval_decision_pending = false;
            if generation == data.integration_generation {
                approval_notice = match result {
                    Ok(message) | Err(message) => message,
                };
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
                #[cfg(target_os = "linux")]
                Action::Move(monitor, x, y) => {
                    let settings = &mut next
                        .get_or_insert_with(|| data.store.saved.clone())
                        .settings;
                    overlay.place_drop(settings, monitor, x, y);
                }
                Action::Settings => open(&app, &mut data, "settings"),
                Action::Conversation => open(&app, &mut data, "conversation"),
                Action::ApprovalChoice { token, choice } => {
                    if token != approval_token || approval_decision_pending {
                        continue;
                    }
                    let Some((revision, request)) = reviewed_approval.clone() else { continue };
                    if revision != data.integration_revision || !data.integration_approvals.contains(&request) {
                        approval_notice = "This approval changed. Review the current request.".into();
                        continue;
                    }
                    if matches!(choice, ApprovalChoice::Next) {
                        approval_index = (approval_index + 1) % data.integration_approvals.len();
                        continue;
                    }
                    approval_decision_pending = true;
                    approval_notice.clear();
                    let generation = data.integration_generation;
                    let handle = app.clone();
                    let sender = decision_tx.clone();
                    tauri::async_runtime::spawn(async move {
                        let approve = !matches!(choice, ApprovalChoice::Deny);
                        let id = request.id.clone();
                        let result = resolve_approval(&handle, &id, approve, Some((revision, request))).await
                            .map(|()| {
                                if approve { "Approved.".into() } else { "Denied.".into() }
                            });
                        let _ = sender.send((generation, result));
                    });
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
                Action::Command(input, images) => {
                    quick_in_flight = true;
                    quick_talk = routes_to_assistant(enabled, &input, &data.store.saved.settings.commands);
                    if !quick_talk { balloon = None; }
                    let handle = app.clone();
                    let sender = quick_tx.clone();
                    tauri::async_runtime::spawn(async move {
                        let result = execute_command(handle, input.clone(), images, true)
                            .await
                            .map(|result| {
                                let assistant_reply = result.assistant_reply;
                                let uncertain = result.submission_uncertain;
                                let local_command = result.local_command;
                                let text = if assistant_reply || uncertain {
                                    result.text
                                } else {
                                    quick_confirmation(&input, result)
                                };
                                (text, assistant_reply, local_command)
                            });
                        let _ = sender.send(result);
                    });
                }
                Action::Quit => {
                    app.exit(0);
                    return false;
                }
            }
        }
        if let Ok(result) = quick_rx.try_recv() {
            quick_in_flight = false;
            let succeeded = result.is_ok();
            overlay.command_finished(succeeded);
            if matches!(&result, Ok((_, _, true))) {
                overlay.react();
            }
            let now = Instant::now();
            match result {
                Ok((text, true, _)) => assistant_replies.push_back(text),
                Ok((text, false, _)) if quick_talk => {
                    if text != "Message queued." { assistant_replies.push_back(text); }
                }
                Ok((text, false, _)) => balloon = Some(speech::Balloon::new(text, now)),
                Err(error) if quick_talk => {
                    let text = speech.chat_error(data.pet.phrases.get("error").map_or(&[], Vec::as_slice))
                        .map_or(error.clone(), |phrase| format!("{phrase}\n{error}"));
                    assistant_replies.push_back(text);
                }
                Err(error) => balloon = Some(speech::Balloon::new(error, now)),
            }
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
                                data.pet.phrases.get("completion").map_or(&[], Vec::as_slice),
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
        let now = Instant::now();
        let just_sent = integration_sent != data.integration_sent;
        if just_sent {
            integration_sent = data.integration_sent;
        }
        let thinking = enabled && (data.conversation_messages.iter().any(conversation::Message::pending)
            || assistant_activity == Some(integration::Activity::Working));
        if thinking {
            if thinking_phrase.is_none() || just_sent {
                let phrases = data.pet.phrases.get("waiting").or_else(|| data.pet.phrases.get("thinking"))
                    .map_or(&[][..], Vec::as_slice);
                thinking_phrase = Some(speech.thinking(phrases));
            }
        } else {
            thinking_phrase = None;
        }
        let working = thinking
            || integration::pet_is_working(saved.agents_working(), assistant_activity, background_working);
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
            working: working || (quick_in_flight && !quick_talk),
            asleep: !quick_in_flight && (saved.settings.asleep || ambient == Ambient::Asleep),
            tired: !quick_in_flight && ambient == Ambient::Tired && !saved.settings.asleep,
        };
        if let Some(tray) = &mut tray {
            tray.update(saved.settings.tray_icon, saved.settings.hidden);
        }
        let pet_asleep = saved.settings.asleep || ambient == Ambient::Asleep;
        let approval_waiting = !data.integration_approvals.is_empty();
        let queued_message = speech.has_pending() || !assistant_replies.is_empty();
        if balloon.as_mut().is_some_and(|line| {
            if approval_waiting {
                line.pause(now);
                false
            } else {
                !line.advance(now, overlay.holding_balloon() || pet_asleep, queued_message)
            }
        }) {
            balloon = None;
        }
        let ready_to_speak = !thinking && now >= quiet_until && balloon.is_none() && announcement.is_none();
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
        } else if !quick_in_flight && !approval_waiting && !pet_asleep && balloon.is_none() {
            if let Some(text) = update_announcement.take() {
                overlay.attention();
                balloon = Some(speech::Balloon::new(text, now));
            } else if let Some(text) = assistant_replies.pop_front() {
                balloon = Some(speech::Balloon::assistant_reply(text, now));
            } else if !thinking {
                balloon = speech.pop_balloon(now)
                    .or_else(|| announcement.take().map(|text| speech::Balloon::new(text, now)));
            }
        }
        if let Some(line) = &mut balloon {
            line.cap_duration(Duration::from_secs(u64::from(
                chatter
                    .balloon_max_seconds
                    .clamp(1, model::BALLOON_MAX_SECONDS),
            )));
        }
        if approval_index >= data.integration_approvals.len() {
            approval_index = 0;
        }
        let current_approval = data.integration_approvals.get(approval_index)
            .map(|item| (data.integration_revision, item.clone()));
        if current_approval != reviewed_approval {
            approval_token = if approval_token == i32::MAX { 1 } else { approval_token + 1 };
            reviewed_approval = current_approval;
        }
        if let Some((_, item)) = &reviewed_approval {
            let mut review = format!("Action: {}", item.summary);
            if let Some(workspace) = &item.workspace {
                review.push_str(&format!("\nWorkspace: {workspace}"));
            }
            if let Some(warning) = &item.warning {
                review.push_str(&format!("\n\n{warning}"));
            }
            review.push_str(&format!("\n\n{}", item.details));
            if item.requires_workspace_choice {
                review.push_str("\n\nUse the connected assistant to choose how to move the workspace.");
            }
            let can_approve = item.validate_decision(true).is_ok();
            overlay.approval(approval_token, &review, can_approve,
                data.integration_approvals.len() > 1,
                approval_decision_pending || data.integration_decisions.contains(&item.id)
                    || data.integration_connection_error.is_some());
        } else {
            overlay.approval(0, "", false, false, false);
        }
        let mut chat_status = Vec::new();
        if enabled {
            if !approval_notice.is_empty() {
                chat_status.push(approval_notice.clone());
            }
            if approval_decision_pending {
                chat_status.push("Sending approval decision…".into());
            }
            if let Some(error) = &data.integration_connection_error {
                chat_status.push(error.clone());
            }
        }
        overlay.conversation_unread(data.integration_replies.len() - data.read_replies.len());
        overlay.chat_status(&chat_status.join(" · "));
        let approval_prompt = reviewed_approval.as_ref().map(|(_, item)| {
            let summary = item.summary.chars().take(160).collect::<String>();
            format!("Approval needed\n{summary}\nClick to review in pet chat")
        });
        let shown_bubble = if approval_waiting {
            if saved.settings.click_through {
                "Approval needed · Open Inbox"
            } else if approval_decision_pending {
                "Sending approval decision…"
            } else {
                approval_prompt.as_deref().unwrap_or("Approval needed")
            }
        } else if pet_asleep {
            ""
        } else if quick_in_flight && !quick_talk {
            THINKING
        } else {
            balloon.as_ref().map_or_else(
                || thinking_phrase.as_deref().unwrap_or(""),
                speech::Balloon::display_text,
            )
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
            } else if quick_in_flight && !quick_talk {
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
        true
    };
    overlay::schedule(scheduler, tick);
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
            store.saved.reset_unconfirmed_activity();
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
            let overlay = Overlay::new(app.handle());
            let (integration_change, integration_updates) = tokio::sync::watch::channel(0);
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
                palette_opening: false,
                overlay_supported: overlay.supported,
                integration_revision: 0,
                integration_generation: 0,
                integration_change,
                integration_approvals: Vec::new(),
                integration_replies: Default::default(),
                integration_reply_id: 0,
                conversation_messages: Default::default(),
                read_replies: Default::default(),
                integration_sent: 0,
                integration_activity: None,
                integration_connection_error: None,
                integration_ready_after: Instant::now(),
                integration_decisions: Default::default(),
                issue,
                last_activity: Instant::now(),
                idle_delays: None,
            };
            if show || !overlay.supported {
                open(app.handle(), &mut data, "commands");
            }
            app.manage(Mutex::new(data));
            start_talk_queue(app.handle(), integration_updates);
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
            import_integration,
            set_integration_enabled,
            remove_integration,
            check_integration,
            resolve_integration_approval,
            save_chatter,
            preview_fact,
            run_command,
            edit_chat_message,
            mark_chat_reply_read,
            copy_text,
            preview_archive,
            create_pet_pack,
            discard_pet_preview,
            pet_preview,
            install_pet,
            replace_pet,
            activate_pet,
            remove_pet,
            hide_palette,
            palette_ready,
            test_notification,
            quit,
            #[cfg(windows)]
            overlay::pet_ready,
            #[cfg(windows)]
            overlay::pet_layout,
            #[cfg(windows)]
            overlay::pet_action,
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

#[cfg(test)]
mod talk_routing_tests {
    use super::*;

    #[test]
    fn assistant_chat_does_not_take_the_command_animation_path() {
        for input in ["hello", "hash sha256 hello", "/not-a-command", "/tmp/example"] {
            assert!(routes_to_assistant(true, input, &[]), "{input}");
        }
        assert!(!routes_to_assistant(true, "/hash sha256 hello", &[]));
        assert!(evaluate("/hash sha256 hello", &[], chrono::Utc::now()).is_ok());
        assert!(!routes_to_assistant(true, "/hash invalid hello", &[]));
        assert!(evaluate("/hash invalid hello", &[], chrono::Utc::now()).is_err());
        assert!(!routes_to_assistant(false, "hash sha256 hello", &[]));
    }
}
