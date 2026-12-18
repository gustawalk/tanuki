use gtk::{gdk, glib::translate::ToGlibPtr, prelude::*};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    ffi::{CStr, CString, c_char, c_int},
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc},
    thread,
    time::{Duration, Instant},
};
use tanuki_animation::{Player, Signals};
use tanuki_pet::{Pet, State};

use crate::{model::{Settings, Theme}, overlay_common::action_channel};
pub use crate::overlay_common::{Action, ApprovalChoice, MonitorInfo, queue_action};

pub fn schedule(_: tauri::AppHandle, mut tick: impl FnMut() -> bool + 'static) {
    gtk::glib::timeout_add_local(Duration::from_millis(32), move || {
        if tick() { gtk::glib::ControlFlow::Continue } else { gtk::glib::ControlFlow::Break }
    });
}

unsafe extern "C" {
    fn tanuki_overlay_init(
        callback: extern "C" fn(c_int, c_int, c_int, *mut gdk::ffi::GdkMonitor),
        submit: extern "C" fn(*const c_char, *const *const c_char, usize),
        complete: extern "C" fn(*const c_char, *mut c_char, usize) -> c_int,
    ) -> c_int;
    fn tanuki_overlay_set_chat_status(status: *const c_char);
    fn tanuki_overlay_set_approval(token: c_int, review: *const c_char, can_approve: c_int,
        has_next: c_int, pending: c_int);
    fn tanuki_overlay_set_conversation(unread: c_int);
    fn tanuki_overlay_command_finished(succeeded: c_int);
    fn tanuki_overlay_set_talk_mode(enabled: c_int);
    fn tanuki_overlay_holding_balloon() -> c_int;
    fn tanuki_overlay_set_theme(theme: c_int);
    fn tanuki_overlay_reset_bounds();
    fn tanuki_overlay_include_bounds(bytes: *const u8, length: usize, frames: c_int);
    fn tanuki_overlay_sheet(
        bytes: *const u8,
        length: usize,
        frames: c_int,
        width: c_int,
        height: c_int,
        extent: c_int,
    );
    fn tanuki_overlay_update(
        monitor: *mut gdk::ffi::GdkMonitor,
        left: c_int,
        top: c_int,
        extent: c_int,
        transparent: c_int,
        visible: c_int,
        index: c_int,
        flipped: c_int,
        bubble: *const c_char,
        bubble_style: c_int,
    );
}

static TALK_MODE: AtomicBool = AtomicBool::new(false);
static CUSTOM_NAMES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static FACT_TOPICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn update_completions(commands: &[tanuki_command::CustomCommand]) {
    *CUSTOM_NAMES.lock().unwrap() = commands
        .iter()
        .map(|command| command.name.clone())
        .collect();
}

pub fn update_fact_topics(topics: &[String]) {
    *FACT_TOPICS.lock().unwrap() = topics.to_vec();
}

extern "C" fn complete(input: *const c_char, output: *mut c_char, capacity: usize) -> c_int {
    let Ok(input) = unsafe { CStr::from_ptr(input) }.to_str() else {
        return 0;
    };
    if TALK_MODE.load(Ordering::Relaxed) && !input.starts_with('/') {
        return 0;
    }
    let input = input.strip_prefix('/').unwrap_or(input).to_lowercase();
    let document_option = input.split_once(' ').and_then(|(name, tail)| {
        if !matches!(name, "cpf" | "cnpj" | "cep") {
            return None;
        }
        let tail = tail.trim_start();
        if !tail.contains(char::is_whitespace) {
            return Some((name, None, tail));
        }
        let (state, prefix) = tail.split_once(char::is_whitespace)?;
        let prefix = prefix.trim_start();
        (name == "cep"
            && !prefix.contains(char::is_whitespace)
            && tanuki_command::CEP_STATES
                .iter()
                .any(|(uf, _)| uf.eq_ignore_ascii_case(state)))
        .then_some((name, Some(state), prefix))
    });
    let candidates = if let Some((name, state, prefix)) = document_option {
        let options = ["--formatted", "--raw", "--prefix"]
            .into_iter()
            .filter(|option| {
                (*option != "--prefix" || name == "cep")
                    && *option != prefix
                    && option.starts_with(prefix)
            })
            .map(|option| {
                state.map_or_else(
                    || format!("{name} {option}"),
                    |uf| format!("{name} {uf} {option}"),
                )
            });
        let states = tanuki_command::CEP_STATES
            .iter()
            .map(|(uf, _)| uf.to_ascii_lowercase())
            .filter(|uf| name == "cep" && state.is_none() && uf != prefix && uf.starts_with(prefix))
            .map(|uf| format!("{name} {uf}"));
        options.chain(states).take(5).collect::<Vec<_>>()
    } else if let Some(prefix) = input
        .strip_prefix("fact ")
        .or_else(|| (input == "fact").then_some(""))
    {
        let prefix = prefix.trim_start();
        FACT_TOPICS
            .lock()
            .unwrap()
            .iter()
            .filter(|topic| {
                let lower = topic.to_lowercase();
                lower != prefix && lower.starts_with(prefix)
            })
            .take(5)
            .map(|topic| format!("fact {topic}"))
            .collect::<Vec<_>>()
    } else if let Some(prefix) = input
        .strip_prefix("say ")
        .or_else(|| (input == "say").then_some(""))
    {
        let prefix = prefix.trim_start();
        if prefix.contains(char::is_whitespace) {
            return 0;
        }
        tanuki_command::SAY_TOPICS
            .iter()
            .filter(|topic| **topic != prefix && topic.starts_with(prefix))
            .map(|topic| format!("say {topic}"))
            .collect::<Vec<_>>()
    } else {
        if input.is_empty()
            || !input
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return 0;
        }
        let custom = CUSTOM_NAMES.lock().unwrap();
        let mut names = tanuki_command::CATALOG
            .iter()
            .map(|entry| entry.name)
            .chain(custom.iter().map(String::as_str))
            .filter(|name| name.starts_with(&input));
        let Some(name) = names.next() else { return 0 };
        if name == input || names.any(|name| name == input) {
            return 0;
        }
        vec![name.to_owned()]
    };
    let joined = candidates.join("\n");
    if joined.is_empty() || joined.len() + 1 > capacity {
        return 0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(joined.as_ptr(), output.cast(), joined.len());
        *output.add(joined.len()) = 0;
    }
    1
}

extern "C" fn action(which: c_int, x: c_int, y: c_int, monitor: *mut gdk::ffi::GdkMonitor) {
    let value = match which {
        -3 => Action::Hover,
        -2 => Action::Wake,
        -1 => Action::Pet,
        0 => Action::Move(monitor as usize, x, y),
        1 => Action::Settings,
        2 => Action::FlipSprite,
        3 => Action::Resize(1),
        4 => Action::Resize(-1),
        5 => Action::Hide,
        6 => Action::Quit,
        8 | 9 | 11 => Action::ApprovalChoice {
            token: x,
            choice: match which {
                8 => ApprovalChoice::Approve,
                9 => ApprovalChoice::Deny,
                _ => ApprovalChoice::Next,
            },
        },
        12 => Action::Conversation,
        _ => return,
    };
    queue_action(value);
}

extern "C" fn submit(text: *const c_char, images: *const *const c_char, count: usize) {
    let text = unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned();
    let images = if count == 0 { Vec::new() } else {
        unsafe { std::slice::from_raw_parts(images, count) }
            .iter().map(|image| unsafe { CStr::from_ptr(*image) }.to_string_lossy().into_owned()).collect()
    };
    queue_action(Action::Command(text, images));
}

struct Target {
    info: MonitorInfo,
    monitor: gdk::Monitor,
    width: i32,
    height: i32,
}

// The preferred canvas origin can be negative when its transparent margin
// extends off-screen. Only an unplaced pet uses the initial -1 coordinates.
// GTK constrains the visible artwork without overwriting this preference
// when a wider animation temporarily needs more room.
fn preferred_position(settings: &Settings, width: i32, height: i32) -> (i32, i32, i32) {
    let size = settings.size.min(width).min(height).max(1);
    let axis = |value: i32, span: i32, inset: i32| {
        if settings.monitor.is_empty() && value == -1 {
            (span - size - inset).max(0)
        } else {
            value.clamp(1 - size, span.max(1) - 1)
        }
    };
    (
        axis(settings.x, width, 30),
        axis(settings.y, height, 68),
        size,
    )
}

#[derive(Clone, Deserialize)]
struct Output {
    name: String,
    description: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    scale: f64,
    transform: u8,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    focused: bool,
}

impl Output {
    fn logical_size(&self) -> (i32, i32) {
        let (width, height) = if self.transform % 2 == 0 {
            (self.width, self.height)
        } else {
            (self.height, self.width)
        };
        (
            (f64::from(width) / self.scale).round() as i32,
            (f64::from(height) / self.scale).round() as i32,
        )
    }
}

fn request<T: DeserializeOwned>(path: &PathBuf, command: &[u8]) -> Option<T> {
    let mut socket = UnixStream::connect(path).ok()?;
    socket
        .set_read_timeout(Some(Duration::from_millis(150)))
        .ok()?;
    socket
        .set_write_timeout(Some(Duration::from_millis(150)))
        .ok()?;
    socket.write_all(command).ok()?;
    let mut bytes = Vec::new();
    socket.take(1024 * 1024).read_to_end(&mut bytes).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn watch_outputs() -> Option<Arc<Mutex<Option<Vec<Output>>>>> {
    let path = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?)
        .join("hypr")
        .join(std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?)
        .join(".socket.sock");
    let result = Arc::new(Mutex::new(None));
    let exchange = Arc::clone(&result);
    thread::spawn(move || {
        loop {
            if let Some(outputs) = request(&path, b"j/monitors") {
                *exchange.lock().unwrap() = Some(outputs);
            }
            thread::sleep(Duration::from_millis(200));
        }
    });
    Some(result)
}

pub struct Overlay {
    pub actions: mpsc::Receiver<Action>,
    pub supported: bool,
    outputs: Option<Arc<Mutex<Option<Vec<Output>>>>>,
    player: Player,
    sheet: Option<(u64, State, i32)>,
    last: Instant,
    was_visible: bool,
    theme: Theme,
}

impl Overlay {
    pub fn new(_: &tauri::AppHandle) -> Self {
        let actions = action_channel();
        let supported = unsafe { tanuki_overlay_init(action, submit, complete) != 0 };
        Self {
            actions,
            supported,
            outputs: supported.then(watch_outputs).flatten(),
            player: Player::default(),
            sheet: None,
            last: Instant::now(),
            was_visible: false,
            theme: Theme::Forest,
        }
    }

    fn targets(&self) -> (Vec<Target>, bool) {
        if !self.supported {
            return (Vec::new(), false);
        }
        let Some(display) = gdk::Display::default() else {
            return (Vec::new(), false);
        };
        let outputs = self
            .outputs
            .as_ref()
            .and_then(|outputs| outputs.lock().unwrap().clone());
        if self.outputs.is_some() && outputs.is_none() {
            return (Vec::new(), false);
        }
        let mut monitors: Vec<_> = (0..display.n_monitors())
            .filter_map(|index| display.monitor(index))
            .collect();
        let Some(mut outputs) = outputs else {
            return (
                monitors
                    .into_iter()
                    .map(|monitor| {
                        let rect = monitor.geometry();
                        let model = monitor
                            .model()
                            .map(|name| name.to_string())
                            .unwrap_or_else(|| "Display".into());
                        Target {
                            info: MonitorInfo {
                                id: format!("{model}@{},{}", rect.x(), rect.y()),
                                name: model,
                            },
                            monitor,
                            width: rect.width(),
                            height: rect.height(),
                        }
                    })
                    .collect(),
                true,
            );
        };
        outputs.sort_by_key(|output| !output.focused);
        let targets = outputs
            .into_iter()
            .filter(|output| !output.disabled)
            .filter_map(|output| {
                let (width, height) = output.logical_size();
                let index = monitors
                    .iter()
                    .position(|monitor| {
                        let rect = monitor.geometry();
                        rect.x() == output.x && rect.y() == output.y
                    })
                    .or_else(|| {
                        // GTK exposes only model strings on Wayland. Use them if layout updates arrive
                        // on the compositor control socket before GDK sees the new output geometry.
                        let mut candidates = monitors.iter().enumerate().filter(|(_, monitor)| {
                            monitor
                                .model()
                                .is_some_and(|model| output.description.contains(model.as_str()))
                        });
                        let (index, _) = candidates.next()?;
                        candidates.next().is_none().then_some(index)
                    })?;
                Some(Target {
                    info: MonitorInfo {
                        id: output.name.clone(),
                        name: if output.description.is_empty() {
                            output.name
                        } else {
                            format!("{} · {}", output.name, output.description)
                        },
                    },
                    monitor: monitors.remove(index),
                    width,
                    height,
                })
            })
            .collect();
        (targets, true)
    }

    pub fn place_drop(&self, settings: &mut Settings, monitor: usize, x: i32, y: i32) {
        if let Some(target) = self
            .targets()
            .0
            .into_iter()
            .find(|target| target.monitor.as_ptr() as usize == monitor)
        {
            settings.monitor = target.info.id;
            settings.x = x;
            settings.y = y;
        }
    }

    pub fn set_theme(&mut self, theme: Theme) {
        if self.supported && self.theme != theme {
            self.theme = theme;
            unsafe { tanuki_overlay_set_theme(theme as c_int) };
        }
    }

    pub fn is_visible(&self) -> bool {
        self.was_visible
    }

    pub fn holding_balloon(&self) -> bool {
        self.was_visible && unsafe { tanuki_overlay_holding_balloon() != 0 }
    }

    pub fn set_talk_mode(&self, enabled: bool) {
        TALK_MODE.store(enabled, Ordering::Relaxed);
        if self.supported {
            unsafe { tanuki_overlay_set_talk_mode(enabled.into()) };
        }
    }

    pub fn chat_status(&self, status: &str) {
        if self.supported {
            let status = CString::new(status.replace('\0', "�")).unwrap();
            unsafe { tanuki_overlay_set_chat_status(status.as_ptr()) };
        }
    }

    pub fn conversation_unread(&self, count: usize) {
        if self.supported {
            unsafe { tanuki_overlay_set_conversation(count as c_int) };
        }
    }

    pub fn approval(&self, token: i32, review: &str, can_approve: bool,
                    has_next: bool, pending: bool) {
        if self.supported {
            let review = CString::new(review.replace('\0', "�")).unwrap();
            unsafe {
                tanuki_overlay_set_approval(token, review.as_ptr(), can_approve.into(),
                    has_next.into(), pending.into())
            };
        }
    }

    pub fn command_finished(&self, succeeded: bool) {
        unsafe { tanuki_overlay_command_finished(succeeded.into()) };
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
        bubble_style: crate::speech::BalloonStyle,
    ) -> Vec<MonitorInfo> {
        let now = Instant::now();
        let ticks = now.duration_since(self.last);
        self.last = now;
        let (targets, ready) = self.targets();
        let choices = targets.iter().map(|target| target.info.clone()).collect();
        let target = targets
            .iter()
            .find(|target| target.info.id == settings.monitor)
            .or_else(|| targets.first());
        if !ready || target.is_none() {
            if self.was_visible {
                unsafe {
                    tanuki_overlay_update(
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        0,
                        c"".as_ptr(),
                        0,
                    );
                }
            }
            self.was_visible = false;
            return choices;
        }
        let target = target.unwrap();
        let (x, y, size) = preferred_position(settings, target.width, target.height);
        settings.monitor.clone_from(&target.info.id);
        settings.x = x;
        settings.y = y;
        let visible = !settings.hidden;
        let (state, frame) = self.player.advance(
            pet,
            signals,
            visible && self.was_visible,
            settings.speed,
            ticks,
        );
        self.was_visible = visible;
        if visible && self.sheet.is_none_or(|(loaded, _, _)| loaded != revision) {
            unsafe {
                tanuki_overlay_reset_bounds();
                for state in State::ALL {
                    if pet.has_animation(state) {
                        let (animation, _) = pet.animation(state);
                        tanuki_overlay_include_bounds(
                            animation.png.as_ptr(),
                            animation.png.len(),
                            animation.frames as c_int,
                        );
                    }
                }
            }
        }
        if visible && self.sheet != Some((revision, state, size)) {
            let (animation, _) = pet.animation(state);
            unsafe {
                tanuki_overlay_sheet(
                    animation.png.as_ptr(),
                    animation.png.len(),
                    animation.frames as c_int,
                    animation.width as c_int,
                    animation.height as c_int,
                    size,
                );
            }
            self.sheet = Some((revision, state, size));
        }
        let message = CString::new(bubble).unwrap_or_default();
        unsafe {
            tanuki_overlay_update(
                target.monitor.to_glib_none().0,
                x,
                y,
                size,
                settings.click_through.into(),
                visible.into(),
                frame as c_int,
                settings.flip_sprite.into(),
                message.as_ptr(),
                bubble_style as c_int,
            );
        }
        choices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unplaced_pets_use_the_default_corner() {
        let mut settings = Settings::default();
        assert_eq!(preferred_position(&settings, 1920, 1080), (1762, 884, 128));
        settings.monitor = "DP-1".into();
        settings.size = 640;
        settings.x = -225;
        settings.y = -1;
        assert_eq!(preferred_position(&settings, 1920, 1080), (-225, -1, 640));
        settings.x = 1500;
        settings.y = 466;
        assert_eq!(preferred_position(&settings, 1920, 1080), (1500, 466, 640));
    }
}
