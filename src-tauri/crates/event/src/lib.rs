use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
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
    TurnInterrupted,
    TaskSucceeded,
    SubagentStarted,
    SubagentStopped,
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
            Self::TurnInterrupted => "Turn interrupted",
            Self::TaskSucceeded => "Task succeeded",
            Self::SubagentStarted => "Subagent started",
            Self::SubagentStopped => "Subagent stopped",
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
            "turn-interrupted" => Ok(Self::TurnInterrupted),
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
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
            && match self.kind {
                Kind::SubagentStarted | Kind::SubagentStopped => self
                    .agent_id
                    .as_ref()
                    .is_some_and(|id| !id.is_empty() && clean(id, 256)),
                _ => self.agent_id.is_none(),
            }
            && self.tool.as_ref().is_none_or(|s| clean(s, 128))
            && self.tool_id.as_ref().is_none_or(|s| clean(s, 256))
            && self
                .session_title
                .as_ref()
                .is_none_or(|s| clean(s, 320) && !s.chars().any(direction_override))
            && self
                .turn_id
                .as_ref()
                .is_none_or(|s| !s.is_empty() && clean(s, 256))
            && self.reply_preview.as_ref().is_none_or(|s| {
                matches!(self.kind, Kind::TurnCompleted | Kind::TaskSucceeded)
                    && s.len() <= 960
                    && !s
                        .chars()
                        .any(|c| (c.is_control() && c != '\n') || direction_override(c))
            })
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

fn direction_override(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn short_reply(reply: &str) -> Option<String> {
    let normalized = reply.replace("\r\n", "\n").replace('\t', "    ");
    let mut chars = normalized
        .trim_matches('\n')
        .chars()
        .filter(|&c| (c == '\n' || !c.is_control()) && !direction_override(c));
    let mut preview: String = chars.by_ref().take(220).collect();
    if chars.next().is_some() {
        preview.push('…');
    }
    let preview = preview.trim_end();
    (!preview.trim().is_empty()).then(|| preview.to_owned())
}

#[derive(Deserialize)]
struct HookInput {
    hook_event_name: String,
    session_id: String,
    cwd: Option<String>,
    tool_name: Option<String>,
    tool_use_id: Option<String>,
    last_assistant_message: Option<String>,
    session_title: Option<String>,
    turn_id: Option<String>,
    agent_id: Option<String>,
    prompt: Option<String>,
}

fn brief_title(title: &str) -> Option<String> {
    let title: String = title
        .split_whitespace()
        .flat_map(|word| word.chars().chain(std::iter::once(' ')))
        .filter(|c| !c.is_control() && !direction_override(*c))
        .take(78)
        .collect();
    let title = title.trim();
    (!title.is_empty()).then(|| title.to_owned())
}

fn codex_title(session: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Row {
        id: String,
        thread_name: String,
    }

    let root = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".codex")))?;
    let mut index = fs::File::open(root.join("session_index.jsonl")).ok()?;
    const LIMIT: u64 = 1024 * 1024;
    let start = index.metadata().ok()?.len().saturating_sub(LIMIT);
    index.seek(SeekFrom::Start(start)).ok()?;
    let mut data = Vec::new();
    index.take(LIMIT).read_to_end(&mut data).ok()?;
    data.rsplit(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Row>(line).ok())
        .find(|row| row.id == session)
        .and_then(|row| brief_title(&row.thread_name))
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
        "Interrupt" if source == "codex" => Kind::TurnInterrupted,
        "SubagentStart" => Kind::SubagentStarted,
        "SubagentStop" => Kind::SubagentStopped,
        _ => return None,
    };
    let tool_event = kind == Kind::ToolCompleted;
    let session_title = input
        .session_title
        .as_deref()
        .and_then(brief_title)
        .or_else(|| {
            (source == "codex" && kind == Kind::TurnCompleted)
                .then(|| codex_title(&input.session_id))
                .flatten()
        })
        .or_else(|| {
            (kind == Kind::PromptSubmitted)
                .then(|| input.prompt.as_deref().and_then(brief_title))
                .flatten()
        });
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
        session_title,
        turn_id: input.turn_id.filter(|id| !id.is_empty() && clean(id, 256)),
        agent_id: if matches!(kind, Kind::SubagentStarted | Kind::SubagentStopped) {
            input.agent_id
        } else {
            None
        },
        reply_preview: if kind == Kind::TurnCompleted {
            input
                .last_assistant_message
                .as_deref()
                .and_then(short_reply)
        } else {
            None
        },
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
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub completed_turn: Option<String>,
    #[serde(default)]
    active_turn: Option<String>,
    process: Option<Process>,
    pending: BTreeSet<String>,
    working: bool,
    #[serde(default)]
    subagents: BTreeMap<String, Option<String>>,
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
            title: None,
            completed_turn: None,
            active_turn: None,
            process: None,
            pending: BTreeSet::new(),
            working: false,
            subagents: BTreeMap::new(),
        };
        session.apply(event, now);
        session
    }

    pub fn apply(&mut self, event: &Event, now: i64) {
        match event.kind {
            Kind::SubagentStarted => {
                if let Some(id) = &event.agent_id {
                    self.subagents.insert(id.clone(), event.turn_id.clone());
                    self.expired = false;
                    self.last = event.kind;
                    self.updated = now;
                    if event.process.is_some() {
                        self.process.clone_from(&event.process);
                    }
                }
                return;
            }
            Kind::SubagentStopped => {
                if let Some(id) = &event.agent_id
                    && self.subagents.get(id).is_some_and(|turn| {
                        !matches!((turn, &event.turn_id), (Some(active), Some(stopped)) if active != stopped)
                    })
                {
                    self.subagents.remove(id);
                    self.last = event.kind;
                    self.updated = now;
                }
                return;
            }
            Kind::SessionEnd => self.subagents.clear(),
            Kind::TurnInterrupted => self.subagents.retain(|_, turn| {
                matches!((turn.as_ref(), &event.turn_id), (Some(active), Some(interrupted)) if active != interrupted)
            }),
            _ => {}
        }
        if event.kind == Kind::TurnInterrupted
            && (!self.working
                || matches!((&self.active_turn, &event.turn_id), (Some(active), Some(interrupted)) if active != interrupted))
        {
            return;
        }
        // Tool hooks can arrive after Stop. They never start work on their own.
        if event.kind == Kind::ToolCompleted && (!self.working() || self.expired) {
            return;
        }
        if self.expired {
            self.pending.clear();
            self.working = false;
        }
        self.expired = false;
        self.last = event.kind;
        if event.kind == Kind::TurnCompleted || self.title.is_none() {
            if event.session_title.is_some() {
                self.title.clone_from(&event.session_title);
            }
        }
        if event.kind == Kind::TurnCompleted {
            self.completed_turn.clone_from(&event.turn_id);
        }
        self.updated = now;
        if event.project.is_some() {
            self.project.clone_from(&event.project);
        }
        if event.process.is_some() {
            self.process.clone_from(&event.process);
        }
        match event.kind {
            Kind::SessionStart
            | Kind::SessionEnd
            | Kind::TurnCompleted
            | Kind::TurnInterrupted
            | Kind::TaskSucceeded => {
                self.pending.clear();
                self.working = false;
                self.active_turn = None;
                if event.kind == Kind::SessionStart {
                    self.process.clone_from(&event.process);
                }
            }
            Kind::PromptSubmitted => {
                self.pending.clear();
                self.working = true;
                self.active_turn.clone_from(&event.turn_id);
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
            }
            Kind::SubagentStarted | Kind::SubagentStopped => unreachable!(),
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
        let stale = now.saturating_sub(self.updated) >= STALE_AFTER;
        if dead || (stale && (self.process.is_none() || self.working())) {
            self.clear_activity();
        }
    }

    /// Hook activity is transient because events can be missed while the receiver is offline.
    pub fn clear_activity(&mut self) {
        self.expired = true;
        self.working = false;
        self.active_turn = None;
        self.pending.clear();
        self.subagents.clear();
    }

    pub fn needs_attention(&self) -> bool {
        !self.pending.is_empty()
    }
    pub fn working(&self) -> bool {
        self.working || !self.subagents.is_empty()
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
    fn subagent_interrupt_clears_only_the_matching_turn() {
        let hook = |kind, turn, agent| {
            let input = serde_json::json!({
                "hook_event_name": kind, "session_id": "s", "turn_id": turn, "agent_id": agent,
            });
            normalize_hook("codex", &serde_json::to_vec(&input).unwrap()).unwrap()
        };
        let mut session = Session::new(&hook("SubagentStart", "one", "a"), 1);
        session.apply(&hook("SubagentStart", "two", "b"), 2);
        session.apply(&hook("Interrupt", "one", ""), 3);
        session.apply(&hook("SubagentStop", "one", "b"), 4);
        assert!(session.working());
        session.apply(&hook("SubagentStop", "two", "b"), 5);
        assert!(!session.working());
        assert!(
            normalize_hook(
                "codex",
                br#"{"hook_event_name":"SubagentStart","session_id":"s"}"#
            )
            .is_none()
        );
    }

    #[test]
    fn codex_interrupt_only_clears_the_matching_active_turn() {
        let prompt = normalize_hook(
            "codex",
            br#"{"hook_event_name":"UserPromptSubmit","session_id":"test","turn_id":"new"}"#,
        )
        .unwrap();
        let mut interrupt = normalize_hook(
            "codex",
            br#"{"hook_event_name":"Interrupt","session_id":"test","turn_id":"old"}"#,
        )
        .unwrap();
        let mut session = Session::new(&prompt, 100);
        session.apply(&interrupt, 101);
        assert!(session.working());

        interrupt.turn_id.clone_from(&prompt.turn_id);
        session.apply(&interrupt, 102);
        assert!(!session.working());
        assert_eq!(session.label(), "Turn interrupted");
        assert!(session.completed_turn.is_none());

        session.apply(&prompt, 103);
        assert!(session.working());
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

    #[test]
    fn reply_preview_preserves_markdown_through_the_hook_packet() {
        let event = normalize_hook(
            "codex",
            br##"{"hook_event_name":"Stop","session_id":"test","last_assistant_message":"# Ready\r\n\r\n- **word** and `code`\u202e"}"##,
        )
        .unwrap();
        let bytes = serde_json::to_vec(&Packet::new(Message::Event(event))).unwrap();
        let Message::Event(event) = Packet::parse(&bytes).unwrap().message else {
            panic!("expected a completion event");
        };
        assert_eq!(
            event.reply_preview.as_deref(),
            Some("# Ready\n\n- **word** and `code`")
        );
        assert_eq!(short_reply(&"🦝".repeat(240)).unwrap().chars().count(), 221);
    }
}
