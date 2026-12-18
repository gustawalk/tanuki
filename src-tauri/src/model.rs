use rand::Rng;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tanuki_command::{CustomCommand, ScheduleKind};
use tanuki_event::{Event, Kind, Session, source_label};
use tanuki_pet::{DEFAULT_ID, Pet};

pub const DEFAULT_PET: &[u8] = include_bytes!("../assets/default.pet");

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayIconStyle {
    #[default]
    Tanuki,
    Cat,
    Moon,
    Terminal,
    Fox,
    Leaf,
    Star,
    Frog,
    Cloud,
    Mushroom,
    Coffee,
    Candle,
    Planet,
    Flower,
    Paw,
    Ghost,
    Heart,
    Acorn,
}

impl<'de> Deserialize<'de> for TrayIconStyle {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Tolerate icons written by newer versions so a downgrade does not stop
        // Tanuki from starting with an otherwise readable config.
        Ok(match String::deserialize(deserializer)?.as_str() {
            "cat" => Self::Cat,
            "moon" => Self::Moon,
            "terminal" => Self::Terminal,
            "fox" => Self::Fox,
            "leaf" => Self::Leaf,
            "star" => Self::Star,
            "frog" => Self::Frog,
            "cloud" => Self::Cloud,
            "mushroom" => Self::Mushroom,
            "coffee" => Self::Coffee,
            "candle" => Self::Candle,
            "planet" => Self::Planet,
            "flower" => Self::Flower,
            "paw" => Self::Paw,
            "ghost" => Self::Ghost,
            "heart" => Self::Heart,
            "acorn" => Self::Acorn,
            _ => Self::Tanuki,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(i32)]
pub enum Theme {
    #[default]
    Forest,
    Slate,
    Dusk,
    Paper,
}

impl<'de> Deserialize<'de> for Theme {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "slate" => Self::Slate,
            "dusk" => Self::Dusk,
            "paper" => Self::Paper,
            _ => Self::Forest,
        })
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct IdleBehavior {
    pub enabled: bool,
    pub tired_min_seconds: u32,
    pub tired_max_seconds: u32,
    pub sleep_delay_seconds: u32,
    pub wake_on_hover: bool,
}

impl Default for IdleBehavior {
    fn default() -> Self {
        Self {
            enabled: true,
            tired_min_seconds: 180,
            tired_max_seconds: 180,
            sleep_delay_seconds: 120,
            wake_on_hover: false,
        }
    }
}

impl IdleBehavior {
    pub fn valid(self) -> bool {
        (1..=86_400).contains(&self.tired_min_seconds)
            && (self.tired_min_seconds..=86_400).contains(&self.tired_max_seconds)
            && (1..=86_400).contains(&self.sleep_delay_seconds)
    }
    pub fn delays(self) -> (Duration, Duration) {
        let config = if self.valid() { self } else { Self::default() };
        let tired =
            rand::thread_rng().gen_range(config.tired_min_seconds..=config.tired_max_seconds);
        (
            Duration::from_secs(u64::from(tired)),
            Duration::from_secs(u64::from(config.sleep_delay_seconds)),
        )
    }
}

pub const MIN_SPEECH_SECONDS: u32 = 300;

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
pub struct SpeechInterval {
    pub min_seconds: u32,
    pub max_seconds: u32,
}

impl Default for SpeechInterval {
    fn default() -> Self {
        Self {
            min_seconds: MIN_SPEECH_SECONDS,
            max_seconds: 600,
        }
    }
}

impl SpeechInterval {
    pub fn valid(self) -> bool {
        (MIN_SPEECH_SECONDS..=86_400).contains(&self.min_seconds)
            && (self.min_seconds..=86_400).contains(&self.max_seconds)
    }

    pub fn delay(self) -> Duration {
        let range = if self.valid() { self } else { Self::default() };
        Duration::from_secs(u64::from(
            rand::thread_rng().gen_range(range.min_seconds..=range.max_seconds),
        ))
    }
}

pub const BALLOON_MAX_SECONDS: u32 = 30;

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Chatter {
    pub balloon_max_seconds: u32,
    pub idle_facts: bool,
    pub idle_lines: bool,
    pub fact_interval: SpeechInterval,
    #[serde(rename = "fact_seconds", skip_serializing)]
    legacy_fact_seconds: Option<u32>,
    pub topics: Vec<String>,
    // Preserve text entered by older versions so it can still be recovered for a pet pack.
    #[serde(rename = "completion_lines", skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    legacy_completion_lines: std::collections::BTreeMap<String, Vec<String>>,
    pub agent_updates: bool,
    pub agent_reply_previews: bool,
    pub agent_project_folder: bool,
    pub agent_session_title: bool,
    pub working_lines: bool,
    pub work_interval: SpeechInterval,
    #[serde(rename = "work_seconds", skip_serializing)]
    legacy_work_seconds: Option<u32>,
    pub interaction_lines: bool,
}

impl Default for Chatter {
    fn default() -> Self {
        Self {
            balloon_max_seconds: 10,
            idle_facts: false,
            idle_lines: true,
            fact_interval: SpeechInterval::default(),
            legacy_fact_seconds: None,
            topics: vec![
                "Astronomy".into(),
                "Wildlife".into(),
                "Computing history".into(),
            ],
            legacy_completion_lines: Default::default(),
            agent_updates: true,
            agent_reply_previews: true,
            agent_project_folder: true,
            agent_session_title: true,
            working_lines: true,
            work_interval: SpeechInterval::default(),
            legacy_work_seconds: None,
            interaction_lines: true,
        }
    }
}

impl Chatter {
    pub fn agent_context(&self, project: Option<&str>, title: Option<&str>) -> String {
        let folder = project
            .filter(|_| self.agent_project_folder)
            .and_then(|path| std::path::Path::new(path).file_name())
            .and_then(|name| name.to_str());
        let title = title.filter(|title| self.agent_session_title && Some(*title) != folder);
        match (folder, title) {
            (Some(folder), Some(title)) => format!("{folder} · {title}"),
            (Some(label), None) | (None, Some(label)) => label.to_owned(),
            (None, None) => String::new(),
        }
    }

    fn migrate_intervals(&mut self) {
        self.balloon_max_seconds = self.balloon_max_seconds.clamp(1, BALLOON_MAX_SECONDS);
        for (legacy, interval) in [
            (self.legacy_fact_seconds.take(), &mut self.fact_interval),
            (self.legacy_work_seconds.take(), &mut self.work_interval),
        ] {
            if !interval.valid() {
                *interval = SpeechInterval::default();
            }
            if *interval == SpeechInterval::default()
                && let Some(seconds) =
                    legacy.filter(|seconds| (MIN_SPEECH_SECONDS..=86_400).contains(seconds))
            {
                *interval = SpeechInterval {
                    min_seconds: seconds,
                    max_seconds: seconds,
                };
            }
        }
    }

    pub fn validate(&mut self) -> Result<(), String> {
        if !(1..=BALLOON_MAX_SECONDS).contains(&self.balloon_max_seconds) {
            return Err(format!(
                "Choose a maximum balloon duration from 1 to {BALLOON_MAX_SECONDS} seconds."
            ));
        }
        if !self.fact_interval.valid() || !self.work_interval.valid() {
            return Err("Speech intervals must be at least 5 minutes. The latest time must equal or exceed the earliest.".into());
        }
        let mut unique = std::collections::BTreeSet::new();
        self.topics = self
            .topics
            .iter()
            .map(|topic| topic.trim())
            .filter(|topic| !topic.is_empty() && unique.insert(topic.to_lowercase()))
            .map(str::to_owned)
            .collect();
        if self.topics.len() > 12
            || self
                .topics
                .iter()
                .any(|topic| !crate::facts::valid_topic(topic))
        {
            return Err("Enter up to 12 topics of at most 80 characters, one per line.".into());
        }
        if self.idle_facts && self.topics.is_empty() {
            return Err("Add at least one topic for idle facts.".into());
        }
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct Settings {
    pub monitor: String,
    pub x: i32,
    pub y: i32,
    pub size: i32,
    pub speed: f64,
    pub click_through: bool,
    #[serde(default)]
    pub flip_sprite: bool,
    pub hidden: bool,
    pub asleep: bool,
    pub idle_behavior: IdleBehavior,
    pub chatter: Chatter,
    pub theme: Theme,
    pub pet: String,
    pub tray_icon: Option<TrayIconStyle>,
    pub commands: Vec<CustomCommand>,
    pub integrations: Vec<crate::integration::Manifest>,
    pub active_integration_id: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            monitor: String::new(),
            x: -1,
            y: -1,
            size: 128,
            speed: 1.0,
            click_through: false,
            flip_sprite: false,
            hidden: false,
            asleep: false,
            idle_behavior: IdleBehavior::default(),
            chatter: Chatter::default(),
            theme: Theme::default(),
            pet: DEFAULT_ID.into(),
            tray_icon: None,
            commands: Vec::new(),
            integrations: Vec::new(),
            active_integration_id: None,
        }
    }
}

impl Settings {
    pub fn integration(&self, id: &str) -> Option<&crate::integration::Manifest> {
        self.integrations.iter().find(|item| item.id == id)
    }

    pub fn active_integration(&self) -> Option<&crate::integration::Manifest> {
        self.integration(self.active_integration_id.as_deref()?)
    }

    pub fn import_integration(&mut self, manifest: crate::integration::Manifest) -> Result<(), String> {
        manifest.validate()?;
        if self.integration(&manifest.id).is_some() {
            return Err("An integration with this ID is already installed.".into());
        }
        self.integrations.push(manifest);
        Ok(())
    }

    pub fn set_integration_enabled(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        if self.integration(id).is_none() {
            return Err("This integration is no longer installed.".into());
        }
        if enabled {
            self.active_integration_id = Some(id.into());
        } else if self.active_integration_id.as_deref() == Some(id) {
            self.active_integration_id = None;
        }
        Ok(())
    }

    pub fn remove_integration(&mut self, id: &str) -> Result<(), String> {
        self.set_integration_enabled(id, false)?;
        self.integrations.retain(|item| item.id != id);
        Ok(())
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Notice {
    pub id: u64,
    pub title: String,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    pub at: i64,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Deadline {
    pub kind: ScheduleKind,
    pub at: i64,
    pub label: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Note {
    pub id: u64,
    pub text: String,
}

fn read_notes<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Note>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Numbered(Note),
        Legacy(String),
    }

    let entries = Vec::<Entry>::deserialize(deserializer)?;
    let mut max_id = entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Numbered(note) => Some(note.id),
            Entry::Legacy(_) => None,
        })
        .max()
        .unwrap_or(0);
    entries
        .into_iter()
        .map(|entry| match entry {
            Entry::Numbered(note) => Ok(note),
            Entry::Legacy(text) => {
                max_id = max_id
                    .checked_add(1)
                    .ok_or_else(|| serde::de::Error::custom("Note number overflow"))?;
                Ok(Note { id: max_id, text })
            }
        })
        .collect()
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Saved {
    pub settings: Settings,
    pub sessions: Vec<Session>,
    pub inbox: Vec<Notice>,
    pub deadlines: Vec<Deadline>,
    #[serde(deserialize_with = "read_notes")]
    pub notes: Vec<Note>,
    next_note: u64,
    next_notice: u64,
}

impl Saved {
    pub fn reset_unconfirmed_activity(&mut self) {
        for session in &mut self.sessions {
            if session.working() || session.needs_attention() {
                session.clear_activity();
            }
        }
    }

    pub fn agents_working(&self) -> bool {
        self.sessions
            .iter()
            .any(|session| session.working() && session.last != Kind::PermissionRequested)
    }

    pub fn save_note(&mut self, text: String) -> Result<u64, String> {
        if text.len() > 4096 || self.notes.len() >= 500 {
            return Err("Notes are limited to 4 KiB each and 500 entries".into());
        }
        let latest = self.notes.iter().map(|note| note.id).max().unwrap_or(0);
        self.next_note = self
            .next_note
            .max(latest)
            .checked_add(1)
            .ok_or("Note number overflow")?;
        self.notes.push(Note {
            id: self.next_note,
            text,
        });
        Ok(self.next_note)
    }

    pub fn remove_note(&mut self, id: u64) -> Result<(), String> {
        let index = self
            .notes
            .iter()
            .position(|note| note.id == id)
            .ok_or_else(|| format!("No note #{id}. Run /note to see your notes."))?;
        self.next_note = self.next_note.max(id);
        self.notes.remove(index);
        Ok(())
    }

    fn notice(&mut self, title: String, detail: String, reply: Option<String>, at: i64) {
        self.next_notice += 1;
        self.inbox.push(Notice {
            id: self.next_notice,
            title,
            detail,
            reply,
            at,
        });
        if self.inbox.len() > 500 {
            self.inbox.remove(0);
        }
    }

    pub fn absorb(&mut self, event: &Event, now: i64) -> bool {
        if event.kind == Kind::PermissionRequested {
            return false;
        }
        let matches = |session: &&mut Session| {
            session.source == event.source && session.session == event.session
        };
        let session = if let Some(session) = self.sessions.iter_mut().find(matches) {
            if event.kind == Kind::TurnCompleted
                && event.turn_id.is_some()
                && event.turn_id == session.completed_turn
            {
                return false;
            }
            session.apply(event, now);
            session
        } else if matches!(
            event.kind,
            Kind::ToolCompleted | Kind::TurnInterrupted | Kind::SubagentStopped
        ) {
            return false;
        } else {
            self.sessions.push(Session::new(event, now));
            self.sessions.last_mut().unwrap()
        };
        if matches!(event.kind, Kind::TurnCompleted | Kind::TaskSucceeded) {
            let mut detail = self
                .settings
                .chatter
                .agent_context(session.project.as_deref(), session.title.as_deref());
            if let Some(tool) = &event.tool {
                if !detail.is_empty() {
                    detail.push_str(" · ");
                }
                detail.push_str(tool);
            }
            let reply = event
                .reply_preview
                .clone()
                .filter(|_| self.settings.chatter.agent_reply_previews);
            self.notice(
                format!("{} · {}", source_label(&event.source), event.kind.label()),
                detail,
                reply,
                now,
            );
        }
        if self.sessions.len() > 200 {
            let oldest = self
                .sessions
                .iter()
                .enumerate()
                .min_by_key(|(_, session)| {
                    (
                        session.needs_attention() || session.working(),
                        session.updated,
                    )
                })
                .unwrap()
                .0;
            self.sessions.remove(oldest);
        }
        true
    }

    pub fn tick(&mut self, now: i64) -> (bool, Vec<Deadline>) {
        let mut changed = false;
        for session in &mut self.sessions {
            let expired = session.expired;
            session.expire(now);
            changed |= expired != session.expired;
        }
        let (ready, pending): (Vec<_>, Vec<_>) = std::mem::take(&mut self.deadlines)
            .into_iter()
            .partition(|deadline| deadline.at <= now);
        self.deadlines = pending;
        for deadline in &ready {
            let title = match deadline.kind {
                ScheduleKind::Timer => "Timer finished",
                ScheduleKind::Reminder => "Reminder",
            };
            self.notice(title.into(), deadline.label.clone(), None, now);
            changed = true;
        }
        (changed, ready)
    }

    pub fn agent_summary(&self) -> String {
        if self.sessions.is_empty() {
            return "No agent sessions reported yet".into();
        }
        self.sessions
            .iter()
            .rev()
            .map(|session| {
                format!(
                    "{} · {}\n{}\nSession {}  ·  {}",
                    source_label(&session.source),
                    session.label(),
                    session.project.as_deref().unwrap_or("Project unavailable"),
                    session.session,
                    command_time(session.updated)
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

#[cfg(unix)]
pub fn command_time(seconds: i64) -> String {
    // Deadlines are stored as Unix seconds. Render local time via the frontend for inbox entries.
    let mut local = std::mem::MaybeUninit::<libc::tm>::uninit();
    let mut buffer = [0; 64];
    unsafe {
        if libc::localtime_r(&seconds, local.as_mut_ptr()).is_null() {
            return seconds.to_string();
        }
        let size = libc::strftime(
            buffer.as_mut_ptr(),
            buffer.len(),
            c"%Y-%m-%d %H:%M:%S %Z".as_ptr(),
            local.as_ptr(),
        );
        if size == 0 {
            return seconds.to_string();
        }
        std::ffi::CStr::from_ptr(buffer.as_ptr())
            .to_string_lossy()
            .into_owned()
    }
}

#[cfg(windows)]
pub fn command_time(seconds: i64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_opt(seconds, 0).single().map_or_else(
        || seconds.to_string(),
        |time| time.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
    )
}

pub struct Store {
    pub root: PathBuf,
    pub saved: Saved,
}

impl Store {
    pub fn load(root: PathBuf) -> Result<Self, Box<dyn std::error::Error>> {
        fs::DirBuilder::new()
            .recursive(true)
            .create(root.join("pets"))?;
        let state = root.join("state.json");
        let mut saved: Saved = match fs::read(&state) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(saved) => saved,
                Err(error) => {
                    eprintln!("tanuki: ignoring unreadable {}: {error}", state.display());
                    if let Err(error) = fs::rename(&state, root.join("state.json.invalid")) {
                        eprintln!("tanuki: could not back up the unreadable state: {error}");
                    }
                    Saved::default()
                }
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => Saved::default(),
            Err(error) => return Err(error.into()),
        };
        saved.settings.chatter.migrate_intervals();
        Ok(Self { root, saved })
    }

    pub fn commit(&mut self, next: Saved) -> Result<(), String> {
        let bytes = serde_json::to_vec(&next).map_err(|err| err.to_string())?;
        atomic_write(&self.root.join("state.json"), &bytes).map_err(|err| err.to_string())?;
        self.saved = next;
        Ok(())
    }

    pub fn read_pet(&self, id: &str) -> Result<Pet, String> {
        if id == DEFAULT_ID {
            return Pet::from_archive(DEFAULT_PET);
        }
        if !tanuki_pet::valid_id(id) {
            return Err("Invalid pet ID".into());
        }
        let bytes = tanuki_pet::read_archive(&self.root.join("pets").join(format!("{id}.pet")))?;
        let pet = Pet::from_archive(&bytes)?;
        if pet.id != id {
            return Err("Installed pet ID does not match its file".into());
        }
        Ok(pet)
    }

    pub fn install_pet(&self, pet: &Pet, bytes: &[u8]) -> Result<(), String> {
        if pet.id == DEFAULT_ID {
            return Err("The bundled Tanuki ID is reserved".into());
        }
        let path = self.root.join("pets").join(format!("{}.pet", pet.id));
        if path.exists() {
            return Err("A pet with this ID is already installed".into());
        }
        atomic_write(&path, bytes).map_err(|err| err.to_string())
    }

    pub fn replace_pet(&self, id: &str, bytes: &[u8]) -> Result<Pet, String> {
        if id == DEFAULT_ID {
            return Err("The bundled pet cannot be replaced".into());
        }
        self.read_pet(id)?;
        let bytes = tanuki_pet::replace_archive_id(bytes, id)?;
        let pet = Pet::from_archive(&bytes)?;
        atomic_write(&self.root.join("pets").join(format!("{id}.pet")), &bytes)
            .map_err(|err| err.to_string())?;
        Ok(pet)
    }

    pub fn remove_pet(&self, id: &str) -> Result<(), String> {
        if !tanuki_pet::valid_id(id) || id == DEFAULT_ID {
            return Err("The bundled pet cannot be removed".into());
        }
        if self.saved.settings.pet == id {
            return Err("Switch to another pet before removing this pack".into());
        }
        fs::remove_file(self.root.join("pets").join(format!("{id}.pet")))
            .map_err(|error| error.to_string())
    }

    pub fn installed(&self) -> Vec<String> {
        let mut ids = vec![DEFAULT_ID.into()];
        if let Ok(entries) = fs::read_dir(self.root.join("pets")) {
            ids.extend(entries.flatten().filter_map(|entry| {
                let path = entry.path();
                let id = path.file_stem()?.to_str()?;
                (path.extension()?.to_str()? == "pet"
                    && id != DEFAULT_ID
                    && tanuki_pet::valid_id(id))
                .then(|| id.to_owned())
            }));
        }
        ids[1..].sort();
        ids
    }
}

pub(crate) fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap();
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopened_pet_drops_unconfirmed_work_and_accepts_new_hooks() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::load(directory.path().into()).unwrap();
        let mut saved = store.saved.clone();
        let prompt = tanuki_event::normalize_hook(
            "codex",
            br#"{"hook_event_name":"UserPromptSubmit","session_id":"test","turn_id":"before-close"}"#,
        ).unwrap();
        saved.absorb(&prompt, 10);
        assert!(saved.agents_working());
        store.commit(saved).unwrap();
        let mut reopened = Store::load(directory.path().into()).unwrap().saved;
        reopened.reset_unconfirmed_activity();
        assert!(!reopened.agents_working());
        assert!(reopened.sessions[0].expired);

        let prompt = Event { turn_id: Some("after-reopen".into()), ..prompt };
        reopened.absorb(&prompt, 20);
        assert!(reopened.agents_working());
    }

    #[test]
    fn subagent_hooks_keep_the_animation_working_until_the_last_agent_stops() {
        use tanuki_animation::{Player, Signals};
        use tanuki_event::{Message, Packet, normalize_hook};

        let mut saved = Saved::default();
        let pet = Pet::from_archive(DEFAULT_PET).unwrap();
        let mut player = Player::default();
        let sequence = [
            ("codex", "parent", "UserPromptSubmit", None, true),
            ("codex", "parent", "SubagentStart", Some("a"), true),
            ("codex", "parent", "SubagentStart", Some("b"), true),
            ("codex", "parent", "Stop", None, true),
            ("claude", "other", "SubagentStart", Some("a"), true),
            ("codex", "parent", "SubagentStop", Some("a"), true),
            ("codex", "parent", "SubagentStop", Some("a"), true),
            ("codex", "parent", "SubagentStop", Some("b"), true),
            ("claude", "other", "SubagentStop", Some("a"), false),
        ];
        for (tick, (source, session, kind, agent, working)) in sequence.into_iter().enumerate() {
            let hook = serde_json::json!({
                "hook_event_name": kind, "session_id": session, "agent_id": agent,
            });
            let event = normalize_hook(source, &serde_json::to_vec(&hook).unwrap()).unwrap();
            let packet = Packet::new(Message::Event(event));
            let Message::Event(event) = Packet::parse(&serde_json::to_vec(&packet).unwrap())
                .unwrap()
                .message
            else {
                panic!("expected hook event");
            };
            assert!(saved.absorb(&event, tick as i64));
            let state = player
                .advance(
                    &pet,
                    Signals {
                        working: saved.agents_working(),
                        ..Signals::default()
                    },
                    true,
                    1.0,
                    std::time::Duration::from_millis(32),
                )
                .0;
            assert_eq!(
                state,
                if working {
                    tanuki_pet::State::Working
                } else {
                    tanuki_pet::State::Idle
                },
                "{source} {kind} {agent:?}"
            );
        }
        assert_eq!(saved.inbox.len(), 1);
    }

    #[test]
    fn inbox_stores_reply_separately_from_literal_context() {
        let event = tanuki_event::normalize_hook(
            "codex",
            br#"{"hook_event_name":"Stop","session_id":"test","cwd":"/projects/**folder**","last_assistant_message":"**word**"}"#,
        )
        .unwrap();
        let mut saved = Saved::default();
        saved.settings.chatter.agent_session_title = false;
        assert!(saved.absorb(&event, 100));
        assert_eq!(saved.inbox[0].detail, "**folder**");
        assert_eq!(saved.inbox[0].reply.as_deref(), Some("**word**"));

        let legacy: Notice = serde_json::from_str(
            r#"{"id":1,"title":"Old notice","detail":"Old detail","at":100,"read":false}"#,
        )
        .unwrap();
        assert_eq!(legacy.detail, "Old detail");
        assert!(legacy.reply.is_none());
        assert!(serde_json::to_value(&legacy).unwrap().get("read").is_none());
    }

    #[test]
    fn old_speech_timings_below_five_minutes_use_the_new_default() {
        let mut chatter: Chatter =
            serde_json::from_str(r#"{"fact_seconds":90,"work_seconds":900}"#).unwrap();
        chatter.migrate_intervals();
        assert!(
            chatter.fact_interval
                == SpeechInterval {
                    min_seconds: 300,
                    max_seconds: 600
                }
        );
        assert!(
            chatter.work_interval
                == SpeechInterval {
                    min_seconds: 900,
                    max_seconds: 900
                }
        );
        chatter.fact_interval.min_seconds = 299;
        assert!(chatter.validate().is_err());
    }

    #[test]
    fn unknown_saved_enum_values_fall_back_instead_of_failing() {
        let settings: Settings =
            serde_json::from_str(r#"{"tray_icon":"future-icon","theme":"future-theme"}"#).unwrap();
        assert_eq!(settings.tray_icon, Some(TrayIconStyle::Tanuki));
        assert_eq!(settings.theme, Theme::Forest);
        assert_eq!(
            serde_json::from_str::<TrayIconStyle>(r#""paw""#).unwrap(),
            TrayIconStyle::Paw
        );
    }

    #[test]
    fn integrations_switch_and_remove_across_restarts() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let first = crate::integration::Manifest {
            version: 1, id: "first".into(), name: "First".into(), protocol: "assistant-v1".into(),
            executable: root.join("first"), args: vec![],
        };
        let mut store = Store::load(root.into()).unwrap();
        let mut next = store.saved.clone();
        next.settings.import_integration(first.clone()).unwrap();
        next.settings.set_integration_enabled("first", true).unwrap();
        store.commit(next.clone()).unwrap();
        assert_eq!(store.saved.settings.active_integration(), Some(&first));
        assert!(next.settings.import_integration(first.clone()).is_err());
        let second = crate::integration::Manifest { id: "second".into(), ..first.clone() };
        next.settings.import_integration(second.clone()).unwrap();
        next.settings.set_integration_enabled("second", true).unwrap();
        next.settings.remove_integration("first").unwrap();
        assert_eq!(next.settings.active_integration(), Some(&second));
        store.commit(next).unwrap();

        let mut store = Store::load(root.into()).unwrap();
        assert_eq!(store.saved.settings.integrations, [second]);
        let mut next = store.saved.clone();
        next.settings.remove_integration("second").unwrap();
        store.commit(next).unwrap();
        let store = Store::load(root.into()).unwrap();
        assert!(store.saved.settings.active_integration().is_none());
        assert!(store.saved.settings.integrations.is_empty());
    }

    #[test]
    fn unreadable_state_is_backed_up_and_replaced_with_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let state = directory.path().join("state.json");
        fs::write(&state, b"{").unwrap();
        let store = Store::load(directory.path().into()).unwrap();
        assert_eq!(store.saved.settings.theme, Theme::Forest);
        assert!(directory.path().join("state.json.invalid").exists());
        assert!(!state.exists());
    }

    #[test]
    fn legacy_notes_gain_stable_numbers_and_removal_does_not_reuse_them() {
        let mut existing: Saved = serde_json::from_str(r#"{"notes":["oi","teste"]}"#).unwrap();
        assert_eq!(existing.notes[0].id, 1);
        assert_eq!(existing.notes[1].id, 2);
        existing.remove_note(2).unwrap();
        let mut reloaded: Saved =
            serde_json::from_slice(&serde_json::to_vec(&existing).unwrap()).unwrap();
        assert_eq!(reloaded.save_note("New note".into()).unwrap(), 3);
        assert!(reloaded.remove_note(2).is_err());
        assert_eq!(reloaded.notes[0].text, "oi");
        assert_eq!(reloaded.notes[1].text, "New note");
    }

    #[test]
    fn overdue_reminder_survives_restart_and_fires_once() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::load(directory.path().into()).unwrap();
        let mut next = store.saved.clone();
        next.deadlines.push(Deadline {
            kind: ScheduleKind::Reminder,
            at: 123,
            label: "Review".into(),
        });
        store.commit(next).unwrap();
        let mut store = Store::load(directory.path().into()).unwrap();
        let mut next = store.saved.clone();
        assert!(next.tick(124).0);
        store.commit(next).unwrap();
        let mut store = Store::load(directory.path().into()).unwrap();
        assert!(!store.saved.tick(125).0);
        assert_eq!(store.saved.inbox[0].detail, "Review");
    }
}
