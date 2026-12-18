use serde::Serialize;
use std::sync::{OnceLock, mpsc};

#[derive(Debug)]
pub enum Action {
    Pet,
    Wake,
    Hover,
    #[cfg(target_os = "linux")]
    Move(usize, i32, i32),
    Settings,
    Conversation,
    ApprovalChoice {
        token: i32,
        choice: ApprovalChoice,
    },
    Hide,
    FlipSprite,
    Resize(i32),
    TogglePet,
    Command(String, Vec<String>),
    TestNotification,
    UpdateAvailable(String),
    PreviewFact(String),
    Quit,
}

#[derive(Debug)]
pub enum ApprovalChoice {
    Approve,
    Deny,
    Next,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MonitorInfo {
    pub id: String,
    pub name: String,
}

static ACTIONS: OnceLock<mpsc::Sender<Action>> = OnceLock::new();

pub fn action_channel() -> mpsc::Receiver<Action> {
    let (sender, receiver) = mpsc::channel();
    let _ = ACTIONS.set(sender);
    receiver
}

pub fn queue_action(action: Action) {
    if let Some(sender) = ACTIONS.get() {
        let _ = sender.send(action);
    }
}
