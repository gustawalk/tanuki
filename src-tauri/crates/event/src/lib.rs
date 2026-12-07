use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs,
    str::FromStr,
    time::{SystemTime, UNIX_EPOCH},
};

pub const VERSION: u8 = 1;
pub const MAX_PACKET: usize = 8192;
const STALE_AFTER: i64 = 2 * 3600;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    SessionStart,
    SessionEnd,
    PromptSubmitted,
    PermissionRequested,
    ToolCompleted,
    TurnCompleted,
    TaskSucceeded,
}

impl Kind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::SessionStart => "Session started",
            Self::SessionEnd => "Session ended",
            Self::PromptSubmitted => "Prompt submitted",
            Self::PermissionRequested => "Permission requested",
            Self::ToolCompleted => "Tool completed",
            Self::TurnCompleted => "Turn completed",
            Self::TaskSucceeded => "Task succeeded",
        }
    }
}

impl FromStr for Kind {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        match input {
            "session-start" => Ok(Self::SessionStart),
            "session-end" => Ok(Self::SessionEnd),
            "prompt-submitted" => Ok(Self::PromptSubmitted),
            "permission-requested" => Ok(Self::PermissionRequested),
            "tool-completed" => Ok(Self::ToolCompleted),
            "turn-completed" => Ok(Self::TurnCompleted),
            "task-succeeded" => Ok(Self::TaskSucceeded),
            _ => Err(format!("Unknown event: {input}")),
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub source: String,
    pub session: String,
    pub kind: Kind,
    pub project: Option<String>,
    pub tool: Option<String>,
    pub tool_id: Option<String>,
    pub process: Option<Process>,
}

impl Event {
    pub fn valid(&self) -> bool {
        !self.source.is_empty()
            && self.source.len() <= 40
            && self
                .source
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            && !self.session.is_empty()
            && clean(&self.session, 256)
            && self.project.as_ref().is_none_or(|s| clean(s, 1024))
            && self.tool.as_ref().is_none_or(|s| clean(s, 128))
            && self.tool_id.as_ref().is_none_or(|s| clean(s, 256))
    }
}

fn clean(value: &str, max: usize) -> bool {
    value.len() <= max && !value.chars().any(char::is_control)
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Message {
    OpenPalette,
    Event(Event),
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Packet {
    pub version: u8,
    pub message: Message,
}

impl Packet {
    pub fn new(message: Message) -> Self {
        Self {
            version: VERSION,
            message,
        }
    }

    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_PACKET {
            return None;
        }
        let packet: Self = serde_json::from_slice(bytes).ok()?;
        if packet.version != VERSION
            || matches!(&packet.message, Message::Event(event) if !event.valid())
        {
            return None;
        }
        Some(packet)
    }
}

#[derive(Deserialize)]
struct HookInput {
    hook_event_name: String,
    session_id: String,
    cwd: Option<String>,
    tool_name: Option<String>,
    tool_use_id: Option<String>,
}

pub fn normalize_hook(source: &str, bytes: &[u8]) -> Option<Event> {
    if !matches!(source, "codex" | "claude") {
        return None;
    }
    let input: HookInput = serde_json::from_slice(bytes).ok()?;
    let kind = match input.hook_event_name.as_str() {
        "SessionStart" => Kind::SessionStart,
        "SessionEnd" => Kind::SessionEnd,
        "UserPromptSubmit" => Kind::PromptSubmitted,
        "PostToolUse" | "PostToolUseFailure" => Kind::ToolCompleted,
        "Stop" => Kind::TurnCompleted,
        _ => return None,
    };
    let tool_event = kind == Kind::ToolCompleted;
    let event = Event {
        source: source.into(),
        session: input.session_id,
        kind,
        project: input.cwd.filter(|value| clean(value, 1024)),
        tool: input
            .tool_name
            .filter(|value| tool_event && clean(value, 128)),
        tool_id: input
            .tool_use_id
            .filter(|value| tool_event && clean(value, 256)),
        process: agent_process(source),
    };
    event.valid().then_some(event)
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Process {
    pid: u32,
    started: u64,
}

struct ProcessStat {
    parent: u32,
    started: u64,
    zombie: bool,
}

fn process_stat(pid: u32) -> Option<ProcessStat> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let mut fields = text.rsplit_once(") ")?.1.split_whitespace();
    let zombie = fields.next()? == "Z";
    let parent = fields.next()?.parse().ok()?;
    let started = fields.nth(17)?.parse().ok()?;
    Some(ProcessStat {
        parent,
        started,
        zombie,
    })
}

fn agent_process(source: &str) -> Option<Process> {
    let mut pid = process_stat(std::process::id())?.parent;
    for _ in 0..16 {
        if pid <= 1 {
            break;
        }
        let stat = process_stat(pid)?;
        let exe = fs::read_link(format!("/proc/{pid}/exe")).ok();
        let name = exe
            .as_ref()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str());
        let comm = fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if name.is_some_and(|name| name == source || name.starts_with(&format!("{source}-")))
            || comm.trim() == source
        {
            return Some(Process {
                pid,
                started: stat.started,
            });
        }
        pid = stat.parent;
    }
    None
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Session {
    pub source: String,
    pub session: String,
    pub project: Option<String>,
    pub last: Kind,
    pub updated: i64,
    pub expired: bool,
    process: Option<Process>,
    pending: BTreeSet<String>,
    working: bool,
}

impl Session {
    pub fn new(event: &Event, now: i64) -> Self {
        let mut session = Self {
            source: event.source.clone(),
            session: event.session.clone(),
            project: None,
            last: event.kind,
            updated: now,
            expired: false,
            process: None,
            pending: BTreeSet::new(),
            working: false,
        };
        session.apply(event, now);
        session
    }

    pub fn apply(&mut self, event: &Event, now: i64) {
        if self.expired {
            self.pending.clear();
            self.working = false;
        }
        self.expired = false;
        self.last = event.kind;
        self.updated = now;
        if event.project.is_some() {
            self.project.clone_from(&event.project);
        }
        if event.process.is_some() {
            self.process.clone_from(&event.process);
        }
        match event.kind {
            Kind::SessionStart | Kind::SessionEnd | Kind::TurnCompleted | Kind::TaskSucceeded => {
                self.pending.clear();
                self.working = false;
                if event.kind == Kind::SessionStart {
                    self.process.clone_from(&event.process);
                }
            }
            Kind::PromptSubmitted => {
                self.pending.clear();
                self.working = true;
            }
            Kind::PermissionRequested => {
                self.pending
                    .insert(event.tool_id.clone().unwrap_or_default());
                self.working = true;
            }
            Kind::ToolCompleted => {
                self.pending.remove("");
                if let Some(id) = &event.tool_id {
                    self.pending.remove(id);
                } else if self.pending.len() == 1 {
                    self.pending.clear();
                }
                self.working = true;
            }
        }
    }

    pub fn expire(&mut self, now: i64) {
        if self.expired || self.last == Kind::SessionEnd {
            return;
        }
        let dead = self.process.as_ref().is_some_and(|process| {
            process_stat(process.pid)
                .is_none_or(|stat| stat.zombie || stat.started != process.started)
        });
        if dead || (self.process.is_none() && now.saturating_sub(self.updated) >= STALE_AFTER) {
            self.expired = true;
            self.working = false;
            self.pending.clear();
        }
    }

    pub fn needs_attention(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn working(&self) -> bool {
        self.working
    }

    pub fn label(&self) -> &'static str {
        if self.expired {
            "Session inactive"
        } else if self.needs_attention() {
            Kind::PermissionRequested.label()
        } else {
            self.last.label()
        }
    }
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

pub fn source_label(source: &str) -> &str {
    match source {
        "codex" => "Codex",
        "claude" => "Claude Code",
        _ => source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_permission_request_hooks() {
        let payload = br#"{"hook_event_name":"PermissionRequest","session_id":"check"}"#;
        assert!(normalize_hook("codex", payload).is_none());
        assert!(normalize_hook("claude", payload).is_none());
    }

    #[test]
    fn hook_copies_metadata_and_stop_completes_only_the_turn() {
        let mut event = normalize_hook(
            "codex",
            br#"{
            "hook_event_name":"Stop","session_id":"test","cwd":"/project",
            "prompt":"secret","transcript_path":"/secret","tool_input":{"secret":"abc"}
        }"#,
        )
        .unwrap();
        assert_eq!(event.kind, Kind::TurnCompleted);
        let json = serde_json::to_string(&Packet::new(Message::Event(event.clone()))).unwrap();
        assert!(!json.contains("secret"));
        event.process = None;
        let mut session = Session::new(&event, 100);
        assert_eq!(session.label(), "Turn completed");
        session.expire(100 + STALE_AFTER);
        assert!(session.expired);
    }
}
