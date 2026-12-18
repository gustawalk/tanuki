use std::{
    path::PathBuf,
    process::{Output, Stdio},
    time::Duration,
};

use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub protocol: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
}

impl Manifest {
    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1
            || self.protocol != "assistant-v1"
            || self.name.trim().is_empty()
            || self.name.chars().any(char::is_control)
            || self.name.chars().count() > 100
            || self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || !self.executable.is_absolute()
            || self.args.len() > 16
        {
            return Err("Use a version 1 assistant-v1 manifest with a name and an absolute executable path.".into());
        }
        Ok(())
    }
}

const UNCERTAIN: &str = "The integration did not confirm submission. Check the Assistant before retrying; the message may already have arrived.";

#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Submission {
    Accepted,
    Queued,
    Rejected { message: String },
    Uncertain { reason: Option<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Working,
    Idle,
    Blocked,
    Starting,
    Stopped,
    Unavailable,
}

pub fn pet_is_working(
    agents_working: bool,
    assistant: Option<Activity>,
    background_working: bool,
) -> bool {
    background_working
        || match assistant {
            Some(Activity::Starting | Activity::Working) => true,
            Some(Activity::Idle | Activity::Blocked | Activity::Stopped) => false,
            Some(Activity::Unavailable) | None => agents_working,
        }
}

#[derive(serde::Deserialize)]
pub struct ReplyPage {
    cursor: String,
    replies: Vec<AssistantReply>,
}

#[derive(serde::Deserialize)]
struct AssistantReply {
    sequence: u64,
    text: String,
}

#[derive(Default)]
pub struct ReplyFeed {
    cursor: Option<String>,
    last_sequence: Option<u64>,
}

impl ReplyFeed {
    pub fn cursor(&self) -> Option<String> {
        self.cursor.clone()
    }

    pub fn receive(&mut self, page: ReplyPage) -> Vec<String> {
        let mut replies = Vec::new();
        for reply in page.replies {
            if self.last_sequence.is_none_or(|last| reply.sequence > last) {
                self.last_sequence = Some(reply.sequence);
                if !reply.text.trim().is_empty() {
                    replies.push(reply.text);
                }
            }
        }
        self.cursor = Some(page.cursor);
        replies
    }
}

#[derive(serde::Deserialize)]
pub struct Snapshot {
    pub state: Activity,
    #[serde(default)]
    pub background_working: bool,
    #[serde(default)]
    pub approvals: Vec<Approval>,
    #[serde(flatten)]
    pub page: ReplyPage,
}

pub async fn snapshot(integration: &Manifest, cursor: Option<String>) -> Result<Snapshot, String> {
    let payload = serde_json::json!({ "after": cursor }).to_string();
    let output = call(
        integration,
        "snapshot",
        Some(payload),
        Duration::from_secs(6),
    )
    .await?;
    serde_json::from_str(&output).map_err(|error| error.to_string())
}

pub async fn wait_for_idle(
    mut observe: impl FnMut() -> Result<(Option<Activity>, Option<String>), String>,
) -> Result<(), String> {
    let mut unavailable_since = tokio::time::Instant::now();
    loop {
        let (activity, error) = observe()?;
        match activity {
            Some(Activity::Idle) => return Ok(()),
            Some(Activity::Working | Activity::Blocked | Activity::Starting) => {
                unavailable_since = tokio::time::Instant::now();
            }
            _ if unavailable_since.elapsed() >= Duration::from_secs(10) => {
                return Err(error.unwrap_or_else(|| "The Assistant is unavailable.".into()));
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

pub async fn submit(
    integration: &Manifest,
    text: String,
    images: Vec<String>,
) -> Result<Submission, String> {
    if text.len() > 16_384
        || (text.trim().is_empty() && images.is_empty())
        || images.len() > 4
        || images.iter().any(|image| image.len() > 5_593_000)
    {
        return Err("Send up to 16 KiB of text and four images of up to 4 MiB each.".into());
    }
    let payload = serde_json::json!({ "text": text, "images": images }).to_string();
    submission_result(
        bridge(
            integration,
            "submit",
            Some(&payload),
            Duration::from_secs(155),
        )
        .await,
    )
}

impl Submission {
    pub fn display_text(self) -> Result<(String, bool, bool), String> {
        match self {
            Self::Accepted => Ok(("Message accepted by the Assistant.".into(), false, false)),
            Self::Queued => Ok(("Follow-up queued.".into(), false, false)),
            Self::Rejected { message } => Err(message),
            Self::Uncertain { reason } => Ok((
                reason.map_or_else(|| UNCERTAIN.into(), |reason| format!("{UNCERTAIN} {reason}")),
                false,
                true,
            )),
        }
    }
}

fn submission_result(output: Result<Output, BridgeError>) -> Result<Submission, String> {
    match output {
        Err(BridgeError::NotStarted(error)) => Err(error),
        Ok(result) if result.status.success() => Ok(serde_json::from_slice(&result.stdout)
            .unwrap_or(Submission::Uncertain { reason: Some("Invalid bridge submission response.".into()) })),
        Ok(result) => Ok(Submission::Uncertain { reason: Some(bridge_error(&result)) }),
        Err(BridgeError::Transport(reason)) => Ok(Submission::Uncertain { reason: Some(reason) }),
    }
}

#[derive(Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
pub struct Approval {
    pub id: String,
    pub summary: String,
    pub warning: Option<String>,
    pub details: String,
    #[serde(default)]
    pub requires_workspace_choice: bool,
    #[serde(default)]
    pub workspace: Option<String>,
}

impl Approval {
    pub fn validate_decision(&self, approve: bool) -> Result<(), String> {
        if approve && self.requires_workspace_choice {
            return Err(
                "Use the connected assistant app to choose how to move the workspace.".into(),
            );
        }
        Ok(())
    }

}

pub async fn resolve(integration: &Manifest, id: String, approve: bool) -> Result<(), String> {
    let mode = if approve { "approve" } else { "decline" };
    call(integration, mode, Some(id), Duration::from_secs(32))
        .await
        .map(|_| ())
}

pub async fn approval_mode(
    integration: &Manifest,
    mode: &str,
    value: String,
) -> Result<(), String> {
    call(integration, mode, Some(value), Duration::from_secs(32))
        .await
        .map(|_| ())
}

async fn call(
    integration: &Manifest,
    mode: &str,
    text: Option<String>,
    limit: Duration,
) -> Result<String, String> {
    let output = bridge(integration, mode, text.as_deref(), limit)
        .await
        .map_err(|error| match error {
            BridgeError::NotStarted(message) | BridgeError::Transport(message) => message,
        })?;
    if !output.status.success() {
        return Err(bridge_error(&output));
    }
    String::from_utf8(output.stdout).map_err(|error| error.to_string())
}

enum BridgeError {
    NotStarted(String),
    Transport(String),
}

fn bridge_error(output: &Output) -> String {
    let error = String::from_utf8_lossy(&output.stderr);
    let trimmed = error.trim();
    if trimmed.is_empty() {
        "The integration exited without a reply.".into()
    } else {
        trimmed.strip_prefix("Error: ").unwrap_or(trimmed).into()
    }
}

async fn bridge(
    integration: &Manifest,
    mode: &str,
    text: Option<&str>,
    limit: Duration,
) -> Result<Output, BridgeError> {
    let mut child = Command::new(&integration.executable)
        .args(&integration.args)
        .arg(mode)
        .stdin(if text.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| {
            BridgeError::NotStarted(format!("Could not start the integration: {error}"))
        })?;
    timeout(limit, async move {
        if let Some(text) = text {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| std::io::Error::other("Bridge input is unavailable."))?;
            // A CLI that does not implement the verb can exit before reading stdin.
            // Keep its exit status and stderr so an explicit unsupported command is distinguishable.
            if let Err(error) = stdin.write_all(text.as_bytes()).await
                && error.kind() != std::io::ErrorKind::BrokenPipe
            {
                return Err(error);
            }
        }
        child.wait_with_output().await
    })
    .await
    .map_err(|_| {
        BridgeError::Transport(
            "The integration timed out. Check the Assistant before retrying.".into(),
        )
    })?
    .map_err(|error| BridgeError::Transport(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn background_activity_is_optional_and_keeps_the_assistant_idle() {
        let mut snapshot = serde_json::json!({"state":"idle","cursor":"","replies":[]});
        let older: Snapshot = serde_json::from_value(snapshot.clone()).unwrap();
        assert!(!older.background_working);
        snapshot["background_working"] = true.into();
        let active: Snapshot = serde_json::from_value(snapshot).unwrap();
        assert_eq!(active.state, Activity::Idle);
        assert!(active.background_working);
    }

    #[test]
    fn active_integration_controls_working_animation() {
        use tanuki_animation::{Player, Signals};
        use tanuki_pet::{Pet, State};

        let pet = Pet::from_archive(crate::model::DEFAULT_PET).unwrap();
        let mut player = Player::default();
        for (agents, assistant, background, expected) in [
            (false, Some(Activity::Idle), false, State::Idle),
            (false, Some(Activity::Working), false, State::Working),
            (false, Some(Activity::Idle), true, State::Working),
            (true, Some(Activity::Idle), false, State::Idle),
            (true, Some(Activity::Blocked), false, State::Idle),
            (true, Some(Activity::Stopped), false, State::Idle),
            (true, Some(Activity::Unavailable), false, State::Working),
            (true, None, false, State::Working),
            (false, Some(Activity::Stopped), false, State::Idle),
        ] {
            let signals = Signals {
                working: pet_is_working(agents, assistant, background),
                ..Signals::default()
            };
            assert_eq!(
                player
                    .advance(&pet, signals, true, 1.0, Duration::from_millis(32))
                    .0,
                expected
            );
        }
    }

    #[test]
    fn replays_pet_and_external_replies_once_in_feed_order() {
        let mut feed = ReplyFeed::default();
        assert!(feed.cursor().is_none());
        let first = serde_json::from_str(
            r#"{"cursor":"one","replies":[
            {"sequence":10,"text":"reply to a pet submission"},
            {"sequence":11,"text":"reply to an external submission"}
        ]}"#,
        )
        .unwrap();
        assert_eq!(
            feed.receive(first),
            [
                "reply to a pet submission",
                "reply to an external submission"
            ]
        );
        assert_eq!(feed.cursor().as_deref(), Some("one"));
        let next = serde_json::from_str(
            r#"{"cursor":"two","replies":[
            {"sequence":11,"text":"reply to an external submission"},
            {"sequence":12,"text":"reply to an external submission"}
        ]}"#,
        )
        .unwrap();
        assert_eq!(feed.receive(next), ["reply to an external submission"]);
        assert_eq!(feed.cursor().as_deref(), Some("two"));
    }

    #[cfg(unix)]
    #[test]
    fn bridge_acknowledges_a_busy_followup_and_never_retries_uncertain_delivery() {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("bridge");
        let log = directory.path().join("calls");
        fs::write(
            &executable,
            r#"#!/bin/sh
printf '%s\n' "$2" >> "${0%/*}/calls"
case "$2" in
    snapshot) printf '{"state":"working","cursor":"one","replies":[]}' ;;
    submit)
        case "$(cat)" in
            *follow-up*) printf '{"status":"queued"}' ;;
            *reject*) printf '{"status":"rejected","message":"nothing was sent"}' ;;
            *timeout*) printf 'deadline has elapsed\n' >&2; exit 1 ;;
            *) printf '{"status":"accepted"}' ;;
        esac ;;
    approve|decline|approve-auto)
        test "$(cat)" = "request-1" || exit 98
        if [ "$2" = "approve-auto" ]; then
            printf 'workspace changed or action is not eligible for Auto-Approval\n' >&2
            exit 1
        fi ;;
    *) exit 99 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let integration = Manifest {
            version: 1,
            id: "test".into(),
            name: "Test integration".into(),
            protocol: "assistant-v1".into(),
            executable,
            args: vec!["example-bridge".into()],
        };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let snapshot = snapshot(&integration, None).await.unwrap();
                assert_eq!(snapshot.state, Activity::Working);
                assert!(snapshot.approvals.is_empty());
                let mut activity = [Activity::Working, Activity::Blocked, Activity::Idle].into_iter();
                wait_for_idle(|| Ok((activity.next(), None))).await.unwrap();
                assert!(activity.next().is_none());
                assert_eq!(
                    submit(&integration, "follow-up".into(), vec![])
                        .await
                        .unwrap(),
                    Submission::Queued
                );
                assert_eq!(
                    submit(&integration, "next".into(), vec![]).await.unwrap(),
                    Submission::Accepted
                );
                assert_eq!(
                    submit(&integration, "reject".into(), vec![])
                        .await
                        .unwrap()
                        .display_text(),
                    Err("nothing was sent".into())
                );
                let (message, _, uncertain) = submit(&integration, "timeout".into(), vec![])
                    .await
                    .unwrap()
                    .display_text()
                    .unwrap();
                assert!(uncertain);
                assert!(message.contains("deadline has elapsed"));
                resolve(&integration, "request-1".into(), true).await.unwrap();
                resolve(&integration, "request-1".into(), false).await.unwrap();
                assert_eq!(
                    approval_mode(&integration, "approve-auto", "request-1".into()).await,
                    Err("workspace changed or action is not eligible for Auto-Approval".into())
                );
            });
        assert_eq!(
            fs::read_to_string(log).unwrap(),
            "snapshot\nsubmit\nsubmit\nsubmit\nsubmit\napprove\ndecline\napprove-auto\n"
        );
    }

    #[test]
    fn workspace_choices_allow_denial_but_require_the_assistant_app_for_approval() {
        let mut request = Approval {
            id: "test".into(),
            summary: String::new(),
            warning: None,
            details: String::new(),
            requires_workspace_choice: true,
            workspace: None,
        };
        assert!(request.validate_decision(true).is_err());
        assert!(request.validate_decision(false).is_ok());
        request.requires_workspace_choice = false;
        assert!(request.validate_decision(true).is_ok());

    }
}
