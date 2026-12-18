use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use tanuki_animation::{Player, Signals};
use tanuki_pet::{Pet, State};
use tauri::{
    AppHandle, Emitter, Monitor, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, window::Color,
};
use windows_sys::Win32::UI::{
    Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
    WindowsAndMessaging::{
        GetForegroundWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SetForegroundWindow, SetWindowPos,
    },
};

pub use crate::overlay_common::{Action, ApprovalChoice, MonitorInfo, queue_action};
use crate::{
    model::{Settings, Theme},
    overlay_common::action_channel,
    speech::BalloonStyle,
};

#[derive(Clone, Copy, Deserialize)]
pub struct HitRegion {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl HitRegion {
    fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

#[derive(Default)]
struct Input {
    ready: bool,
    regions: Vec<HitRegion>,
    drag_requested: bool,
    previous_focus: isize,
}

static INPUT: Mutex<Input> = Mutex::new(Input {
    ready: false,
    regions: Vec::new(),
    drag_requested: false,
    previous_focus: 0,
});
thread_local! {
    static TICK: RefCell<Option<Box<dyn FnMut() -> bool>>> = RefCell::new(None);
}

pub fn update_completions(_: &[tanuki_command::CustomCommand]) {}
pub fn update_fact_topics(_: &[String]) {}

pub fn schedule(app: AppHandle, tick: impl FnMut() -> bool + 'static) {
    TICK.with(|slot| *slot.borrow_mut() = Some(Box::new(tick)));
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(32));
            let (tx, rx) = mpsc::sync_channel(1);
            if app
                .run_on_main_thread(move || {
                    let keep = TICK.with(|slot| {
                        let mut slot = slot.borrow_mut();
                        let keep = slot.as_mut().is_some_and(|tick| tick());
                        if !keep {
                            *slot = None;
                        }
                        keep
                    });
                    let _ = tx.send(keep);
                })
                .is_err()
                || !rx.recv().unwrap_or(false)
            {
                break;
            }
        }
    });
}

fn check_window(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "pet" {
        Ok(())
    } else {
        Err("Unavailable outside the pet overlay".into())
    }
}

#[tauri::command]
pub fn pet_ready(window: WebviewWindow) -> Result<(), String> {
    check_window(&window)?;
    INPUT.lock().unwrap().ready = true;
    Ok(())
}

#[tauri::command]
pub fn pet_layout(window: WebviewWindow, regions: Vec<HitRegion>) -> Result<(), String> {
    check_window(&window)?;
    if regions.len() > 5
        || regions.iter().any(|region| {
            ![region.x, region.y, region.width, region.height]
                .into_iter()
                .all(f64::is_finite)
                || region.width <= 0.0
                || region.height <= 0.0
        })
    {
        return Err("Invalid pet controls".into());
    }
    INPUT.lock().unwrap().regions = regions;
    Ok(())
}

#[tauri::command]
pub fn pet_action(
    window: WebviewWindow,
    action: &str,
    text: Option<String>,
    images: Option<Vec<String>>,
    token: Option<i32>,
) -> Result<(), String> {
    check_window(&window)?;
    let action = match action {
        "hover" => Action::Hover,
        "pet" => Action::Pet,
        "settings" => Action::Settings,
        "conversation" => Action::Conversation,
        "flip" => Action::FlipSprite,
        "grow" => Action::Resize(1),
        "shrink" => Action::Resize(-1),
        "hide" => Action::Hide,
        "quit" => Action::Quit,
        "drag" => {
            INPUT.lock().unwrap().drag_requested = true;
            Action::Wake
        }
        "focus" => {
            let handle = window.hwnd().map_err(|error| error.to_string())?.0.cast();
            let previous = unsafe { GetForegroundWindow() };
            if previous != handle {
                INPUT.lock().unwrap().previous_focus = previous as isize;
            }
            window
                .set_focusable(true)
                .map_err(|error| error.to_string())?;
            return window.set_focus().map_err(|error| error.to_string());
        }
        "blur" => return release_focus(&window),
        "submit" => Action::Command(text.unwrap_or_default(), images.unwrap_or_default()),
        "approve" | "deny" | "next" => Action::ApprovalChoice {
            token: token.ok_or("Missing approval token")?,
            choice: match action {
                "approve" => ApprovalChoice::Approve,
                "deny" => ApprovalChoice::Deny,
                _ => ApprovalChoice::Next,
            },
        },
        _ => return Err("Unknown pet action".into()),
    };
    queue_action(action);
    Ok(())
}

fn release_focus(window: &WebviewWindow) -> Result<(), String> {
    let previous = std::mem::take(&mut INPUT.lock().unwrap().previous_focus);
    if previous != 0
        && let Ok(handle) = window.hwnd()
    {
        unsafe {
            if GetForegroundWindow() == handle.0.cast() {
                SetForegroundWindow(previous as _);
            }
        }
    }
    window
        .set_focusable(false)
        .map_err(|error| error.to_string())
}

#[derive(Clone, Default, PartialEq, Serialize)]
struct Approval {
    token: i32,
    review: String,
    can_approve: bool,
    has_next: bool,
    pending: bool,
}

#[derive(Clone, Default, PartialEq, Serialize)]
struct View {
    x: i32,
    y: i32,
    size: i32,
    frame: u32,
    frames: u32,
    flipped: bool,
    click_through: bool,
    theme: &'static str,
    talk: bool,
    unread: usize,
    status: String,
    bubble: String,
    assistant_reply: bool,
    approval: Approval,
}

#[derive(Clone, Serialize)]
struct Sheet {
    image: String,
    width: u32,
    height: u32,
}

fn monitor_info(monitor: &Monitor) -> MonitorInfo {
    let name = monitor.name().cloned().unwrap_or_else(|| "Display".into());
    let position = monitor.position();
    MonitorInfo {
        id: format!("{name}@{},{}", position.x, position.y),
        name,
    }
}

fn markup_text(text: &str) -> String {
    text.replace("<b>", "")
        .replace("</b>", "")
        .replace("<i>", "")
        .replace("</i>", "")
        .replace("<tt>", "")
        .replace("</tt>", "")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub struct Overlay {
    pub actions: mpsc::Receiver<Action>,
    pub supported: bool,
    window: Option<WebviewWindow>,
    player: Player,
    sheet: Option<(u64, State)>,
    last: Instant,
    raise_at: Instant,
    visible: bool,
    ignoring: bool,
    over_pet: bool,
    origin: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>,
    drag: Option<(f64, f64)>,
    current: View,
    sent: Option<View>,
    bubble_source: Option<(String, BalloonStyle)>,
}

impl Overlay {
    pub fn new(app: &AppHandle) -> Self {
        let actions = action_channel();
        let dev = app
            .config()
            .build
            .dev_url
            .clone()
            .filter(|_| tauri::is_dev());
        let window =
            WebviewWindowBuilder::new(app, "pet", WebviewUrl::App(PathBuf::from("index.html")))
                .visible(false)
                .focused(false)
                .focusable(false)
                .transparent(true)
                .decorations(false)
                .shadow(false)
                .resizable(false)
                .skip_taskbar(true)
                .always_on_top(true)
                .background_color(Color(0, 0, 0, 0))
                .initialization_script("window.__TANUKI_PET__ = true;")
                .on_navigation(move |url| {
                    url.username().is_empty()
                        && url.password().is_none()
                        && ((url.scheme() == "http"
                            && url.host_str() == Some("tauri.localhost")
                            && url.port().is_none())
                            || dev.as_ref().is_some_and(|dev| url.origin() == dev.origin()))
                })
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                .build()
                .inspect_err(|error| eprintln!("tanuki: Windows overlay unavailable: {error}"))
                .ok();
        if let Some(window) = &window {
            let _ = window.set_ignore_cursor_events(true);
        }
        Self {
            actions,
            supported: window.is_some(),
            window,
            player: Player::default(),
            sheet: None,
            last: Instant::now(),
            raise_at: Instant::now(),
            visible: false,
            ignoring: true,
            over_pet: false,
            origin: None,
            drag: None,
            current: View::default(),
            sent: None,
            bubble_source: None,
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        self.current.theme = match theme {
            Theme::Forest => "forest",
            Theme::Slate => "slate",
            Theme::Dusk => "dusk",
            Theme::Paper => "paper",
        };
    }
    pub fn is_visible(&self) -> bool {
        self.visible
    }
    pub fn holding_balloon(&self) -> bool {
        self.visible && !self.ignoring
    }
    pub fn set_talk_mode(&mut self, enabled: bool) {
        self.current.talk = enabled;
    }
    pub fn chat_status(&mut self, status: &str) {
        self.current.status = status.into();
    }
    pub fn conversation_unread(&mut self, count: usize) {
        self.current.unread = count;
    }
    pub fn approval(
        &mut self,
        token: i32,
        review: &str,
        can_approve: bool,
        has_next: bool,
        pending: bool,
    ) {
        self.current.approval = Approval {
            token,
            review: review.into(),
            can_approve,
            has_next,
            pending,
        };
    }
    pub fn command_finished(&self, succeeded: bool) {
        if let Some(window) = &self.window {
            let _ = window.emit("pet-command-finished", succeeded);
        }
    }
    pub fn react(&mut self) {
        self.player.react(State::Happy);
    }
    pub fn attention(&mut self) {
        self.player.react(State::Attention);
    }
    pub fn pet(&mut self, pet: &Pet) {
        self.player.react(if pet.has_animation(State::Petting) {
            State::Petting
        } else {
            State::Happy
        });
    }

    pub fn draw(
        &mut self,
        settings: &mut Settings,
        pet: &Pet,
        revision: u64,
        signals: Signals,
        bubble: &str,
        style: BalloonStyle,
    ) -> Vec<MonitorInfo> {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last);
        self.last = now;
        let Some(window) = &self.window else {
            return Vec::new();
        };
        let monitors = window.available_monitors().unwrap_or_default();
        let choices: Vec<_> = monitors.iter().map(monitor_info).collect();
        let Some(mut index) = choices
            .iter()
            .position(|monitor| monitor.id == settings.monitor)
            .or_else(|| (!monitors.is_empty()).then_some(0))
        else {
            if self.visible {
                let _ = window.hide();
                self.visible = false;
            }
            return choices;
        };
        let (ready, drag_requested) = {
            let mut input = INPUT.lock().unwrap();
            (input.ready, std::mem::take(&mut input.drag_requested))
        };
        if !ready || settings.hidden {
            if self.visible {
                let _ = release_focus(window);
                let _ = window.hide();
                self.visible = false;
            }
            self.drag = None;
            return choices;
        }
        let cursor = window.cursor_position().ok();
        let pressed = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) < 0 };
        if settings.click_through {
            if !self.current.click_through {
                let _ = release_focus(window);
            }
            self.drag = None;
        } else if drag_requested
            && pressed
            && let (Some(cursor), Some((origin, _))) = (cursor, self.origin)
        {
            let scale = monitors[index].scale_factor();
            self.drag = Some((
                (cursor.x - f64::from(origin.x)) / scale - f64::from(self.current.x),
                (cursor.y - f64::from(origin.y)) / scale - f64::from(self.current.y),
            ));
        }
        if let (Some(_), Some(cursor)) = (self.drag, cursor)
            && let Some(candidate) = monitors.iter().position(|monitor| {
                let p = monitor.position();
                let s = monitor.size();
                cursor.x >= f64::from(p.x)
                    && cursor.x < f64::from(p.x) + f64::from(s.width)
                    && cursor.y >= f64::from(p.y)
                    && cursor.y < f64::from(p.y) + f64::from(s.height)
            })
        {
            index = candidate;
        }
        let monitor = &monitors[index];
        let scale = monitor.scale_factor();
        let origin = *monitor.position();
        let size = *monitor.size();
        let width = (f64::from(size.width) / scale).floor() as i32;
        let height = (f64::from(size.height) / scale).floor() as i32;
        let extent = settings.size.min(width).min(height).max(1);
        let position = if let (Some((dx, dy)), Some(cursor)) = (self.drag, cursor) {
            (
                ((cursor.x - f64::from(origin.x)) / scale - dx) as i32,
                ((cursor.y - f64::from(origin.y)) / scale - dy) as i32,
            )
        } else if settings.monitor.is_empty() && settings.x == -1 && settings.y == -1 {
            (width - extent - 30, height - extent - 68)
        } else {
            (settings.x, settings.y)
        };
        let x = position.0.clamp(0, (width - extent).max(0));
        let y = position.1.clamp(0, (height - extent).max(0));
        if self.drag.is_none() || !pressed {
            settings.monitor.clone_from(&choices[index].id);
            settings.x = x;
            settings.y = y;
            self.drag = None;
        }
        if self.origin != Some((origin, size)) {
            let _ = window.set_position(origin);
            let _ = window.set_size(size);
            self.origin = Some((origin, size));
        }
        let (state, frame) =
            self.player
                .advance(pet, signals, self.visible, settings.speed, elapsed);
        let (animation, _) = pet.animation(state);
        if self.sheet != Some((revision, state)) {
            let image = format!(
                "data:image/png;base64,{}",
                STANDARD.encode(animation.png.as_slice())
            );
            if window
                .emit(
                    "pet-sheet",
                    Sheet {
                        image,
                        width: animation.width,
                        height: animation.height,
                    },
                )
                .is_ok()
            {
                self.sheet = Some((revision, state));
            }
        }
        self.current.x = x;
        self.current.y = y;
        self.current.size = extent;
        self.current.frame = frame;
        self.current.frames = animation.frames;
        self.current.flipped = settings.flip_sprite;
        self.current.click_through = settings.click_through;
        self.current.assistant_reply = style == BalloonStyle::AssistantReply;
        if !self
            .bubble_source
            .as_ref()
            .is_some_and(|(text, previous_style)| text == bubble && *previous_style == style)
        {
            self.bubble_source = Some((bubble.into(), style));
            self.current.bubble = match style {
                BalloonStyle::MarkdownAgentContext | BalloonStyle::MarkdownAgentReply => {
                    markup_text(bubble)
                }
                _ => bubble.into(),
            };
        }
        let point = cursor.map(|cursor| {
            (
                (cursor.x - f64::from(origin.x)) / scale,
                (cursor.y - f64::from(origin.y)) / scale,
            )
        });
        let hit = point.is_some_and(|(x, y)| {
            INPUT
                .lock()
                .unwrap()
                .regions
                .iter()
                .any(|r| r.contains(x, y))
        });
        let over_pet = point.is_some_and(|(px, py)| {
            HitRegion {
                x: x.into(),
                y: y.into(),
                width: extent.into(),
                height: extent.into(),
            }
            .contains(px, py)
        });
        if over_pet && !self.over_pet && !settings.click_through {
            queue_action(Action::Hover);
        }
        self.over_pet = over_pet;
        let ignore = settings.click_through || (!hit && self.drag.is_none());
        if ignore != self.ignoring && window.set_ignore_cursor_events(ignore).is_ok() {
            self.ignoring = ignore;
        }
        if self.sent.as_ref() != Some(&self.current)
            && window.emit("pet-view", &self.current).is_ok()
        {
            self.sent = Some(self.current.clone());
        }
        if !self.visible && window.show().is_ok() {
            self.visible = true;
        }
        if now >= self.raise_at
            && let Ok(hwnd) = window.hwnd()
        {
            // Reassert topmost after another borderless app moves itself into the topmost band.
            unsafe {
                SetWindowPos(
                    hwnd.0.cast(),
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
            self.raise_at = now + Duration::from_millis(250);
        }
        choices
    }
}
